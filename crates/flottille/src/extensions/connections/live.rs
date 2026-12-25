//! The live view of an agent's browser (#1734, `docs/extensions.md`, "The live view"): while a
//! window reads its frames, a helper of Flottille's (`live.js`, started by
//! `client::live_helper`) connects to the socket Playwright MCP already binds for the browser,
//! sends the page's frames (Playwright's screencast: frames only when the page changes) and plays
//! the user's input in the same page.
//!
//! The frames are no events: they live here, in memory, the newest alone, never in the store. A
//! window reads them with `connection.browser_frame`, which waits for one newer than the last it
//! has; the same method serves a window of another machine, through its link, as any other. The
//! stream sends ten frames a second at most, the newest of those that came meanwhile, whoever
//! reads it; once the page settles (no frame for [`SETTLE`]) the helper takes one picture at the
//! device's scale, which replaces the last frame: the still page is sharp.
//!
//! The user's input (`connection.browser_input`) is checked here and written to the helper as one
//! of its verbs, which carry coordinates, keys and text, never code. It waits behind the browser's
//! turn, as a call of the agent's does: a login never meets it. The turn is held until the helper
//! says the verb played; one that did not within [`PLAYED`] ends the helper there and then, so that
//! nothing queued behind it ever plays later, under whoever takes the turn next. A dialog the page
//! opens is shown by the view (its words masked) and answered there; a file chooser is cancelled
//! by the daemon (`client`). A helper that fails to start is started again after 1, 2, 4… seconds,
//! 30 at most, and the view says why meanwhile.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot, watch};

use crate::daemon::Daemon;

/// The shortest time between two frames sent: ten a second at most.
pub const EVERY: Duration = Duration::from_millis(100);
/// How long the page shows no new frame before it counts as settled.
pub const SETTLE: Duration = Duration::from_millis(300);
/// How long a read waits for a newer frame before it answers with none.
const WAIT: Duration = Duration::from_secs(2);
/// How long the helper may take to play a verb.
const PLAYED: Duration = Duration::from_secs(5);
/// The longest text typed or pasted at once.
const TEXT: usize = 10_000;
/// The most characters typed by one verb: each plays well within [`PLAYED`], inside the turn.
/// Small, as an Enter it types may submit a form whose page opens a dialog: the verb is then said
/// played, and the characters of it after the Enter play once the dialog is answered (the parts
/// after it never do).
const TYPED: usize = 20;
/// How long a viewer that read no frame still counts as watching.
const WATCHING: Duration = Duration::from_secs(5);
/// The longest wait before a helper that failed is started again.
const BACK_OFF: Duration = Duration::from_secs(30);
/// The id of the verb that gives the page back its size, which no input takes (one the helper's
/// numbers carry exactly).
const RESTORE: u64 = 1 << 50;
/// What the view says when the user's Playwright cannot stream.
const UNSUPPORTED: &str = "the Playwright that runs this browser has no screencast, which the \
                           live view needs: the view shows the card's picture. A newer \
                           @playwright/mcp brings it";

/// How long a stream nobody reads lives on.
fn idle() -> Duration {
    std::env::var("FLOTTILLE_LIVE_IDLE_MS")
        .ok()
        .filter(|_| cfg!(debug_assertions))
        .and_then(|ms| ms.parse().ok())
        .map(Duration::from_millis)
        .unwrap_or(Duration::from_secs(10))
}

/// What a window reads of a stream.
#[derive(Clone, Default)]
struct Seen {
    /// Each frame sent, and each dialog opened or answered, takes the next number, from the time
    /// the stream started.
    seq: u64,
    frame: Option<Frame>,
    /// The dialog the page shows (`{type, message, default}`), until it is answered.
    dialog: Option<Value>,
    /// Why the stream ended, once it did.
    ended: Option<String>,
}

#[derive(Clone)]
struct Frame {
    /// A JPEG, in base64.
    picture: Arc<str>,
    /// The page's size, in CSS pixels.
    width: u64,
    height: u64,
    /// The still picture, at the device's scale.
    sharp: bool,
}

/// One browser's stream, while a window reads it.
struct Stream {
    seen: watch::Sender<Seen>,
    verbs: mpsc::UnboundedSender<String>,
    next: AtomicU64,
    played: Mutex<HashMap<u64, oneshot::Sender<()>>>,
    read_at: Mutex<Instant>,
    /// The page's size when its helper started (`ready`), before this stream changed it.
    started_at: Mutex<Option<Value>>,
    /// The windows that read it, by the id each gives, and when each last did.
    viewers: Mutex<HashMap<String, (Instant, Option<u64>)>>,
    /// The tab it streams, by its id (#1801): `None` for the page the agent last opened.
    tab: Mutex<Option<u64>>,
    /// Asks its task to end the helper's process at once (its own `Child`, never a pid that may
    /// be another's), and is told once it is ended.
    kill: mpsc::UnboundedSender<oneshot::Sender<()>>,
    /// What reads and writes its streams, aborted with the stream.
    task: tokio::task::AbortHandle,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The streams of every browser, by its key (`adapters::browser_key`).
#[derive(Default)]
pub struct Streams {
    streams: Mutex<HashMap<String, Arc<Stream>>>,
    /// The browsers whose helper failed to start: how many times in a row, when it may start
    /// again, and why.
    failing: Mutex<HashMap<String, (u32, Instant, String)>>,
    /// The size each browser's page had before a live view first changed it: what it gets back
    /// once no view watches, whichever helper changed it, even one that was ended (a helper only
    /// knows the size the page had when it started).
    originals: Mutex<HashMap<String, Value>>,
    /// The tabs of each browser a live view resized (#1801), by their ids: each gets back its
    /// size once no view watches, whichever helper resized it.
    resized: Mutex<HashMap<String, std::collections::BTreeSet<u64>>>,
}

impl Streams {
    /// Whether the browser `key` streams to a live view now.
    pub fn streaming(&self, key: &str) -> bool {
        self.of(key).is_some()
    }

    fn of(&self, key: &str) -> Option<Arc<Stream>> {
        self.streams
            .lock()
            .unwrap()
            .get(key)
            .filter(|stream| stream.seen.borrow().ended.is_none())
            .cloned()
    }

    /// Why the helper of `key` is not started again yet, while it waits after a failure.
    fn waiting(&self, key: &str) -> Option<String> {
        let failing = self.failing.lock().unwrap();
        let (_, until, why) = failing.get(key)?;
        let left = until.checked_duration_since(Instant::now())?;
        Some(format!(
            "the live view could not start: {why}; it tries again in {} s",
            left.as_millis().div_ceil(1000).max(1)
        ))
    }

    /// The helper of `key` failed to start, `why`: it waits twice as long as the time before,
    /// [`BACK_OFF`] at most (at once for a Playwright that cannot stream).
    fn failed(&self, key: &str, why: &str, unsupported: bool) {
        let mut failing = self.failing.lock().unwrap();
        let times = failing.get(key).map_or(0, |(times, _, _)| *times) + 1;
        let wait = match unsupported {
            true => BACK_OFF,
            false => Duration::from_secs(1 << (times - 1).min(5)).min(BACK_OFF),
        };
        failing.insert(
            key.to_owned(),
            (times, Instant::now() + wait, why.to_owned()),
        );
    }

    /// The helper of `key` streams: it starts afresh next time.
    fn started(&self, key: &str) {
        self.failing.lock().unwrap().remove(key);
    }
}

/// Where the tab `tab` of the browser is (#1801), as its card listed it at the last look: its
/// place among the pages and its address, by which the helper finds that page and keeps it.
/// `None` for no tab asked.
fn tab_where(
    daemon: &Daemon,
    name: &str,
    session: &str,
    tab: Option<u64>,
) -> Result<Option<Value>, String> {
    let Some(tab) = tab else {
        return Ok(None);
    };
    daemon
        .extensions
        .connections
        .views
        .card(name, session)
        .and_then(|card| card.tab_where(tab))
        .map(|(index, url)| Some(json!({"index": index, "url": url})))
        .ok_or_else(|| format!("no tab {tab} of the browser of {name} is open"))
}

/// `connection.browser_frame {name, session?, tab?, after?}`: the newest frame of the browser, once
/// it is newer than `after` (the `seq` of the last one the window has), waiting [`WAIT`] at most;
/// with none newer, the same `seq` and no picture. The first read starts the stream; a stream
/// nobody read for a while ends. `tab` streams that tab of the browser (#1801), whichever the
/// agent acts in: the helper watches its page and never selects it.
pub async fn frame(
    daemon: &Arc<Daemon>,
    name: &str,
    session: &str,
    tab: Option<u64>,
    after: Option<u64>,
    viewer: &str,
) -> Result<Value, String> {
    let views = &daemon.extensions.connections.views;
    if views.card(name, session).is_none() {
        return Err(format!("no browser of {name} is open"));
    }
    let place = tab_where(daemon, name, session, tab)?;
    // Agent-browser's browser shows its pictures: the live view is Playwright MCP's.
    if super::client::drives_agent_browser(daemon, name) {
        return Err(format!(
            "the browser of {name} is agent-browser's, whose view shows its pictures: the live \
             view is Playwright MCP's"
        ));
    }
    let key = super::adapters::browser_key(name, session);
    let stream = streamed(daemon, name, session, &key)?;
    *stream.read_at.lock().unwrap() = Instant::now();
    // Another tab asked: the helper streams its page from now on, and the frame of the one before
    // is no longer the view's. One tab per stream: while another window views another tab of
    // the browser, this view waits for it to close rather than take the stream from it.
    if let Some(place) = place {
        let before = *stream.tab.lock().unwrap();
        if before != tab {
            let other = stream
                .viewers
                .lock()
                .unwrap()
                .iter()
                .any(|(id, (read, of))| id != viewer && *of == before && read.elapsed() < WATCHING);
            if other {
                return Err(format!(
                    "another window views another tab of the browser of {name}: this view \
                     waits until it closes"
                ));
            }
            *stream.tab.lock().unwrap() = tab;
            stream.seen.send_modify(|seen| seen.frame = None);
            let mut watch = json!({"verb": "watch"});
            watch["index"] = place["index"].clone();
            watch["url"] = place["url"].clone();
            played_in_time(daemon, &key, &stream, watch).await?;
        }
    }
    stream
        .viewers
        .lock()
        .unwrap()
        .insert(viewer.to_owned(), (Instant::now(), tab));
    let mut seen = stream.seen.subscribe();
    let after = after.unwrap_or(0);
    let newer = tokio::time::timeout(
        WAIT,
        seen.wait_for(|seen| seen.ended.is_some() || seen.seq > after && seen.frame.is_some()),
    )
    .await;
    let seen = match newer {
        Ok(Ok(seen)) => seen.clone(),
        _ => stream.seen.borrow().clone(),
    };
    *stream.read_at.lock().unwrap() = Instant::now();
    if let Some(why) = &seen.ended {
        forget(daemon, &key, &stream);
        return Err(why.clone());
    }
    let frame = seen.frame.filter(|_| seen.seq > after);
    Ok(json!({
        "name": name,
        "session": session,
        "tab": tab,
        "seq": seen.seq,
        "picture": frame.as_ref().map(|frame| &*frame.picture),
        "width": frame.as_ref().map(|frame| frame.width),
        "height": frame.as_ref().map(|frame| frame.height),
        "sharp": frame.as_ref().is_some_and(|frame| frame.sharp),
        "dialog": seen.dialog,
    }))
}

/// `connection.browser_input {name, session?, input, viewer?}`: the user's input, played in the
/// page the live view shows, once the browser's turn is free; answered once it is played. While
/// the page waits for its dialog, the dialog's answer alone is taken: the input that opened it
/// stays stuck in the page until then, and anything behind it would wait for it. `end`: the
/// window `viewer` closed its view; once no window watches, the page gets back its size, inside
/// the turn, and the stream ends.
pub async fn input(
    daemon: &Arc<Daemon>,
    name: &str,
    session: &str,
    tab: Option<u64>,
    input: &Value,
    viewer: &str,
) -> Result<Value, String> {
    let mut verb = verb(input)?;
    // The page of the tab the view shows (#1801): the page the helper watches, which it holds
    // itself, never one found again by a place that a tab closing meanwhile would shift.
    if verb["verb"] != "end" && tab.is_some() {
        verb["watched"] = json!(true);
    }
    let key = super::adapters::browser_key(name, session);
    let lives = &daemon.extensions.connections.lives;
    let answered = json!({"name": name, "session": session});
    if verb["verb"] == "end" {
        if let Some(stream) = lives.of(&key) {
            let mut viewers = stream.viewers.lock().unwrap();
            viewers.remove(viewer);
            viewers.retain(|_, (read, _)| read.elapsed() < WATCHING);
            // An empty line is the stream's own word to end: its task gives the page back its
            // size under the turn, then closes the helper's input.
            if viewers.is_empty() {
                let _ = stream.verbs.send(String::new());
            }
        }
        return Ok(answered);
    }
    let stream = lives
        .of(&key)
        .ok_or_else(|| format!("the live view of the browser of {name} is not open"))?;
    // The input goes to the tab the view shows, and to no other.
    if tab.is_some() && *stream.tab.lock().unwrap() != tab {
        return Err(format!(
            "the live view of the browser of {name} shows another tab: the input was not played"
        ));
    }
    // A dialog's answer never waits behind the turn: the page waits for it, and so may the
    // call that holds the turn.
    if verb["verb"] == "dialog" {
        played_in_time(daemon, &key, &stream, verb).await?;
        return Ok(answered);
    }
    let waits = || "the page waits for its dialog to be answered first".to_owned();
    if stream.seen.borrow().dialog.is_some() {
        return Err(waits());
    }
    super::client::in_turn(daemon, &key, async {
        // The stream may have ended, or the page opened a dialog, while the input waited for
        // the turn.
        let seen = stream.seen.borrow().clone();
        if seen.ended.is_some() {
            return Err(format!(
                "the live view of the browser of {name} is not open"
            ));
        }
        if seen.dialog.is_some() {
            return Err(waits());
        }
        // A long text is typed a part at a time, each within its own deadline.
        // The page's own size is kept before a view first changes it.
        if verb["verb"] == "resize" {
            let at_start = stream.started_at.lock().unwrap().clone();
            let size = at_start.or_else(|| {
                let seen = stream.seen.borrow();
                seen.frame
                    .as_ref()
                    .map(|frame| json!({"width": frame.width, "height": frame.height}))
            });
            if let Some(size) = size {
                lives
                    .originals
                    .lock()
                    .unwrap()
                    .entry(key.clone())
                    .or_insert(size);
            }
            if let Some(tab) = tab {
                lives
                    .resized
                    .lock()
                    .unwrap()
                    .entry(key.clone())
                    .or_default()
                    .insert(tab);
            }
        }
        for (part, verb) in typed_in_parts(verb).into_iter().enumerate() {
            // A part may have opened a dialog (an Enter that sent a form): the page takes
            // nothing more until it is answered, and the rest of the text is not typed.
            if part > 0 && stream.seen.borrow().dialog.is_some() {
                return Err(
                    "the page opened a dialog while the text was typed: the rest of it was not \
                     typed"
                        .to_owned(),
                );
            }
            played_in_time(daemon, &key, &stream, verb).await?;
        }
        Ok(())
    })
    .await
    .ok_or_else(|| "its browser does not run".to_owned())??;
    Ok(answered)
}

/// `verb`, a text to type cut into verbs of [`TYPED`] characters at most; any other alone.
fn typed_in_parts(verb: Value) -> Vec<Value> {
    let Some(text) = verb["text"].as_str().filter(|_| verb["verb"] == "type") else {
        return vec![verb];
    };
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunks(TYPED)
        .map(|part| {
            let mut typed = json!({"verb": "type", "text": part.iter().collect::<String>()});
            // Each part in the page of the tab the view shows.
            if !verb["watched"].is_null() {
                typed["watched"] = verb["watched"].clone();
            }
            typed
        })
        .collect()
}

/// `verb` played by the helper within [`PLAYED`]; else its helper is ended there and then, the
/// turn still held: nothing it queued plays later.
async fn played_in_time(
    daemon: &Daemon,
    key: &str,
    stream: &Arc<Stream>,
    verb: Value,
) -> Result<(), String> {
    if played(stream, verb).await {
        return Ok(());
    }
    let why = format!(
        "the page did not take the input within {} seconds: the live view starts again",
        PLAYED.as_secs()
    );
    ended_now(daemon, key, stream, &why).await;
    Err(why)
}

/// The helper of `stream` ended at once by its own task, which holds its `Child` (a process the
/// daemon reaped is never signalled: its pid may be another's by then), `why` said to its
/// readers.
async fn ended_now(daemon: &Daemon, key: &str, stream: &Arc<Stream>, why: &str) {
    let (ack, acked) = oneshot::channel();
    if stream.kill.send(ack).is_ok() {
        let _ = tokio::time::timeout(Duration::from_secs(2), acked).await;
    }
    stream.task.abort();
    stream
        .seen
        .send_modify(|seen| seen.ended = Some(why.to_owned()));
    forget(daemon, key, stream);
}

/// The answer awaited for a verb, given up when its wait is dropped.
struct Awaited<'a> {
    stream: &'a Stream,
    id: u64,
}

impl Drop for Awaited<'_> {
    fn drop(&mut self) {
        self.stream.played.lock().unwrap().remove(&self.id);
    }
}

/// `verb` written to the helper, waited for until played, [`PLAYED`] at most: whether it played.
/// It carries that deadline, past which the helper drops it unplayed.
async fn played(stream: &Stream, mut verb: Value) -> bool {
    let id = stream.next.fetch_add(1, Ordering::Relaxed);
    verb["id"] = json!(id);
    verb["before"] = json!(flottille_core::store::now_ms() as u64 + PLAYED.as_millis() as u64);
    let (done, answered) = oneshot::channel();
    stream.played.lock().unwrap().insert(id, done);
    let _awaited = Awaited { stream, id };
    stream.verbs.send(verb.to_string()).is_ok()
        && tokio::time::timeout(PLAYED, answered)
            .await
            .is_ok_and(|answered| answered.is_ok())
}

/// The helper's verb for the user's `input`, built here from what it says, checked: a verb never
/// carries anything but coordinates, a button, a key's name and text.
fn verb(input: &Value) -> Result<Value, String> {
    let kind = input["kind"].as_str().unwrap_or_default();
    let number = |key: &str, limit: f64| -> Result<f64, String> {
        input[key]
            .as_f64()
            .filter(|value| value.is_finite() && value.abs() <= limit)
            .ok_or_else(|| format!("`{key}` is a number of {limit} at most"))
    };
    let point = || -> Result<(f64, f64), String> {
        let (x, y) = (number("x", 100_000.)?, number("y", 100_000.)?);
        Ok((x.max(0.), y.max(0.)))
    };
    let text = |key: &str| -> Result<String, String> {
        input[key]
            .as_str()
            .filter(|text| text.chars().count() <= TEXT)
            .map(str::to_owned)
            .ok_or_else(|| format!("`{key}` is a text of {TEXT} characters at most"))
    };
    Ok(match kind {
        "move" | "down" | "up" => {
            let (x, y) = point()?;
            let button = match input["button"].as_str().unwrap_or("left") {
                button @ ("left" | "right" | "middle") => button,
                _ => return Err("`button` is left, right or middle".into()),
            };
            let count = input["count"].as_u64().unwrap_or(1).clamp(1, 3);
            json!({"verb": kind, "x": x, "y": y, "button": button, "count": count})
        }
        "wheel" => {
            let (x, y) = point()?;
            json!({"verb": "wheel", "x": x, "y": y,
                "dx": number("dx", 100_000.)?, "dy": number("dy", 100_000.)?})
        }
        "press" => json!({"verb": "press", "key": key_of(input)?}),
        "type" => json!({"verb": "type", "text": text("text")?}),
        "paste" => json!({"verb": "insert", "text": text("text")?}),
        "resize" => {
            let side = |key: &str| {
                input[key]
                    .as_u64()
                    .filter(|side| (100..=4000).contains(side))
                    .ok_or_else(|| format!("`{key}` is a number of pixels from 100 to 4000"))
            };
            json!({"verb": "resize", "width": side("width")?, "height": side("height")?})
        }
        "dialog" => {
            let accept = input["accept"]
                .as_bool()
                .ok_or("`accept` says whether the dialog is accepted")?;
            let text = match input.get("text") {
                None | Some(Value::Null) => None,
                Some(_) => Some(text("text")?),
            };
            json!({"verb": "dialog", "accept": accept, "text": text})
        }
        "end" => json!({"verb": "end"}),
        _ => {
            return Err(
                "`kind` is move, down, up, wheel, press, type, paste, resize, dialog or end".into(),
            );
        }
    })
}

/// A key as Playwright names it: a character, or a name of letters and digits, joined by `+` to
/// the modifiers held (`Control+a`, `Shift+ArrowLeft`, `Enter`).
fn key_of(input: &Value) -> Result<String, String> {
    let refused = || "`key` names a key as Playwright does: `Enter`, `Control+a`".to_owned();
    let key = input["key"].as_str().ok_or_else(refused)?;
    // `+` itself, alone or after the modifiers (`Control++`), is a key too.
    let parts: Vec<&str> = match key.strip_suffix("++") {
        _ if key == "+" => vec!["+"],
        Some(held) => held.split('+').chain(["+"]).collect(),
        None => key.split('+').collect(),
    };
    let fits = key.len() <= 64
        && parts.iter().all(|part| {
            part.chars().count() == 1 && !part.chars().any(char::is_control)
                || !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric())
        });
    fits.then(|| key.to_owned()).ok_or_else(refused)
}

/// The stream of the browser `key` (`session` of the connection `name`), started when none runs
/// and its helper does not wait after a failure. The streams are not held while it starts.
fn streamed(
    daemon: &Arc<Daemon>,
    name: &str,
    session: &str,
    key: &str,
) -> Result<Arc<Stream>, String> {
    let lives = &daemon.extensions.connections.lives;
    if let Some(stream) = lives.of(key) {
        return Ok(stream);
    }
    if let Some(why) = lives.waiting(key) {
        return Err(why);
    }
    let mut child = match super::client::live_helper(daemon, key) {
        Ok(child) => child,
        Err(why) => {
            lives.failed(key, &why, false);
            return Err(lives.waiting(key).unwrap_or(why));
        }
    };
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("the live view's streams could not be opened".into());
    };
    // Its numbers go on from the time it starts: a window that read a stream before reads the
    // new one's frames as newer.
    let (seen, _) = watch::channel(Seen {
        seq: flottille_core::store::now_ms() as u64,
        ..Seen::default()
    });
    let (verbs, asked) = mpsc::unbounded_channel();
    let (kill, kills) = mpsc::unbounded_channel();
    // The task is given its stream once it is made: it never looks for one that is not yet.
    let (give, given) = oneshot::channel::<Weak<Stream>>();
    let (owner, of) = (
        Arc::downgrade(daemon),
        Of {
            key: key.to_owned(),
            name: name.to_owned(),
            session: session.to_owned(),
        },
    );
    let task = tokio::spawn(async move {
        if let Ok(stream) = given.await {
            run(owner, of, stream, child, stdin, stdout, (asked, kills)).await;
        }
    });
    let stream = Arc::new(Stream {
        seen,
        verbs,
        next: AtomicU64::new(1),
        played: Mutex::new(HashMap::new()),
        read_at: Mutex::new(Instant::now()),
        started_at: Mutex::new(None),
        viewers: Mutex::new(HashMap::new()),
        tab: Mutex::new(None),
        kill,
        task: task.abort_handle(),
    });
    let _ = give.send(Arc::downgrade(&stream));
    let mut streams = lives.streams.lock().unwrap();
    // Another read started one meanwhile: it is the one kept, and this one ends as it is dropped.
    if let Some(kept) = streams
        .get(key)
        .filter(|kept| kept.seen.borrow().ended.is_none())
    {
        return Ok(kept.clone());
    }
    streams.insert(key.to_owned(), stream.clone());
    Ok(stream)
}

/// The browser a stream is of: its key, its connection and its session.
struct Of {
    key: String,
    name: String,
    session: String,
}

/// `text`, a word of the page's, masked as the browser's card is: with the place its last agent
/// worked in.
async fn masked(daemon: &Daemon, of: &Of, text: &str) -> String {
    let card = daemon
        .extensions
        .connections
        .views
        .card(&of.name, &of.session);
    let masks = super::views::Masking::read(card.and_then(|card| card.place)).await;
    masks.text(text)
}

/// The stream `stream` of `key` forgotten, when it is still the one kept.
fn forget(daemon: &Daemon, key: &str, stream: &Arc<Stream>) {
    let mut streams = daemon.extensions.connections.lives.streams.lock().unwrap();
    if streams
        .get(key)
        .is_some_and(|kept| Arc::ptr_eq(kept, stream))
    {
        streams.remove(key);
    }
}

/// What a stream does while it lives: the helper's messages read, its frames sent at most every
/// [`EVERY`], the still picture asked once the page settled, the verbs written; it ends when the
/// helper does, or nobody read it for [`idle`].
async fn run(
    daemon: Weak<Daemon>,
    of: Of,
    stream: Weak<Stream>,
    mut child: tokio::process::Child,
    mut stdin: tokio::process::ChildStdin,
    stdout: tokio::process::ChildStdout,
    (mut asked, mut kills): (
        mpsc::UnboundedReceiver<String>,
        mpsc::UnboundedReceiver<oneshot::Sender<()>>,
    ),
) {
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    let mut sent_at: Option<Instant> = None;
    // The frame that waits for its turn, and when the last came.
    let mut waiting: Option<Frame> = None;
    let mut came_at = Instant::now();
    // The last frame the screencast sent, and whether the still picture was asked since.
    let mut last: Option<Arc<str>> = None;
    let mut still_asked = true;
    let mut sharp_shown = false;
    let mut tick = tokio::time::interval(Duration::from_millis(25));
    let key = of.key.clone();
    // Whether it sent a frame, what it last said went wrong, and whether it cannot stream.
    let (mut framed, mut said_wrong, mut unsupported) = (false, None::<String>, false);
    let why = loop {
        tokio::select! {
            line = lines.next_line() => {
                let Ok(Some(line)) = line else {
                    break "its helper stopped".to_owned();
                };
                let Ok(said) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                let Some(stream) = stream.upgrade() else {
                    break "nobody reads it".to_owned();
                };
                if let Some(picture) = said["frame"].as_str() {
                    let frame = Frame {
                        picture: picture.into(),
                        width: said["width"].as_u64().unwrap_or_default(),
                        height: said["height"].as_u64().unwrap_or_default(),
                        sharp: said["sharp"] == true,
                    };
                    if !framed && let Some(daemon) = daemon.upgrade() {
                        daemon.extensions.connections.lives.started(&key);
                    }
                    framed = true;
                    if frame.sharp {
                        waiting = Some(frame);
                        continue;
                    }
                    // The still picture's own capture makes the screencast send the page again:
                    // the same picture is no change.
                    if sharp_shown && last.as_ref() == Some(&frame.picture) {
                        continue;
                    }
                    last = Some(frame.picture.clone());
                    came_at = Instant::now();
                    still_asked = false;
                    waiting = Some(frame);
                } else if let Some(dialog) = said.get("dialog") {
                    // The page's words, masked before they leave the daemon.
                    let dialog = match (dialog.is_object(), daemon.upgrade()) {
                        (true, Some(daemon)) => {
                            let text = |field: &str| dialog[field].as_str().unwrap_or_default();
                            let message = masked(&daemon, &of, text("message")).await;
                            let default = masked(&daemon, &of, text("default")).await;
                            Some(json!({"type": dialog["type"], "message": message,
                                "default": default}))
                        }
                        _ => None,
                    };
                    stream.seen.send_modify(|seen| {
                        seen.seq += 1;
                        seen.dialog = dialog;
                    });
                } else if said["filechooser"] == true {
                    if let Some(daemon) = daemon.upgrade() {
                        let key = key.clone();
                        tokio::spawn(async move {
                            super::client::chooser_cancelled(&daemon, &key).await;
                        });
                    }
                } else if let Some(id) = said["done"].as_u64() {
                    if let Some(done) = stream.played.lock().unwrap().remove(&id) {
                        let _ = done.send(());
                    }
                } else if said["ready"] == true {
                    *stream.started_at.lock().unwrap() = Some(said["size"].clone());
                } else if said["unsupported"] == true {
                    unsupported = true;
                } else if let Some(error) = said["error"].as_str() {
                    eprintln!("flottille daemon: the live view of {key}: {error}");
                    said_wrong = Some(error.to_owned());
                }
            }
            verb = asked.recv() => {
                let Some(verb) = verb else {
                    break "nobody reads it".to_owned();
                };
                if verb.is_empty() {
                    break "the view closed".to_owned();
                }
                if stdin.write_all(format!("{verb}\n").as_bytes()).await.is_err() {
                    break "its helper stopped".to_owned();
                }
            }
            Some(ack) = kills.recv() => {
                // A verb did not play in time: the helper ends now, while its caller holds the
                // turn; that caller says why and forgets the stream.
                let _ = child.start_kill();
                let _ = child.wait().await;
                let _ = ack.send(());
                return;
            }
            _ = tick.tick() => {}
        }
        let Some(stream) = stream.upgrade() else {
            break "nobody reads it".to_owned();
        };
        let now = Instant::now();
        // Nobody waits for a frame, nor read one for a while.
        if stream.seen.receiver_count() == 0
            && now.duration_since(*stream.read_at.lock().unwrap()) > idle()
        {
            break "nobody reads it".to_owned();
        }
        if waiting.is_some() && sent_at.is_none_or(|at| now.duration_since(at) >= EVERY) {
            let frame = waiting.take().expect("a frame waits");
            sharp_shown = frame.sharp;
            stream.seen.send_modify(|seen| {
                seen.seq += 1;
                seen.frame = Some(frame);
            });
            sent_at = Some(now);
        }
        if !still_asked && waiting.is_none() && now.duration_since(came_at) >= SETTLE {
            still_asked = true;
            let still = json!({"id": 0, "verb": "still"}).to_string();
            if stdin
                .write_all(format!("{still}\n").as_bytes())
                .await
                .is_err()
            {
                break "its helper stopped".to_owned();
            }
        }
    };
    // A helper that never sent a frame failed to start: it waits before the next.
    let restoring = why != "its helper stopped";
    let said = match (framed, daemon.upgrade()) {
        (false, Some(daemon)) if !restoring => {
            let lives = &daemon.extensions.connections.lives;
            let wrong = match unsupported {
                true => UNSUPPORTED.to_owned(),
                false => match said_wrong {
                    Some(wrong) => masked(&daemon, &of, &wrong).await,
                    None => why,
                },
            };
            lives.failed(&key, &wrong, unsupported);
            lives.waiting(&key).unwrap_or(wrong)
        }
        _ => format!("the live view of the browser ended: {why}"),
    };
    // It ends for its readers first: a view opened meanwhile starts a stream of its own at once,
    // its input queued behind this one's restore. Kept here until this task is done: a stream
    // that is dropped aborts its task.
    let _kept = stream.upgrade();
    if let Some(stream) = &_kept {
        stream.seen.send_modify(|seen| seen.ended = Some(said));
        if let Some(daemon) = daemon.upgrade() {
            forget(&daemon, &key, stream);
        }
    }
    // The page gets back the size it had before the first view, under the browser's turn as any
    // input of the view's: never during an agent's call or a login.
    if restoring && let Some(daemon) = daemon.upgrade() {
        let lives = &daemon.extensions.connections.lives;
        let restore = async {
            let Some(size) = lives.originals.lock().unwrap().get(&key).cloned() else {
                return;
            };
            // Every tab a view resized, whichever helper did (one ended since knows nothing of it),
            // found as the card lists it now.
            let card = daemon
                .extensions
                .connections
                .views
                .card(&of.name, &of.session);
            let pages: Vec<Value> = lives
                .resized
                .lock()
                .unwrap()
                .get(&key)
                .into_iter()
                .flatten()
                .filter_map(|tab| card.as_ref()?.tab_where(*tab))
                .map(|(index, url)| json!({"index": index, "url": url}))
                .collect();
            let verb = json!({"id": RESTORE, "verb": "restore", "size": size, "pages": pages,
                "before": flottille_core::store::now_ms() as u64 + PLAYED.as_millis() as u64});
            if stdin
                .write_all(format!("{verb}\n").as_bytes())
                .await
                .is_err()
            {
                return;
            }
            let restored = async {
                while let Ok(Some(line)) = lines.next_line().await {
                    if serde_json::from_str::<Value>(&line)
                        .is_ok_and(|said| said["done"].as_u64() == Some(RESTORE))
                    {
                        return true;
                    }
                }
                false
            };
            // Kept while another view watches: its own end gives it back.
            if tokio::time::timeout(PLAYED, restored).await == Ok(true) && lives.of(&key).is_none()
            {
                lives.originals.lock().unwrap().remove(&key);
                lives.resized.lock().unwrap().remove(&key);
            }
        };
        super::client::in_turn(&daemon, &key, restore).await;
    }
    // Its input closed, the helper leaves the browser to the agent; then it is ended.
    drop(stdin);
    if tokio::time::timeout(Duration::from_secs(2), child.wait())
        .await
        .is_err()
    {
        let _ = child.start_kill();
        let _ = child.wait().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_verb_carries_coordinates_keys_and_text_never_code() {
        let click = verb(&json!({"kind": "down", "x": 12.5, "y": 40, "count": 2})).unwrap();
        assert_eq!(
            click,
            json!({"verb": "down", "x": 12.5, "y": 40.0, "button": "left", "count": 2})
        );
        assert_eq!(
            verb(&json!({"kind": "paste", "text": "Zoë 東京"})).unwrap(),
            json!({"verb": "insert", "text": "Zoë 東京"})
        );
        for key in [
            "Enter",
            "Control+a",
            "Shift+ArrowLeft",
            "+",
            "é",
            "Control++",
        ] {
            assert!(verb(&json!({"kind": "press", "key": key})).is_ok(), "{key}");
        }
        // Nothing but the verbs: no script, no key that is a sentence, no number that is none.
        for refused in [
            json!({"kind": "evaluate", "text": "document.cookie"}),
            json!({"kind": "run", "code": "process.exit()"}),
            json!({"kind": "press", "key": "a(); b"}),
            json!({"kind": "press", "key": ""}),
            json!({"kind": "move", "x": "1e400", "y": 0}),
            json!({"kind": "down", "x": 1, "y": 1, "button": "back"}),
            json!({"kind": "resize", "width": 50, "height": 600}),
            json!({"kind": "type", "text": "x".repeat(TEXT + 1)}),
        ] {
            assert!(verb(&refused).is_err(), "{refused}");
        }
        // Whatever else the input says is not carried.
        let moved = verb(&json!({"kind": "move", "x": 1, "y": 2, "code": "alert(1)"})).unwrap();
        assert!(moved.get("code").is_none(), "{moved}");
    }
}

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
//! turn, as a call of the agent's does: a login never meets it. A dialog the page opens is shown
//! by the view and answered there; a file chooser is cancelled by the daemon (`client`).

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
    /// The helper's process: what reads and writes its streams, aborted with the stream.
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
}

impl Streams {
    fn of(&self, key: &str) -> Option<Arc<Stream>> {
        self.streams.lock().unwrap().get(key).cloned()
    }
}

/// `connection.browser_frame {name, session?, after?}`: the newest frame of the browser, once it
/// is newer than `after` (the `seq` of the last one the window has), waiting [`WAIT`] at most;
/// with none newer, the same `seq` and no picture. The first read starts the stream; a stream
/// nobody read for a while ends.
pub async fn frame(
    daemon: &Arc<Daemon>,
    name: &str,
    session: &str,
    after: Option<u64>,
) -> Result<Value, String> {
    let views = &daemon.extensions.connections.views;
    if views.card(name, session).is_none() {
        return Err(format!("no browser of {name} is open"));
    }
    let key = super::adapters::browser_key(name, session);
    let stream = streamed(daemon, &key)?;
    *stream.read_at.lock().unwrap() = Instant::now();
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
        return Err(format!("the live view of the browser ended: {why}"));
    }
    let frame = seen.frame.filter(|_| seen.seq > after);
    Ok(json!({
        "name": name,
        "session": session,
        "seq": seen.seq,
        "picture": frame.as_ref().map(|frame| &*frame.picture),
        "width": frame.as_ref().map(|frame| frame.width),
        "height": frame.as_ref().map(|frame| frame.height),
        "sharp": frame.as_ref().is_some_and(|frame| frame.sharp),
        "dialog": seen.dialog,
    }))
}

/// `connection.browser_input {name, session?, input}`: the user's input, played in the page the
/// live view shows, once the browser's turn is free; answered once it is played.
pub async fn input(
    daemon: &Arc<Daemon>,
    name: &str,
    session: &str,
    input: &Value,
) -> Result<Value, String> {
    let verb = verb(input)?;
    let key = super::adapters::browser_key(name, session);
    let stream = daemon
        .extensions
        .connections
        .lives
        .of(&key)
        .filter(|stream| stream.seen.borrow().ended.is_none())
        .ok_or_else(|| format!("the live view of the browser of {name} is not open"))?;
    // A dialog's answer never waits behind the turn: the page waits for it, and so may the
    // call that holds the turn.
    if verb["verb"] == "dialog" {
        played(&stream, verb).await;
    } else {
        super::client::in_turn(daemon, &key, played(&stream, verb))
            .await
            .ok_or_else(|| "its browser does not run".to_owned())?;
    }
    Ok(json!({"name": name, "session": session}))
}

/// `verb` written to the helper, waited for until played, [`PLAYED`] at most.
async fn played(stream: &Stream, mut verb: Value) {
    let id = stream.next.fetch_add(1, Ordering::Relaxed);
    verb["id"] = json!(id);
    let (done, played) = oneshot::channel();
    stream.played.lock().unwrap().insert(id, done);
    if stream.verbs.send(verb.to_string()).is_ok() {
        let _ = tokio::time::timeout(PLAYED, played).await;
    }
    stream.played.lock().unwrap().remove(&id);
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
        _ => {
            return Err(
                "`kind` is move, down, up, wheel, press, type, paste, resize or dialog".into(),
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

/// The stream of the browser `key`, started when none runs.
fn streamed(daemon: &Arc<Daemon>, key: &str) -> Result<Arc<Stream>, String> {
    let lives = &daemon.extensions.connections.lives;
    let mut streams = lives.streams.lock().unwrap();
    if let Some(stream) = streams.get(key)
        && stream.seen.borrow().ended.is_none()
    {
        return Ok(stream.clone());
    }
    let mut child = super::client::live_helper(daemon, key)?;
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
    // The task is given its stream once it is made: it never looks for one that is not yet.
    let (give, given) = oneshot::channel::<Weak<Stream>>();
    let (owner, of) = (Arc::downgrade(daemon), key.to_owned());
    let task = tokio::spawn(async move {
        if let Ok(stream) = given.await {
            run(owner, of, stream, child, stdin, stdout, asked).await;
        }
    });
    let stream = Arc::new(Stream {
        seen,
        verbs,
        next: AtomicU64::new(1),
        played: Mutex::new(HashMap::new()),
        read_at: Mutex::new(Instant::now()),
        task: task.abort_handle(),
    });
    let _ = give.send(Arc::downgrade(&stream));
    streams.insert(key.to_owned(), stream.clone());
    Ok(stream)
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
    key: String,
    stream: Weak<Stream>,
    mut child: tokio::process::Child,
    mut stdin: tokio::process::ChildStdin,
    stdout: tokio::process::ChildStdout,
    mut asked: mpsc::UnboundedReceiver<String>,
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
                    stream.seen.send_modify(|seen| {
                        seen.seq += 1;
                        seen.dialog = Some(dialog.clone()).filter(|dialog| !dialog.is_null());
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
                } else if let Some(error) = said["error"].as_str() {
                    eprintln!("flottille daemon: the live view of {key}: {error}");
                }
            }
            verb = asked.recv() => {
                let Some(verb) = verb else {
                    break "nobody reads it".to_owned();
                };
                if stdin.write_all(format!("{verb}\n").as_bytes()).await.is_err() {
                    break "its helper stopped".to_owned();
                }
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
    // Its input closed, the helper leaves the browser to the agent; then it is ended.
    drop(stdin);
    if tokio::time::timeout(Duration::from_secs(2), child.wait())
        .await
        .is_err()
    {
        let _ = child.start_kill();
        let _ = child.wait().await;
    }
    if let Some(stream) = stream.upgrade() {
        stream.seen.send_modify(|seen| seen.ended = Some(why));
        if let Some(daemon) = daemon.upgrade() {
            forget(&daemon, &key, &stream);
        }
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

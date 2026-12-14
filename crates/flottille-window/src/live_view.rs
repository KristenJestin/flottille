//! The live view of an agent's browser (#1734, `docs/extensions.md`, "The live view"): while the
//! larger view is open, a thread of its own reads the browser's frames from the daemon of its
//! machine (`connection.browser_frame`, which waits for a newer one), and another sends the user's
//! input there in the order it came (`connection.browser_input`). Each has its own connection, so
//! neither waits behind the page's other reads; a window of another machine reads through its
//! link as any other request does.
//!
//! What the user does on the picture is mapped to the page: a point to the page's CSS pixels (the
//! picture is drawn whole in its box), a key to Playwright's name for it or to its text, a paste to
//! the clipboard's text, the wheel to pixels.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use serde_json::{Value, json};

use crate::link::{Conn, Connect, Update, Updates};
use crate::session_link::SessionUpdate;

/// How long a read of a frame may take: the daemon answers within two seconds.
const READ: Duration = Duration::from_secs(8);
/// How long an input may wait: behind the agent's call that holds the browser.
const PLAYED: Duration = Duration::from_secs(60);

/// A frame of the page, and the dialog it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveFrame {
    pub seq: u64,
    /// A JPEG in base64; `None` when only the dialog changed.
    pub picture: Option<String>,
    /// The page's size, in CSS pixels.
    pub width: u32,
    pub height: u32,
    /// The still picture of a settled page, at the device's scale.
    pub sharp: bool,
    pub dialog: Option<PageDialog>,
}

/// A dialog the page opened: `alert`, `confirm`, `prompt` or `beforeunload`.
#[derive(Clone, Debug, PartialEq)]
pub struct PageDialog {
    pub kind: String,
    pub message: String,
    /// What a prompt holds at first.
    pub default: String,
}

impl PageDialog {
    fn of(value: &Value) -> Option<PageDialog> {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
        value.is_object().then(|| PageDialog {
            kind: text("type"),
            message: text("message"),
            default: text("default"),
        })
    }

    /// Whether it may be refused: an alert has only OK.
    pub fn can_cancel(&self) -> bool {
        self.kind != "alert"
    }

    /// Whether it asks for a text.
    pub fn asks_text(&self) -> bool {
        self.kind == "prompt"
    }
}

impl LiveFrame {
    pub fn of(value: &Value) -> LiveFrame {
        LiveFrame {
            seq: value["seq"].as_u64().unwrap_or_default(),
            picture: value["picture"].as_str().map(str::to_owned),
            width: value["width"].as_u64().unwrap_or_default() as u32,
            height: value["height"].as_u64().unwrap_or_default() as u32,
            sharp: value["sharp"] == true,
            dialog: PageDialog::of(&value["dialog"]),
        }
    }
}

/// What the live view's threads tell the view.
#[derive(Clone, Debug, PartialEq)]
pub enum LiveNews {
    Frame(LiveFrame),
    /// The daemon refused to stream or to play the user's input, and why.
    Failed(String),
}

/// Where the threads tell the view what they heard: the page's updates, which the window takes
/// as it takes its link's, with the page's token.
#[derive(Clone)]
pub struct Tell {
    pub updates: Updates,
    pub token: u64,
}

impl Tell {
    /// Whether the page may still take it.
    fn unbounded_send(&self, news: LiveNews) -> Result<(), ()> {
        self.updates
            .unbounded_send(Update::Session {
                token: self.token,
                update: SessionUpdate::BrowserLive(news),
            })
            .map_err(drop)
    }
}

/// The threads of one open view: they end when it is dropped.
pub struct Live {
    stop: Arc<AtomicBool>,
    inputs: Sender<Value>,
    connect: Connect,
    browser: Value,
    news: Tell,
}

impl Drop for Live {
    /// The view closed: its threads end, and its stream ends there and then, the page given back
    /// the size it had (a `viewer` cannot end it: its stream ends unread, as surely).
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.send(json!({"kind": "end"}));
    }
}

impl Live {
    /// Reads the frames of the browser `session` of the connection `name` on the machine
    /// `connect` reaches, of its tab `tab` when it lists tabs (#1801), each sent to `news`, and
    /// sends what [`Live::send`] is given there, to that tab's page.
    pub fn start(
        connect: Connect,
        name: String,
        session: String,
        tab: Option<u64>,
        news: Tell,
    ) -> Live {
        let stop = Arc::new(AtomicBool::new(false));
        let (inputs, asked) = channel();
        // Its own id among the windows that watch the browser: the stream ends only once the
        // last of them leaves.
        static VIEWS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let viewer = format!(
            "{}-{}-{}",
            std::process::id(),
            VIEWS.fetch_add(1, Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos())
        );
        let mut browser = json!({"name": name, "session": session, "viewer": viewer});
        if let Some(tab) = tab {
            browser["tab"] = json!(tab);
        }
        {
            let (connect, stop, news, browser) =
                (connect.clone(), stop.clone(), news.clone(), browser.clone());
            std::thread::Builder::new()
                .name("flottille-live-frames".into())
                .spawn(move || frames(&connect, &stop, &news, &browser))
                .expect("a thread for the live view's frames");
        }
        {
            let (connect, news, browser) = (connect.clone(), news.clone(), browser.clone());
            std::thread::Builder::new()
                .name("flottille-live-input".into())
                .spawn(move || played(&connect, &asked, &news, &browser))
                .expect("a thread for the live view's input");
        }
        Live {
            stop,
            inputs,
            connect,
            browser,
            news,
        }
    }

    /// The user's input, played in the page in the order it came; the answer to a dialog and the
    /// view's end at once, on their own.
    pub fn send(&self, input: Value) {
        if input["kind"] != "dialog" && input["kind"] != "end" {
            let _ = self.inputs.send(input);
            return;
        }
        let (connect, news) = (self.connect.clone(), self.news.clone());
        let mut params = self.browser.clone();
        params["input"] = input;
        let _ = std::thread::Builder::new()
            .name("flottille-live-answer".into())
            .spawn(move || {
                let answered = connected(&connect)
                    .ok_or_else(|| "the browser's machine cannot be reached".to_owned())
                    .and_then(|mut conn| {
                        conn.ask_within("connection.browser_input", params, PLAYED)?
                    });
                if let Err(why) = answered {
                    let _ = news.unbounded_send(LiveNews::Failed(why));
                }
            });
    }
}

fn connected(connect: &Connect) -> Option<Conn> {
    Conn::new(connect().ok()?).ok()
}

/// Reads the frames, each newer than the last, until the view closes.
fn frames(connect: &Connect, stop: &AtomicBool, news: &Tell, browser: &Value) {
    let mut after = 0;
    let mut said: Option<String> = None;
    while !stop.load(Ordering::Relaxed) {
        let Some(mut conn) = connected(connect) else {
            std::thread::sleep(Duration::from_millis(500));
            continue;
        };
        while !stop.load(Ordering::Relaxed) {
            let mut asked = browser.clone();
            asked["after"] = json!(after);
            let sent = match conn.ask_within("connection.browser_frame", asked, READ) {
                Ok(Ok(answer)) => {
                    said = None;
                    let frame = LiveFrame::of(&answer);
                    // A stream started again counts afresh.
                    after = frame.seq;
                    if frame.picture.is_none() && frame.dialog.is_none() {
                        continue;
                    }
                    news.unbounded_send(LiveNews::Frame(frame))
                }
                Ok(Err(why)) => {
                    let sent = match said.as_ref() == Some(&why) {
                        true => Ok(()),
                        false => news.unbounded_send(LiveNews::Failed(why.clone())),
                    };
                    said = Some(why);
                    std::thread::sleep(Duration::from_secs(1));
                    sent
                }
                Err(_) => break,
            };
            if sent.is_err() {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Sends each input in turn; of the moves that wait, only the last.
fn played(connect: &Connect, asked: &Receiver<Value>, news: &Tell, browser: &Value) {
    let mut conn: Option<Conn> = None;
    let mut next: Option<Value> = None;
    loop {
        let input = match next.take() {
            Some(input) => input,
            None => match asked.recv() {
                Ok(input) => input,
                Err(_) => return,
            },
        };
        let mut input = input;
        while input["kind"] == "move" {
            match asked.try_recv() {
                Ok(later) if later["kind"] == "move" => input = later,
                Ok(later) => {
                    next = Some(later);
                    break;
                }
                Err(_) => break,
            }
        }
        if conn.is_none() {
            conn = connected(connect);
        }
        let Some(link) = conn.as_mut() else {
            continue;
        };
        let mut params = browser.clone();
        params["input"] = input;
        match link.ask_within("connection.browser_input", params, PLAYED) {
            Ok(Ok(_)) => {}
            Ok(Err(why)) => {
                if news.unbounded_send(LiveNews::Failed(why)).is_err() {
                    return;
                }
            }
            Err(_) => conn = None,
        }
    }
}

/// The point `at` of the picture's box of size `size`, in the page of size `page` (CSS pixels),
/// the picture drawn whole and centred in its box; `None` outside the picture.
pub fn to_page(at: (f32, f32), size: (f32, f32), page: (u32, u32)) -> Option<(f64, f64)> {
    let (width, height) = (page.0.max(1) as f32, page.1.max(1) as f32);
    let scale = (size.0 / width).min(size.1 / height);
    if scale <= 0. {
        return None;
    }
    let (left, top) = (
        (size.0 - width * scale) / 2.,
        (size.1 - height * scale) / 2.,
    );
    let (x, y) = ((at.0 - left) / scale, (at.1 - top) / scale);
    let inside = (0. ..=width).contains(&x) && (0. ..=height).contains(&y);
    inside.then(|| (round(x), round(y)))
}

/// [`to_page`], a point outside the picture brought to its nearest edge: where a button pressed
/// in the page is released when the mouse left it.
pub fn to_page_edge(at: (f32, f32), size: (f32, f32), page: (u32, u32)) -> Option<(f64, f64)> {
    let (width, height) = (page.0.max(1) as f32, page.1.max(1) as f32);
    let scale = (size.0 / width).min(size.1 / height);
    if scale <= 0. {
        return None;
    }
    let (left, top) = (
        (size.0 - width * scale) / 2.,
        (size.1 - height * scale) / 2.,
    );
    let x = ((at.0 - left) / scale).clamp(0., width);
    let y = ((at.1 - top) / scale).clamp(0., height);
    Some((round(x), round(y)))
}

fn round(value: f32) -> f64 {
    (f64::from(value) * 10.).round() / 10.
}

/// What a key pressed on the picture does in the page.
#[derive(Clone, Debug, PartialEq)]
pub enum Keyed {
    /// A key Playwright names, with the modifiers held: `Enter`, `Control+a`, `Shift+Tab`.
    Press(String),
    /// Text typed.
    Type(String),
    /// The clipboard's text, pasted.
    Paste,
}

/// The key `key` (as GPUI names it: `a`, `enter`, `pageup`), `typed` its text, with the modifiers
/// held, in the page.
pub fn keyed(
    key: &str,
    typed: Option<&str>,
    (control, alt, shift, platform): (bool, bool, bool, bool),
) -> Option<Keyed> {
    let named = match key {
        "enter" => Some("Enter"),
        "backspace" => Some("Backspace"),
        "tab" => Some("Tab"),
        "escape" => Some("Escape"),
        "delete" => Some("Delete"),
        "insert" => Some("Insert"),
        "left" => Some("ArrowLeft"),
        "right" => Some("ArrowRight"),
        "up" => Some("ArrowUp"),
        "down" => Some("ArrowDown"),
        "home" => Some("Home"),
        "end" => Some("End"),
        "pageup" => Some("PageUp"),
        "pagedown" => Some("PageDown"),
        _ => None,
    };
    let function = key
        .strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .filter(|n| (1..=12).contains(n))
        .map(|n| format!("F{n}"));
    if (control || platform) && !alt && key == "v" {
        return Some(Keyed::Paste);
    }
    let held = |name: String| {
        let mut parts = Vec::new();
        for (on, modifier) in [
            (control, "Control"),
            (alt, "Alt"),
            (platform, "Meta"),
            (shift, "Shift"),
        ] {
            if on {
                parts.push(modifier.to_owned());
            }
        }
        parts.push(name);
        parts.join("+")
    };
    if let Some(name) = named.map(str::to_owned).or(function) {
        return Some(Keyed::Press(held(name)));
    }
    if control || alt || platform {
        let name = match key {
            "space" => " ".to_owned(),
            key if key.chars().count() == 1 => key.to_owned(),
            _ => return None,
        };
        return Some(Keyed::Press(held(name)));
    }
    let text = typed
        .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
        .map(str::to_owned)
        .or_else(|| match key {
            "space" => Some(" ".to_owned()),
            key if key.chars().count() == 1 => Some(key.to_owned()),
            _ => None,
        })?;
    Some(Keyed::Type(text))
}

/// The pixels a wheel moved by GPUI's delta (`lines` when it counts lines): positive scrolls the
/// page down and right, as Playwright's wheel does, where GPUI's positive delta moves the content
/// down.
pub fn wheeled(x: f32, y: f32, lines: bool) -> (f64, f64) {
    let unit = if lines { 40. } else { 1. };
    (round(-x * unit), round(-y * unit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_of_the_picture_is_a_point_of_the_page() {
        // The box at the page's own size: the same point.
        assert_eq!(
            to_page((120., 48.), (900., 560.), (900, 560)),
            Some((120., 48.))
        );
        // A page twice as large, drawn at half its size.
        assert_eq!(
            to_page((100., 50.), (640., 360.), (1280, 720)),
            Some((200., 100.))
        );
        // Drawn whole and centred: the bands beside the picture are no page.
        assert_eq!(to_page((10., 50.), (800., 300.), (400, 300)), None);
        assert_eq!(
            to_page((250., 0.), (800., 300.), (400, 300)),
            Some((50., 0.))
        );
        // Released outside: at the nearest edge.
        assert_eq!(
            to_page_edge((-40., 500.), (900., 560.), (900, 560)),
            Some((0., 500.))
        );
    }

    #[test]
    fn a_key_is_said_as_playwright_names_it() {
        let none = (false, false, false, false);
        assert_eq!(keyed("a", Some("a"), none), Some(Keyed::Type("a".into())));
        assert_eq!(keyed("e", Some("é"), none), Some(Keyed::Type("é".into())));
        assert_eq!(
            keyed("space", Some(" "), none),
            Some(Keyed::Type(" ".into()))
        );
        assert_eq!(
            keyed("enter", None, none),
            Some(Keyed::Press("Enter".into()))
        );
        assert_eq!(
            keyed("tab", None, (false, false, true, false)),
            Some(Keyed::Press("Shift+Tab".into()))
        );
        assert_eq!(
            keyed("a", Some("a"), (true, false, false, false)),
            Some(Keyed::Press("Control+a".into()))
        );
        assert_eq!(
            keyed("pagedown", None, none),
            Some(Keyed::Press("PageDown".into()))
        );
        assert_eq!(keyed("f5", None, none), Some(Keyed::Press("F5".into())));
        assert_eq!(
            keyed("v", Some("v"), (true, false, false, false)),
            Some(Keyed::Paste)
        );
        assert_eq!(
            keyed("v", Some("v"), (false, false, false, true)),
            Some(Keyed::Paste)
        );
        assert_eq!(keyed("capslock", None, none), None);
    }

    #[test]
    fn the_wheel_scrolls_the_page_as_the_user_scrolled() {
        // GPUI's delta is negative when the content moves up: the page scrolls down.
        assert_eq!(wheeled(0., -120., false), (0., 120.));
        assert_eq!(wheeled(0., 3., true), (0., -120.));
    }
}

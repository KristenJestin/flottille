//! The window's timings (`docs/developer.md`, "Timings"): while this machine's Developer mode
//! records them, each action that opens something (a session, a page, a panel, Settings, a
//! dialog) with the requests it sent and the time to its first frame with content, the frames
//! whose view took longer than 50 ms to build, and how long each event waited before it was
//! handled. Appended to a file of the window's own beside the daemon's, which this machine's daemon
//! names. Off, each place costs one atomic read.
//!
//! The recording is the window's own (`Timings`, a global of its app): its views read it from
//! their context, its threads from the connection they dial. The shell wraps the window's
//! `Connect` (`dialling`) so that dialling says, on the thread that dials, whose window the
//! connection serves; a `Conn` keeps it.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use flottille_core::timings::{Writer, ms};
use gpui_kit::{App, Global};
use serde_json::json;

use crate::link::Connect;

/// A frame whose view takes longer than this to build is written.
pub const SLOW_FRAME: Duration = Duration::from_millis(50);

/// One window's recording.
#[derive(Default)]
pub struct Timings {
    on: AtomicBool,
    next_action: AtomicU64,
    recording: Mutex<Recording>,
    writer: Writer,
}

#[derive(Default)]
struct Recording {
    /// The window's file, beside the daemon's.
    file: Option<PathBuf>,
    /// The daemon's file the window follows: only its own off stops the recording.
    follows: Option<PathBuf>,
    /// The action opening now: its id, its kind, when it began, the requests it sent.
    action: Option<(u64, &'static str, Instant, u32)>,
}

/// The window's recording, as its app holds it.
pub struct Window(pub Arc<Timings>);

impl Global for Window {}

thread_local! {
    /// The recording of the window whose connection this thread dialled last.
    static DIALLED: RefCell<Option<Arc<Timings>>> = const { RefCell::new(None) };
}

/// The window's recording of this app, made the first time it is asked.
pub fn window(cx: &mut App) -> Arc<Timings> {
    if !cx.has_global::<Window>() {
        cx.set_global(Window(Arc::default()));
    }
    cx.global::<Window>().0.clone()
}

/// The window's recording of this app, when it has one.
pub fn of(cx: &App) -> Option<Arc<Timings>> {
    cx.try_global::<Window>().map(|window| window.0.clone())
}

/// `connect`, each dial saying on its thread that the connection is `timings`' window's.
pub fn dialling(connect: Connect, timings: Arc<Timings>) -> Connect {
    Arc::new(move || {
        DIALLED.with(|dialled| *dialled.borrow_mut() = Some(timings.clone()));
        connect()
    })
}

/// The recording of the window whose connection this thread dialled last.
pub fn dialled() -> Option<Arc<Timings>> {
    DIALLED.with(|dialled| dialled.borrow().clone())
}

impl Timings {
    /// Whether the window records: what each place asks first.
    pub fn on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    fn recording(&self) -> std::sync::MutexGuard<'_, Recording> {
        self.recording.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self, recording: &Recording, kind: &str, fields: serde_json::Value) {
        if let Some(file) = &recording.file {
            self.writer.line(file, kind, fields);
        }
    }

    /// Follows what this machine's daemon says: on, written beside `file`.
    pub fn follow(&self, on: bool, file: &Path) {
        let mut recording = self.recording();
        recording.follows = Some(file.to_owned());
        recording.file = Some(flottille_core::timings::window_file(file));
        if !on {
            recording.action = None;
        }
        self.on.store(on, Ordering::Relaxed);
    }

    /// The daemon's file the window follows, once it said it.
    pub fn follows(&self) -> Option<PathBuf> {
        self.recording().follows.clone()
    }

    /// The user opened something of `kind`: the requests from now on are its own until its
    /// first frame with content.
    pub fn opened(&self, kind: &'static str) {
        if !self.on() {
            return;
        }
        let id = self.next_action.fetch_add(1, Ordering::Relaxed) + 1;
        self.recording().action = Some((id, kind, Instant::now(), 0));
    }

    /// A frame of `kind` with its content is drawn: the action opening it, if it is one, is
    /// written.
    pub fn shown(&self, kind: &'static str) {
        if !self.on() {
            return;
        }
        let mut recording = self.recording();
        if !recording
            .action
            .is_some_and(|(_, opening, _, _)| opening == kind)
        {
            return;
        }
        let Some((id, kind, began, requests)) = recording.action.take() else {
            return;
        };
        self.write(
            &recording,
            "action",
            json!({"id": id, "action": kind, "first_frame_ms": ms(began.elapsed()),
                "requests": requests}),
        );
    }

    /// Whether an action of `kind` is opening.
    pub fn opening(&self, kind: &'static str) -> bool {
        self.on()
            && self
                .recording()
                .action
                .is_some_and(|(_, opening, _, _)| opening == kind)
    }

    /// A request answered after `took`: the action opening, if one is, sent it.
    pub fn round_trip(&self, method: &str, took: Duration) {
        if !self.on() {
            return;
        }
        let mut recording = self.recording();
        let action = recording.action.as_mut().map(|(id, _, _, requests)| {
            *requests += 1;
            *id
        });
        self.write(
            &recording,
            "round_trip",
            json!({"action": action, "method": method, "ms": ms(took)}),
        );
    }

    /// An event of the daemon named `name`, stored at `at` (milliseconds since the Unix epoch),
    /// is being handled.
    pub fn event_handled(&self, name: &str, at: u64) {
        if !self.on() {
            return;
        }
        let waited = flottille_core::store::now_ms().saturating_sub(at);
        self.write(
            &self.recording(),
            "event_wait",
            json!({"name": name, "ms": waited as f64}),
        );
    }

    /// Measures the building of `view`'s frame until it is dropped: a slow one is written.
    pub fn frame(self: &Arc<Self>, view: &'static str) -> Frame {
        Frame(self.on().then(|| (self.clone(), view, Instant::now())))
    }
}

pub struct Frame(Option<(Arc<Timings>, &'static str, Instant)>);

impl Drop for Frame {
    fn drop(&mut self) {
        if let Some((timings, view, began)) = &self.0
            && began.elapsed() > SLOW_FRAME
            && timings.on()
        {
            timings.write(
                &timings.recording(),
                "slow_frame",
                json!({"view": view, "ms": ms(began.elapsed())}),
            );
        }
    }
}

/// [`Timings::frame`] of this app's window.
pub fn frame(view: &'static str, cx: &App) -> Frame {
    match cx.try_global::<Window>() {
        Some(window) => window.0.frame(view),
        None => Frame(None),
    }
}

/// [`Timings::opened`] of this app's window.
pub fn opened(kind: &'static str, cx: &App) {
    if let Some(window) = cx.try_global::<Window>() {
        window.0.opened(kind);
    }
}

/// [`Timings::shown`] of this app's window.
pub fn shown(kind: &'static str, cx: &App) {
    if let Some(window) = cx.try_global::<Window>() {
        window.0.shown(kind);
    }
}

/// The action of `kind` opening, if one is, is written once the frame being built is drawn: its
/// content, which this frame holds, is then on screen.
pub fn shown_once_drawn(kind: &'static str, window: &gpui_kit::Window, cx: &App) {
    if let Some(timings) = of(cx)
        && timings.opening(kind)
    {
        window.on_next_frame(move |_, _| timings.shown(kind));
    }
}

/// Whether this app's window records.
pub fn on(cx: &App) -> bool {
    cx.try_global::<Window>()
        .is_some_and(|window| window.0.on())
}

//! The window's timings (`docs/developer.md`, "Timings"): while this machine's Developer mode
//! records them, each action that opens something (a session, a page, Settings, a dialog) with
//! the requests it sent and the time to its first frame with content, the frames whose view took
//! longer than 50 ms to build, and how long each event waited before it was handled. Appended to
//! the file the daemon writes, which this machine's daemon names. Off, each place costs one
//! atomic read.
//!
//! One recording for the process: a window is one per process, and its requests are asked on
//! threads that have no window to read it from.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use flottille_core::timings::{Writer, ms};
use serde_json::json;

/// A frame whose view takes longer than this to build is written.
pub const SLOW_FRAME: Duration = Duration::from_millis(50);

static ON: AtomicBool = AtomicBool::new(false);
static NEXT_ACTION: AtomicU64 = AtomicU64::new(1);

struct Recording {
    file: Option<PathBuf>,
    writer: Option<Writer>,
    /// The action opening now: its id, its kind, when it began, the requests it sent.
    action: Option<(u64, &'static str, Instant, u32)>,
}

static RECORDING: Mutex<Recording> = Mutex::new(Recording {
    file: None,
    writer: None,
    action: None,
});

fn recording() -> std::sync::MutexGuard<'static, Recording> {
    RECORDING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the window records: what each place asks first.
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Follows what this machine's daemon says: on, written to `file`. Off is taken only from the
/// daemon whose file is written, so that a window of another daemon never stops this one.
pub fn follow(on: bool, file: &Path) {
    let mut recording = recording();
    if on {
        recording.file = Some(file.to_owned());
        recording.writer.get_or_insert_with(Writer::default);
        ON.store(true, Ordering::Relaxed);
    } else if recording.file.as_deref() == Some(file) {
        ON.store(false, Ordering::Relaxed);
        recording.action = None;
    }
}

fn write(recording: &Recording, kind: &str, fields: serde_json::Value) {
    if let (Some(file), Some(writer)) = (&recording.file, &recording.writer) {
        writer.line(file, kind, fields);
    }
}

/// The user opened something of `kind` (`session`, `page`, `settings`, `dialog`): the requests
/// from now on are its own until its first frame with content.
pub fn opened(kind: &'static str) {
    if !on() {
        return;
    }
    let id = NEXT_ACTION.fetch_add(1, Ordering::Relaxed);
    recording().action = Some((id, kind, Instant::now(), 0));
}

/// A frame of `kind` with its content is drawn: the action opening it, if it is one, is written.
pub fn shown(kind: &'static str) {
    if !on() {
        return;
    }
    let mut recording = recording();
    if !recording
        .action
        .is_some_and(|(_, opening, _, _)| opening == kind)
    {
        return;
    }
    let Some((id, kind, began, requests)) = recording.action.take() else {
        return;
    };
    write(
        &recording,
        "action",
        json!({"id": id, "action": kind, "first_frame_ms": ms(began.elapsed()),
            "requests": requests}),
    );
}

/// A request answered after `took`: the action opening, if one is, sent it.
pub fn round_trip(method: &str, took: Duration) {
    if !on() {
        return;
    }
    let mut recording = recording();
    let action = recording.action.as_mut().map(|(id, _, _, requests)| {
        *requests += 1;
        *id
    });
    write(
        &recording,
        "round_trip",
        json!({"action": action, "method": method, "ms": ms(took)}),
    );
}

/// An event of the daemon named `name`, stored at `at` (milliseconds since the Unix epoch), is
/// being handled.
pub fn event_handled(name: &str, at: u64) {
    if !on() {
        return;
    }
    let waited = flottille_core::store::now_ms().saturating_sub(at);
    write(
        &recording(),
        "event_wait",
        json!({"name": name, "ms": waited as f64}),
    );
}

/// Measures the building of `view`'s frame until it is dropped: a slow one is written.
pub fn frame(view: &'static str) -> Frame {
    Frame(on().then(|| (view, Instant::now())))
}

pub struct Frame(Option<(&'static str, Instant)>);

impl Drop for Frame {
    fn drop(&mut self) {
        if let Some((view, began)) = self.0
            && began.elapsed() > SLOW_FRAME
            && on()
        {
            write(
                &recording(),
                "slow_frame",
                json!({"view": view, "ms": ms(began.elapsed())}),
            );
        }
    }
}

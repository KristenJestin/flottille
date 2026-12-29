//! The desktop's own notifications (#1002, `docs/design.md`, §11): `org.freedesktop.Notifications`
//! on the session bus, which every Linux desktop's notification server answers. The daemon sends
//! them itself, never through `notify-send`, and nothing here is specific to one desktop.
//!
//! A platform's sender is an implementation of [`Desktop`]'s calls, with the [`Heard`] it reports:
//! this one is Linux's (`system_notifications/freedesktop.rs`); macOS has none yet, and says so.
//!
//! One notification of Flottille's is one of the desktop's, sent once and closed when it is
//! answered or read elsewhere. The actions are asked for only when the server says it has them
//! (`actions`): the buttons it is given (`rings.rs`), and every notification's default action
//! opens its session. The words of the user's own are taken where the server says so
//! (`inline-reply`, which KDE made and others follow: the action of that name, the signal
//! `NotificationReplied`). The bold and the italics go to a server that says `body-markup`. What a
//! notification is goes in hints, some of Flottille's own (`docs/design.md`, §11). The sound is
//! Flottille's own, played by the daemon, unless the user chose the desktop's: then, on a server
//! that says it plays sounds (`sound`), the notification carries a sound hint.
//!
//! What the desktop tells back is said with the server that told it, the bus's unique name of
//! the connection that owned `org.freedesktop.Notifications` then: another server that takes the
//! name later numbers its notifications from 1 again, and its numbers name none of Flottille's.
//! Every call is given [`ANSWER_WITHIN`]: a bus or a server that hangs holds nothing up.

use std::sync::Arc;
use std::time::Duration;

use flottille_protocol::offers::Written;
use futures::future::BoxFuture;

#[cfg(target_os = "linux")]
#[path = "system_notifications/freedesktop.rs"]
mod system;
#[cfg(not(target_os = "linux"))]
#[path = "system_notifications/none.rs"]
mod system;

pub use system::{Desktop, absent_bus_socket};

/// How long the bus and the server have to answer a call.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(5);

/// What a hint of a notification says.
#[derive(Clone, Debug, PartialEq)]
pub enum Hint {
    Word(String),
    Number(u64),
}

/// What a notification says to the desktop.
#[derive(Default)]
pub struct Outgoing {
    pub summary: String,
    /// Plain words.
    pub body: String,
    /// The same for a server that reads markup, the body escaped when there is none.
    pub markup: Option<String>,
    /// A picture of what it is about (a bot's face), as a file: shown where the server shows one.
    pub image: Option<std::path::PathBuf>,
    /// The buttons beside Open: the key each is told back with, and its label.
    pub buttons: Vec<(String, String)>,
    /// The field the user writes in, where the server has one.
    pub written: Option<Written>,
    /// What it is, in the hints: a name, and a word or a number.
    pub hints: Vec<(&'static str, Hint)>,
    /// Whether it stays until it is answered, rather than leaving after the desktop's own time.
    pub stays: bool,
    /// Whether the desktop plays its own sound for it.
    pub sounds: bool,
    /// Whether the desktop forgets it once shown: the preview of its sound.
    pub passes: bool,
}

/// What the desktop tells back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The user chose an action of the notification `number` of `server` (a bus's unique name):
    /// `default`, or the key of one of its buttons.
    Action {
        server: String,
        number: u32,
        key: String,
    },
    /// The user wrote `text` in the notification `number` of `server`.
    Replied {
        server: String,
        number: u32,
        text: String,
    },
    /// The notification `number` of `server` is gone: closed by the user, expired, or by the
    /// daemon.
    Closed { server: String, number: u32 },
}

impl Heard {
    /// The notification it is of.
    pub fn shown(&self) -> Shown {
        match self {
            Heard::Action { server, number, .. }
            | Heard::Replied { server, number, .. }
            | Heard::Closed { server, number } => (server.clone(), *number),
        }
    }
}

/// A notification the desktop shows: the server that numbered it, and its number.
pub type Shown = (String, u32);

/// What is done with what the desktop tells back, one word after the other.
pub type Hears = Arc<dyn Fn(Heard) -> BoxFuture<'static, ()> + Send + Sync>;

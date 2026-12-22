//! Flottille's mobile core (`docs/remote.md`, "The Android app"): what the phone holds and does in
//! Rust, behind a coarse boundary the Kotlin app reaches through UniFFI.
//!
//! - the device key, sealed by a key the app holds in the Android Keystore (`Sealer`), and the
//!   key of the phone's endpoint;
//! - pairing with the hub's pair code (`Core::join`), and the member list checked back to the
//!   hub's key and its root;
//! - the control session to the hub (presence), a link to each runner, requests signed with the
//!   device key, and each runner's events resumed after the last one seen;
//! - a view state computed here (`ViewState`), handed with each batch of events (`Listener`);
//! - a panic hook that keeps the message for the app's next start (`keep_panics`).

uniffi::setup_scaffolding!();

mod bot;
mod join;
mod keys;
mod link;
mod mobile;
mod panic;
mod start;
mod tunnel;
mod view;

pub use bot::{BotChanges, BotSettings, MemoryEntry};
pub use join::{HubCard, hub_card};
pub use keys::Sealer;
pub use mobile::{AttachedFile, Batch, Core, Event, Listener, Picture, Quote, Reply};
pub use panic::{PANIC_FILE, keep_panics, last_panic};
pub use start::{StartAgent, StartChoices, StartLimit, StartPlace, StartRepository};
pub use tunnel::{Opened, TunnelEnd, TunnelView};
pub use view::{
    ArgumentView, AskOption, AskQuestion, AskView, BotView, ChildView, ConversationView,
    DismissedView, Entry, FileLink, ListedProjectView, LossView, MachineView, MemberView,
    NoticeView, ProjectView, RequestView, RunView, SessionView, SubjectView, TaskSessionView,
    TaskView, ViewState, WorkspaceView,
};

/// Why the core could not do what it was asked: a sentence for the user.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum MobileError {
    Refused {
        why: String,
    },
    /// What was answered is no longer waiting: the request or the question is decided already,
    /// or the machine has none of that number. Its card folds; any other refusal keeps it.
    Gone {
        why: String,
    },
}

impl MobileError {
    pub(crate) fn new(why: impl Into<String>) -> MobileError {
        MobileError::Refused { why: why.into() }
    }
}

impl std::fmt::Display for MobileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MobileError::Refused { why } | MobileError::Gone { why } => f.write_str(why),
        }
    }
}

impl std::error::Error for MobileError {}

/// What the app's side threw that is not a `MobileError` (a sealer's unexpected exception): a
/// refusal said, never a panic of the core.
impl From<uniffi::UnexpectedUniFFICallbackError> for MobileError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> MobileError {
        MobileError::new(format!("the app failed: {}", error.reason))
    }
}

/// What the core says of itself to the hub and to each runner: Flottille's version, the protocols
/// it speaks.
pub(crate) fn hello() -> flottille_link::Hello {
    flottille_link::Hello::ours(env!("CARGO_PKG_VERSION"))
}

/// Whether `url` names the machine it is read on (`localhost`, a name under it, `127.0.0.1`,
/// `[::1]`, `0.0.0.0`): such an address of another machine's run opens through a tunnel, any
/// other opens as it is.
#[uniffi::export]
pub fn address_is_local(url: String) -> bool {
    flottille_protocol::address::is_local(&url)
}

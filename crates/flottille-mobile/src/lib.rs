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
//! - the bots' faces, as the outlines their one model gives (`FaceLife`);
//! - a panic hook that keeps the message for the app's next start (`keep_panics`).

uniffi::setup_scaffolding!();

mod bot;
mod face;
mod face_choice;
mod join;
mod keys;
mod limits;
mod link;
mod listens;
mod mobile;
mod panic;
mod start;
mod tunnel;
mod view;

pub use bot::{BotAccount, BotChanges, BotSettings, FaceChange, MemoryEntry};
pub use face::{FaceLife, FaceLook};
pub use face_choice::{FaceFamily, FaceOption, FaceSurprise};
pub use join::{HubCard, hub_card};
pub use keys::Sealer;
pub use limits::{
    LimitAct, LimitBarSaid, LimitLine, LimitRow, LimitWaiter, LimitsSaid, Offsets, WaitingView,
    limit_bar_said, limits_said,
};
pub use listens::{ListenHeard, ListenSaid, ListenView, NoteWords, listen_said};
pub use mobile::{AttachedFile, Batch, Core, Event, Listener, Picture, Quote, Reply};
pub use panic::{PANIC_FILE, keep_panics, last_panic};
pub use start::{StartAgent, StartChoices, StartLimit, StartPlace, StartRepository};
pub use tunnel::{Opened, TunnelEnd, TunnelView};
pub use view::{
    ArgumentView, AskOption, AskQuestion, AskView, BotReactionView, BotView, ChildView,
    ConversationView, DismissedView, Entry, FileLink, GivenLine, ListedProjectView, LossView,
    MachineView, MemberView, NoticeView, Part, ProjectView, RequestView, RoomView, RunView,
    SessionView, SubjectView, TaskSessionView, TaskView, ViewState, WorkspaceView,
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
    /// No answer came: it may have been done.
    Unanswered {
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
            MobileError::Refused { why }
            | MobileError::Gone { why }
            | MobileError::Unanswered { why } => f.write_str(why),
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

/// An instant as the phone's clock reads it.
#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct Moment {
    /// Milliseconds since the epoch.
    pub ms: u64,
    /// How far east of UTC the clock is at that instant, in seconds.
    pub offset: i32,
}

impl From<Moment> for flottille_protocol::message_times::Moment {
    fn from(moment: Moment) -> Self {
        Self {
            ms: moment.ms,
            offset: moment.offset.into(),
        }
    }
}

/// The time that stands over a message of the user's on a bot's page, said at `at`, the one before
/// it said at `before`, read at `now`: `None` when they are close. The window's rule and its words.
#[uniffi::export]
pub fn time_between(before: Moment, at: Moment, now: Moment, twelve: bool) -> Option<String> {
    flottille_protocol::message_times::between(before.into(), at.into(), now.into(), twelve)
}

/// The line of a wait at a usage limit the conversation keeps, `at` and `ended` its two instants as
/// the phone's clock reads them, read at `now`: the window's words, and the provider's when there is
/// no reset to wait for.
#[uniffi::export]
pub fn limit_said(
    kept: view::LimitKept,
    at: Moment,
    ended: Option<Moment>,
    now: Moment,
    twelve: bool,
) -> String {
    use flottille_protocol::usage_limits::{Clock, REACHED, REFUSED};
    let offset = |ms: u64| {
        let mut known = [Some(at), ended].into_iter().flatten();
        let known = known.find(|moment| moment.ms == ms);
        i64::from(known.unwrap_or(now).offset)
    };
    let clock = Clock {
        now: now.ms,
        offset: &offset,
        twelve,
    };
    let title = if kept.refused { REFUSED } else { REACHED };
    let over = ended.map(|ended| (ended.ms, kept.resumed));
    let said = flottille_protocol::usage_limits::kept(title, at.ms, over, &clock);
    match kept.sentence.filter(|_| ended.is_none()) {
        Some(says) => format!("{said} · {says}"),
        None => said,
    }
}

/// When a bot last spoke, in the few letters its line has room for, read at `now`: the window's words.
#[uniffi::export]
pub fn time_brief(at: Moment, now: Moment, twelve: bool) -> String {
    flottille_protocol::message_times::brief(at.into(), now.into(), twelve)
}

/// The picture of the project `name`, made from its name alone: its shape as the path of an SVG in a
/// box of 24, the shape's colour and the ground's, as `0xrrggbb`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ProjectPicture {
    pub path: String,
    pub over: u32,
    pub under: u32,
}

#[uniffi::export]
pub fn project_picture(name: &str) -> ProjectPicture {
    let picture = flottille_protocol::project_pictures::of(name);
    ProjectPicture {
        path: picture.shape.path().to_owned(),
        over: picture.over,
        under: picture.under,
    }
}

/// The time over a message a bot told, said at `at`, read at `now`: the window's words.
#[uniffi::export]
pub fn time_said(at: Moment, now: Moment, twelve: bool) -> String {
    flottille_protocol::message_times::said(at.into(), now.into(), twelve)
}

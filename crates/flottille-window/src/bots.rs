//! The bots in the window (`docs/bots.md`): the sidebar's "Bots" section above the projects, its
//! heading the Projects heading with a "+" (New bot), one row per bot with its avatar, its name,
//! its state and how many sessions it launched are open; the dialog that makes one; and the
//! settings of a bot, from its page's "⋯" or its row's menu: role, mode, models,
//! scope, look and Remove bot…. There is no Stop and no Start: a bot is always on.

pub mod all_sessions;
mod avatar;
mod form;
mod header;
mod list;
mod look;
mod models;
mod new;
mod notebook;
pub mod sessions;
mod settings;
mod starts;

pub use avatar::{
    avatar, avatar_face_id, colour_hex, face, face_expression, face_of, face_shade, off_mark,
    one_of_many, option, page_face_id, row_face_id, same_pictures, status_mark,
};
pub(crate) use avatar::{say_listening, say_reaction, speaks};
pub use form::{moves_to, pick_a_project};
pub(crate) use header::{beside_field, header, off_card, works};
pub use header::{menu, picture_of};
pub(crate) use list::machine_heading;
pub use list::{BotsSection, Shown};
pub use look::{LookChoice, LookKind, Looks};
pub(crate) use look::{say_left_out, say_models_left_out, say_provider_left_out};
pub use new::NewBot;
pub use notebook::{BotMemory, BotNotebook};
pub use sessions::BotSessions;
pub use settings::BotSettings;
pub use starts::{NewBotStarts, Then as StartsThen};

use gpui_design_system::Icon;
use gpui_kit::{App, ElementId, WeakEntity};
use serde_json::Value;

use crate::model::Bot;
use crate::opening::For;
use crate::shell::Shell;

/// What a page says of a bot that works in every project.
pub const ALL_PROJECTS: &str = "All projects";
/// The ⋯ menu's entries of a bot's page.
pub const SETTINGS_ENTRY: &str = "Settings…";
pub const NOTEBOOK_ENTRY: &str = "Notebook";
pub const MEMORY_ENTRY: &str = "Memory";
/// The switch of the ⋯ menu that shows the bot's work beside what it tells the user.
pub const SHOW_WORK: &str = "Show its work";
pub const REMOVE_BOT: &str = "Remove bot…";
/// The entry of a bot's menus that shows it again, while this machine hides it.
pub const SHOW_HERE: &str = "Show on this machine";
/// What the empty Bots section says under its heading.
pub const NO_BOT_YET: &str = "No bot yet.";
/// What the Bots section says when this machine hides every bot.
pub const ALL_HIDDEN: &str = "Every bot is hidden on this machine";

/// The ⋯ menu's entry of a bot's routines: how many it owns.
pub fn routines_entry(count: usize) -> String {
    format!("Routines ({count})")
}

/// The icons a bot may wear: the kit's, by the name the daemon keeps.
pub const BOT_ICONS: [(&str, &str, Icon); 8] = [
    ("terminal", "Terminal", Icon::Terminal),
    ("service", "Server", crate::glyphs::MACHINES),
    ("search", "Search", Icon::Search),
    ("bell", "Bell", Icon::Bell),
    ("key", "Key", Icon::Key),
    ("branch", "Branch", Icon::Branch),
    ("folder", "Folder", Icon::Folder),
    ("clock", "Clock", Icon::Clock),
];

/// The element id of what holds a bot's row, whose tooltip says its name once the list is closed.
pub fn bot_row_tip_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-tip-{id}").into())
}

pub fn section_id() -> ElementId {
    "bots-section".into()
}
pub fn bot_row_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-{id}").into())
}
/// The "+" beside the window's name.
pub fn new_bot_id() -> ElementId {
    "new-bot".into()
}
/// The line of the empty section.
pub fn no_bot_id() -> ElementId {
    "bots-none".into()
}
/// The line of the section when this machine hides every bot.
pub fn all_hidden_id() -> ElementId {
    "bots-all-hidden".into()
}
/// A bot's row's second line: the last thing it said, until when it waits, or how many sessions it
/// launched are open.
pub fn bot_row_line_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-line-{id}").into())
}
/// When it said it.
pub fn bot_row_when_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-when-{id}").into())
}
/// A bot's avatar on its row, and beside the field of its page.
pub fn bot_row_avatar_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-avatar-{id}").into())
}
pub fn bot_page_avatar_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-page-avatar-{id}").into())
}
/// The menu a right click on a bot's row opens.
pub fn bot_row_menu_id(id: &str) -> String {
    format!("bot-row-menu-{id}")
}

/// The button of a bot's page's header that opens and closes its work (#2124), and what it says
/// the bot has (`2 tasks · 1 agent`).
pub fn rail_toggle_id() -> ElementId {
    "bot-rail-toggle".into()
}
pub fn rail_toggle_counts_id() -> ElementId {
    "bot-rail-toggle-counts".into()
}

pub fn bot_state_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-state-{id}").into())
}
pub fn bot_menu_id() -> ElementId {
    BOT_MENU.into()
}
const BOT_MENU: &str = "bot-menu";
pub fn bot_settings_entry_id() -> ElementId {
    "bot-menu-settings".into()
}
/// All its sessions, in a bot's page's "⋯" (#2689).
pub fn bot_sessions_entry_id() -> ElementId {
    "bot-menu-sessions".into()
}
pub fn bot_notebook_entry_id() -> ElementId {
    "bot-menu-notebook".into()
}
pub fn bot_memory_entry_id() -> ElementId {
    "bot-menu-memory".into()
}
pub fn bot_done_entry_id() -> ElementId {
    "bot-menu-done".into()
}
pub fn bot_work_entry_id() -> ElementId {
    "bot-menu-work".into()
}
/// The "Show its work" switch of a bot's row's menu.
pub fn bot_row_work_entry_id(id: &str) -> ElementId {
    ElementId::Name(format!("{}-work", bot_row_menu_id(id)).into())
}
pub fn bot_remove_entry_id() -> ElementId {
    "bot-menu-remove".into()
}
pub fn bot_routines_entry_id() -> ElementId {
    "bot-menu-routines".into()
}
/// Hide on this machine, in a bot's page's "⋯" (#2101).
pub fn bot_hide_entry_id() -> ElementId {
    "bot-menu-hide".into()
}
/// Hide on this machine, in a bot's row's menu.
pub fn bot_row_hide_entry_id(id: &str) -> ElementId {
    ElementId::Name(format!("{}-hide", bot_row_menu_id(id)).into())
}
/// The mark of the machine a bot of another machine runs on, on its row: its icon in its colour,
/// its name and state in its tooltip, as a project's row of another machine has it.
pub fn bot_machine_mark_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-machine-{id}").into())
}
/// The same mark in its page's header.
pub fn bot_page_machine_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-page-machine-{id}").into())
}
/// The heading of a machine's bots, while the projects are shown by machine.
pub fn bots_machine_id(machine: &str) -> ElementId {
    ElementId::Name(format!("bots-machine-{machine}").into())
}

/// Asks the machine of a bot (`None`: the one in front) a `bot.*` method once the form that asks is
/// drawn: the shell, which carries it, may be what updates that form.
fn ask(
    shell: &WeakEntity<Shell>,
    method: &'static str,
    params: Value,
    then: Then,
    machine: Option<String>,
    cx: &mut App,
) {
    let shell = shell.clone();
    cx.defer(move |cx| {
        shell
            .update(cx, |shell, cx| {
                shell.ask_bot(method, params, then, machine, cx)
            })
            .ok();
    });
}

/// What an answer of the daemon about bots is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// `bot.create`, with the face sent (null for another look), of which its machine may keep a
    /// part, for the New bot it was asked from ([`NewBot::answered`]); with the provider chosen, which
    /// one of before does not take.
    Created {
        sent: Value,
        provider: Option<String>,
        /// The account chosen, which the bot is given once it is made: `bot.create` takes none.
        account: Option<String>,
        /// The models given for its sessions.
        models: Value,
        machine: Option<String>,
        asked: For,
    },
    /// `bot.set` of this bot, with the face sent, for the settings it was asked from
    /// ([`BotSettings::answered`]), or no form from a menu.
    Set(String, Value, For),
    /// `bot.set` of this bot's "Show its work": only a failure is said, the switch says the rest.
    ShowWork(String),
    /// `bot.remove` of this bot, for the confirmation it was asked from.
    Removed(String, For),
    /// `bot.show` of this bot, read for its picture.
    Shown(String),
    /// `bot.show` of this bot on its machine, read to open its settings.
    Settings(String),
    /// The same, read again while they are open: it may have been changed elsewhere.
    Again(String),
    /// `bot.suggest_models` of `machine`, for the sessions' list of this bot's settings or for its
    /// helpers', of New bot with no `bot`.
    Proposed {
        bot: Option<String>,
        machine: Option<String>,
        sessions: bool,
    },
    /// `bot.starts` of this machine (`None`: this one), what New bot opens on.
    Starts(Option<String>),
    /// `project.list` of the bot's machine, the projects its settings offer; the bot as it was
    /// read.
    Projects(Box<Bot>),
    /// `bot.sessions` of this bot on its machine, read for the list of all of them.
    Sessions(String),
    /// `bot.notebook` of this bot on its machine, read to show it.
    Notebook(String),
    /// `provider.list` of this machine, read for the dialog of a bot of it.
    Providers(String),
    /// `routine.list` of the bot's machine, read for the routines its settings list.
    Routines(String),
    /// `routine.list` of the bot's machine, read for how many routines it owns, which its menus
    /// say (#2042).
    Owned(String),
    /// `bot.send` of the ticket `key` handed to the bot `name`.
    Given { key: String, name: String },
}

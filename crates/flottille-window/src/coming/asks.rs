//! What the page of a bot asks of the daemon that holds its routines: of its machine, or of the one
//! a routine runs on. The answers come back by the shell (`shell/bot_sessions.rs`).

use gpui_design_system::{Toast, toast};
use gpui_kit::{App, WeakEntity};
use serde_json::Value;

use crate::opening::For;
use crate::sentences::say;
use crate::shell::Shell;

/// What the answer to a request about a bot's routines leads to.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// `routine.show` of `id`, read for its line, which is open.
    Shown { id: String },
    /// The same, read for the form that changes it: it runs on `machine`, as the bot's names it.
    Change { id: String, machine: Option<String> },
    /// A routine was run, paused, resumed, removed, or a result of its opened.
    Acted { what: Act, name: String },
    /// The form's save, of a routine made or of the one `editing`.
    Saved {
        name: String,
        editing: Option<String>,
        asked: For,
    },
}

/// What is done to a routine from its line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Run,
    Pause,
    Resume,
    Remove,
    Open,
}

impl Act {
    pub(super) fn method(self) -> &'static str {
        match self {
            Act::Run => "routine.run",
            Act::Pause => "routine.pause",
            Act::Resume => "routine.resume",
            Act::Remove => "routine.remove",
            Act::Open => "routine.open",
        }
    }
}

/// Who asks: the page of the bot `bot`.
#[derive(Clone)]
pub struct Asked {
    pub shell: WeakEntity<Shell>,
    pub bot: String,
}

impl Asked {
    /// Asks the machine `machine` as the bot's names it (`None`: the bot's own), once the update
    /// running now is over.
    pub(super) fn ask(
        &self,
        machine: Option<String>,
        method: &'static str,
        params: Value,
        then: Then,
        cx: &mut App,
    ) {
        let (shell, bot) = (self.shell.clone(), self.bot.clone());
        cx.defer(move |cx| {
            shell
                .update(cx, |shell, cx| {
                    let machine = shell.machine_beside(&bot, machine.as_deref(), cx);
                    let then = crate::bots::Then::Coming(bot, then);
                    shell.ask_bot(method, params, then, machine, cx);
                })
                .ok();
        });
    }

    /// The same of `machine` as this window names it (`None`: this one).
    pub(crate) fn ask_on(
        &self,
        machine: Option<String>,
        method: &'static str,
        params: Value,
        then: Then,
        cx: &mut App,
    ) {
        let (shell, bot) = (self.shell.clone(), self.bot.clone());
        cx.defer(move |cx| {
            shell
                .update(cx, |shell, cx| {
                    let then = crate::bots::Then::Coming(bot, then);
                    shell.ask_bot(method, params, then, machine, cx);
                })
                .ok();
        });
    }
}

/// Says why what was asked was not done. What is done is seen on the page.
pub(crate) fn say_refused(then: &Then, why: String, cx: &mut App) {
    let title = match then {
        Then::Shown { .. } => return,
        Then::Change { .. } => say!("coming.routine.not_read").to_owned(),
        Then::Acted { what, name } => match what {
            Act::Run => say!("coming.routine.not_run", name = name),
            Act::Pause => say!("coming.routine.not_paused", name = name),
            Act::Resume => say!("coming.routine.not_resumed", name = name),
            Act::Remove => say!("coming.routine.not_removed", name = name),
            Act::Open => return,
        },
        Then::Saved { name, .. } => say!("coming.routine.not_kept", name = name),
    };
    toast(Toast::failure(title).detail(why), cx);
}

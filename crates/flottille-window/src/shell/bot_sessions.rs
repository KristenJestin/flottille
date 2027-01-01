//! All the sessions of a bot in the panel over its page (#2689): what opens them, what reads them
//! again, and the one chosen, which takes their place. The panel is the one of `over.rs`.

use gpui_design_system::{Toast, toast};
use gpui_kit::{AppContext as _, Context, Window};
use serde_json::{Value, json};

use super::{Selection, Shell};
use crate::bots::all_sessions::{AllSessions, Line};
use crate::page::Page;
use crate::sentences::say;

impl Shell {
    /// Opens all the sessions of the bot `id` over its page, with nothing typed: its "⋯" asks it.
    pub fn open_bot_sessions(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let list = Selection::BotSessions(id.to_owned());
        if self.selected.as_ref() != Some(&list) {
            self.all_sessions = None;
        }
        self.open(list, window, cx);
    }

    /// The list of the bot `id` is about to be shown: the one left, as it was, or a new one. It is
    /// read in both.
    pub(super) fn hold_bot_sessions(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let held = self.all_sessions.as_ref();
        if held.is_none_or(|list| list.read(cx).bot() != id) {
            let Some(bot) = self.snapshot.bot(id).cloned() else {
                return;
            };
            let shell = cx.entity().downgrade();
            self.all_sessions = Some(cx.new(|cx| AllSessions::new(shell, &bot, window, cx)));
        }
    }

    /// The page of the list of the bot `id`, once it is held.
    pub(super) fn bot_sessions_page(&self, id: &str, cx: &gpui_kit::App) -> Page {
        let list = self.all_sessions.as_ref();
        match list.filter(|list| list.read(cx).bot() == id && self.snapshot.bot(id).is_some()) {
            Some(list) => Page::BotSessions {
                bot: id.to_owned(),
                list: list.clone(),
            },
            None => Page::Empty,
        }
    }

    /// Reads the list shown: as it opens, and each time something happened.
    pub(super) fn read_bot_sessions(&mut self, cx: &mut Context<Self>) {
        let Some(Selection::BotSessions(id)) = self.selected.clone() else {
            return;
        };
        let Some(list) = self.all_sessions.clone() else {
            return;
        };
        let machine = list.read(cx).machine().map(str::to_owned);
        if list.update(cx, |list, _| list.asks()) {
            let then = crate::bots::Then::Sessions(id.clone());
            self.ask_bot("bot.sessions", json!({"bot": id}), then, machine, cx);
        }
    }

    pub(super) fn bot_sessions_answered(
        &mut self,
        id: &str,
        answer: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        let list = self.all_sessions.clone();
        let Some(list) = list.filter(|list| list.read(cx).bot() == id) else {
            return;
        };
        let lines = match answer {
            Ok(answer) => Ok(Line::of(&answer)),
            // A machine of before 0.8: what this window knows of them.
            Err(why) if crate::link::unknown_method(&why) => Ok(Line::known(&self.snapshot, id)),
            Err(why) => Err(why),
        };
        if list.update(cx, |list, cx| list.answered(lines, cx)) {
            self.read_bot_sessions(cx);
        }
    }

    /// Opens the session `id` of the list, on `machine` as the bot's names it (`None`: the bot's own).
    /// One that ended long ago is in no list of this window's: the sessions stay until it is read.
    pub(crate) fn open_listed_session(
        &mut self,
        id: &str,
        machine: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let list = self.all_sessions.as_ref();
        let of_the_bot = list.and_then(|list| list.read(cx).machine().map(str::to_owned));
        let this = self.machines.read(cx).machines();
        let this = this.and_then(|read| read.this.clone());
        let machine = machine.map(str::to_owned).or(of_the_bot);
        let machine = machine.filter(|machine| Some(machine) != this.as_ref());
        let row = match &machine {
            Some(machine) => crate::model::elsewhere_id(machine, id),
            None => id.to_owned(),
        };
        let session = Selection::Session(row);
        if self.page_of(&session, cx) != Page::Empty {
            self.open(session, window, cx);
            return;
        }
        match &machine {
            None => self.seen.want(id),
            Some(machine) => {
                if !self.want_ended(machine, id) {
                    let why = say!("bot_sessions.not_reached", machine = machine);
                    toast(
                        Toast::failure(say!("bot_sessions.not_opened")).detail(why),
                        cx,
                    );
                    return;
                }
            }
        }
        self.reopen = Some((session, None));
    }

    /// The session awaited from `machine` cannot be read, `why`.
    pub(super) fn not_read_there(&mut self, machine: &str, why: &str, cx: &mut Context<Self>) {
        let of_it = |session: &Selection| match session {
            Selection::Session(row) => row
                .strip_suffix(machine)
                .is_some_and(|row| row.ends_with('@')),
            _ => false,
        };
        if self.reopen.as_ref().is_some_and(|(page, _)| of_it(page)) {
            self.reopen = None;
            let said = Toast::failure(say!("bot_sessions.not_opened")).detail(why.to_owned());
            toast(said, cx);
        }
    }
}

//! What is behind a bot in the panel over its page: all its sessions (#2689) and what is coming for
//! it (#2690). What opens it, what reads it again, the session chosen there, which takes its place,
//! and what is asked about the bot's routines. The panel is the one of `over.rs`.

use gpui_design_system::{Toast, toast};
use gpui_kit::{App, AppContext as _, Context, Entity, Window};
use serde_json::{Value, json};

use super::{Selection, Shell};
use crate::bots::all_sessions::Line;
use crate::bots::behind::{Behind, Part};
use crate::coming::Then;
use crate::commands::ShellOf;
use crate::page::Page;
use crate::routines::{ForBot, Routine};
use crate::sentences::say;

impl Shell {
    /// Opens what is behind the bot `id` over its page, on `part`, with nothing typed: its "⋯" asks
    /// it.
    pub fn open_bot_behind(
        &mut self,
        id: &str,
        part: Part,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_behind(id, part, None, window, cx);
    }

    /// Opens what is coming for the bot `id`, the line `key` open when one is named: the lines beside
    /// its talk ask it.
    pub fn open_coming(
        &mut self,
        id: &str,
        key: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_behind(id, Part::Coming, key, window, cx);
    }

    fn show_behind(
        &mut self,
        id: &str,
        part: Part,
        key: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = Selection::BotSessions(id.to_owned());
        if self.selected.as_ref() != Some(&panel) {
            self.bot_behind = None;
        }
        self.open(panel, window, cx);
        if let Some(behind) = self.bot_behind.clone() {
            behind.update(cx, |behind, cx| behind.show(part, key, cx));
            self.read_behind(cx);
        }
    }

    /// Opens the memory of the bot `id`: a notice of its talk leads there.
    pub fn open_bot_memory(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_bot_behind(id, Part::Knows, window, cx);
    }

    /// The memory shown behind a bot, `bot` when one is named.
    pub(super) fn memory_behind(
        &self,
        bot: Option<&str>,
        cx: &App,
    ) -> Option<Entity<crate::memory::MemoryTab>> {
        let behind = self.bot_behind.as_ref()?.read(cx);
        let its = bot.is_none_or(|bot| bot == behind.bot());
        its.then(|| behind.memory().clone())
    }

    /// What was done in the scope of the bot whose panel it is.
    pub(super) fn done_behind(&self, cx: &App) -> Option<Entity<crate::done::DoneTab>> {
        Some(self.bot_behind.as_ref()?.read(cx).done().clone())
    }

    /// Reads on its machine what the tab shown does not read by itself: the notebook of the bot.
    pub(crate) fn read_behind(&mut self, cx: &mut Context<Self>) {
        let Some(behind) = self.bot_behind.as_ref().map(|behind| behind.read(cx)) else {
            return;
        };
        if behind.part() != Part::Knows {
            return;
        }
        let (id, machine) = (behind.bot().to_owned(), behind.machine().map(str::to_owned));
        let then = crate::bots::Then::Notebook(id.clone());
        self.ask_bot("bot.notebook", json!({"bot": id}), then, machine, cx);
    }

    /// The notebook of the bot `id` was read. What was read before stays when it could not be.
    pub(super) fn notebook_read(
        &mut self,
        id: &str,
        answer: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        let behind = self.bot_behind.clone();
        let Some(behind) = behind.filter(|behind| behind.read(cx).bot() == id) else {
            return;
        };
        match answer {
            Ok(read) => {
                let text = read["text"].as_str().unwrap_or_default();
                behind.update(cx, |behind, cx| behind.set_notebook(text, cx));
            }
            Err(why) => toast(
                Toast::failure(say!("behind.notes_not_read")).detail(why),
                cx,
            ),
        }
    }

    /// What is behind the bot `id` is about to be shown: as it was left, or new.
    pub(super) fn hold_bot_sessions(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let held = self.bot_behind.as_ref();
        if held.is_none_or(|behind| behind.read(cx).bot() != id) {
            let Some(bot) = self.snapshot.bot(id).cloned() else {
                return;
            };
            let shell = cx.entity().downgrade();
            let front = self.front.clone();
            self.bot_behind = Some(cx.new(|cx| Behind::new(shell, &bot, front, window, cx)));
        }
    }

    /// The page of what is behind the bot `id`, once it is held.
    pub(super) fn bot_sessions_page(&self, id: &str, cx: &App) -> Page {
        let behind = self.bot_behind.as_ref();
        match behind.filter(|held| held.read(cx).bot() == id && self.snapshot.bot(id).is_some()) {
            Some(behind) => Page::BotSessions {
                bot: id.to_owned(),
                list: behind.clone(),
            },
            None => Page::Empty,
        }
    }

    /// The page of its bot, under it, reads what is coming.
    pub(super) fn give_behind_its_page(&self, cx: &mut Context<Self>) {
        let Some(Selection::BotSessions(id)) = &self.selected else {
            return;
        };
        if let Some(page) = self.open_page(id, cx)
            && let Some(behind) = self.bot_behind.clone()
        {
            behind.update(cx, |behind, cx| behind.set_page(&page, cx));
        }
    }

    /// Reads the list shown: as it opens, and each time something happened.
    pub(super) fn read_bot_sessions(&mut self, cx: &mut Context<Self>) {
        let Some(Selection::BotSessions(id)) = self.selected.clone() else {
            return;
        };
        let Some(behind) = self.bot_behind.clone() else {
            return;
        };
        let machine = behind.read(cx).machine().map(str::to_owned);
        let list = behind.read(cx).sessions().clone();
        self.read_behind(cx);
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
        let behind = self.bot_behind.as_ref().map(|behind| behind.read(cx));
        let Some(behind) = behind.filter(|behind| behind.bot() == id) else {
            return;
        };
        let list = behind.sessions().clone();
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
        let Some(bot) = self
            .bot_behind
            .as_ref()
            .map(|held| held.read(cx).bot().to_owned())
        else {
            return;
        };
        let machine = self.machine_beside(&bot, machine, cx);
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

    /// The machine `machine` as the one of the bot `bot` names it (`None`: the bot's own), as this
    /// window does: `None` for this one.
    pub(crate) fn machine_beside(
        &self,
        bot: &str,
        machine: Option<&str>,
        cx: &App,
    ) -> Option<String> {
        let own = self.snapshot.bot(bot).and_then(|bot| bot.machine.clone());
        let machine = machine.map(str::to_owned).or(own);
        machine.filter(|machine| Some(machine) != self.this_name(cx).as_ref())
    }

    /// The name this machine has among the user's.
    fn this_name(&self, cx: &App) -> Option<String> {
        let machines = self.machines.read(cx).machines();
        machines.and_then(|read| read.this.clone())
    }

    /// The bot `id` as a routine is made for it, or changed.
    fn for_bot(
        &self,
        id: &str,
        projects: Vec<(String, Option<String>)>,
        cx: &App,
    ) -> Option<ForBot> {
        Some(ForBot {
            id: id.to_owned(),
            machine: self.snapshot.bot(id)?.machine.clone(),
            this_machine: self.this_name(cx),
            chosen: (projects.len() == 1).then_some(0),
            projects,
            trigger_over: false,
        })
    }

    /// The projects the bot `id` covers, each once: on its own machine when that one has it, else on
    /// the first that does.
    fn projects_of_bot(&self, id: &str) -> Vec<(String, Option<String>)> {
        let Some(bot) = self.snapshot.bot(id) else {
            return Vec::new();
        };
        let read = self.bot_scopes.get(id).cloned().flatten();
        let scope = bot.scope.clone().or(read);
        let others = self.snapshot.homes.iter().map(|home| &home.machine);
        let others = others.filter(|name| Some(*name) != self.snapshot.this_machine.as_ref());
        let mut machines = vec![bot.machine.clone(), None];
        machines.extend(others.cloned().map(Some));
        let mut found: Vec<(String, Option<String>)> = Vec::new();
        for machine in machines {
            for project in self.projects_on(machine.as_deref()) {
                let covered = scope.as_ref().is_none_or(|scope| scope.contains(&project));
                if covered && !found.iter().any(|(known, _)| *known == project) {
                    found.push((project, machine.clone()));
                }
            }
        }
        found.sort();
        found
    }

    /// "Plan something" for the bot `id`.
    pub fn plan_for_bot(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let dialogs = self
            .open_page(id, cx)
            .and_then(|page| page.read(cx).coming_dialogs().cloned());
        let Some((dialogs, mut bot)) = dialogs.zip(self.for_bot(id, self.projects_of_bot(id), cx))
        else {
            return;
        };
        bot.trigger_over = true;
        let shell = ShellOf::from(cx.entity().downgrade());
        dialogs.update(cx, |dialogs, cx| dialogs.plan(shell, bot, window, cx));
    }

    /// What was asked about the routines of the bot `id` was answered.
    pub(super) fn coming_answered(
        &mut self,
        id: &str,
        then: Then,
        answer: Result<Value, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialogs = self
            .open_page(id, cx)
            .and_then(|page| page.read(cx).coming_dialogs().cloned());
        let behind = self.bot_behind.as_ref().map(|behind| behind.read(cx));
        let coming = behind
            .filter(|behind| behind.bot() == id)
            .and_then(|behind| behind.coming().cloned());
        if let Some(dialogs) = &dialogs {
            let done = answer.is_ok();
            dialogs.update(cx, |dialogs, cx| dialogs.answered(&then, done, cx));
        }
        let answer = match answer {
            Ok(answer) => answer,
            Err(why) => {
                crate::coming::say_refused(&then, why, cx);
                return;
            }
        };
        match then {
            Then::Shown { id } => {
                if let Some(coming) = coming {
                    coming.update(cx, |coming, cx| coming.read(&id, &answer, cx));
                }
            }
            Then::Change { machine, .. } => {
                let Some(routine) = Routine::of(&answer["routine"]) else {
                    return;
                };
                let machine = self.machine_beside(id, machine.as_deref(), cx);
                let places = vec![(routine.project.clone(), machine)];
                if let Some((dialogs, bot)) = dialogs.zip(self.for_bot(id, places, cx)) {
                    let shell = ShellOf::from(cx.entity().downgrade());
                    dialogs.update(cx, |dialogs, cx| {
                        dialogs.change_routine(&routine, shell, bot, window, cx)
                    });
                }
            }
            // The list follows the daemon's word; what an open line says is read again.
            Then::Acted { .. } | Then::Saved { .. } => {
                if let Some(coming) = coming {
                    coming.update(cx, |coming, cx| coming.read_again(cx));
                }
            }
        }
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

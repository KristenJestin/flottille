//! The bots: the section of the list, their pages, their dialogs, and what the daemon answers of
//! them.

use crate::state::{AgentState, Status};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use gpui_kit::{AppContext as _, Context, Entity, Window};

use super::{Selection, Shell, now_ms};
use crate::actions::Command;
use crate::chosen::{Chosen, LISTED_WITHIN};
use crate::kept::Written;
use crate::sentences::say;
use crate::session::{Opened, SessionPage, Works, WorksIn};

/// A bot's status as its row's mark shows it: the state it follows, and its icon.
pub(super) struct BotMarks {
    status: Entity<Status>,
    row: Entity<crate::state::StateIcon>,
}

/// How long after a bot's picture or role could not be read it is asked again.
const BOT_READ_AGAIN: Duration = Duration::from_secs(30);

/// The bots (`docs/bots.md`): the sidebar's section, their pages, their dialogs.
impl Shell {
    pub fn bots_section(&self) -> &Entity<crate::bots::BotsSection> {
        &self.bots_section
    }

    /// How many times the shell was rendered.
    pub fn renders(&self) -> usize {
        self.renders
    }

    pub fn new_bot_dialog(&self) -> &Entity<crate::bots::NewBot> {
        &self.new_bot
    }

    pub fn bot_settings_dialog(&self) -> &Entity<crate::bots::BotSettings> {
        &self.bot_settings
    }

    pub fn bot_notebook_dialog(&self) -> &Entity<crate::bots::BotNotebook> {
        &self.bot_notebook
    }

    /// The dialog of what was done in a bot's scope.
    pub fn bot_done_dialog(&self) -> &Entity<crate::done::BotDone> {
        &self.bot_done
    }

    pub fn bot_memory_dialog(&self) -> &Entity<crate::bots::BotMemory> {
        &self.bot_memory
    }

    /// The bots as the last read says them: their rows, their states, their pictures, the open
    /// page's header.
    pub(super) fn sync_bots(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bots = self.snapshot.bots.clone();
        self.bot_statuses
            .retain(|id, _| bots.iter().any(|bot| &bot.id == id));
        for bot in &bots {
            let state = match bot.state.as_str() {
                "working" => AgentState::Running,
                "offline" => AgentState::Failed,
                _ => AgentState::Idle,
            };
            match self.bot_statuses.get(&bot.id) {
                Some(status) => status.update(cx, |status, cx| status.set(state, cx)),
                None => {
                    let status = cx.new(|_| Status::new(state));
                    self.bot_statuses.insert(bot.id.clone(), status);
                }
            }
            // How many routines it owns, which its menus say: read once as it is first listed,
            // and again as its page opens.
            if !self.bot_routines.contains_key(&bot.id) {
                self.bot_routines.insert(bot.id.clone(), Vec::new());
                self.ask_bot(
                    "routine.list",
                    serde_json::json!({}),
                    crate::bots::Then::Owned(bot.id.clone()),
                    bot.machine.clone(),
                    cx,
                );
            }
        }
        self.read_bots(cx);
        self.offer_bots(cx);
        let selected = self.selected_bot();
        let pictures = self.bot_pictures.clone();
        let listed = bots.clone();
        self.bots_section.update(cx, |section, cx| {
            section.set(listed, selected, pictures, cx)
        });
        let homes = self.snapshot.homes.clone();
        self.bots_view(homes, cx);
        // A hidden bot is named in Settings as the bots are read: after a restart, after a rename.
        self.say_hidden(cx);
        self.mark_bots(cx);
        for page in self.open_pages().cloned().collect::<Vec<_>>() {
            let id = page.read(cx).id().to_owned();
            if let Some(bot) = bots.iter().find(|bot| bot.id == id) {
                let head = self.bot_head(bot, window, cx);
                page.update(cx, |page, cx| page.set_bot(Some(head), cx));
            }
        }
        self.say_crew(cx);
        self.say_no_bot(cx);
        if let Some(made) = self.bot_to_open.clone()
            && bots.iter().any(|bot| bot.id == made)
        {
            self.bot_to_open = None;
            self.open(Selection::Bot(made), window, cx);
        }
        self.reopen_now(window, cx);
    }

    /// The main area says there is no bot while no machine has one and no project can be opened.
    pub(super) fn say_no_bot(&self, cx: &mut Context<Self>) {
        let no_bot = self.snapshot.bots.is_empty() && self.first_shown().is_none();
        self.main.update(cx, |main, cx| main.set_no_bot(no_bot, cx));
    }

    /// Whether the page shown is that of the bot `id`, alone or under all its sessions.
    pub(super) fn shows_bot(&self, id: &str) -> bool {
        matches!(&self.selected, Some(Selection::Bot(on) | Selection::BotSessions(on)) if on == id)
    }

    /// The bot whose line shows the page open: its own page, or that of a session it launched, which
    /// has no line of its own in the list.
    pub(super) fn selected_bot(&self) -> Option<String> {
        match &self.selected {
            Some(Selection::Bot(id) | Selection::BotSessions(id)) => Some(id.clone()),
            Some(Selection::Session(id)) => self.bot_over(id),
            _ => None,
        }
    }

    /// Reads on its machine what no list says of a bot, once: its picture, and the role of a bot
    /// of another machine. While that machine is off it waits for it; a bot whose process alone is
    /// down is read as any.
    pub(super) fn read_bots(&mut self, cx: &mut Context<Self>) {
        // Asked by this machine's pages, whichever machine's are in front. While another's take
        // an answer aside, the next read of the bots asks.
        if self.pages_machine().is_some() {
            if !self.aside {
                self.on_pages(None, cx, |shell, cx| shell.read_bots(cx));
            }
            return;
        }
        for bot in &self.snapshot.bots {
            let off = bot.machine.as_ref().is_some_and(|machine| {
                let home = self.snapshot.homes.iter().find(|h| &h.machine == machine);
                home.is_some_and(|home| home.offline)
            });
            if off {
                self.bots_asked.remove(&bot.id);
            } else if (bot.look == crate::model::BotLook::Picture || bot.machine.is_some())
                && self.bots_asked.insert(bot.id.clone())
            {
                let method = "bot.show".to_owned();
                let params = serde_json::json!({"bot": bot.id});
                let then = crate::bots::Then::Shown(bot.id.clone());
                let then = crate::extensions::Then::Bot(then);
                self.actions.send(match bot.machine.clone() {
                    None => Command::Ask {
                        method,
                        params,
                        then,
                    },
                    machine => Command::Signed {
                        machine,
                        method,
                        params,
                        then,
                    },
                });
            }
        }
    }

    /// The settings of the bot `id` changed on its machine: what was read of it is read again.
    pub(super) fn bot_changed(&mut self, id: &str, cx: &mut Context<Self>) {
        self.bots_asked.remove(id);
        self.read_bots(cx);
        self.bot_touched(id, cx);
    }

    /// The bot `id` is not what it was: its settings, when they are open, are told what it is now.
    pub(super) fn bot_touched(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(bot) = self.snapshot.bot(id) else {
            return;
        };
        if self.bot_settings.read(cx).bot_id() == Some(id) {
            let (params, machine) = (serde_json::json!({"bot": id}), bot.machine.clone());
            let then = crate::bots::Then::Again(id.to_owned());
            self.ask_bot("bot.show", params, then, machine, cx);
        }
    }

    /// The bots as the switcher finds them: those of every machine, each with its role. All of
    /// them, never less those this machine hides (#2101): a hidden bot is still found.
    pub(super) fn offer_bots(&self, cx: &mut Context<Self>) {
        let mut bots = self.snapshot.bots.clone();
        for bot in &mut bots {
            if let Some(role) = self
                .bot_roles
                .get(&bot.id)
                .filter(|_| bot.machine.is_some())
            {
                bot.role = role.clone();
            }
        }
        let waiting = self.bots_section.read(cx).all_waiting();
        let (pictures, homes) = (self.bot_pictures.clone(), self.snapshot.homes.clone());
        // Deferred: the switcher itself may be what opened the page that asks this.
        let switcher = self.switcher.clone();
        cx.defer(move |cx| {
            switcher.update(cx, |switcher, cx| {
                switcher.set_bots(bots, waiting, pictures, homes, cx)
            });
        });
    }

    fn bot_head(
        &mut self,
        bot: &crate::model::Bot,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::session::BotHead {
        let menu = self.bot_menu(&bot.id, false, cx);
        let waiting = self.bots_section.read(cx).waiting(&bot.id) > 0;
        let status = bot.status(waiting, self.snapshot.launched_by_bot(&bot.id));
        let home = self.bots_section.read(cx).home_of(bot);
        crate::session::BotHead {
            works: self.bot_works(bot),
            bot: bot.clone(),
            picture: self.bot_pictures.get(&bot.id).cloned(),
            menu,
            waiting,
            status,
            home,
            sessions: self.bot_sessions.get(&bot.id).cloned(),
        }
    }

    /// Where `bot` works, as its page's header says it; `None` until its machine, another one,
    /// said it.
    fn bot_works(&self, bot: &crate::model::Bot) -> Option<Works> {
        let machine = bot.machine.as_deref();
        let scope = match machine {
            None => &bot.scope,
            Some(_) => self.bot_scopes.get(&bot.id)?,
        };
        let Some(scope) = scope else {
            return Some(Works::Everywhere);
        };
        let projects = scope.iter().map(|name| {
            let row = self.row_of(machine, name);
            let here = self.snapshot.projects.iter().find(|p| p.name == row);
            WorksIn {
                name: name.clone(),
                folder: here
                    .filter(|_| machine.is_none())
                    .map(|project| crate::project::home_relative(&project.folder)),
                row,
            }
        });
        Some(Works::In(projects.collect()))
    }

    /// The menu of the bot `id`, its page's ⋯ or its row's, built again when the count of its
    /// routines changed.
    fn bot_menu(
        &mut self,
        id: &str,
        row: bool,
        cx: &mut Context<Self>,
    ) -> Entity<gpui_design_system::Menu> {
        let routines = self.bot_routines.get(id).map_or(0, Vec::len);
        let show_work = self.snapshot.bot(id).is_some_and(|bot| bot.show_work);
        let hidden = self.is_bot_hidden(id);
        let menus = match row {
            true => &self.bot_row_menus,
            false => &self.bot_menus,
        };
        // A menu open on screen is kept until it closes: a new count rebuilds it then.
        if let Some((count, menu)) = menus.get(id)
            && (*count == (routines, hidden) || menu.read(cx).is_open())
        {
            // Another client may have changed it: the switch follows the bot.
            let switch = match row {
                true => crate::bots::bot_row_work_entry_id(id),
                false => crate::bots::bot_work_entry_id(),
            };
            let menu = menu.clone();
            menu.update(cx, |menu, cx| menu.set_switch(&switch, show_work, cx));
            return menu;
        }
        let shell = cx.entity().downgrade();
        let menu = crate::bots::menu(shell, id, routines, show_work, hidden, row, cx);
        let menus = match row {
            true => &mut self.bot_row_menus,
            false => &mut self.bot_menus,
        };
        menus.insert(id.to_owned(), ((routines, hidden), menu.clone()));
        menu
    }

    /// The marks of the bot `id`, following `status`: its state as an agent's (working runs,
    /// needing the user waits for them, off failed), made the first time.
    fn bot_marks_of(
        &mut self,
        id: &str,
        status: &crate::model::BotStatus,
        cx: &mut Context<Self>,
    ) -> &BotMarks {
        use crate::model::BotStatus;
        let state = match status {
            BotStatus::Working => AgentState::Running,
            BotStatus::NeedsYou => AgentState::NeedsYou,
            BotStatus::Off(_) => AgentState::Failed,
            BotStatus::Idle => AgentState::Idle,
        };
        if let Some(marks) = self.bot_marks.get(id) {
            marks.status.update(cx, |status, cx| status.set(state, cx));
        } else {
            let status = cx.new(|_| Status::new(state));
            let row = cx.new(|cx| crate::state::StateIcon::new(status.clone(), cx));
            self.bot_marks
                .insert(id.to_owned(), BotMarks { status, row });
        }
        &self.bot_marks[id]
    }

    /// Each bot's status, from what waits for the user and the sessions it launched, on its row
    /// and on its page's header when it is open.
    pub(super) fn mark_bots(&mut self, cx: &mut Context<Self>) {
        let bots = self.snapshot.bots.clone();
        self.bot_marks
            .retain(|id, _| bots.iter().any(|bot| &bot.id == id));
        // A message a bot told that the user has not seen, on any machine: its notification is
        // unread, counted once, which its page reads when seen (#2112).
        let unread: HashSet<String> = self
            .bell_items()
            .into_iter()
            .filter(|(_, item)| !item.read && item.kind == "told")
            .filter_map(|(machine, item)| {
                let session = item.session.as_deref()?;
                Some(self.snapshot.bot_of_session(machine, session)?.id.clone())
            })
            .collect();
        let clock = crate::limit_bar::clock_now();
        let mut shown = HashMap::new();
        for bot in &bots {
            let waiting = self.bots_section.read(cx).waiting(&bot.id) > 0;
            let launched = self.snapshot.launched_by_bot(&bot.id);
            let status = bot.status(waiting, launched);
            let icon = self.bot_marks_of(&bot.id, &status, cx).row.clone();
            let menu = self.bot_menu(&bot.id, true, cx);
            shown.insert(
                bot.id.clone(),
                crate::bots::Shown {
                    status,
                    launched,
                    waits: self.snapshot.bot_waits(bot, &clock),
                    unread: unread.contains(&bot.id),
                    icon,
                    menu,
                },
            );
        }
        self.bots_section
            .update(cx, |section, cx| section.set_shown(shown, cx));
        for page in self.open_pages().cloned().collect::<Vec<_>>() {
            let id = page.read(cx).id().to_owned();
            if let Some(bot) = bots.iter().find(|bot| bot.id == id) {
                let waiting = self.bots_section.read(cx).waiting(&bot.id) > 0;
                let status = bot.status(waiting, self.snapshot.launched_by_bot(&bot.id));
                let menu = self.bot_menu(&bot.id, false, cx);
                page.update(cx, |page, cx| page.set_bot_status(status, menu, cx));
            }
        }
        self.say_fleet(cx);
    }

    /// Who works on each machine, for Settings, Machines.
    pub(super) fn say_fleet(&self, cx: &mut Context<Self>) {
        let asking = self.bots_section.read(cx).all_waiting();
        let Some(fleet) = (self.machines.read(cx).machines())
            .map(|read| crate::fleet::Fleet::of(&self.snapshot, read, &asking))
        else {
            return;
        };
        let at_work = |id: &String| fleet.bot(id).is_some();
        let pictures = self.bot_pictures.iter().filter(|(id, _)| at_work(id));
        let pictures = (pictures.map(|(id, picture)| (id.clone(), picture.clone()))).collect();
        // Read first: a view written has every view that read it drawn again.
        let shown = self.fleet.read(cx);
        if shown.fleet != fleet || !crate::bots::same_pictures(&shown.pictures, &pictures) {
            self.fleet.update(cx, |now, cx| {
                *now = crate::fleet::FleetNow { fleet, pictures };
                cx.notify();
            });
        }
    }

    /// The page of `bot`: a session's page of its conversation, its composer writing to the bot,
    /// its header the bot's.
    pub(super) fn bot_page(
        &mut self,
        bot: crate::model::Bot,
        status: Entity<Status>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SessionPage> {
        // A bot has no project: its page names none, and holds no folder.
        let opened = Opened {
            id: bot.id.clone(),
            title: bot.name.clone(),
            header: bot.name.clone(),
            project: String::new(),
            place: None,
            folder: None,
            started_by: None,
            led_by: None,
            child_of: None,
        };
        let this = cx.entity().downgrade();
        // Its machine's actions, taken now, as a session's page of another machine takes them:
        // what the page reads and answers goes to the machine the bot runs on.
        let machine = self.machine_of(&Selection::Bot(bot.id.clone()), cx);
        let asks = self
            .actions_of(machine.as_deref())
            .unwrap_or_else(|| self.actions.clone());
        // Kept under the row its answers name, as a session's of that machine is: another
        // machine's by its id there.
        let row = match &machine {
            Some(machine) => crate::model::elsewhere_id(machine, &bot.id),
            None => bot.id.clone(),
        };
        let reply = self.reply_for(&row, &bot.id, "", machine.clone(), window, cx);
        reply.update(cx, |reply, cx| reply.to_bot(&bot.name, window, cx));
        let dock = self
            .docks
            .entry(bot.id.clone())
            .or_insert_with(|| cx.new(|_| crate::ask_dock::AskDock::new()))
            .clone();
        // Its machine's, which is not the one in front under a session of another.
        let (follow, providers) = self.ways_of(machine.as_deref());
        let layout = self.layout;
        let page = cx.new(|cx| {
            SessionPage::new(
                this,
                opened,
                status,
                reply,
                dock,
                follow,
                (machine, asks),
                layout,
                cx,
            )
        });
        // How many routines it owns, read again as its page opens: its ⋯ says it.
        self.ask_bot(
            "routine.list",
            serde_json::json!({}),
            crate::bots::Then::Owned(bot.id.clone()),
            bot.machine.clone(),
            cx,
        );
        let head = self.bot_head(&bot, window, cx);
        page.update(cx, |page, cx| {
            page.set_providers(&providers, cx);
            page.set_bot(Some(head), cx);
        });
        page
    }

    pub fn open_bot(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open(Selection::Bot(id.to_owned()), window, cx);
    }

    /// Brings the first card that waits on the page of the bot or the session `id` (its row's) in
    /// sight: once that page is there, when it is only being opened.
    pub fn seek_waiting(&mut self, id: &str, cx: &mut Context<Self>) {
        self.seeking = Some(id.to_owned());
        self.sight_waiting(cx);
    }

    pub(super) fn sight_waiting(&mut self, cx: &mut Context<Self>) {
        let Some(sought) = &self.seeking else {
            return;
        };
        let of = |page: &&Entity<SessionPage>| {
            let page = page.read(cx);
            let row =
                (page.machine()).map(|machine| crate::model::elsewhere_id(machine, page.id()));
            page.id() == sought || row.as_ref() == Some(sought)
        };
        let page = self.open_pages().find(of).cloned();
        if let Some(page) = page {
            self.seeking = None;
            page.update(cx, |page, cx| page.seek_waiting(cx));
        }
    }

    pub fn new_bot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_bot
            .update(cx, |dialog, cx| dialog.open(window, cx));
    }

    /// Asks the machine of a bot (`None`: this one, whichever is in front) a `bot.*` method: another
    /// machine's is signed by this device and carried there, as any request for it is.
    pub fn ask_bot(
        &mut self,
        method: &str,
        params: serde_json::Value,
        then: crate::bots::Then,
        machine: Option<String>,
        _: &mut Context<Self>,
    ) {
        let then = crate::extensions::Then::Bot(then);
        let method = method.to_owned();
        let here = machine.is_none();
        match machine.filter(|machine| Some(machine) != self.front.as_ref()) {
            None => {
                let asked = Command::Ask {
                    method,
                    params,
                    then,
                };
                match here {
                    true => self.perform_here(asked),
                    false => self.actions.send(asked),
                }
            }
            Some(machine) => self.actions.send(Command::Signed {
                machine: Some(machine),
                method,
                params,
                then,
            }),
        }
    }

    /// Reads the bot `id` on its machine, then opens its settings with what it has there: a list
    /// of another machine holds neither its role nor its models.
    pub fn open_bot_settings(&mut self, id: &str, _: &mut Window, cx: &mut Context<Self>) {
        let Some(bot) = self.snapshot.bot(id).cloned() else {
            return;
        };
        self.ask_bot(
            "bot.show",
            serde_json::json!({"bot": id}),
            crate::bots::Then::Settings(id.to_owned()),
            bot.machine,
            cx,
        );
    }

    /// Opens the settings of the bot `id` on its account: the bar of its usage limit leads there.
    pub fn open_bot_account(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.bot_settings
            .update(cx, |settings, _| settings.lead_to_account(id));
        self.open_bot_settings(id, window, cx);
    }

    /// Reads the notebook of the bot `id` on its machine, then shows it, read only.
    pub fn open_bot_notebook(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(bot) = self.snapshot.bot(id).cloned() else {
            return;
        };
        self.ask_bot(
            "bot.notebook",
            serde_json::json!({"bot": id}),
            crate::bots::Then::Notebook(id.to_owned()),
            bot.machine,
            cx,
        );
    }

    /// Opens the bot `id`'s own memory, its list asked of the machine it runs on.
    pub fn open_bot_memory(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(bot) = self.snapshot.bot(id).cloned() else {
            return;
        };
        // Asked as its other dialogs are: through the machine in front, signed for another.
        let machine = bot
            .machine
            .clone()
            .filter(|machine| Some(machine) != self.front.as_ref());
        let asks = crate::commands::ShellOf::on(cx.entity().downgrade(), self.front.clone());
        let tab = cx.new(|cx| crate::memory::MemoryTab::for_bot(asks, bot.id.clone(), machine, cx));
        self.bot_memory
            .update(cx, |dialog, cx| dialog.show(&bot.id, &bot.name, tab, cx));
    }

    /// What the window keeps under `key` when it is one of a bot's rail (whether it is open, or
    /// which of its sections are) or of a question's card (that it is folded).
    pub(super) fn own_key_kept(&self, key: &str) -> Option<serde_json::Value> {
        if key == crate::kept::LIST_CLOSED {
            return Some(match self.list_closed {
                true => serde_json::json!(true),
                false => serde_json::Value::Null,
            });
        }
        if key == crate::kept::PAGE {
            return Some(serde_json::json!(self.page_kept));
        }
        if let Some(bot) = crate::kept::rail_bot(key) {
            let open = self.rails.get(bot).copied().unwrap_or(true);
            return Some(serde_json::json!(open));
        }
        if let Some((agent, ask)) = crate::kept::ask_of(key) {
            let folded = self.folded_asks.contains(&(agent.to_owned(), ask));
            return Some(match folded {
                true => serde_json::json!(true),
                false => serde_json::Value::Null,
            });
        }
        let (bot, section) = crate::kept::section_of(key)?;
        let kept = self
            .rail_sections
            .get(&(bot.to_owned(), section.to_owned()));
        let open = kept
            .copied()
            .unwrap_or(crate::kept::section_at_first(section));
        Some(serde_json::json!(open))
    }

    /// Closes the dialog of what was done in a bot's scope, when it is open.
    pub fn close_bot_done(&mut self, cx: &mut Context<Self>) {
        if self.bot_done.read(cx).is_open() {
            self.bot_done.update(cx, |dialog, cx| dialog.close(cx));
        }
    }

    /// Opens what was done in the scope of the bot `id`, read on the machine it runs on.
    pub fn open_bot_done(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(bot) = self.snapshot.bot(id).cloned() else {
            return;
        };
        // Asked as its other dialogs are: through the machine in front, signed for another.
        let machine = bot
            .machine
            .clone()
            .filter(|machine| Some(machine) != self.front.as_ref());
        let asks = crate::commands::ShellOf::on(cx.entity().downgrade(), self.front.clone());
        let of = crate::done::Of::Bot {
            id: bot.id.clone(),
            machine,
        };
        let tab = cx.new(|cx| crate::done::DoneTab::new(asks, of, cx));
        self.bot_done
            .update(cx, |dialog, cx| dialog.show(&bot.name, tab, cx));
    }

    /// The daemon answered a write of a bot's rail or of a question's fold: one it could not take
    /// is asked again, later, while the window's choice is still the one it carried.
    pub(super) fn own_key_written(
        &mut self,
        key: String,
        value: serde_json::Value,
        result: Written,
        cx: &mut Context<Self>,
    ) {
        if result != Written::Retry {
            return;
        }
        let wait = crate::kept::DEBOUNCE * 2;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |shell, _| {
                if shell.own_key_kept(&key).as_ref() == Some(&value) {
                    shell.perform_here(Command::WindowSet { key, value });
                }
            })
            .ok();
        })
        .detach();
    }

    /// A task's card was clicked on its bot's page: the rail shows the task, unfolded, ringing.
    pub fn reveal_bot_task(&mut self, task: u64, _: &mut Window, cx: &mut Context<Self>) {
        let bot_s = |page: &&Entity<SessionPage>| page.read(cx).is_bot();
        let Some(page) = self.open_pages().find(bot_s).cloned() else {
            return;
        };
        // The column opens and its Tasks unfold, kept for the bot, here: the page does not reach
        // the shell while the shell is being updated.
        let column = page.read(cx).rail_column_of_bot().map(str::to_owned);
        if let Some(bot) = column {
            self.set_bot_rail(&bot, true, cx);
        }
        let bot = page.read(cx).bot_id().map(str::to_owned);
        if let Some(bot) = bot {
            self.set_bot_section(&bot, crate::bot_tasks::TASKS_SECTION, true, cx);
            // The group the task is in too.
            let found = page.read(cx).bot_task(task, cx);
            if let Some(found) = found {
                let group = crate::bot_tasks::GROUPS[found.group()];
                self.set_bot_section(&bot, group, true, cx);
            }
        }
        page.update(cx, |page, cx| page.reveal_task(task, cx));
    }

    /// A watch of a bot's task, or one of its tickets or pull requests, was clicked: what it
    /// follows opens in its project's lists.
    pub fn open_watched(
        &mut self,
        project: &str,
        kind: &str,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Its project's page first, as a routine's notification opens it: a project hidden on
        // this machine stays hidden.
        self.open(Selection::Project(project.to_owned()), window, cx);
        self.open_item_of(project, kind, key, window, cx);
    }

    /// Whether the user left the rail of the bot `id`'s page open or closed (#2124), `Some(None)` when
    /// they touched neither; `None` until the window read what the daemon keeps, so that a rail left
    /// closed is never drawn open.
    pub fn bot_rail_kept(&self, id: &str) -> Option<Option<bool>> {
        self.kept_read.then(|| self.rails.get(id).copied())
    }

    /// Opens or closes the rail of the bot `id`'s page: the daemon keeps it for the bot.
    pub fn set_bot_rail(&mut self, id: &str, open: bool, cx: &mut Context<Self>) {
        if self.rails.get(id) == Some(&open) {
            return;
        }
        self.rails.insert(id.to_owned(), open);
        // Its own key: another window's choice for another bot, or its sidebar, stays.
        self.perform_here(Command::WindowSet {
            key: crate::kept::rail_key(id),
            value: serde_json::json!(open),
        });
        cx.notify();
    }

    /// Whether the section `section` of the rail of the bot `id` is unfolded, as the user left it
    /// for the bot: unfolded at first (#2251), but what is to do (#2622); `None` until the window read what the daemon keeps.
    pub fn bot_section_open(&self, id: &str, section: &str) -> Option<bool> {
        let key = (id.to_owned(), section.to_owned());
        let first = crate::kept::section_at_first(section);
        self.kept_read
            .then(|| self.rail_sections.get(&key).copied().unwrap_or(first))
    }

    /// Unfolds or folds the section `section` of the rail of the bot `id`: the daemon keeps it for
    /// the bot, under a key of its own.
    pub fn set_bot_section(&mut self, id: &str, section: &str, open: bool, cx: &mut Context<Self>) {
        let first = crate::kept::section_at_first(section);
        if self.bot_section_open(id, section).unwrap_or(first) == open {
            return;
        }
        self.rail_sections
            .insert((id.to_owned(), section.to_owned()), open);
        self.perform_here(Command::WindowSet {
            key: crate::kept::section_key(id, section),
            value: serde_json::json!(open),
        });
        cx.notify();
    }

    /// The asks of `agent` whose card the user left folded (#2329).
    pub fn folded_asks_of(&self, agent: &str) -> Vec<u64> {
        let mine = self.folded_asks.iter().filter(|(asks, _)| asks == agent);
        mine.map(|(_, ask)| *ask).collect()
    }

    /// The card of the ask `ask` of `agent` was folded or unfolded: the daemon keeps it, under a
    /// key of its own, while the question waits.
    pub fn set_ask_folded(&mut self, agent: &str, ask: u64, folded: bool) {
        let which = (agent.to_owned(), ask);
        let changed = match folded {
            true => self.folded_asks.insert(which),
            false => self.folded_asks.remove(&which),
        };
        if changed {
            let key = crate::kept::ask_key(agent, ask);
            let value = self.own_key_kept(&key).unwrap_or_default();
            self.perform_here(Command::WindowSet { key, value });
        }
    }

    /// The user closed the line of a limit near, as `usage_limits::Near::closing` says it: the
    /// daemon keeps it, for every page, and forgets those whose reset has long passed.
    pub fn close_limit(&mut self, key: String, at: u64, cx: &mut Context<Self>) {
        use flottille_protocol::usage_limits::CLOSED_MS;
        let mut closed = cx
            .try_global::<crate::limit_bar::ClosedLimits>()
            .map(|closed| closed.0.clone())
            .unwrap_or_default();
        let now = now_ms();
        let past = |at: &u64| at.saturating_add(CLOSED_MS) <= now;
        for (key, _) in closed.iter().filter(|(_, at)| past(at)) {
            self.perform_here(Command::WindowSet {
                key: crate::kept::limit_key(key),
                value: serde_json::Value::Null,
            });
        }
        closed.retain(|_, at| !past(at));
        closed.insert(key.clone(), at);
        cx.set_global(crate::limit_bar::ClosedLimits(closed));
        self.perform_here(Command::WindowSet {
            key: crate::kept::limit_key(&key),
            value: serde_json::json!(at),
        });
    }

    /// The asks of `agent` that wait are `waiting`: the fold of one that no longer does goes.
    pub fn forget_answered_folds(&mut self, agent: &str, waiting: &[u64]) {
        for ask in self.folded_asks_of(agent) {
            if !waiting.contains(&ask) {
                self.set_ask_folded(agent, ask, false);
            }
        }
    }

    /// The bot `id` was removed from this window: what it kept of its rail goes, wherever the bot
    /// ran.
    fn forget_bot_rail(&mut self, id: &str) {
        self.forget_answered_folds(id, &[]);
        let mut keys = Vec::new();
        if self.rails.remove(id).is_some() {
            keys.push(crate::kept::rail_key(id));
        }
        self.rail_sections.retain(|(bot, section), _| {
            if bot == id {
                keys.push(crate::kept::section_key(bot, section));
            }
            bot != id
        });
        for key in keys {
            self.perform_here(Command::WindowSet {
                key,
                value: serde_json::Value::Null,
            });
        }
    }

    /// How many routines the bot `id` owns, as its menus say.
    pub fn bot_routines_count(&self, id: &str) -> usize {
        self.bot_routines.get(id).map_or(0, Vec::len)
    }

    /// Opens the Routines showing the bot `id`'s own: those of the project of its first routine,
    /// else of the first project of its scope, else of the first project.
    pub fn open_bot_routines(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bot) = self.snapshot.bot(id).cloned() else {
            return;
        };
        let Some(project) = self
            .bot_routines
            .get(id)
            .and_then(|projects| projects.first().cloned())
            .or_else(|| bot.scope.as_ref().and_then(|scope| scope.first().cloned()))
            .or_else(|| self.project_names().into_iter().next())
        else {
            return;
        };
        self.open_routines(&project, window, cx);
        if let Some(page) = self.main.read(cx).project_page().cloned()
            && page.read(cx).name() == project
        {
            page.update(cx, |page, cx| page.show_routines_of(&bot.id, &bot.name, cx));
        }
    }

    /// Asks its machine to remove `bot`: what opens after it (the next bot's page, the one before
    /// it for the last) is taken now; with no other bot, the first project's opens.
    /// `asked`: the confirmation it is asked from.
    pub fn remove_bot(
        &mut self,
        bot: &crate::model::Bot,
        asked: crate::opening::For,
        cx: &mut Context<Self>,
    ) {
        // Never a bot this machine hides: its page would open with no row in the sidebar.
        let then = self.next_shown_bot(&bot.id).map(Selection::Bot);
        self.bot_removals.insert(bot.id.clone(), then);
        self.ask_bot(
            "bot.remove",
            serde_json::json!({"bot": bot.id}),
            crate::bots::Then::Removed(bot.id.clone(), asked),
            bot.machine.clone(),
            cx,
        );
    }

    /// "Show its work" of a bot's ⋯: its page shows or folds its work at once, and the bot keeps
    /// the choice (`bot.set`), on its machine.
    pub fn toggle_bot_work(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(bot) = self.snapshot.bot(id).cloned() else {
            return;
        };
        let shown = !bot.show_work;
        self.show_bot_work(id, shown, cx);
        let ask = match self.work_chosen.get_mut(id) {
            Some(chosen) => chosen.choose(shown),
            None => {
                self.work_chosen.insert(id.to_owned(), Chosen::new(shown));
                true
            }
        };
        if ask {
            self.ask_bot_work(id, shown, cx);
        }
    }

    fn ask_bot_work(&mut self, id: &str, shown: bool, cx: &mut Context<Self>) {
        let machine = self.snapshot.bot(id).and_then(|bot| bot.machine.clone());
        self.ask_bot(
            "bot.set",
            serde_json::json!({"bot": id, "show_work": shown}),
            crate::bots::Then::ShowWork(id.to_owned()),
            machine,
            cx,
        );
    }

    /// The daemon answered a choice of "Show its work": one made meanwhile is asked now, and one
    /// refused goes back.
    fn bot_work_answered(
        &mut self,
        id: String,
        kept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chosen) = self.work_chosen.get_mut(&id) else {
            return;
        };
        let at = Instant::now();
        let ask = chosen.answered(kept, at);
        let shown = chosen.shown();
        if ask {
            self.ask_bot_work(&id, shown, cx);
            return;
        }
        if !kept {
            self.show_bot_work(&id, shown, cx);
        }
        // Another client may have changed it since: what was last read is shown by then.
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(LISTED_WITHIN).await;
            this.update_in(cx, |shell, window, cx| {
                if let Some(chosen) = shell.work_chosen.get_mut(&id) {
                    chosen.listed(at);
                    shell.settle_work_chosen();
                    if !shell.work_chosen.contains_key(&id) {
                        shell.show_merged(window, cx);
                        shell.sync_bots(window, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Lets go of the choices of "Show its work" the last read settles, and of a bot that is gone.
    pub(super) fn settle_work_chosen(&mut self) {
        let Some(read) = &self.read else { return };
        let Some(begun) = read.bots_read_at else {
            return;
        };
        self.work_chosen.retain(|id, chosen| {
            read.bot(id)
                .is_some_and(|bot| !chosen.settled(begun, bot.show_work))
        });
    }

    /// The bot's page and its menu say whether its work is shown.
    fn show_bot_work(&mut self, id: &str, shown: bool, cx: &mut Context<Self>) {
        if let Some(bot) = self.snapshot.bots.iter_mut().find(|bot| bot.id == id) {
            bot.show_work = shown;
        }
        if let Some((_, menu)) = self.bot_menus.get(id) {
            menu.update(cx, |menu, cx| {
                menu.set_switch(&crate::bots::bot_work_entry_id(), shown, cx)
            });
        }
        if let Some((_, menu)) = self.bot_row_menus.get(id) {
            menu.update(cx, |menu, cx| {
                menu.set_switch(&crate::bots::bot_row_work_entry_id(id), shown, cx)
            });
        }
        if let Some(page) = self.open_page(id, cx) {
            page.update(cx, |page, cx| page.show_bot_work(shown, cx));
        }
    }

    pub fn open_bot_removal(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(bot) = self.snapshot.bot(id).cloned() else {
            return;
        };
        self.bot_settings
            .update(cx, |settings, cx| settings.open_removal(bot, cx));
    }

    pub(super) fn bot_answered(
        &mut self,
        then: crate::bots::Then,
        answer: Result<serde_json::Value, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_design_system::{Toast, toast};
        let refused = answer.as_ref().err().cloned();
        match then {
            crate::bots::Then::Created {
                sent,
                provider,
                account,
                models,
                machine,
                asked,
            } => {
                let open = self.new_bot.update(cx, |dialog, cx| {
                    dialog.answered(&asked, refused.clone(), cx)
                });
                if let Some(why) = refused.filter(|_| !open) {
                    toast(
                        Toast::failure(say!("bot_form.failed.created")).detail(why),
                        cx,
                    );
                }
                if let Ok(made) = &answer
                    && let Some(id) = made["bot"]["id"].as_str()
                {
                    // Its page does not open under a New bot being filled in.
                    if !self.new_bot.read(cx).is_open() {
                        self.bot_to_open = Some(id.to_owned());
                    }
                    crate::bots::say_left_out(&sent, made, machine.as_deref(), cx);
                    crate::bots::say_provider_left_out(
                        provider.as_deref(),
                        made,
                        machine.as_deref(),
                        cx,
                    );
                    crate::bots::say_models_left_out(&models, made, machine.as_deref(), cx);
                    if let Some(account) = account {
                        let then = crate::bots::Then::Set(
                            id.to_owned(),
                            serde_json::Value::Null,
                            crate::opening::For::no_form(()),
                        );
                        let set = serde_json::json!({"bot": id, "account": account});
                        self.ask_bot("bot.set", set, then, machine.clone(), cx);
                    }
                    self.sync_bots(window, cx);
                }
            }
            // Refused: its page and its menu go back to what the bot keeps.
            crate::bots::Then::ShowWork(id) => {
                self.bot_work_answered(id, refused.is_none(), window, cx);
                if let Some(why) = refused {
                    toast(Toast::failure(say!("bot_form.failed.work")).detail(why), cx);
                }
            }
            crate::bots::Then::Set(id, sent, asked) => {
                let open = self.bot_settings.update(cx, |settings, cx| {
                    settings.answered(&asked, refused.clone(), cx)
                });
                match refused {
                    Some(why) if !open => toast(
                        Toast::failure(say!("bot_form.failed.changed")).detail(why),
                        cx,
                    ),
                    Some(_) => {}
                    None => {
                        // Closed before it was saved, its changes are kept no more.
                        if !open {
                            self.bot_settings
                                .update(cx, |settings, _| settings.forget(&id));
                        }
                        let machine = self.snapshot.bot(&id).and_then(|bot| bot.machine.clone());
                        // Whether its settings are still open or not.
                        if let Ok(set) = &answer {
                            crate::bots::say_left_out(&sent, set, machine.as_deref(), cx);
                        }
                    }
                }
            }
            crate::bots::Then::Removed(id, asked) => {
                let open = self.bot_settings.update(cx, |settings, cx| {
                    settings.answered(&asked, refused.clone(), cx)
                });
                if let Some(why) = refused.clone().filter(|_| !open) {
                    toast(
                        Toast::failure(say!("bot_form.failed.removed")).detail(why),
                        cx,
                    );
                }
                let asked = self.bot_removals.remove(&id);
                if refused.is_none() {
                    self.bot_settings
                        .update(cx, |settings, _| settings.forget(&id));
                    self.forget_bot_rail(&id);
                    // Its page gives way to the next bot's, else to the first project's.
                    if self.shows_bot(&id) {
                        match asked.flatten() {
                            Some(then) => self.open(then, window, cx),
                            None => {
                                let next = self.first_shown();
                                self.show_next(next, window, cx);
                            }
                        }
                    }
                    self.bot_menus.remove(&id);
                    self.bot_row_menus.remove(&id);
                    self.bot_routines.remove(&id);
                    self.bot_roles.remove(&id);
                    self.bot_scopes.remove(&id);
                    // A removed bot leaves the list of what this machine hides, whichever
                    // machine it ran on: this machine's daemon forgets it too.
                    if self.is_bot_hidden(&id) {
                        self.hidden_bots.retain(|hidden| *hidden != id);
                        self.say_hidden(cx);
                        self.bot_hides_pending += 1;
                        self.perform_here(Command::HideBot {
                            id: id.clone(),
                            name: String::new(),
                            hide: false,
                            quiet: true,
                        });
                    }
                }
            }
            crate::bots::Then::Settings(id) => {
                let listed = self.snapshot.bot(&id).cloned();
                match (answer, listed) {
                    (Ok(shown), Some(listed)) => {
                        if let Some(mut bot) = crate::model::Bot::of(&shown["bot"]) {
                            // Its machine as this window knows it: the bot says none of its own.
                            bot.machine = listed.machine;
                            // Its scope offers the projects of its machine, read there.
                            let machine = bot.machine.clone();
                            self.ask_bot(
                                "project.list",
                                serde_json::json!({}),
                                crate::bots::Then::Projects(Box::new(bot)),
                                machine,
                                cx,
                            );
                        }
                    }
                    (Err(why), _) => toast(
                        Toast::failure(say!("bot_form.failed.settings")).detail(why),
                        cx,
                    ),
                    (Ok(_), None) => {}
                }
            }
            crate::bots::Then::Again(id) => {
                let machine = self.snapshot.bot(&id).map(|bot| bot.machine.clone());
                // Not read: what is open is saved as it would have been.
                if let (Ok(shown), Some(machine)) = (answer, machine)
                    && let Some(mut bot) = crate::model::Bot::of(&shown["bot"])
                {
                    bot.machine = machine;
                    self.bot_settings
                        .update(cx, |settings, cx| settings.said_now(bot, cx));
                }
            }
            crate::bots::Then::Proposed {
                bot,
                machine,
                sessions,
            } => {
                // Once the shell is done: the form reads the providers it holds.
                match bot {
                    None => self.new_bot.update(cx, |_, cx| {
                        cx.defer_in(window, move |dialog, window, cx| {
                            let answer = answer.as_ref().map_err(Clone::clone);
                            dialog.proposed((&machine, sessions), answer, window, cx)
                        })
                    }),
                    Some(bot) => self.bot_settings.update(cx, |_, cx| {
                        cx.defer_in(window, move |settings, window, cx| {
                            let answer = answer.as_ref().map_err(Clone::clone);
                            settings.proposed((&bot, &machine, sessions), answer, window, cx)
                        })
                    }),
                }
            }
            crate::bots::Then::Starts(machine) => {
                // Not read, it opens as with nothing chosen.
                if let Ok(starts) = answer {
                    self.new_bot.update(cx, |dialog, cx| {
                        dialog.starts_read(&machine, &starts, window, cx)
                    });
                }
            }
            crate::bots::Then::Projects(bot) => match answer {
                Ok(listed) => {
                    let projects: Vec<String> = listed["projects"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|project| project["name"].as_str())
                        .filter(|name| !self.is_hidden(name))
                        .map(str::to_owned)
                        .collect();
                    // The routines it owns are its machine's.
                    self.ask_bot(
                        "routine.list",
                        serde_json::json!({}),
                        crate::bots::Then::Routines(bot.id.clone()),
                        bot.machine.clone(),
                        cx,
                    );
                    let picture = self.bot_pictures.get(&bot.id).cloned();
                    self.bot_settings.update(cx, |settings, cx| {
                        settings.open(*bot, projects, window, cx);
                        settings.show_picture(picture, cx);
                    });
                }
                Err(why) => toast(
                    Toast::failure(say!("bot_form.failed.settings")).detail(why),
                    cx,
                ),
            },
            crate::bots::Then::Sessions(id) => self.bot_sessions_answered(&id, answer, cx),
            crate::bots::Then::Notebook(id) => match answer {
                Ok(read) => {
                    let name = self
                        .snapshot
                        .bot(&id)
                        .map(|bot| bot.name.clone())
                        .unwrap_or_default();
                    let text = read["text"].as_str().unwrap_or_default().to_owned();
                    self.bot_notebook
                        .update(cx, |notebook, cx| notebook.show(&name, &text, cx));
                }
                Err(why) => toast(
                    Toast::failure(say!("bot_form.failed.notebook")).detail(why),
                    cx,
                ),
            },
            crate::bots::Then::Providers(machine) => {
                let read = || answer.as_ref().map_err(Clone::clone);
                self.new_bot
                    .update(cx, |dialog, cx| dialog.providers_read(&machine, read(), cx));
                self.bot_settings
                    .update(cx, |dialog, cx| dialog.providers_read(&machine, read(), cx));
            }
            crate::bots::Then::Routines(id) => {
                // Read for the settings of that bot: they may have closed or moved on meanwhile.
                if let Ok(listed) = answer
                    && self.bot_settings.read(cx).bot_id() == Some(id.as_str())
                {
                    self.bot_settings
                        .update(cx, |settings, cx| settings.set_routines(&listed, cx));
                }
            }
            crate::bots::Then::Given { key, name } => self.given(&name, &key, refused, cx),
            crate::bots::Then::Owned(id) => {
                // The projects of the routines it owns, in the order listed: its menus count them.
                if let Ok(listed) = answer
                    && self.snapshot.bot(&id).is_some()
                {
                    let projects: Vec<String> = listed["routines"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|routine| routine["bot"]["id"].as_str() == Some(id.as_str()))
                        .filter_map(|routine| routine["project"].as_str().map(str::to_owned))
                        .collect();
                    if self.bot_routines.get(&id) != Some(&projects) {
                        self.bot_routines.insert(id, projects);
                        self.mark_bots(cx);
                    }
                }
            }
            crate::bots::Then::Shown(id) => {
                let Ok(shown) = answer else {
                    // Not read: asked again in a while.
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(BOT_READ_AGAIN).await;
                        this.update(cx, |shell, cx| shell.bot_changed(&id, cx)).ok();
                    })
                    .detach();
                    return;
                };
                if let Some(role) = shown["bot"]["role"].as_str() {
                    self.bot_roles.insert(id.clone(), role.to_owned());
                    self.offer_bots(cx);
                }
                let scope = crate::model::scope_of(&shown["bot"]["scope"]);
                let moved = self.bot_scopes.insert(id.clone(), scope.clone()) != Some(scope);
                let picture = crate::bots::picture_of(&shown);
                let pictured = picture.is_some();
                if let Some(picture) = picture {
                    self.bot_pictures.insert(id, picture);
                }
                if moved || pictured {
                    self.sync_bots(window, cx);
                }
                if pictured {
                    self.ring(cx);
                }
            }
        }
    }
}

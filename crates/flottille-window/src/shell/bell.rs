//! What rings: the bell and what ended, the toasts, the sound, whether the user is looking.

use std::collections::HashMap;
use std::sync::Arc;

use flottille_protocol::offers::NO;
use gpui_design_system::Toast;
use gpui_kit::{App, AppContext as _, Context, Window};

use super::answers::{own_id, toast_of};
use super::opener::{off_line, off_words};
use super::settings::unread_words;
use super::{PRESENCE_EVERY, Selection, Shell, now_ms};
use crate::actions::{Answer, Command, Reading};
use crate::link::{self, Update};
use crate::model::{BellItem, News, Rang, Snapshot};

/// Another machine's bell link (#1280): its connection, which the bell's reads and "Ended" use
/// too, and what it last read of that machine's notification centre.
pub(super) struct Bell {
    pub(super) connect: link::Connect,
    /// Dropped, its link ends.
    _end: link::End,
    read: Option<Snapshot>,
    /// Whether its ended sessions are being read: one read at a time.
    ending: bool,
    /// The sessions of [`Shell::want_ended`] that read was asked with.
    with: Vec<String>,
}

impl Shell {
    /// The user turned the wheel: reading is an input too.
    pub(crate) fn wheel_turned(&mut self, window: &Window, cx: &App) {
        crate::sight::scrolled(cx);
        self.tell_presence(window.is_window_active(), true);
    }

    /// Tells this machine's daemon whether the user is at this window, and that they gave it an
    /// input: the phone is told only while the user is away (`docs/remote.md`,
    /// "Notifications"). An input is told at most every `PRESENCE_EVERY`, the focus at once.
    pub(super) fn tell_presence(&mut self, focused: bool, input: bool) {
        let now = std::time::Instant::now();
        let same = self.told_focus == Some(focused);
        if input {
            let recent = self
                .told_input
                .is_some_and(|at| now.saturating_duration_since(at) < PRESENCE_EVERY);
            if same && recent {
                return;
            }
            self.told_input = Some(now);
        } else if same {
            return;
        }
        self.told_focus = Some(focused);
        self.remote.presence(focused, input);
    }

    /// A bell link for each other machine that runs sessions and is online, made once its key is
    /// read: the window says what waits there too (#1280). One that goes off has its link ended, its
    /// notifications and its ended sessions taken out, and "Ended" says so once; it is followed
    /// again once it is back.
    pub(super) fn follow_bells(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(read) = self
            .machines
            .read(cx)
            .machines()
            .filter(|read| read.off.is_none())
            .cloned()
        else {
            return;
        };
        let runners = || {
            read.machines
                .iter()
                .filter(|machine| machine.role.as_deref() == Some("runner"))
        };
        let followed =
            |name: &str| runners().any(|machine| machine.name == name && machine.online());
        let gone: Vec<String> = self
            .bells
            .keys()
            .filter(|name| !followed(name))
            .cloned()
            .collect();
        let mut changed = !gone.is_empty();
        for name in gone {
            self.bells.remove(&name);
            self.ended_there.remove(&name);
            self.marked_there.retain(|(machine, _)| *machine != name);
            if let Some(off) = read.machine(&name).filter(|machine| !machine.online()) {
                self.unlisted.insert(name, off_line(off));
            }
        }
        for machine in runners() {
            // Back: what it ended is read again once its bell reads it; still off, what it says
            // is kept current.
            let said = (!machine.online()).then(|| off_line(machine));
            match said {
                Some(said)
                    if self
                        .unlisted
                        .get(&machine.name)
                        .is_some_and(|was| *was != said) =>
                {
                    self.unlisted.insert(machine.name.clone(), said);
                    changed = true;
                }
                None if self.unlisted.remove(&machine.name).is_some() => changed = true,
                _ => {}
            }
        }
        if changed {
            self.say_unlisted(cx);
            self.show_merged(window, cx);
            self.ring(cx);
        }
        let wanted: Vec<String> = runners()
            .filter(|machine| machine.online())
            .map(|machine| machine.name.clone())
            .filter(|name| !self.bells.contains_key(name))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let Some(key) = self.key.clone() else {
            if self.key_reading.is_none() {
                // Read once, off the UI thread, as a page of another machine reads it; not read,
                // it is said once and read again at the next news of the machines.
                let remote = self.remote.clone();
                self.key_reading = Some(cx.spawn_in(window, async move |this, cx| {
                    let key = cx.background_spawn(async move { remote.key() }).await;
                    this.update_in(cx, |shell, window, cx| {
                        shell.key_reading = None;
                        match key {
                            Ok(key) => {
                                shell.key_read(key, cx);
                                shell.follow_bells(window, cx);
                            }
                            Err(why) if !shell.key_failed => {
                                shell.key_failed = true;
                                gpui_design_system::toast(
                                    gpui_design_system::Toast::failure(
                                        "What waits on your other machines cannot be followed",
                                    )
                                    .detail(why),
                                    cx,
                                );
                            }
                            Err(_) => {}
                        }
                    })
                    .ok();
                }));
            }
            return;
        };
        for name in wanted {
            let aim = crate::machines::Aim::default();
            aim.set(Some((name.clone(), key.clone())));
            let aimed = aim.connect(self.local.clone());
            let dials = self.asked_there.entry(name.clone()).or_default().0.clone();
            let connect: link::Connect = Arc::new(move || {
                dials.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                aimed()
            });
            let (updates, end) = link::Updates::from(self.sender.clone())
                .logging(self.log.clone())
                .of(&name)
                .ending();
            link::spawn_bell_into(connect.clone(), updates, self.heard_of(&name));
            self.bells.insert(
                name,
                Bell {
                    connect,
                    _end: end,
                    read: None,
                    ending: false,
                    with: Vec::new(),
                },
            );
        }
    }

    /// Another machine's notification centre, as its bell link read it. Its first read asks it
    /// for its ended sessions too, so that "Ended" holds them before it is first opened.
    pub(super) fn bell_read(&mut self, machine: String, read: Snapshot, cx: &mut Context<Self>) {
        let Some(bell) = self.bells.get_mut(&machine) else {
            return;
        };
        let first = bell.read.is_none();
        bell.read = Some(read);
        self.ring(cx);
        if first {
            self.ask_ended_of(&machine);
        }
    }

    /// "Ended" was opened: each other machine followed is asked for its ended sessions, unless
    /// it is being asked, and a runner that is off is said so, once (#1280).
    pub fn ended_opened(&mut self, cx: &mut Context<Self>) {
        let mut names: Vec<String> = self.bells.keys().cloned().collect();
        names.sort();
        for name in names {
            self.ask_ended_of(&name);
        }
        let off: Vec<(String, String)> = self
            .machines
            .read(cx)
            .machines()
            .into_iter()
            .flat_map(|read| &read.machines)
            .filter(|machine| machine.role.as_deref() == Some("runner") && !machine.online())
            .map(|machine| (machine.name.clone(), off_line(machine)))
            .collect();
        let mut changed = false;
        for (name, said) in off {
            if self.unlisted.get(&name) != Some(&said) {
                self.unlisted.insert(name, said);
                changed = true;
            }
        }
        if changed {
            self.say_unlisted(cx);
        }
    }

    /// Asks `machine` for its ended session `id` too, from now on: one that ended before those its
    /// list says. False while that machine is not followed.
    pub(super) fn want_ended(&mut self, machine: &str, id: &str) -> bool {
        if !self.bells.contains_key(machine) {
            return false;
        }
        let wanted = self.wanted_there.entry(machine.to_owned()).or_default();
        wanted.insert(id.to_owned());
        self.ask_ended_of(machine);
        true
    }

    /// Asks `machine` for its ended sessions, off the UI thread, on its bell link's connection.
    fn ask_ended_of(&mut self, machine: &str) {
        let Some(bell) = self.bells.get_mut(machine).filter(|bell| !bell.ending) else {
            return;
        };
        bell.ending = true;
        let wanted = self.wanted_there.get(machine);
        let wanted: Vec<String> = wanted.into_iter().flatten().cloned().collect();
        bell.with.clone_from(&wanted);
        self.asked_there.entry(machine.to_owned()).or_default().1 += 1;
        let (connect, updates) = (
            bell.connect.clone(),
            link::Updates::from(self.sender.clone()).of(machine),
        );
        let spawned = std::thread::Builder::new()
            .name("flottille-ended".into())
            .spawn(move || {
                let read = link::read_ended(&connect, &wanted, link::NOT_ANSWERING);
                let _ = updates.unbounded_send(Update::EndedThere(read));
            });
        if let Err(error) = spawned {
            eprintln!("flottille: the ended sessions of {machine} cannot be read: {error}");
        }
    }

    /// What `machine` answered of its ended sessions: its rows of "Ended", or why there are none.
    pub(super) fn ended_read(
        &mut self,
        machine: String,
        read: Result<Snapshot, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bell) = self.bells.get_mut(&machine) else {
            return;
        };
        bell.ending = false;
        let with = std::mem::take(&mut bell.with);
        match read {
            Ok(read) => {
                let look = self
                    .machines
                    .read(cx)
                    .machines()
                    .and_then(|read| read.members.iter().find(|m| m.name == machine))
                    .map(crate::machines::Member::look_words);
                let missing = read.not_read.first().cloned();
                self.ended_there
                    .insert(machine.clone(), read.ended_of(&machine, look));
                match missing {
                    Some(why) => self
                        .unlisted
                        .insert(machine.clone(), format!("{machine}: {why}")),
                    None => self.unlisted.remove(&machine),
                };
            }
            Err(why) => {
                let off = self
                    .machines
                    .read(cx)
                    .machines()
                    .and_then(|read| read.machine(&machine))
                    .filter(|found| !found.online())
                    .map(|found| found.state_words());
                // Off, it shows none; refused a page, it keeps those known.
                if off.is_some() {
                    self.ended_there.remove(&machine);
                }
                let said = match off {
                    Some(state) => off_words(&machine, &state),
                    None => format!("{machine}'s ended sessions are not listed: {why}"),
                };
                self.not_read_there(&machine, &said, cx);
                self.unlisted.insert(machine.clone(), said);
            }
        }
        self.say_unlisted(cx);
        self.show_merged(window, cx);
        // One opened meanwhile was not asked for with them.
        let wanted = self.wanted_there.get(&machine);
        if wanted.is_some_and(|wanted| wanted.iter().any(|id| !with.contains(id))) {
            self.ask_ended_of(&machine);
        }
        self.reopen_now(window, cx);
        self.ring(cx);
    }

    /// The notifications of every machine: this one's as they are, another's keyed and tied to its
    /// row by that machine's name (`n-3@server`, the session `a1@server`), with that machine.
    pub fn bell_items(&self) -> Vec<(Option<&str>, BellItem)> {
        let mut items: Vec<(Option<&str>, BellItem)> = self
            .snapshot
            .bell
            .iter()
            .map(|item| (None, item.clone()))
            .collect();
        let mut machines: Vec<&String> = self.bells.keys().collect();
        machines.sort();
        for machine in machines {
            let Some(read) = &self.bells[machine].read else {
                continue;
            };
            for item in &read.bell {
                let mut item = item.clone();
                item.key = format!("{}@{machine}", item.key);
                item.session = item
                    .session
                    .map(|agent| crate::model::elsewhere_id(machine, &agent));
                items.push((Some(machine.as_str()), item));
            }
        }
        items
    }

    /// Whether the bell and "Ended" have read `machine` once.
    pub fn bell_reached(&self, machine: &str) -> bool {
        self.bells
            .get(machine)
            .is_some_and(|bell| bell.read.is_some())
            && (self.ended_there.contains_key(machine) || self.unlisted.contains_key(machine))
    }

    /// Whether the window keeps what it heard of `machine` (its last event's number).
    pub fn has_heard_of(&self, machine: &str) -> bool {
        self.heard_there.contains_key(machine)
    }

    /// How many connections the bell links of `machine` made.
    pub fn bell_dials(&self, machine: &str) -> usize {
        self.asked_there.get(machine).map_or(0, |(dials, _)| {
            dials.load(std::sync::atomic::Ordering::Relaxed)
        })
    }

    /// How many reads of the ended sessions of `machine` were started.
    pub fn ended_reads(&self, machine: &str) -> usize {
        self.asked_there.get(machine).map_or(0, |(_, reads)| *reads)
    }

    /// The user confirmed the end of the session of the row `session`: one of another machine,
    /// of its list or launched there by an agent of this machine, is closed through this machine's
    /// daemon, which keeps the close while that machine is off (`docs/remote.md`, "One list of
    /// every machine"), and leaves the list at once; any other is stopped where it runs.
    pub fn end_confirmed(&mut self, session: String, window: &mut Window, cx: &mut Context<Self>) {
        let listed = self
            .snapshot
            .elsewhere(&session)
            .and_then(|found| found.elsewhere.clone())
            .filter(|there| !there.here);
        let Some(there) = listed else {
            self.perform_here(Command::Stop { session });
            return;
        };
        self.closing.insert(session);
        self.remote.close(there.machine, there.agent);
        self.share_remote_agents(cx);
        if let Some(last) = self.read.clone() {
            let merged = self.with_elsewhere(last, cx);
            self.show(merged, window, cx);
        }
    }

    /// This machine's daemon kept the close of `agent` of `machine`, or said why not: a refused
    /// close brings its row back.
    pub(super) fn closed(
        &mut self,
        machine: String,
        agent: String,
        refused: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offline = self
            .machines
            .read(cx)
            .machines()
            .and_then(|read| read.machine(&machine))
            .filter(|found| !found.online())
            .map(|found| found.state_words());
        let toast = match (refused, offline) {
            (Some(why), _) => {
                self.closing
                    .remove(&crate::model::elsewhere_id(&machine, &agent));
                self.share_remote_agents(cx);
                if let Some(last) = self.read.clone() {
                    let merged = self.with_elsewhere(last, cx);
                    self.show(merged, window, cx);
                }
                gpui_design_system::Toast::failure("The session was not closed").detail(why)
            }
            (None, Some(state)) => gpui_design_system::Toast::success("Session closed").detail(
                format!("{machine} is {state}: it closes there when it is back"),
            ),
            // Its row is gone.
            (None, None) => return,
        };
        gpui_design_system::toast(toast, cx);
    }

    /// Tells the daemon whether this window is focused and which session it shows.
    pub(super) fn tell_window_presence(&mut self, window: &Window) {
        // A bot's page is its conversation in sight: its requests ring no toast over its rail.
        let session = match &self.selected {
            Some(Selection::Session(id)) => Some(id.clone()),
            Some(Selection::Bot(id) | Selection::BotSessions(id)) => self.bot_session(id),
            _ => None,
        };
        let focused = self.following && window.is_window_active();
        self.presence
            .tell(crate::presence::State { focused, session });
        // The bot's page under a session is in front too. A connection tells one page: the bot's has
        // its own, which a daemon of before understands as another window.
        let under = match &self.selected {
            Some(Selection::Session(id)) => self.bot_over(id),
            _ => None,
        };
        let under = under.and_then(|bot| self.bot_session(&bot));
        if under.is_some() || self.under_presence.is_some() {
            let local = self.local.clone();
            self.under_presence
                .get_or_insert_with(|| crate::presence::Presence::spawn(local))
                .tell(crate::presence::State {
                    focused: focused && under.is_some(),
                    session: under,
                });
        }
    }

    /// The daemon rang a notification in this window, which is focused and does not show its
    /// session: the same title and text as the system's would have had, in a toast of the kit.
    /// Its buttons are those the daemon offers: what its card's do on a request (primary) and No, a question's
    /// choices; what is written is, in the page a click opens. A click opens the session; it folds away after a few seconds unless hovered, and
    /// at once when the notification is answered or read. One of another machine is drawn the same,
    /// and answered there.
    pub(super) fn rang(&mut self, rang: Rang, window: &Window, cx: &mut Context<Self>) {
        // This window lost the focus since: the daemon has the desktop show it.
        if !window.is_window_active() {
            self.presence.unshown(rang.id, rang.machine);
            return;
        }
        // Its row, which the window reads, is said by a toast that stays.
        if crate::model::said_by_a_toast(&rang.kind, rang.session.as_deref())
            && (rang.machine.as_ref()).is_none_or(|machine| self.bells.contains_key(machine))
        {
            self.muted = false;
            self.tell_notices(cx);
            return;
        }
        let machine = rang.machine.clone();
        let key = toast_of(rang.id, machine.as_deref());
        // Its session is a bot's own: its click opens the bot's page, a bot's message even before
        // the bots were read; that one is titled by the bot (the daemon names it too).
        let told = rang.kind == "told";
        let bot = rang.session.as_deref().and_then(|session| {
            self.snapshot
                .bot_told_of(machine.as_deref(), session, &rang.kind)
                .map(|bot| bot.id.clone())
                .or_else(|| told.then(|| own_id(session, machine.as_deref()).to_owned()))
        });
        let title = bot
            .as_deref()
            .filter(|_| told)
            .and_then(|id| self.snapshot.bot(id))
            .map_or(rang.title.clone(), |bot| bot.name.clone());
        let mut toast = gpui_design_system::Toast::notice(title).keyed(key);
        // What waits for an answer stays until it has one, from here or from elsewhere.
        let asks = rang.request.is_some() || rang.question.is_some();
        if asks {
            toast = toast.stays();
        }
        if let Some(bot) = bot.as_deref().and_then(|id| self.snapshot.bot(id)) {
            let picture = self.bot_pictures.get(&bot.id).cloned();
            toast = toast.leading(crate::bots::speaks(bot.clone(), picture, asks, rang.id));
        }
        if let Some(detail) = rang.detail() {
            toast = toast.detail(detail);
        }
        if let (Some(number), Some(session)) = (rang.request, rang.session.as_deref()) {
            let session = own_id(session, machine.as_deref());
            let answer = |answer: Answer| {
                let (shell, session) = (cx.entity().downgrade(), session.to_owned());
                let (words, machine) = (rang.words.clone(), machine.clone());
                move |_: &mut Window, cx: &mut App| {
                    // The button is within what opens the session: its press stops there.
                    cx.stop_propagation();
                    shell
                        .update(cx, |shell, cx| {
                            let command = Command::Answer {
                                session: session.clone(),
                                number,
                                answer,
                                steps: None,
                                words: words.clone(),
                            };
                            shell.answer_toast(machine.clone(), command, cx)
                        })
                        .ok();
                }
            };
            if rang.offers.deny {
                toast = toast.quiet_action(NO, answer(Answer::Deny));
            }
            if rang.offers.allow {
                toast =
                    toast.primary_action(rang.offers.allow_said().to_owned(), answer(Answer::Once));
            }
        }
        if let (Some(seq), Some(session)) = (rang.question, rang.session.as_deref()) {
            let session = own_id(session, machine.as_deref());
            for choice in &rang.offers.choices {
                let (shell, session) = (cx.entity().downgrade(), session.to_owned());
                let (choice, machine) = (choice.clone(), machine.clone());
                let label = choice.clone();
                toast = toast.action(label, move |_: &mut Window, cx: &mut App| {
                    cx.stop_propagation();
                    shell
                        .update(cx, |shell, cx| {
                            let command = Command::AnswerQuestion {
                                session: session.clone(),
                                seq,
                                answers: vec![flottille_core::question::Answer {
                                    choices: vec![choice.clone()],
                                    text: String::new(),
                                }],
                            };
                            shell.answer_toast(machine.clone(), command, cx)
                        })
                        .ok();
                });
            }
        }
        if let Some(session) = rang.session {
            let shell = cx.entity().downgrade();
            // A routine's run is read on its result page, not in the conversation.
            let routine = (rang.kind == "routine" && machine.is_none() && bot.is_none())
                .then(|| (session.clone(), rang.title));
            // What asks opens the page on its card.
            let sought = (asks || rang.kind == "vault")
                .then(|| bot.clone().unwrap_or_else(|| session.clone()));
            let opens = match bot {
                Some(bot) => Selection::Bot(bot),
                None => Selection::Session(session),
            };
            toast = toast.on_open(move |window, cx| {
                shell
                    .update(cx, |shell, cx| {
                        let Some((session, name)) = routine.clone() else {
                            shell.open(opens.clone(), window, cx);
                            if let Some(sought) = &sought {
                                shell.seek_waiting(sought, cx);
                            }
                            return;
                        };
                        // Its session may be read after the toast came, even after the click.
                        shell.run_to_open = Some((session.clone(), name));
                        shell.open_run_read(window, cx);
                        if shell.run_to_open.is_some() {
                            shell.seen.want(&session);
                        }
                    })
                    .ok();
            });
        }
        gpui_design_system::toast(toast, cx);
    }

    /// Answers a request or a question from its toast, on the machine it waits on (`None`: this one).
    fn answer_toast(&mut self, machine: Option<String>, command: Command, cx: &mut Context<Self>) {
        if self.can_reach(machine.as_deref(), cx) {
            self.reach_of(machine).0.send(command);
            return;
        }
        gpui_design_system::toast(
            gpui_design_system::Toast::failure("It was not answered").detail(format!(
                "{} cannot be reached yet: it still waits there.",
                machine.unwrap_or_default()
            )),
            cx,
        );
    }

    /// What the agent said or what the user told it ends the row of links it was sharing.
    pub(super) fn spoke(&mut self, agent: &str) {
        if let Some(sharing) = self.sharing.get_mut(agent) {
            sharing.end();
        }
    }

    /// An agent said something, reported or was woken: its session's row says it, unless the
    /// session is the one open, where it is in sight.
    pub(super) fn news(&mut self, news: News, cx: &mut Context<Self>) {
        self.spoke(&news.agent);
        let session = self.snapshot.root_of(&news.agent);
        if self.selected == Some(Selection::Session(session.clone())) {
            return;
        }
        let said = unread_words(news.said);
        // A message comes in many pieces, and says less than a report or a change: it never
        // replaces what the row said.
        let weak = news.said == News::MESSAGE && self.news.contains_key(&session);
        if !weak && self.news.get(&session) != Some(&said) {
            self.news.insert(session, said);
            self.ring(cx);
        }
    }

    /// Brings the sessions' and the bots' marks up to the notification centre the daemon keeps and
    /// what the agents changed.
    pub(super) fn ring(&mut self, cx: &mut Context<Self>) {
        let mut told = false;
        for (id, row) in &self.sessions {
            let said = self.news.get(id).map(String::as_str);
            if row.read(cx).unread() != said {
                row.update(cx, |row, cx| row.set_unread(said, cx));
                told = true;
            }
        }
        if told {
            self.sidebar.update(cx, |sidebar, cx| sidebar.say_own(cx));
        }
        // What was answered or read, anywhere, leaves the screen: its toast folds away.
        let here = self.snapshot.bell.iter().map(|item| (None, item));
        let there = self.bells.iter().flat_map(|(machine, bell)| {
            let read = bell.read.iter().flat_map(|read| &read.bell);
            read.map(move |item| (Some(machine.as_str()), item))
        });
        for (machine, item) in here.chain(there) {
            if item.read || item.resolved {
                gpui_design_system::toast::withdraw(&toast_of(item.id, machine), cx);
            }
        }
        self.tell_notices(cx);
        // Each bot needs the user while one of its questions or held requests waits for them, on
        // every machine: its row and its header say it, its face asks.
        let mut questions: HashMap<String, usize> = HashMap::new();
        let mut waiting = 0;
        for (machine, item) in self.bell_items() {
            if !flottille_core::notification::NEEDS_YOU.contains(&item.kind.as_str())
                || item.resolved
            {
                continue;
            }
            waiting += 1;
            if let Some(bot) = (item.session.as_deref())
                .and_then(|session| self.snapshot.bot_told_of(machine, session, &item.kind))
            {
                *questions.entry(bot.id.clone()).or_default() += 1;
            }
        }
        for page in self.open_pages().cloned().collect::<Vec<_>>() {
            let waiting = questions.get(page.read(cx).id()).is_some_and(|n| *n > 0);
            page.update(cx, |page, cx| page.set_bot_waiting(waiting, cx));
        }
        self.bots_section
            .update(cx, |section, cx| section.set_questions(questions, cx));
        self.offer_bots(cx);
        if self.top.read(cx).waiting() != waiting {
            self.top.update(cx, |top, cx| top.set_waiting(waiting, cx));
        }
        // What arrives in the session that is open stays unread: the window may be open with
        // nobody looking. Opening the session reads it.
        // What waits for the user changes the bots' status.
        self.mark_bots(cx);
    }

    /// Says in a toast each notification nothing else in the window says (#2625): an outside
    /// service's incident, a forge's limit, a message dropped, what the daemon says of a run's agent
    /// folders, a failure of no session. The toast stays until the user dismisses it or it is over;
    /// said, it is read. It waits until the user is in the window and what rings may ring, and what
    /// is older than a read row is kept is no longer said.
    pub(super) fn tell_notices(&mut self, cx: &mut Context<Self>) {
        let notices: Vec<(Option<String>, BellItem)> = (self.bell_items().into_iter())
            .filter(|(_, item)| crate::model::said_by_a_toast(&item.kind, item.session.as_deref()))
            .map(|(machine, item)| (machine.map(str::to_owned), item))
            .collect();
        let now = now_ms();
        for (machine, item) in notices {
            // An incident is one, on however many machines that read it.
            let key = match &item.link {
                Some(link) => format!("notice-{link}"),
                None => format!("notice-{}", item.key),
            };
            let told = (machine.clone(), item.id);
            if item.read {
                // A limit back within the hour is unread again, and said again.
                self.noticed.remove(&told);
                if item.resolved {
                    gpui_design_system::toast::withdraw(&key, cx);
                }
                continue;
            }
            if !self.active
                || self.muted
                || now.saturating_sub(item.at) > flottille_core::notification::READ_KEPT_MS
                || !self.noticed.insert(told)
            {
                continue;
            }
            let title = match machine.as_deref().filter(|_| item.link.is_none()) {
                Some(machine) => format!("{} · {machine}", item.label),
                None => item.label.clone(),
            };
            let mut toast = Toast::failure(title).keyed(key);
            if !item.detail.is_empty() {
                toast = toast.detail(item.detail.clone());
            }
            let shell = cx.entity().downgrade();
            if let Some(link) = item.link.clone() {
                toast = toast.action("Open its page", move |_, cx| {
                    shell.update(cx, |shell, _| shell.open_link(&link)).ok();
                });
            } else if let Some(session) = item.session.clone() {
                let bot = (self.snapshot).bot_told_of(machine.as_deref(), &session, &item.kind);
                let opens = match bot {
                    Some(bot) => Selection::Bot(bot.id.clone()),
                    None => Selection::Session(session),
                };
                toast = toast.on_open(move |window, cx| {
                    shell
                        .update(cx, |shell, cx| shell.open(opens.clone(), window, cx))
                        .ok();
                });
            }
            gpui_design_system::toast(toast, cx);
            let ids = vec![item.id];
            match machine {
                Some(machine) => self.read_there(&machine, Reading::Ids(ids.clone()), ids),
                None => {
                    self.marked.insert(item.id);
                    self.perform_here(Command::ReadNotifications(Reading::Ids(ids)));
                }
            }
        }
    }
}

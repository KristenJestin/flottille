//! What waits for the user in a session: a request answered, a question, where it is shown.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{App, Context, ElementId, Entity, SharedString, Window};

use super::SessionPage;
use super::column::WorkPlace;
use super::words::clock;
use crate::actions::{Answer, AttachedFile, Command, Pasted};
use crate::conversation::Block;
use crate::session_link::{Request, TreeAgent};
use crate::shell::Layout;

/// Where a request was asked: on the machine of the page, or on another one (`None`: this one),
/// whose numbers are its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Origin {
    #[default]
    Page,
    Machine(Option<String>),
}

/// A request as the page and its rail tell it from any other: its machine and its number there.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RequestKey {
    pub origin: Origin,
    pub number: u64,
}

impl RequestKey {
    /// A request of the page's own machine.
    pub fn page(number: u64) -> Self {
        Self {
            origin: Origin::Page,
            number,
        }
    }
}

/// What the ids of a card end with: its number for the page's machine, as always; its machine
/// first for another one.
impl std::fmt::Display for RequestKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.origin {
            Origin::Page => write!(f, "{}", self.number),
            Origin::Machine(Some(machine)) => write!(f, "{machine}-{}", self.number),
            Origin::Machine(None) => write!(f, "here-{}", self.number),
        }
    }
}

impl SessionPage {
    /// Tells the composer whether something waits over it: what is sent next goes after it.
    pub(super) fn say_what_waits(&self, cx: &mut Context<Self>) {
        let waits = self.queued.read(cx).holds_any();
        self.reply.update(cx, |reply, _| reply.waits = waits);
    }

    /// The decision the page knows of a request.
    pub fn decision(&self, number: u64) -> Option<&str> {
        self.decision_of(&self.shown_key(number))
    }

    /// The key of a request the conversation shown names by its number: of the machine of the
    /// launch of another machine shown, else of the page's.
    pub(super) fn shown_key(&self, number: u64) -> RequestKey {
        match &self.aside {
            Some(aside) => RequestKey {
                origin: Origin::Machine(aside.machine.clone()),
                number,
            },
            None => RequestKey::page(number),
        }
    }

    /// The request `key`, as its machine said it.
    pub(super) fn request(&self, key: &RequestKey) -> Option<&Request> {
        match &key.origin {
            Origin::Page => self.requests.get(&key.number),
            Origin::Machine(machine) => self
                .watches_of(machine)
                .find_map(|w| w.requests.get(&key.number)),
        }
    }

    /// The decision the page knows of the request `key`.
    pub(super) fn decision_of(&self, key: &RequestKey) -> Option<&str> {
        // The decision known answered what it did before: its machine says that it waits again.
        if self.request(key).is_some_and(Request::waits_again) {
            return None;
        }
        let number = key.number;
        match &key.origin {
            Origin::Page => self
                .decisions
                .get(&number)
                .or_else(|| self.requests.get(&number)?.decision.as_ref()),
            Origin::Machine(machine) => self
                .aside
                .as_ref()
                .filter(|aside| &aside.machine == machine)
                .and_then(|aside| aside.decisions.get(&number))
                .or_else(|| {
                    self.watches_of(machine).find_map(|w| {
                        w.decisions
                            .get(&number)
                            .or_else(|| w.requests.get(&number)?.decision.as_ref())
                    })
                }),
        }
        .map(String::as_str)
    }

    /// The decisions the conversation shown says.
    pub(super) fn decisions_shown(&mut self) -> &mut HashMap<u64, String> {
        match &mut self.aside {
            Some(aside) => &mut aside.decisions,
            None => &mut self.decisions,
        }
    }

    /// The user answers a request from its card in the rail: Allow or Deny. The daemon's answer
    /// comes back to [`SessionPage::answered`].
    /// `steps`: for a workspace's removal, the teardown steps the user left checked, and for its
    /// creation, the setup steps; those the request checked when none.
    pub fn answer(
        &mut self,
        key: RequestKey,
        answer: Answer,
        steps: Option<Vec<String>>,
        words: Option<String>,
        _: &mut Context<Self>,
    ) {
        let Some((asks, session)) = self.answering(&key) else {
            return;
        };
        asks.send(Command::Answer {
            session,
            number: key.number,
            answer,
            steps,
            words,
        });
    }

    /// Allow on a held launch that needs files: they are made and shared from `from_step` on,
    /// then the launch is allowed. Each step comes back to [`SessionPage::allowing`], the
    /// approval to [`SessionPage::answered`].
    pub fn allow_sharing(
        &mut self,
        key: RequestKey,
        needs: crate::waiting::Needs,
        from_step: usize,
        _: &mut Context<Self>,
    ) {
        let words = self.request(&key).and_then(|r| r.words.clone());
        let Some((asks, session)) = self.answering(&key) else {
            return;
        };
        asks.send(Command::AllowSharing {
            session,
            number: key.number,
            needs,
            from_step,
            words,
        });
    }

    /// Allow on an agent's change of About you for all machines: the device signs `about.share`
    /// with the card's `fields`, then the request is allowed. The answer comes back to
    /// [`SessionPage::answered`].
    pub fn allow_about(
        &mut self,
        key: RequestKey,
        fields: Vec<(String, String)>,
        _: &mut Context<Self>,
    ) {
        let words = self.request(&key).and_then(|r| r.words.clone());
        let Some((asks, session)) = self.answering(&key) else {
            return;
        };
        asks.send(Command::AllowAbout {
            session,
            number: key.number,
            fields,
            words,
            aimed: false,
        });
    }

    /// A step of an Allow that shares files, for its card.
    pub fn allowing(
        &mut self,
        key: RequestKey,
        at: Option<usize>,
        step: crate::waiting::Step,
        why: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let waiting = self.waiting(cx);
        waiting.update(cx, |waiting, cx| waiting.allowing(key, at, step, why, cx));
    }

    /// What the daemon answered to an answer given on a card.
    pub fn answered(
        &mut self,
        key: RequestKey,
        decision: Option<String>,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let waiting = self.waiting(cx);
        if decision.as_deref() == Some("once")
            && let Some(files) = waiting.read(cx).shared(&key)
        {
            self.shared.insert(key.clone(), files);
        }
        // The decision is the request's of its own machine, whatever the page shows now.
        if let Some(decision) = decision {
            let number = key.number;
            match &key.origin {
                Origin::Page => {
                    self.decisions.insert(number, decision);
                }
                Origin::Machine(machine) => {
                    for watch in self.watches.values_mut() {
                        if &watch.machine == machine {
                            watch.decisions.insert(number, decision.clone());
                        }
                    }
                    if let Some(aside) = self.aside.as_mut().filter(|a| &a.machine == machine) {
                        aside.decisions.insert(number, decision);
                    }
                }
            }
        }
        waiting.update(cx, |waiting, cx| waiting.answered(key, refused, cx));
        self.refresh_conversation(cx);
    }

    /// Opens the dialog of an agent's request to write a connection.
    pub fn open_connection_request(&mut self, key: RequestKey, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, cx| match key.origin {
                Origin::Page => shell.open_connection_request(key.number, cx),
                // A launch of another machine's request is read and answered there.
                Origin::Machine(machine) => {
                    shell.open_connection_request_on(key.number, machine, cx)
                }
            })
            .ok();
    }

    /// The conversation's line about a request was clicked: the rail shows its card, at its top.
    pub fn reveal_waiting(&mut self, number: u64, cx: &mut Context<Self>) {
        self.open_rail(cx);
        let key = self.shown_key(number);
        self.rail.update(cx, |rail, cx| rail.reveal(key, cx));
    }

    /// Opens the rail for what waits in it: the drawer of a narrower window, or a bot's work,
    /// which the user may have closed (a session's column never is).
    fn open_rail(&self, cx: &mut Context<Self>) {
        if self.bot.is_some() && self.work_place() == Some(WorkPlace::Bubble) {
            return self.open_bubble(cx);
        }
        if self.bot.is_none() && self.layout != Layout::Wide {
            crate::timings::opened("panel", cx);
            self.drawer.update(cx, |drawer, cx| drawer.open(cx));
            return;
        }
        let Some(bot) = self.bot_id().map(str::to_owned) else {
            return;
        };
        // The shell keeps the choice for the bot, and may be what asks for this: once it is free.
        let (shell, page) = (self.shell.clone(), cx.entity().downgrade());
        cx.defer(move |cx| {
            shell
                .update(cx, |shell, cx| shell.set_bot_rail(&bot, true, cx))
                .ok();
            page.update(cx, |_, cx| cx.notify()).ok();
        });
    }

    /// Brings the first card that waits in sight, now or once it is read. A question docked above
    /// the composer is in sight already: with no card yet, it is what the user came for.
    pub fn seek_waiting(&self, cx: &mut Context<Self>) {
        self.seeking.set(true);
        self.sight_waiting(cx);
        self.sight_asks(cx);
        if self.ask_dock.read(cx).shown().is_some() {
            self.seeking.set(false);
        }
    }

    /// With no request held, a vault entry asked is what the user came for: the rail opens on it.
    pub(super) fn sight_asks(&self, cx: &mut Context<Self>) {
        let waiting = self.waiting(cx);
        if self.seeking.get() && waiting.read(cx).asks().next().is_some() {
            self.seeking.set(false);
            self.open_rail(cx);
            waiting.update(cx, |waiting, cx| waiting.unfold(cx));
        }
    }

    pub(super) fn sight_waiting(&self, cx: &mut Context<Self>) {
        if !self.seeking.get() {
            return;
        }
        let first = self.waiting(cx).read(cx).cards().first().cloned();
        if let Some(card) = first {
            self.seeking.set(false);
            self.open_rail(cx);
            self.rail.update(cx, |rail, cx| rail.reveal(card.key, cx));
        }
    }

    /// Show all on a card that is cut: the request is read whole on its machine.
    pub fn show_request(&mut self, key: RequestKey) {
        if let Some((asks, session)) = self.answering(&key) {
            asks.send(Command::ShowRequest {
                session,
                number: key.number,
            });
        }
    }

    /// The request asked by [`SessionPage::show_request`]: shown whole, or why not on its card.
    pub fn request_shown(
        &mut self,
        key: RequestKey,
        text: Result<(String, Option<String>), String>,
        cx: &mut Context<Self>,
    ) {
        match text {
            Ok((text, words)) => {
                if let Some(words) = words {
                    self.read_whole.insert(key.clone(), words);
                    cx.notify();
                }
                let name = format!("Request #{}", key.number);
                self.text_viewer
                    .update(cx, |viewer, cx| viewer.show_fitting(&name, &text, cx));
            }
            Err(why) => {
                let waiting = self.waiting(cx);
                waiting.update(cx, |waiting, cx| waiting.unshown(key, why, cx));
            }
        }
    }

    /// A decision on a request, read from the shown agent's events.
    pub(super) fn note_decision(&mut self, event: &flottille_protocol::Event) {
        let decision = match event.name.as_str() {
            "approval.decided" => event.data["decision"].as_str(),
            "approval.cancelled" => Some("cancelled"),
            _ => None,
        };
        if let (Some(decision), Some(number)) = (decision, event.data["number"].as_u64()) {
            self.decisions_shown().insert(number, decision.to_owned());
        }
    }

    /// The asks of the agent shown that wait for the user, oldest first, as the dock draws them:
    /// the root's to the user, or those an agent the session launched asked its launcher, which
    /// the user may answer too (#1537). Before its conversation is read, the page cannot say
    /// them: the dock keeps its cards, and drops those the tree says were answered.
    pub(crate) fn asks(&self, cx: &App) -> crate::ask_dock::Asks {
        // An agent the session launched that asks nothing leaves the root's cards as they are.
        let own = self.shown == self.opened.id
            || self
                .shown_questions()
                .is_some_and(|asked| !asked.is_empty());
        let waiting = (self.read && own).then(|| {
            let view = self.conversation.read(cx);
            let mut waiting = Vec::new();
            for &at in &view.specials {
                if let Block::Question {
                    seq,
                    questions,
                    answers,
                    ..
                } = &view.model.blocks()[at]
                    && (self.asking(*seq) || self.given_to(*seq).is_some())
                    // Taken once, then given back by a turn that failed: they are in the
                    // conversation already, and the agent reads them again.
                    && !(answers.is_some() && view.model.took_answers(*seq))
                {
                    waiting.push(crate::ask_dock::Waiting {
                        at,
                        seq: *seq,
                        questions: questions.clone(),
                        when: SharedString::from(view.model.at(at).map(clock).unwrap_or_default()),
                        answers: answers.clone(),
                        taken_back: crate::question_card::sent_as(&self.opened.id, *seq, cx)
                            .is_some_and(|sent| view.model.withdrew(&sent)),
                        routine: self
                            .shown_questions()
                            .into_iter()
                            .flatten()
                            .find(|asked| asked.seq == *seq)
                            .and_then(|asked| asked.routine.clone()),
                    });
                }
            }
            // A question an agent the session launched asks its launcher is a line of its
            // conversation, not a card: its card is the tree's, at that line.
            if self.shown != self.opened.id {
                let blocks = view.model.blocks();
                for asked in self.shown_questions().unwrap_or_default() {
                    if waiting.iter().any(|w| w.seq == asked.seq) || blocks.is_empty() {
                        continue;
                    }
                    let at = blocks
                        .iter()
                        .rposition(|block| {
                            matches!(block, Block::Asked { text, .. } if *text == asked.text)
                        })
                        .unwrap_or(blocks.len() - 1);
                    waiting.push(crate::ask_dock::Waiting {
                        at,
                        seq: asked.seq,
                        questions: asked.questions.clone(),
                        when: SharedString::from(view.model.at(at).map(clock).unwrap_or_default()),
                        answers: None,
                        taken_back: false,
                        routine: asked.routine.clone(),
                    });
                }
            }
            waiting.sort_by_key(|w| w.at);
            waiting
        });
        let asking = match own {
            true => self.shown_questions(),
            false => self
                .tree
                .iter()
                .find(|a| a.parent.is_none())
                .map(|root| root.questions.as_slice()),
        }
        .map(|questions| questions.iter().map(|q| q.seq).collect());
        let (_, asker) = self.shown_there();
        let folded = self.shell.upgrade();
        crate::ask_dock::Asks {
            waiting,
            asking,
            folded: folded.map_or_else(Vec::new, |shell| shell.read(cx).folded_asks_of(&asker)),
            asker,
            session: self.opened.id.clone(),
            title: self.opened.title.clone(),
            read: self.read,
        }
    }

    /// What stands over the composer, as the page has it now.
    pub(super) fn says(&self) -> crate::ask_dock::Says {
        crate::ask_dock::Says {
            conversation: self.conversation.clone(),
            starting: self.starting.clone(),
            behind: self.behind.clone(),
            unread: self.unread_line(),
            checks: crate::extensions::review::waiting_for(&self.tree, &self.shown)
                .map(SharedString::from),
            column: self.column(),
        }
    }

    /// The dock of the asks that wait.
    pub fn ask_dock(&self) -> &Entity<crate::ask_dock::AskDock> {
        &self.ask_dock
    }

    /// The line of an ask in the conversation: the focus goes to its card in the dock.
    pub fn summon_ask(&mut self, seq: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_dock
            .update(cx, |dock, cx| dock.summon(seq, window, cx));
    }

    /// The user answers the ask of `seq` from its card, one answer per question: the daemon
    /// sends the root one message quoting each (`agent.answer`).
    pub fn answer_question(
        &mut self,
        seq: u64,
        answers: Vec<flottille_core::question::Answer>,
        _: &mut Context<Self>,
    ) {
        let (asks, session) = self.shown_there();
        asks.send(Command::AnswerQuestion {
            session,
            seq,
            answers,
        });
    }

    /// What the daemon answered to the answer of the question of `seq`.
    pub fn question_answered(
        &mut self,
        seq: u64,
        refused: Option<String>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = self.ask_dock.read(cx).card(seq, cx).cloned();
        if let Some(answer) = answer {
            answer.update(cx, |answer, cx| answer.answered(refused, cx));
        }
    }

    /// Whether the session waits for the answer of its pilot, as the daemon says it.
    pub(super) fn waits_on_pilot(&self) -> bool {
        self.tree
            .iter()
            .find(|a| a.parent.is_none())
            .is_some_and(|root| root.waiting_on.as_deref() == Some("pilot"))
    }

    /// The questions `tree` says no longer wait: the window forgets the folds of their cards. Asked
    /// once this update is over, the shell may be the one updating.
    pub(super) fn forget_answered_folds(&self, tree: &[TreeAgent], cx: &mut Context<Self>) {
        let waiting: Vec<(String, Vec<u64>)> = tree
            .iter()
            .map(|agent| {
                let asked = agent.questions.iter().chain(&agent.launcher_questions);
                (agent.id.clone(), asked.map(|q| q.seq).collect())
            })
            .collect();
        let shell = self.shell.clone();
        cx.defer(move |cx| {
            shell
                .update(cx, |shell, _| {
                    for (agent, waiting) in &waiting {
                        shell.forget_answered_folds(agent, waiting);
                    }
                })
                .ok();
        });
    }

    /// Whether the question of `seq` waits for the user's answer, as the daemon says it.
    pub(super) fn asking(&self, seq: u64) -> bool {
        self.shown_questions()
            .is_some_and(|questions| questions.iter().any(|q| q.seq == seq))
    }

    /// The delivery that holds the answers the user gave to the ask of `seq`, while the agent has
    /// not taken them.
    fn given_to(&self, seq: u64) -> Option<&str> {
        let shown = self.tree.iter().find(|a| a.id == self.shown)?;
        let mut answering = shown.answering.iter();
        answering
            .find(|(asked, _)| *asked == seq)
            .map(|(_, delivery)| delivery.as_str())
    }

    /// The answers given from the cards of the dock that wait for the agent, as the messages of
    /// the user that wait show them.
    pub(super) fn given_answers(
        &self,
        asks: &crate::ask_dock::Asks,
        cx: &App,
    ) -> Option<Vec<crate::queued::GivenAnswers>> {
        let given = asks.waiting.as_ref()?.iter().filter_map(|waiting| {
            let seq = waiting.seq;
            Some(crate::queued::GivenAnswers {
                seq,
                delivery: self
                    .given_to(seq)
                    .map(str::to_owned)
                    .or_else(|| crate::question_card::sent_as(&asks.session, seq, cx)),
                title: asks.title.clone(),
                when: waiting.when.clone(),
                questions: waiting.questions.clone(),
                answers: waiting.answers.clone()?,
                at_once: self.bot.is_some() && asks.asker == self.opened.id,
            })
        });
        Some(given.collect())
    }
}

/// What the daemon said when it took a message: its delivery, and the last event before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accepted {
    pub delivery: String,
    pub after: u64,
    /// Its machine is off: it waits on this one until that one is back, said by why it is off
    /// (`server is offline since 22:14`).
    pub waits: Option<String>,
}

/// A message sent from the composer and not recorded yet: shown from the moment it is sent, in
/// the conversation, or under it where a message waits when a turn ran as it was sent.
#[derive(Clone, Debug)]
pub struct Pending {
    pub key: u64,
    pub text: String,
    /// The passages it quotes, each with its answer: they come back with it to be edited.
    pub quotes: Vec<flottille_protocol::Quote>,
    pub images: Vec<Arc<gpui_kit::Image>>,
    /// The large pasted texts that go with it, as files.
    pub texts: Vec<Pasted>,
    /// The other files attached to it.
    pub files: Vec<AttachedFile>,
    /// Why the daemon refused it: it stays, with Retry and Edit.
    pub refused: Option<String>,
    pub accepted: Option<Accepted>,
    /// A turn ran as it was sent, the bot tidied its memory or something waited already: it is under
    /// the conversation, over the composer, until it is read. Chosen once, as it is sent.
    pub queued: bool,
    /// The last event of the conversation shown as it was sent: its record comes after.
    pub since: Option<u64>,
    /// The id its delivery takes, chosen here: its record is known by it whenever it comes.
    pub delivery: String,
    /// The ask whose card was in front of the user as they sent it (`agent.send`'s `seen`).
    pub seen: Option<Vec<u64>>,
}

impl Pending {
    /// Sent, and the daemon has not answered yet.
    pub fn in_flight(&self) -> bool {
        self.accepted.is_none() && self.refused.is_none()
    }

    /// Taken by the daemon as `delivery`, and not refused since.
    pub(super) fn is(&self, delivery: &str) -> bool {
        self.refused.is_none()
            && self
                .accepted
                .as_ref()
                .is_some_and(|a| a.delivery == delivery)
    }
}

/// The id of a part of a message being sent: `pending-<key>-<part>`.
pub fn pending_part(key: u64, part: &str) -> ElementId {
    ElementId::Name(format!("pending-{key}-{part}").into())
}

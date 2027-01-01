//! The card of an ask of the root to the user (`docs/tools.md`, "ask"), docked above the
//! composer while it waits (`ask_dock.rs`): who asks, by the session's title, an `asks you` tag
//! and how many questions are answered, then one question at a time (`2 of 4`, Previous and
//! Next, `←`/`→`, a dot per question), each with its options as rows (a round mark for one choice, a square one for
//! several) and, as the last row, "Something else…", which holds its field of several lines,
//! right of its mark, once it is picked. Under the options, "+ Add a note" unfolds a field for a
//! note with the choice, before the choice too: picking one moves on to the next question
//! (`Enter` breaks a line, `Ctrl+Enter` moves on to the next question unanswered, and sends once
//! every question is answered). Tab and Shift+Tab go over the rows, "+ Add a note" and Answer,
//! Space and Enter press the one that has the focus. The steps are the dock's to draw, above the part
//! that scrolls. One Answer for the
//! whole card, once every question has a choice or words: the daemon sends the agent one message
//! quoting each question with its answer under it (`agent.answer`). Answered, the card leaves the
//! dock for the place of a message of the user, folded to its answers: each question on one line,
//! what the user chose and wrote under it. Taken back before the agent read them, it returns.
//! A control at the right end of the header, after the time, folds the card to that header, as
//! does a click on the header's empty space (its title, its `asks you` tag and its
//! count) while the user reads the message above it; what was chosen and written stays, and the
//! footer stays as long as every question is answered, so that Answer is one click away.

use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;
use std::time::Duration;

use flottille_core::question::{Answer, Question};
use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Block, Button, Card, ChoiceRow, Dots, Field, Icon, ScrollArea, Toast, Type as _, changing,
    fade, hoverable, icon, look, palette, presence, pressable, quoted_title, sliding, space,
    text_input, tipped, tipped_when_cut, toast, turning,
};
use gpui_kit::base::input::{InputEvent, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, FocusHandle, Focusable as _,
    FontWeight, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Role, ScrollEvent, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled, Subscription, Task, TestSupportExt as _,
    Transformation, WeakEntity, Window, div, px, radians,
};

use crate::a11y::Told as _;
use crate::commands::{spaced, stack};
use crate::design::{Scale as _, radius};
use crate::dock_layout::{Capped, Fitted, Growth, Room, Sheet, Sight};
use crate::session::{MarkdownText, SessionPage};

/// The most lines a field grows to before it scrolls.
const MOST_LINES: usize = 8;

/// The asks whose answer the user sent, by session, with the delivery that holds it: the window
/// keeps them, so that a page opened again, or a history read again, does not ask for an answer
/// twice.
#[derive(Default)]
struct SentAnswers(HashMap<(String, u64), Option<String>>);

impl gpui_kit::Global for SentAnswers {}

/// The answer to the ask `seq` of `session` was taken by the daemon.
pub fn answers_sent(session: &str, seq: u64, delivery: Option<String>, cx: &mut App) {
    let sent = &mut cx.default_global::<SentAnswers>().0;
    sent.insert((session.to_owned(), seq), delivery);
}

/// The delivery of the answer sent from this window to the ask `seq` of `session`: what a machine
/// of before #2240 does not say in its tree.
pub fn sent_as(session: &str, seq: u64, cx: &App) -> Option<String> {
    let sent = &cx.try_global::<SentAnswers>()?.0;
    sent.get(&(session.to_owned(), seq))?.clone()
}

/// What a window that was started again knows: nothing but what the daemon's history says.
pub fn forget_sent_answers(cx: &mut App) {
    cx.default_global::<SentAnswers>().0.clear();
}

/// The ask's card: what the user chose and wrote in it. The dock draws it ([`Self::sheet`]).
pub struct QuestionCard {
    seq: u64,
    session: String,
    /// The agent that asks, its fold kept under it.
    asker: String,
    page: WeakEntity<SessionPage>,
    /// The session's title and the time of the ask, which the row says.
    title: String,
    when: SharedString,
    /// The routine a bot asks it for, by its name, said over its words.
    routine: Option<String>,
    questions: Vec<Question>,
    texts: Vec<MarkdownText>,
    /// The words of "Something else…", or of a question with no options.
    fields: Vec<Entity<TextareaState>>,
    /// The note that goes with a choice.
    notes: Vec<Entity<TextareaState>>,
    /// The options chosen, by question.
    chosen: Vec<Vec<String>>,
    /// "Something else…" is picked.
    other: Vec<bool>,
    /// "+ Add a note" was clicked.
    noting: Vec<bool>,
    sending: bool,
    /// Its machine is off: it is answered once that one is back.
    off: bool,
    /// What takes `Ctrl+Enter` when no field has the focus: a card of options alone has none
    /// open, and a click on a row puts the focus here.
    focus: FocusHandle,
    /// "+ Add a note" and Answer, as stops of the Tab key: a row of a choice keeps its own.
    note_focus: FocusHandle,
    send_focus: FocusHandle,
    /// The history says the ask was answered (`agent.answered`): true after a restart too.
    answered: bool,
    /// The answers the history holds, as they were last brought into the card.
    given: Option<Vec<Answer>>,
    /// The question shown, from 0.
    current: usize,
    /// The card is folded to its header: its own, per ask, kept with the window's state while the
    /// question waits. A new card comes unfolded.
    folded: bool,
    /// The card was asked for from the conversation: its ring lights once, then fades.
    pulsing: bool,
    _pulse: Option<Task<()>>,
    /// Its height as it goes from a question to the next.
    growth: Growth,
    /// Where its questions are scrolled.
    sight: Sight,
    /// The pointer went down on it and is not up yet: what is selected in it, maybe.
    pressed: bool,
    _subscriptions: Vec<Subscription>,
}

impl QuestionCard {
    pub fn new(
        seq: u64,
        session: String,
        questions: Vec<Question>,
        page: WeakEntity<SessionPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subscriptions = Vec::new();
        let mut make =
            |placeholder: Option<&'static str>, window: &mut Window, cx: &mut Context<Self>| {
                let field = cx.new(|cx| {
                    let mut field = TextareaState::new(window, cx).auto_grow(1, MOST_LINES);
                    if let Some(placeholder) = placeholder {
                        field = field.placeholder(placeholder);
                    }
                    gpui_design_system::follow_theme(&mut field, cx);
                    field
                });
                subscriptions.push(cx.subscribe_in(
                    &field,
                    window,
                    move |this: &mut Self, _, event, window, cx| match event {
                        InputEvent::Change => {
                            this.sight.seek();
                            cx.notify()
                        }
                        // `Enter` breaks the line in the field; `Ctrl+Enter` moves on or sends,
                        // and the field that gives way with its question does not keep the focus.
                        InputEvent::PressEnter {
                            secondary: true, ..
                        } => {
                            this.advance_from_here(window, cx);
                        }
                        _ => {}
                    },
                ));
                field
            };
        let fields: Vec<_> = questions
            .iter()
            .map(|q| {
                let placeholder = (!q.options.is_empty()).then_some("Say what you want instead");
                make(placeholder, window, cx)
            })
            .collect();
        let notes: Vec<_> = questions
            .iter()
            .map(|_| make(Some("Optional"), window, cx))
            .collect();
        subscriptions.push(cx.observe_global::<SentAnswers>(|_, cx| cx.notify()));
        let texts = questions
            .iter()
            .map(|q| MarkdownText::new(&q.question, cx))
            .collect();
        QuestionCard {
            seq,
            asker: session.clone(),
            session,
            page,
            title: String::new(),
            when: SharedString::default(),
            routine: None,
            other: vec![false; questions.len()],
            noting: vec![false; questions.len()],
            chosen: vec![Vec::new(); questions.len()],
            questions,
            texts,
            fields,
            notes,
            sending: false,
            off: false,
            focus: cx.focus_handle(),
            note_focus: cx.focus_handle().tab_stop(true),
            send_focus: cx.focus_handle().tab_stop(true),
            answered: false,
            given: None,
            current: 0,
            folded: false,
            pulsing: false,
            _pulse: None,
            growth: Growth::default(),
            sight: Sight::default(),
            pressed: false,
            _subscriptions: subscriptions,
        }
    }

    /// The session's title and the time of the ask, as the row says them.
    pub fn set_header(&mut self, title: &str, when: SharedString, cx: &mut Context<Self>) {
        if self.title != title || self.when != when {
            self.title = title.to_owned();
            self.when = when;
            cx.notify();
        }
    }

    /// Its machine is off, or back: the dock says so as it draws the card.
    pub(crate) fn set_off(&mut self, off: bool) {
        self.off = off;
    }

    /// The routine it is asked for: once known it stays, the answered card saying it still.
    pub fn set_routine(&mut self, routine: Option<&str>, cx: &mut Context<Self>) {
        if routine.is_some() && self.routine.as_deref() != routine {
            self.routine = routine.map(str::to_owned);
            cx.notify();
        }
    }

    /// The field of the words of question `n` (from 0): "Something else…", or the whole answer
    /// of a question with no options.
    pub fn field(&self, n: usize) -> &Entity<TextareaState> {
        &self.fields[n]
    }

    /// How tall its body is drawn, for the card that takes its place; none before it is.
    pub fn body(&self) -> Option<Pixels> {
        self.growth.drawn()
    }

    /// It comes in the place of a card whose body was `from` tall: it goes to its own height
    /// from there.
    pub fn take_place(&mut self, from: Pixels, cx: &App) {
        self.growth.change_from(from, cx);
    }

    /// Question `n` comes in the place of the one shown.
    fn turn_to(&mut self, n: usize, cx: &App) {
        self.current = n;
        self.growth.change(cx);
        self.sight.reset();
    }

    /// A page of the session opened again on the dock: the answers go through it.
    pub fn attach(&mut self, page: WeakEntity<SessionPage>) {
        self.page = page;
    }

    /// It asks more than one question: it has steps.
    pub fn several(&self) -> bool {
        self.questions.len() > 1
    }

    /// What its elements' ids start with: the ask's number, which a page read again or earlier
    /// events loaded do not move.
    fn prefix(&self) -> String {
        format!("ask-{}", self.seq)
    }

    /// What its header says on the right: when it was asked, and on which machine when the window
    /// shows another.
    pub fn meta(&self, cx: &App) -> SharedString {
        match crate::machines::shown_on(cx) {
            // A question of a session on another machine says which.
            Some(there) => SharedString::from(format!("{} · {there}", self.when)),
            None => self.when.clone(),
        }
    }

    /// The ask's number in the history.
    pub fn seq(&self) -> u64 {
        self.seq
    }

    /// The question shown, from 0.
    pub fn current(&self) -> usize {
        self.current
    }

    /// Shows question `n` (from 0): it slides in from the side of the move.
    pub fn go(&mut self, n: usize, cx: &mut Context<Self>) {
        let n = n.min(self.questions.len().saturating_sub(1));
        if self.current != n {
            self.turn_to(n, cx);
            cx.notify();
        }
    }

    /// [`go`](Self::go) from an element of the card or its steps: what has the focus in the
    /// question left does not keep it, the card takes it.
    fn step_to(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (at, within) = (self.current, self.focus.contains_focused(window, cx));
        self.go(n, cx);
        if within && self.current != at {
            window.focus(&self.focus, cx);
        }
    }

    /// Whether one of its fields has the focus: the keys are the field's then.
    fn is_typing(&self, window: &Window, cx: &App) -> bool {
        let mut fields = self.fields.iter().chain(&self.notes);
        fields.any(|field| field.read(cx).focus_handle(cx).is_focused(window))
    }

    /// Whether the card is folded to its header.
    pub fn is_folded(&self) -> bool {
        self.folded
    }

    /// The card is made again for a question of `asker` that waits, folded or not as the user left
    /// it.
    pub fn restore(&mut self, asker: String, folded: bool) {
        self.asker = asker;
        self.folded = folded;
    }

    /// The window keeps the fold as it is now. Asked once this update is over: the page or the
    /// shell may be the one updating.
    fn keep_fold(&self, cx: &mut App) {
        let (page, asker) = (self.page.clone(), self.asker.clone());
        let (seq, folded) = (self.seq, self.folded);
        cx.defer(move |cx| {
            if let Some(page) = page.upgrade() {
                page.read(cx)
                    .shell()
                    .update(cx, |shell, _| shell.set_ask_folded(&asker, seq, folded))
                    .ok();
            }
        });
    }

    /// Folds the card to its header, or unfolds it: what was chosen and written stays.
    pub fn fold(&mut self, folded: bool, cx: &mut Context<Self>) {
        if self.folded != folded {
            self.folded = folded;
            self.keep_fold(cx);
            cx.notify();
        }
    }

    /// Brings the focus to the card, which lights its ring once: a folded card unfolds, the user
    /// asked for what it holds.
    pub fn summon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fold(false, cx);
        window.focus(&self.focus, cx);
        self.pulsing = true;
        self._pulse = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(gpui_design_system::motion::PANEL + Duration::from_millis(120))
                .await;
            this.update(cx, |this, cx| {
                this.pulsing = false;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Its ring is lit: the line in the conversation asked for it.
    pub fn pulsing(&self) -> bool {
        self.pulsing
    }

    /// Whether the card itself holds the focus (what takes `Ctrl+Enter` when no field has it).
    pub fn has_focus(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// The field of the note that goes with the choice of question `n`.
    pub fn note(&self, n: usize) -> &Entity<TextareaState> {
        &self.notes[n]
    }

    /// Picks the option `label` of question `n`, or lets it go: a question of one choice keeps
    /// the last one picked, "Something else…" included.
    pub fn choose(&mut self, n: usize, label: &str, cx: &mut Context<Self>) {
        let multiple = self.questions[n].multiple;
        let chosen = &mut self.chosen[n];
        match chosen.iter().position(|c| c == label) {
            Some(at) => {
                chosen.remove(at);
            }
            None if multiple => chosen.push(label.to_owned()),
            None => {
                *chosen = vec![label.to_owned()];
                self.other[n] = false;
            }
        }
        // In the order the agent gave them.
        let order: Vec<&str> = self.questions[n]
            .options
            .iter()
            .map(|o| o.label.as_str())
            .collect();
        chosen.sort_by_key(|c| order.iter().position(|o| o == c));
        // One choice is the whole answer: the next question waiting for one comes.
        if !multiple && !self.chosen[n].is_empty() {
            let len = self.questions.len();
            let next = (n + 1..len).chain(0..n).find(|&m| !self.is_answered(m, cx));
            if let Some(next) = next {
                self.turn_to(next, cx);
            }
        }
        cx.notify();
    }

    /// Picks "Something else…" of question `n`, or lets it go: in a question of one choice it
    /// takes the place of the option chosen.
    pub fn choose_other(&mut self, n: usize, cx: &mut Context<Self>) {
        self.other[n] = !self.other[n];
        if self.other[n] && !self.questions[n].multiple {
            self.chosen[n].clear();
        }
        cx.notify();
    }

    /// Whether the words of question `n` are asked: "Something else…" is picked, or there is
    /// nothing else to pick.
    fn words_open(&self, n: usize) -> bool {
        self.questions[n].options.is_empty() || self.other[n]
    }

    /// Whether the note of question `n` is open: it may have one, and the button was clicked.
    fn note_open(&self, n: usize) -> bool {
        self.can_note(n) && self.noting[n]
    }

    /// Whether question `n` may have a note, before its choice too: it has options, and the
    /// words of "Something else…" are not asked. A choice moves on to the next question, so a
    /// note may come first.
    fn can_note(&self, n: usize) -> bool {
        !self.questions[n].options.is_empty() && !self.other[n]
    }

    /// The answers as the card holds them, one per question: the choices, and the words that
    /// were asked ("Something else…") or the note that was opened.
    pub fn answers(&self, cx: &App) -> Vec<Answer> {
        (0..self.questions.len())
            .map(|n| {
                let words =
                    |field: &Entity<TextareaState>| field.read(cx).value().trim().to_owned();
                let text = if self.words_open(n) {
                    words(&self.fields[n])
                } else if self.note_open(n) {
                    words(&self.notes[n])
                } else {
                    String::new()
                };
                Answer {
                    choices: self.chosen[n].clone(),
                    text,
                }
            })
            .collect()
    }

    /// How many questions have a choice or words: "Something else…" always needs its words, with
    /// another choice beside it or not.
    pub fn answered_count(&self, cx: &App) -> usize {
        (0..self.questions.len())
            .filter(|&n| self.is_answered(n, cx))
            .count()
    }

    /// Whether question `n` has a choice or words: a note alone is no answer.
    fn is_answered(&self, n: usize, cx: &App) -> bool {
        let answer = &self.answers(cx)[n];
        if self.words_open(n) {
            !answer.text.is_empty()
        } else {
            !answer.choices.is_empty()
        }
    }

    /// Every question has a choice or words.
    pub fn is_ready(&self, cx: &App) -> bool {
        self.answered_count(cx) == self.questions.len()
    }

    /// Whether the answer went. The window's memory says it, and so does the ask's history once the
    /// answers were kept with it: the card leaves the dock then.
    pub fn is_sent(&self, cx: &App) -> bool {
        self.answered
            || cx
                .try_global::<SentAnswers>()
                .is_some_and(|sent| sent.0.contains_key(&(self.session.clone(), self.seq)))
    }

    /// The answers the ask's history holds, given from this card or from anywhere: they are what it
    /// shows if it comes back. Without them, once they were there, or once the answer sent from
    /// here was `taken_back`, it asks again.
    pub fn set_given(
        &mut self,
        given: Option<&[Answer]>,
        taken_back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match given {
            Some(answers) => {
                self.answered = true;
                if self.given.as_deref() != Some(answers) {
                    self.given = Some(answers.to_vec());
                    if !flottille_core::question::closed(answers) && !self.says(answers, cx) {
                        self.fill(answers, window, cx);
                    }
                }
            }
            None if self.answered || taken_back => {
                self.answered = false;
                self.given = None;
                self.sending = false;
                // Its answer forgot its fold.
                self.folded = false;
                let sent = &mut cx.default_global::<SentAnswers>().0;
                sent.remove(&(self.session.clone(), self.seq));
                cx.notify();
            }
            None => {}
        }
    }

    /// Whether what is chosen and written in the card is `answers`, as the history keeps them: a
    /// secret is masked there, and stays whole here.
    fn says(&self, answers: &[Answer], cx: &App) -> bool {
        let here = self.answers(cx);
        here.len() == answers.len()
            && here.iter().zip(answers).all(|(here, kept)| {
                here.choices == kept.choices
                    && (here.text == kept.text
                        || !here.text.is_empty()
                            && kept.text.contains(flottille_core::secrets::MASK))
            })
    }

    /// Chooses and writes what `answers` say, and nothing else.
    fn fill(&mut self, answers: &[Answer], window: &mut Window, cx: &mut Context<Self>) {
        for (n, answer) in answers.iter().enumerate().take(self.questions.len()) {
            // Words beside a choice are its note, but where several may be picked they may be
            // "Something else…" too: they come back as the note, whole.
            let (words, note) = match answer.choices.is_empty() {
                true => (answer.text.clone(), String::new()),
                false => (String::new(), answer.text.clone()),
            };
            self.chosen[n].clone_from(&answer.choices);
            self.other[n] = !words.is_empty() && !self.questions[n].options.is_empty();
            self.noting[n] = !note.is_empty();
            for (field, text) in [(&self.fields[n], words), (&self.notes[n], note)] {
                field.update(cx, |field, cx| field.set_value(text, window, cx));
            }
        }
    }

    /// Closes the ask with no answer, from its cross: the agent is told so, as the answer of each
    /// question.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.sending || self.off || self.is_sent(cx) {
            return;
        }
        self.sending = true;
        let answer = Answer {
            text: flottille_core::question::CLOSED.to_owned(),
            ..Answer::default()
        };
        let (seq, answers) = (self.seq, vec![answer; self.questions.len()]);
        self.page
            .update(cx, |page, cx| page.answer_question(seq, answers, cx))
            .ok();
        cx.notify();
    }

    /// Sends the answers to the root, once every question has one.
    pub fn send(&mut self, cx: &mut Context<Self>) {
        if !self.is_ready(cx) || self.sending || self.off || self.is_sent(cx) {
            return;
        }
        self.sending = true;
        let (seq, answers) = (self.seq, self.answers(cx));
        self.page
            .update(cx, |page, cx| page.answer_question(seq, answers, cx))
            .ok();
        cx.notify();
    }

    /// The question `Ctrl+Enter` goes to: the next one still unanswered after the one shown, back
    /// to the first; none once every question is answered, or when the one shown is the last.
    fn next_unanswered(&self, cx: &App) -> Option<usize> {
        let (n, len) = (self.current, self.questions.len());
        (n + 1..len).chain(0..n).find(|&m| !self.is_answered(m, cx))
    }

    /// `Ctrl+Enter`: the next question still unanswered, as Next does, then the answers, once
    /// every question has one.
    pub fn advance(&mut self, cx: &mut Context<Self>) {
        match self.next_unanswered(cx) {
            Some(next) => self.go(next, cx),
            None => self.send(cx),
        }
    }

    /// [`advance`](Self::advance), the card taking the focus from what gives way with its question
    /// or its answers.
    fn advance_from_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.current;
        self.advance(cx);
        if self.sending || self.current != at {
            window.focus(&self.focus, cx);
        }
    }

    /// What the daemon answered to the answers sent.
    pub fn answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        self.sending = false;
        if let Some(why) = refused {
            toast(Toast::failure("The answer was not sent").detail(why), cx);
        }
        cx.notify();
    }

    fn block(&self, n: usize, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let prefix = self.prefix();
        let id = |part: String| ElementId::Name(format!("{prefix}-{part}").into());
        let question = &self.questions[n];
        let card = cx.entity().downgrade();
        let rows = question.options.iter().enumerate().map(|(j, option)| {
            let label = option.label.clone();
            let mut row = ChoiceRow::new(id(format!("question-{n}-option-{j}")), label.clone())
                .chosen(self.chosen[n].contains(&label))
                .on_click({
                    let card = card.clone();
                    move |window, cx| {
                        card.update(cx, |card, cx| {
                            card.choose(n, &label, cx);
                            // Picked from the keyboard, the row keeps the focus while it is there.
                            if card.current != n || !window.last_input_was_keyboard() {
                                window.focus(&card.focus, cx);
                            }
                        })
                        .ok();
                    }
                });
            if question.multiple {
                row = row.square();
            }
            match &option.description {
                Some(description) => self.sight.keep(row.description(description.clone())),
                None => self.sight.keep(row),
            }
        });
        // A field with its words, for a reader of the screen: gpui-kit's own says nothing.
        let mut told = |part: &str, label: &'static str, field: &Entity<TextareaState>| {
            let element = div().id(id(format!("{part}-{n}-input")));
            text_input(element, field, label, window, cx).child(field.clone())
        };
        let other_field = told("other", "Your answer", &self.fields[n]);
        let answer_field = told("answer", "Your answer", &self.fields[n]);
        let note_field = told("note", "Note with your choice", &self.notes[n]);
        // The words of "Something else…" are its field, in its row: the row's words are its label,
        // so the field is named for readers of the screen only.
        let inline = {
            let frame = div()
                .id(id(format!("answer-{n}-frame")))
                .noted("Your answer")
                .px(space::MD)
                .py(space::XS)
                .rounded(radius::CONTROL)
                .bg(p.field)
                .border_1()
                .border_color(p.field_line)
                .text_interface()
                .child(other_field)
                .test_support();
            gpui_design_system::growing(id(format!("answer-{n}-height")), frame)
        };
        let other = (!question.options.is_empty()).then(|| {
            let mut row = ChoiceRow::new(id(format!("question-{n}-other")), "Something else…")
                .faint()
                .chosen(self.other[n])
                .field("Something else:", inline)
                .field_inset(px(5.))
                .on_click({
                    let card = card.clone();
                    move |window, cx| {
                        card.update(cx, |card, cx| {
                            card.choose_other(n, cx);
                            // The words are asked at once; without them, `Ctrl+Enter` still sends.
                            if card.other[n] {
                                window.focus(&card.fields[n].read(cx).focus_handle(cx), cx);
                            } else if !window.last_input_was_keyboard() {
                                window.focus(&card.focus, cx);
                            }
                        })
                        .ok();
                    }
                });
            if question.multiple {
                row = row.square();
            }
            self.sight.keep_field(row, &self.fields[n])
        });
        let field = |part: &str, label: &'static str, field: Stateful<Div>, state| {
            let frame = div()
                .id(id(format!("{part}-{n}-frame")))
                .px(space::MD)
                .py(space::XS)
                .rounded(radius::CONTROL)
                .bg(p.field)
                .border_1()
                .border_color(p.field_line)
                .text_interface()
                .child(field)
                .test_support();
            let field = div().ml(space::XXL).child(Field::new(
                id(format!("{part}-{n}-field")),
                label,
                gpui_design_system::growing(id(format!("{part}-{n}-height")), frame),
            ));
            self.sight.keep_field(field, state)
        };
        let several = question.multiple.then(|| {
            div()
                .id(id(format!("question-{n}-several")))
                .reads("several")
                .flex_none()
                .ml_auto()
                .whitespace_nowrap()
                .text_detail()
                .text_color(p.faint)
                .child("several")
                .test_support()
        });
        let top = div()
            .flex()
            .items_start()
            .gap(space::SM)
            .child(
                div()
                    .flex_none()
                    .w(space::XL)
                    .mono_code()
                    .text_color(p.faint)
                    .child(format!("{}", n + 1)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_interface()
                    .medium()
                    .child(self.texts[n].view(id(format!("question-{n}-text")))),
            )
            .children(several);
        let options = div()
            .id(id(format!("question-{n}-options")))
            .ml(space::XXL)
            .flex()
            .flex_col()
            .gap(space::XS)
            .children(rows)
            .children(other)
            .test_support();
        let inputs = stack(space::SM)
            .when(!question.options.is_empty(), |d| {
                d.child(spaced(space::SM, options))
            })
            .child(
                presence(
                    id(format!("question-{n}-words")),
                    question.options.is_empty(),
                    field("answer", "Your answer", answer_field, &self.fields[n]),
                )
                .space(space::SM),
            )
            .child(
                presence(
                    id(format!("note-{n}-open")),
                    self.note_open(n),
                    field("note", "Note with your choice", note_field, &self.notes[n]),
                )
                .space(space::SM),
            )
            .child(
                presence(
                    id(format!("note-{n}-ask")),
                    self.can_note(n) && !self.noting[n],
                    self.sight.keep(
                        div()
                            .ml(space::XXL)
                            .flex()
                            // A press does not take the focus: the scroll would bring the button
                            // into sight from under the pointer.
                            .capture_any_mouse_down(|_, window, _| window.prevent_default())
                            .child(
                                Button::quiet(id(format!("note-{n}-add")), "+ Add a note")
                                    .track_focus(&self.note_focus)
                                    .on_click({
                                        let card = card.clone();
                                        move |_, window, cx| {
                                            card.update(cx, |card, cx| {
                                                card.noting[n] = true;
                                                // Its words are asked at once, as those of
                                                // "Something else…".
                                                let note = card.notes[n].read(cx).focus_handle(cx);
                                                window.focus(&note, cx);
                                                cx.notify();
                                            })
                                            .ok();
                                        }
                                    }),
                            ),
                    ),
                )
                .space(space::SM),
            );
        div()
            .id(id(format!("question-{n}")))
            .flex_none()
            .role(Role::Group)
            .aria_label(SharedString::from(question.question.clone()))
            .px(space::LG)
            .py(space::MD)
            .flex()
            .flex_col()
            .child(top)
            .child(div().pt(space::SM).child(inputs))
            .test_support()
    }

    /// The control in the header that folds the card to it and unfolds it: a chevron that turns,
    /// its hover and press faded, its tooltip saying what a click does.
    fn fold_control(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let id = ElementId::Name(format!("{}-question-fold", self.prefix()).into());
        let tip = match self.folded {
            true => "Unfold the question",
            false => "Fold the question",
        };
        let turned = turning(
            ElementId::Name(format!("{}-question-fold-chevron", self.prefix()).into()),
            !self.folded,
            window,
            cx,
        );
        let button = div()
            .id(id.clone())
            .aria_label(tip)
            .aria_expanded(!self.folded)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(radius::CONTROL)
            .cursor_pointer()
            .presses(cx.listener(|this, _, _, cx| {
                // The header around it folds on a click too.
                cx.stop_propagation();
                this.fold(!this.folded, cx);
            }));
        let button = pressable(button, move |d, hover, press| {
            // An icon draws in its own ink and inherits none: without it, nothing is drawn.
            d.bg(p.hover.opacity((hover + press * 0.5).min(1.))).child(
                icon(Icon::Chevron)
                    .size(px(15.))
                    .text_color(gpui_design_system::color::mix(p.mute, p.text, hover))
                    .with_transformation(Transformation::rotate(radians(-FRAC_PI_2 * turned))),
            )
        });
        let frame = div()
            .id(ElementId::Name(
                format!("{}-question-fold-tip", self.prefix()).into(),
            ))
            .flex_none()
            .child(button);
        // The button is taller than the header's line: it overflows into the header's padding,
        // so that the card is as tall as it was before it could fold.
        div()
            .flex_none()
            .h(px(20.))
            .flex()
            .items_center()
            .child(tipped(frame, tip, 28., window, cx))
    }

    /// The cross before the fold: it closes the question with no answer, until one was sent.
    fn close_control(&self, sent: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let id = ElementId::Name(format!("{}-question-close", self.prefix()).into());
        // As tall as the header's line, as the fold beside it.
        div().flex_none().h(px(20.)).flex().items_center().child(
            Button::icon(id, Icon::Close, "Close without an answer")
                .disabled(sent || self.sending || self.off)
                .on_click(cx.listener(|this, _, _, cx| {
                    // The header around it folds on a click.
                    cx.stop_propagation();
                    this.close(cx);
                })),
        )
    }

    /// "n of m answered", faint: it fades back in when the count changes.
    fn count(&self, cx: &App) -> impl IntoElement {
        let p = palette(cx);
        let id = ElementId::Name(format!("{}-question-count", self.prefix()).into());
        let said = format!(
            "{} of {} answered",
            self.answered_count(cx),
            self.questions.len()
        );
        let fade = ElementId::Name(format!("{}-question-count-fade", self.prefix()).into());
        changing(fade, said, move |text| {
            div()
                .id(id)
                .reads(text.clone())
                .flex_none()
                .whitespace_nowrap()
                .text_detail()
                .text_color(p.faint)
                .child(text)
                .test_support()
                .into_any_element()
        })
    }
}

impl QuestionCard {
    /// The card, made once the dock knows the room it has.
    pub fn sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Fitted {
        let p = palette(cx);
        let prefix = self.prefix();
        let id = |part: &str| ElementId::Name(format!("{prefix}-{part}").into());
        let sent = self.is_sent(cx);
        let ready = self.is_ready(cx);
        let narrow = window.viewport_size().width < px(crate::shell::NARROW);
        let trailing = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(space::SM)
            .child(self.count(cx))
            // A narrow header has no room for the time beside its two controls.
            .children((!narrow).then(|| {
                div()
                    .id(id("question-when"))
                    .flex_none()
                    .whitespace_nowrap()
                    .mono_small()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(p.faint)
                    .child(self.meta(cx))
                    .test_support()
            }))
            .child(self.close_control(sent, cx))
            .child(self.fold_control(window, cx))
            .into_any_element();
        // The time is the header's, before the fold that ends it; a click on what is left of the
        // header folds the card as the control does.
        let header = div()
            .id(id("question-head"))
            .w_full()
            .rounded(radius::CONTROL)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.fold(!this.folded, cx)))
            .child(head(
                &prefix,
                "question",
                &self.title,
                "asks you",
                (p.wait_ink(), p.wait_bg),
                Some(trailing),
            ));
        let header = hoverable(header, move |d, hover| d.bg(p.hover.opacity(hover * 0.5)));
        let line = || div().flex_none().h(look().border).bg(p.line);
        let header = div()
            .w_full()
            .pl(space::LG)
            .pr(space::MD)
            .py(space::MD)
            .text_interface()
            .medium()
            .title_text()
            .child(header)
            .children(self.routine.as_deref().map(|routine| {
                let said = flottille_protocol::words::for_routine(routine);
                div()
                    .id(id("question-routine"))
                    .reads(SharedString::from(said.clone()))
                    .pt(space::XS)
                    .text_small()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(p.mute)
                    .child(SharedString::from(said))
                    .test_support()
            }));
        let current = self.current;
        let question = self.block(current, window, cx).into_any_element();
        let (area, page) = (id(&format!("question-{current}-area")), id("question-page"));
        let (scroll, above) = (self.sight.scroll.clone(), line());
        let questions = move |most: Pixels| {
            let area = ScrollArea::new(area, &scroll, most - look().border)
                .fading(p.card)
                .child(question);
            div()
                .w_full()
                .flex()
                .flex_col()
                .child(above)
                .child(sliding(page, current, area))
                .into_any_element()
        };
        let why = if ready {
            "Sent to the agent as one message."
        } else {
            "Answer each question to send."
        };
        let why = changing(id("answer-why-fade"), why, {
            let id = id("answer-why");
            move |text| {
                div()
                    .id(id)
                    .reads(text.clone())
                    .text_detail()
                    .text_color(p.faint)
                    .child(text)
                    .test_support()
                    .into_any_element()
            }
        });
        // What `Ctrl+Enter` does now: Next while another question waits, then Answer.
        let does = match self.next_unanswered(cx) {
            Some(_) => "Next",
            None => "Answer",
        };
        let does = changing(id("answer-keys-does-fade"), does, {
            let id = id("answer-keys-does");
            move |text| {
                div()
                    .id(id)
                    .reads(text.clone())
                    .text_detail()
                    .text_color(p.faint)
                    .child(text)
                    .test_support()
                    .into_any_element()
            }
        });
        let unsendable = !ready || sent || self.sending || self.off;
        let send = div()
            .flex()
            .items_center()
            .gap(space::MD)
            .child(div().flex_1().min_w_0().child(why))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(space::SM)
                    .child(
                        div()
                            .id(id("answer-keys"))
                            .noted("Ctrl+Enter")
                            .mono_small()
                            .text_color(p.faint)
                            .child("Ctrl+Enter")
                            .test_support(),
                    )
                    .child(does),
            )
            .child(
                Button::primary(id("answer-send"), "Answer")
                    .disabled(unsendable)
                    .when(!unsendable, |button| button.track_focus(&self.send_focus))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.send(cx);
                        // The button is no stop once the answers left.
                        window.focus(&this.focus, cx);
                    })),
            );
        let footer = div()
            .id(id("answer-footer"))
            .px(space::LG)
            .py(space::MD)
            .child(send)
            .test_support();
        let footer = div().w_full().flex().flex_col().child(line()).child(footer);
        let open = fade(
            id("question-open"),
            !self.folded,
            gpui_design_system::motion::PANEL,
            window,
            cx,
        );
        // Folded, and the fold over, nothing of the questions is drawn.
        let shows = open > 0. || !self.folded;
        // Folded, the footer stays once every question is answered: Answer is one click away.
        let keeps_footer = ready;
        let (growth, sight) = (self.growth.clone(), self.sight.clone());
        let ring = fade(id("question-pulse"), self.pulsing, PULSE, window, cx);
        let card = div()
            .id(id("question-text"))
            .relative()
            .track_focus(&self.focus)
            .on_scroll(cx.listener(Self::wheel))
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, _| {
                this.pressed |= event.button == MouseButton::Left;
            }))
            .capture_any_mouse_up(cx.listener(|this, _, _, _| this.pressed = false))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.pressed = false),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let keys = &event.keystroke;
                // A field takes its own `Ctrl+Enter` (its `PressEnter`), so that a press moves on
                // once, and in it the arrows move the caret: the card's keys are those pressed on
                // the card itself, on a row or on a button.
                if this.is_typing(window, cx) {
                    return;
                }
                if keys.key == "enter" && keys.modifiers.secondary(cx) {
                    cx.stop_propagation();
                    this.advance_from_here(window, cx);
                }
                if !keys.modifiers.modified() {
                    match keys.key.as_str() {
                        "left" => this.step_to(this.current.saturating_sub(1), window, cx),
                        "right" => this.step_to(this.current + 1, window, cx),
                        _ => {}
                    }
                }
            }));
        Box::new(move |room| {
            let border = look().border * 2.;
            let sheet = Sheet {
                header: header.into_any_element(),
                questions: shows.then(|| Box::new(questions) as Capped),
                footer: footer.into_any_element(),
                room: Room {
                    width: room.width - border,
                    ..room.less(border)
                },
                open,
                keeps_footer,
                growth,
                sight,
            };
            card.child(Card::new().child(sheet))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(radius::CARD)
                        .border_2()
                        .border_color(p.ring_ink().opacity(ring)),
                )
                .test_support()
                .into_any_element()
        })
    }

    /// The wheel over the card scrolls its questions, from its header and its footer too, and the
    /// conversation behind only once they cannot go that way.
    fn wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let by = event.delta.pixel_delta(window.line_height()).y;
        // A selection that reaches an edge turns the wheel by itself: that is no wish to see what
        // is behind.
        if by == px(0.) || self.pressed {
            return;
        }
        let inside = self.sight.scroll.bounds().contains(&event.position);
        if self.folded || !self.sight.wheel(by, inside) {
            self.page
                .update(cx, |page, cx| {
                    page.conversation()
                        .update(cx, |conversation, cx| conversation.scroll_by(-by, cx))
                })
                .ok();
        }
        cx.notify();
    }
}

impl gpui_kit::Focusable for QuestionCard {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// How long the ring of a card asked for from the conversation takes to light and to fade.
const PULSE: Duration = gpui_design_system::motion::PANEL;

impl QuestionCard {
    /// Its steps, which the dock draws above the part that scrolls: Previous, `2 of 4` and a
    /// dot per question, Next.
    pub fn steps(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let prefix = self.prefix();
        let id = |part: &str| ElementId::Name(format!("{prefix}-{part}").into());
        let (current, len) = (self.current, self.questions.len());
        let mut dots = Dots::new(id("question-dots"), "Questions").current(current);
        for n in 0..len {
            dots = dots.dot(self.is_answered(n, cx));
        }
        let step = changing(
            id("question-step-fade"),
            format!("{} of {len}", current + 1),
            {
                let id = id("question-step");
                move |text| {
                    div()
                        .id(id)
                        .reads(text.clone())
                        .flex_none()
                        .whitespace_nowrap()
                        .mono_small()
                        .text_color(p.faint)
                        .child(text)
                        .test_support()
                        .into_any_element()
                }
            },
        );
        div()
            .px(space::LG)
            .py(space::SM)
            .flex()
            .items_center()
            .gap(space::MD)
            .child(
                Button::quiet(id("question-previous"), "Previous")
                    .disabled(current == 0)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.step_to(this.current.saturating_sub(1), window, cx)
                    })),
            )
            .child(div().flex_1())
            .child(step)
            .child(dots)
            .child(div().flex_1())
            .child(
                Button::quiet(id("question-next"), "Next")
                    .disabled(current + 1 >= len)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.step_to(this.current + 1, window, cx)
                    })),
            )
            .into_any_element()
    }
}

/// The header of a card of an ask: the session's title, a tag saying what the card is, what it
/// counts, if anything. `part` names its title (`<part>-title`) and its tag (`<part>-tag`).
fn head(
    prefix: &str,
    part: &str,
    title: &str,
    tag: &'static str,
    (ink, fill): (Hsla, Hsla),
    count: Option<AnyElement>,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(space::SM)
        .w_full()
        .child(div().flex_1().min_w_0().child(heading(
            prefix,
            &format!("{part}-title"),
            quoted_title(title),
        )))
        .child(
            div()
                .id(ElementId::Name(format!("{prefix}-{part}-tag").into()))
                .reads(tag)
                .flex_none()
                .px(space::SM)
                .rounded_full()
                .bg(fill)
                .text_color(ink)
                .text_small()
                .medium()
                .child(tag)
                .test_support(),
        )
        .children(count)
}

/// What a card of a led session's question says under its title: who answers it, and that the
/// user may too.
pub const ASKED_NOTE: &str = "Its parent answers at the end of its turn; you can answer here too.";

/// A card's title, named for who reads it; `prefix` starts its id (`row-<at>`, `ask-<seq>`).
pub(crate) fn heading(prefix: &str, part: &str, said: String) -> impl IntoElement {
    let said = SharedString::from(said);
    div()
        .id(ElementId::Name(format!("{prefix}-{part}").into()))
        .reads(said.clone())
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(said)
        .test_support()
}

/// The card of an ask the user answered, folded to its answers: each question on one line, what
/// the user chose under it, the note under that. `unread` says that the agent ended before it read
/// them. `prefix` starts the ids of its elements.
pub fn answered_card(
    prefix: &str,
    title: &str,
    when: SharedString,
    (questions, answers): (&[Question], &[Answer]),
    unread: bool,
    window: &mut Window,
    cx: &mut App,
) -> Card {
    let p = palette(cx);
    let id = |part: String| ElementId::Name(format!("{prefix}-{part}").into());
    let off = fade(id("answered-unread".into()), unread, PANEL, window, cx);
    let ink = mix(p.ok, p.mute, off);
    let mut card = Card::new()
        .title(head(
            prefix,
            "answered",
            title,
            if unread { "not read" } else { "answered" },
            (ink, mix(p.ok_bg, p.card2, off)),
            None,
        ))
        .meta(when);
    for (n, (q, a)) in questions.iter().zip(answers).enumerate() {
        let asked = q.question.lines().next().unwrap_or_default().to_owned();
        let mut said: Vec<String> = Vec::new();
        if !a.choices.is_empty() {
            said.push(a.choices.join(", "));
        }
        if !a.text.is_empty() {
            said.push(a.text.clone());
        }
        let said = said.join("\n");
        // What was chosen is the answer; the words under a choice are its note, and words
        // alone are the answer.
        let (headline, note) = match a.choices.is_empty() {
            true => (a.text.clone(), String::new()),
            false => (a.choices.join(", "), a.text.clone()),
        };
        let lines = |part: &str, text: &str, ink, weight| {
            div()
                .id(id(format!("answered-{n}-{part}")))
                .min_w_0()
                .flex()
                .flex_col()
                .text_interface()
                .font_weight(weight)
                .text_color(ink)
                .children(
                    text.lines()
                        .map(|line| div().child(line.to_owned()))
                        .collect::<Vec<_>>(),
                )
                .test_support()
        };
        card = card.block(
            Block::new().child(
                div()
                    .id(id(format!("answered-{n}")))
                    .px(space::LG)
                    .py(space::MD)
                    .flex()
                    .flex_col()
                    .gap(space::XS)
                    .child(tipped_when_cut(
                        div()
                            .id(id(format!("answered-{n}-question")))
                            .reads(SharedString::from(asked.clone()))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_interface()
                            .text_color(p.mute)
                            .child(SharedString::from(format!("{} · {asked}", n + 1))),
                        format!("{} · {asked}", n + 1),
                        window,
                        cx,
                    ))
                    .child(
                        div()
                            .id(id(format!("answered-{n}-answer")))
                            .reads(SharedString::from(said.clone()))
                            .flex()
                            .flex_col()
                            .gap(space::XS)
                            .child(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(space::SM)
                                    .child(
                                        div()
                                            .flex_none()
                                            .pt(space::XS)
                                            .child(icon(Icon::Check).size(px(13.)).text_color(ink)),
                                    )
                                    .child(
                                        lines("headline", &headline, p.text, FontWeight::MEDIUM)
                                            .flex_1(),
                                    ),
                            )
                            .when(!note.is_empty(), |d| {
                                d.child(div().ml(space::XL).child(lines(
                                    "note",
                                    &note,
                                    p.mute,
                                    FontWeight::NORMAL,
                                )))
                            })
                            .test_support(),
                    )
                    .test_support(),
            ),
        );
    }
    card
}

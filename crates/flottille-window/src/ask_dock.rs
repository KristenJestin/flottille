//! The dock of a session's asks (`docs/design.md` §10, the session's page): while an ask waits
//! for the user, its card stands above the composer, a little narrower than it, never scrolled
//! away with the conversation. Several waiting, the oldest shows, `1 of 2 asks` above it; the
//! next slides in once it is answered, and the dock folds away with the last.
//!
//! The asks are the root's, and the dock is the session's, not its page's (the shell keeps one
//! per session, as it keeps the composer): what the user chose and wrote stays while a
//! sub-agent's conversation is shown, and when the page is left and opened again.

use flottille_core::question::Question;
use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::{Button, changing, fade, palette, presence_of, sliding, space};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, SharedString,
    Styled as _, TestSupportExt as _, WeakEntity, Window, div, px,
};

use crate::a11y::Told as _;
use crate::design::Scale as _;
use crate::dock_layout::{Dock, Fitted, Room, Stage};
use crate::loading::SessionStarting;
use crate::question_card::QuestionCard;
use crate::session::{ConversationView, SessionPage};

/// An ask that waits, as the conversation holds it.
pub struct Waiting {
    /// Its row in the conversation.
    pub at: usize,
    pub seq: u64,
    pub questions: Vec<Question>,
    /// When it was asked, as the card says it.
    pub when: SharedString,
    /// The answers given from its card, which the agent has not taken yet: the card is out of the
    /// dock, kept as it was for when they are taken back.
    pub answers: Option<Vec<flottille_core::question::Answer>>,
    /// The answer this window sent was taken back: the ask waits for another.
    pub taken_back: bool,
    /// The routine a bot asks it for, by its name.
    pub routine: Option<String>,
}

/// What the page says about its asks, for the dock.
pub struct Asks {
    /// The asks that wait, oldest first; `None` while the page cannot say them (a sub-agent's
    /// conversation is shown, or the root's is not read yet).
    pub waiting: Option<Vec<Waiting>>,
    /// The numbers of the asks the daemon's tree says wait, once the tree is read.
    pub asking: Option<Vec<u64>>,
    pub session: String,
    /// The agent whose asks `waiting` holds, and those of them the user left folded.
    pub asker: String,
    pub folded: Vec<u64>,
    pub title: String,
    /// The conversation was read: what waits now waited when the page was opened.
    pub read: bool,
}

pub struct AskDock {
    page: WeakEntity<SessionPage>,
    /// The cards of the asks that wait, oldest first.
    cards: Vec<Entity<QuestionCard>>,
    /// The cards answered, whose answers the agent has not taken yet.
    given: Vec<Entity<QuestionCard>>,
    /// The ask whose answers the user takes back: its card has the focus once it is back.
    taken_back: Option<u64>,
    /// The card last shown, drawn while the dock folds away.
    last: Option<Entity<QuestionCard>>,
    /// A page was just opened on the dock: an ask that waited takes the focus once, as the
    /// sidebar's "needs you" leads here. One asked later never takes it from the composer.
    opening: bool,
    /// How far it is up from the composer.
    open: Motion,
    /// The room the page has for it, and the space it leaves on each side.
    room: Room,
    beside: Pixels,
    /// What waits changed since the page last said it.
    stale: bool,
    renders: usize,
}

impl Default for AskDock {
    fn default() -> Self {
        Self::new()
    }
}

impl AskDock {
    pub fn new() -> Self {
        Self {
            page: WeakEntity::new_invalid(),
            cards: Vec::new(),
            given: Vec::new(),
            taken_back: None,
            last: None,
            opening: true,
            open: Motion::settled(0.),
            room: Room::default(),
            beside: px(0.),
            stale: false,
            renders: 0,
        }
    }

    /// A page of the session opens on the dock: the cards answer through it, and an ask that
    /// waits takes the focus once more.
    pub fn attach(&mut self, page: WeakEntity<SessionPage>, cx: &mut Context<Self>) {
        self.page = page.clone();
        self.opening = true;
        for card in self.cards.iter().chain(&self.given) {
            card.update(cx, |card, _| card.attach(page.clone()));
        }
    }

    /// The card of the ask `seq`, while it waits, or while its answers do.
    pub fn card(&self, seq: u64, cx: &App) -> Option<&Entity<QuestionCard>> {
        let mut cards = self.cards.iter().chain(&self.given);
        cards.find(|card| card.read(cx).seq() == seq)
    }

    /// The user takes back the answers of the ask `seq`: its card has the focus once it is back.
    pub fn take_back(&mut self, seq: u64) {
        self.taken_back = Some(seq);
    }

    /// The card shown, the oldest ask that waits.
    pub fn shown(&self) -> Option<&Entity<QuestionCard>> {
        self.cards.first()
    }

    /// The cards of the asks that wait, oldest first.
    pub fn cards(&self) -> &[Entity<QuestionCard>] {
        &self.cards
    }

    /// Brings the focus to the card of `seq` and lights it: the line in the conversation asks
    /// for it.
    pub fn summon(&mut self, seq: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = self.card(seq, cx).cloned() {
            card.update(cx, |card, cx| card.summon(window, cx));
        }
    }

    /// Brings the cards up to what the page says waits, before the page is drawn: `beside` is the
    /// space the dock leaves on each side.
    pub fn sync(
        &mut self,
        asks: Asks,
        beside: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.beside = beside;
        self.stale = false;
        let before = self.cards.first().cloned();
        // The card shown held the focus as it left: the next one takes it, the user answers on.
        let held = before
            .as_ref()
            .is_some_and(|card| card.focus_handle(cx).contains_focused(window, cx));
        match asks.waiting {
            Some(waiting) => {
                let mut cards = Vec::with_capacity(waiting.len());
                let mut given = Vec::new();
                for waiting in &waiting {
                    let card = match self.card(waiting.seq, cx) {
                        Some(card) => card.clone(),
                        None => {
                            let (seq, questions) = (waiting.seq, waiting.questions.clone());
                            let (session, page) = (asks.session.clone(), self.page.clone());
                            let folded = asks.folded.contains(&seq);
                            let card = cx.new(|cx| {
                                let mut card =
                                    QuestionCard::new(seq, session, questions, page, window, cx);
                                card.restore(asks.asker.clone(), folded);
                                card
                            });
                            // The page draws the cards: what changes in one is drawn by it.
                            cx.observe(&card, |_, _, cx| cx.notify()).detach();
                            card
                        }
                    };
                    card.update(cx, |card, cx| {
                        card.set_given(waiting.answers.as_deref(), waiting.taken_back, window, cx);
                        card.set_header(&asks.title, waiting.when.clone(), cx);
                        card.set_routine(waiting.routine.as_deref(), cx);
                    });
                    match waiting.answers {
                        Some(_) => given.push(card),
                        None => cards.push(card),
                    }
                }
                self.cards = cards;
                self.given = given;
                if let Some(back) = self.taken_back
                    && let Some(card) = self.cards.iter().find(|card| card.read(cx).seq() == back)
                {
                    self.taken_back = None;
                    card.clone().update(cx, |card, cx| card.summon(window, cx));
                }
            }
            None => {
                if let Some(asking) = &asks.asking {
                    self.cards
                        .retain(|card| asking.contains(&card.read(cx).seq()));
                }
            }
        }
        match self.cards.first().cloned() {
            Some(first) => {
                let opening = self.opening && asks.read;
                if opening {
                    self.opening = false;
                }
                let moved_on = held && before.as_ref() != Some(&first);
                // One the user folded stays as they left it, and takes no focus.
                let summoned = opening && !first.read(cx).is_folded();
                if summoned || moved_on {
                    let card = first.clone();
                    cx.defer_in(window, move |this, window, cx| {
                        // The history is read after the page opens: a user who has begun to
                        // write meanwhile keeps the focus.
                        let typing = summoned
                            && this
                                .page
                                .read_with(cx, |page, cx| page.typing(window, cx))
                                .unwrap_or(false);
                        if typing {
                            return;
                        }
                        card.update(cx, |card, cx| match summoned {
                            true => card.summon(window, cx),
                            false => window.focus(&card.focus_handle(cx), cx),
                        });
                    });
                }
                // The card of the next ask takes the place of the one answered, from its height.
                if let Some(before) = before.filter(|before| *before != first)
                    && let Some(from) = before.read(cx).body()
                {
                    first.update(cx, |card, cx| card.take_place(from, cx));
                }
                self.last = Some(first);
            }
            None if asks.read => self.opening = false,
            None => {}
        }
        let to = if self.cards.is_empty() { 0. } else { 1. };
        if self.open.target() != to {
            let now = cx.background_executor().now();
            self.open.animate(to, PANEL, now, cx.reduce_motion());
        }
    }

    /// `1 of 2 asks`, above the steps.
    fn count(&self, cx: &App) -> AnyElement {
        let p = palette(cx);
        let count = (self.cards.len() > 1)
            .then(|| SharedString::from(format!("1 of {} asks", self.cards.len())));
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(presence_of("ask-dock-count-line", count, move |said| {
                div()
                    .id("ask-dock-count")
                    .pb(space::SM)
                    .text_detail()
                    .text_color(p.faint)
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            }))
            .into_any_element()
    }
}

impl AskDock {
    /// The steps of the card shown (Previous, `2 of 4` and its dots, Next), above the part that
    /// scrolls, so that they stay in sight, how far they are unfolded, and how much of their
    /// height is theirs whether the card is folded or not.
    fn steps(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<(AnyElement, f32, f32)> {
        let card = self.last.clone()?;
        let (seq, several, folded) = {
            let card = card.read(cx);
            (card.seq(), card.several(), card.is_folded())
        };
        let shown = several && !folded && !self.cards.is_empty();
        let open = fade("ask-dock-steps", shown, PANEL, window, cx);
        let left = fade("ask-dock-steps-left", several, PANEL, window, cx);
        // The steps move with their card's page: the next card's come in as it does.
        (shown || open > 0.).then(|| {
            let steps = card.update(cx, |card, cx| card.steps(cx));
            let steps = div().w_full().opacity(open).child(sliding(
                "ask-dock-steps-page",
                seq as usize,
                steps,
            ));
            (steps.into_any_element(), open, left)
        })
    }

    /// Whether a card shows, one on its way in or out included.
    fn is_open(&self, cx: &App) -> bool {
        let now = cx.background_executor().now();
        !self.cards.is_empty() || (self.last.is_some() && self.open.is_running(now))
    }

    /// The room the page has for it, as it was last laid out.
    pub fn room(&self) -> Room {
        self.room
    }

    pub fn set_room(&mut self, room: Room) {
        self.room = room;
    }

    /// What waits changed: the page says it again.
    pub fn ask_again(&mut self, cx: &mut Context<Self>) {
        self.stale = true;
        cx.notify();
    }

    /// Whether [`ask_again`](Self::ask_again) was called since the page said what waits.
    pub fn is_stale(&self) -> bool {
        self.stale
    }

    pub fn renders(&self) -> usize {
        self.renders
    }
}

impl Render for AskDock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        let now = cx.background_executor().now();
        if self.open.is_running(now) {
            window.request_animation_frame();
        }
        let open = self.open.value(now);
        let beside = self.beside;
        let frame = div()
            .id("ask-dock-frame")
            .w_full()
            .flex()
            .flex_col()
            .px(beside);
        let dock = self.last.clone().map(|shown| {
            let above = self.count(cx);
            let steps = self.steps(window, cx);
            let seq = shown.read(cx).seq();
            let sheet = shown.update(cx, |card, cx| card.sheet(window, cx));
            let card: Fitted = Box::new(move |room| {
                div()
                    .w_full()
                    .opacity(open)
                    .child(sliding("ask-dock-page", seq as usize, sheet(room)))
                    .into_any_element()
            });
            div()
                .id("ask-dock")
                .child(Dock {
                    above,
                    steps,
                    card: Some(card),
                    room: Room {
                        width: self.room.width - beside * 2.,
                        ..self.room
                    },
                    open,
                    apart: space::SM,
                })
                .test_support()
        });
        frame.children(dock).test_support()
    }
}

/// What stands between the page's header and its composer: the conversation, the lines under it
/// and the dock. It is a view of its own because the card is laid out before the conversation:
/// what draws the conversation again (a label that pulses, a reply that streams) has the view that
/// lays it out drawn again too, which is this one and not the whole page.
pub struct Talk {
    page: WeakEntity<SessionPage>,
    dock: Entity<AskDock>,
    says: Says,
}

/// What the page says of it.
#[derive(Clone, PartialEq)]
pub struct Says {
    pub conversation: Entity<ConversationView>,
    /// A session that starts shows over the conversation.
    pub starting: Option<Entity<SessionStarting>>,
    /// Why what is shown is behind, when it is.
    pub behind: Option<SharedString>,
    /// What of it could not be read.
    pub unread: Option<SharedString>,
    /// What a review waits for.
    pub checks: Option<SharedString>,
    pub narrow: bool,
}

impl Talk {
    pub fn new(page: WeakEntity<SessionPage>, dock: Entity<AskDock>, says: Says) -> Self {
        Self { page, dock, says }
    }

    pub fn says(&self) -> &Says {
        &self.says
    }

    pub fn set(&mut self, says: Says, cx: &mut Context<Self>) {
        self.says = says;
        cx.notify();
    }

    /// A line under the conversation, which folds away once there is nothing to say.
    fn line(
        &self,
        id: &'static str,
        said: Option<SharedString>,
        ink: Hsla,
    ) -> impl IntoElement + use<> {
        let beside = self.beside();
        presence_of(format!("{id}-line"), said, move |said| {
            div()
                .id(id)
                .flex_none()
                .w_full()
                .max_w(WIDEST)
                .mx_auto()
                .px(beside)
                .pb(space::SM)
                .text_detail()
                .text_color(ink)
                .reads(said.clone())
                // It changes while it stays: the new words fade in.
                .child(changing(format!("{id}-said"), said, |said| {
                    div().child(said).into_any_element()
                }))
                .test_support()
                .into_any_element()
        })
    }
}

impl Talk {
    /// What could not be read is said once, the rest of the page there, and is asked again from
    /// here (#2217).
    fn unread(&self, ink: Hsla) -> impl IntoElement + use<> {
        let page = self.page.clone();
        let beside = self.beside();
        presence_of(
            "session-unread-line",
            self.says.unread.clone(),
            move |said| {
                div()
                    .flex_none()
                    .w_full()
                    .max_w(WIDEST)
                    .mx_auto()
                    .px(beside)
                    .pb(space::SM)
                    .flex()
                    .items_center()
                    .gap(space::MD)
                    .text_detail()
                    .text_color(ink)
                    .child(
                        div()
                            .id("session-unread")
                            .flex_1()
                            .min_w_0()
                            .reads(said.clone())
                            .child(changing("session-unread-said", said, |said| {
                                div().child(said).into_any_element()
                            }))
                            .test_support(),
                    )
                    .child(Button::quiet("session-unread-again", "Try again").on_click(
                        move |_, _, cx| {
                            page.update(cx, |page, _| page.read_parts_again()).ok();
                        },
                    ))
                    .into_any_element()
            },
        )
    }

    /// The space on each side of a line, as the composer's.
    fn beside(&self) -> Pixels {
        if self.says.narrow {
            space::LG
        } else {
            space::XXL
        }
    }
}

/// The widest the dock and the lines get, as the composer.
const WIDEST: Pixels = px(780.);

impl Render for Talk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let page = self.page.clone();
        let conversation = SessionPage::over_conversation(
            page,
            div()
                .size_full()
                .relative()
                .child(self.says.conversation.clone()),
            self.says.starting.clone(),
        );
        let lines = div()
            .w_full()
            // A follow that cannot start again says so once, and the line folds away when it
            // follows again (#2143).
            .child(self.line("session-behind", self.says.behind.clone(), p.fail))
            .child(self.unread(p.fail))
            // A review says what it waits for under its steps, and the line folds away with it.
            .child(self.line("session-waiting-checks", self.says.checks.clone(), p.faint));
        // The conversation gives up its room to the dock first, down to what it keeps: past that
        // the questions of the card scroll.
        match self.dock.read(cx).is_open(cx) {
            true => Stage::new(conversation, lines, self.dock.clone(), WIDEST).into_any_element(),
            false => div()
                .size_full()
                .flex()
                .flex_col()
                .child(div().flex_1().min_h_0().child(conversation))
                .child(lines)
                .into_any_element(),
        }
    }
}

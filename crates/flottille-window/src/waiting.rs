//! The rail's "Waiting for you" section, pinned at the rail's bottom: each request that reached
//! the user is a compact card with Details, Deny and Allow, and so is each request of an agent for
//! a vault entry (`vault_ask.rs`), with Details, Dismiss and New entry. The conversation keeps one
//! neutral line per request, which lights its card here; an answered request leaves the rail and
//! its line says the outcome. The section folds away when nothing waits: it is where the page
//! says, once, that the user is needed.
//!
//! The text of a card is what the daemon gave (`says`, the class, the judge's reason, the reasons
//! it was held, who asked); the window only joins the reasons into sentences.
//!
//! A held launch that needs files the receiving machine lacks (its `needs`) lists them on its
//! card, one step each, then the approval: Allow makes each file a vault entry on the caller's
//! machine and shares it, one after the other, then allows the launch (`docs/remote.md`, "What
//! travels"). Each step's mark and word move as it goes; a step that fails says which file and why
//! and the launch stays held, Try again resuming at that step.

use crate::a11y::Told as _;
use crate::design::{Scale as _, radius};
use crate::state::{AgentState, StateIcon, Status};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use std::f32::consts::PI;

use flottille_protocol::deeds::CAN_BE_UNDONE;
use gpui_design_system::color::mix;
use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::toast::uncovered;
use gpui_design_system::{
    Button, Icon, Item, Listing, Palette, Placement, Type, changed, fade, hoverable, icon, palette,
    presence, presence_of, space, turning,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Task, TestSupportExt as _, Transformation, WeakEntity, Window, div, point, px, radians,
};

use crate::actions::Answer;
use crate::commands::spaced;
use crate::conversation::{VaultAsk, VaultProposal};
use crate::runs::{rail_fold, rail_section};
use crate::sentences::say;
use crate::session::{ApprovalCard, RequestKey, SessionPage};
use crate::steps::{StepRow, StepTone};

/// What waits for the user, as the section lists it: a request held for them, or an agent's
/// request for a vault entry with who asked it.
#[derive(Clone, Debug, PartialEq)]
enum Held {
    Request(ApprovalCard),
    Vault(RequestKey, VaultAsk, String),
}

/// How long a card the user was sent to stays lit.
const POINTED: Duration = Duration::from_millis(1600);

/// How long a card whose Allow made and shared its files shows its marks before it folds away.
const LINGER: Duration = Duration::from_millis(900);

/// What a held launch needs shared before it is allowed (its request's `needs`): files of the
/// caller's project `project` on the machine `from`, each made a vault entry there and shared with
/// the machine `to`, where the launch is held.
#[derive(Clone, Debug, PartialEq)]
pub struct Needs {
    pub from: String,
    pub to: String,
    pub project: String,
    pub files: Vec<NeededFile>,
}

/// A file a held launch needs, and the vault entry it is made into.
#[derive(Clone, Debug, PartialEq)]
pub struct NeededFile {
    pub path: String,
    pub entry: String,
}

impl Needs {
    /// The `needs` of a request's call, when it has some.
    pub fn of(needs: &serde_json::Value) -> Option<Needs> {
        let text = |value: &serde_json::Value| value.as_str().map(str::to_owned);
        let files: Vec<NeededFile> = needs["files"]
            .as_array()?
            .iter()
            .filter_map(|file| {
                Some(NeededFile {
                    path: text(&file["path"])?,
                    entry: text(&file["entry"])?,
                })
            })
            .collect();
        (!files.is_empty()).then_some(())?;
        Some(Needs {
            from: text(&needs["from"])?,
            to: text(&needs["to"])?,
            project: text(&needs["project"])?,
            files,
        })
    }
}

/// Where a step of an Allow that shares files is: a file's, or the approval's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Waiting,
    Making,
    Sharing,
    Shared,
    NotMade,
    NotShared,
    Allowing,
    Allowed,
    NotAllowed,
}

impl Step {
    /// The one word its row says.
    pub fn word(self) -> &'static str {
        match self {
            Step::Waiting => "Waiting",
            Step::Making => "Making…",
            Step::Sharing => "Sharing…",
            Step::Shared => "Shared",
            Step::NotMade => "Not made",
            Step::NotShared => "Not shared",
            Step::Allowing => "Allowing…",
            Step::Allowed => "Allowed",
            Step::NotAllowed => "Not allowed",
        }
    }

    fn failed(self) -> bool {
        matches!(self, Step::NotMade | Step::NotShared | Step::NotAllowed)
    }

    /// Its mark: the window's state mark, a quiet ring, the spinner, a check or a cross.
    fn state(self) -> AgentState {
        match self {
            Step::Waiting => AgentState::Idle,
            Step::Making | Step::Sharing | Step::Allowing => AgentState::Running,
            Step::Shared | Step::Allowed => AgentState::Completed,
            Step::NotMade | Step::NotShared | Step::NotAllowed => AgentState::Failed,
        }
    }

    fn tone(self) -> StepTone {
        match self.state() {
            AgentState::Running => StepTone::Now,
            AgentState::Completed => StepTone::Done,
            AgentState::Failed => StepTone::Failed,
            _ => StepTone::Todo,
        }
    }
}

/// The steps of a card that needs files: each file's, then the approval's, each with its mark.
struct Run {
    /// The needs these steps were made for: another list of files is another run.
    needs: Needs,
    /// Allow was clicked on these steps: what an earlier run's Allow still says is not theirs.
    started: bool,
    steps: Vec<Step>,
    marks: Vec<(Entity<Status>, Entity<StateIcon>)>,
}

impl Run {
    fn new(needs: &Needs, cx: &mut Context<Waiting>) -> Run {
        let files = needs.files.len();
        let marks = (0..=files)
            .map(|_| {
                let status = cx.new(|_| Status::new(AgentState::Idle));
                let icon = {
                    let status = status.clone();
                    cx.new(|cx| StateIcon::new(status, cx))
                };
                (status, icon)
            })
            .collect();
        Run {
            needs: needs.clone(),
            started: false,
            steps: vec![Step::Waiting; files + 1],
            marks,
        }
    }

    fn approval(&self) -> Step {
        self.steps[self.steps.len() - 1]
    }

    /// The step `at` (`None`: the approval) is now `step`; its mark follows.
    fn set(&mut self, at: Option<usize>, step: Step, cx: &mut Context<Waiting>) {
        let at = at.unwrap_or(self.steps.len() - 1).min(self.steps.len() - 1);
        self.steps[at] = step;
        self.marks[at]
            .0
            .update(cx, |status, cx| status.set(step.state(), cx));
    }

    fn failed(&self) -> bool {
        self.steps.iter().any(|step| step.failed())
    }
}

pub use flottille_protocol::words::sentences;

pub struct Waiting {
    page: WeakEntity<SessionPage>,
    /// The requests that wait, in the order they were asked.
    cards: Vec<ApprovalCard>,
    /// The requests for a vault entry that wait, each told by its machine and its number there,
    /// with who asked it, in the order they were asked, after the requests.
    asks: Vec<(RequestKey, VaultAsk, String)>,
    list: Listing<Held>,
    /// Answers sent and not yet taken.
    busy: HashSet<RequestKey>,
    /// What the daemon said when it refused an answer.
    errors: HashMap<RequestKey, SharedString>,
    /// The card the user was sent to from the conversation: lit for a moment.
    pointed: Option<RequestKey>,
    /// The cards whose details are unfolded.
    open: HashSet<RequestKey>,
    /// The requests for a vault entry whose details are unfolded.
    open_asks: HashSet<RequestKey>,
    /// The steps of the cards that need files, made with the card.
    runs: HashMap<RequestKey, Run>,
    /// The cards allowed with their files, which show their marks a moment before they fold away,
    /// each with what folds it.
    lingering: HashMap<RequestKey, Task<()>>,
    /// The boxes of a removal's teardown steps, or of a creation's setup steps, the user
    /// changed, by card: the card's own otherwise.
    teardown: HashMap<RequestKey, Vec<bool>>,
    /// The pulsing dot of a request to judge.
    dot: Entity<StateIcon>,
    scroll: ScrollHandle,
    /// The section is open under its heading, as the user left it: open at first (#1690).
    section_open: bool,
    /// The card the section is to scroll to, what of it, and when to measure it: once what makes
    /// it taller (a failure's line) has unfolded, never before.
    reveal: Option<(RequestKey, Reveal, Instant)>,
    /// The section's scroll on its way to a card, over `PANEL`.
    scrolling: Option<Motion>,
    _lit: Option<Task<()>>,
    renders: usize,
}

/// What a removal would lose and what it leaves on this machine, by cause: a small quiet heading
/// each, the first in red, over lines in the ordinary ink.
pub(crate) fn losses_block(
    id: ElementId,
    groups: &[flottille_protocol::words::LossGroup],
    p: Palette,
) -> AnyElement {
    let text = flottille_protocol::words::losses_text(groups);
    let mut heading = "";
    let mut rows: Vec<AnyElement> = Vec::new();
    for group in groups {
        if group.heading != heading {
            let first = heading.is_empty();
            heading = group.heading;
            let ink = match heading == flottille_protocol::words::LOST {
                true => p.fail,
                false => p.faint,
            };
            rows.push(
                div()
                    .when(!first, |d| d.pt(space::SM))
                    .text_small()
                    .medium()
                    .text_color(ink)
                    .child(heading)
                    .into_any_element(),
            );
        }
        if !group.cause.is_empty() {
            rows.push(
                div()
                    .text_small()
                    .text_color(p.faint)
                    .child(group.cause)
                    .into_any_element(),
            );
        }
        rows.extend(group.lines.iter().map(|line| {
            div()
                .text_color(p.text)
                .child(SharedString::from(line.said.clone()))
                .into_any_element()
        }));
    }
    div()
        .id(id)
        .min_w_0()
        .flex()
        .flex_col()
        .text_detail()
        .reads(text)
        .children(rows)
        .test_support()
        .into_any_element()
}

impl Waiting {
    pub fn new(page: WeakEntity<SessionPage>, cx: &mut Context<Self>) -> Self {
        let status = cx.new(|_| Status::new(AgentState::NeedsYou));
        Self {
            page,
            cards: Vec::new(),
            asks: Vec::new(),
            list: Listing::default(),
            busy: HashSet::new(),
            errors: HashMap::new(),
            pointed: None,
            open: HashSet::new(),
            open_asks: HashSet::new(),
            runs: HashMap::new(),
            lingering: HashMap::new(),
            teardown: HashMap::new(),
            dot: cx.new(|cx| StateIcon::new(status, cx)),
            scroll: ScrollHandle::new(),
            section_open: true,
            reveal: None,
            scrolling: None,
            _lit: None,
            renders: 0,
        }
    }

    /// The requests that wait for the user.
    pub fn cards(&self) -> &[ApprovalCard] {
        &self.cards
    }

    /// The requests for a vault entry that wait for the user.
    pub fn asks(&self) -> impl Iterator<Item = &VaultAsk> {
        self.asks.iter().map(|(_, ask, _)| ask)
    }

    /// Whether anything waits for the user.
    pub fn waits(&self) -> bool {
        !self.cards.is_empty() || !self.asks.is_empty()
    }

    /// Unfolds the section under its heading.
    pub fn unfold(&mut self, cx: &mut Context<Self>) {
        self.section_open = true;
        cx.notify();
    }

    pub fn renders(&self) -> usize {
        self.renders
    }

    /// How far the section's cards are scrolled, as a distance down from their top.
    pub fn scrolled(&self) -> gpui_kit::Pixels {
        -self.scroll.offset().y
    }

    /// The card the user was sent to, while it is lit.
    pub fn pointed(&self) -> Option<u64> {
        self.pointed.as_ref().map(|key| key.number)
    }

    /// The requests that wait now; nothing is drawn again when they are what was drawn. A card
    /// whose Allow shared its files stays a moment, its marks seen, before it folds away.
    pub fn set(&mut self, mut cards: Vec<ApprovalCard>, cx: &mut Context<Self>) {
        // A request asked again is back while its card folds away: it stays, its steps to do.
        for card in &cards {
            if self.lingering.remove(&card.key).is_some() {
                self.runs.remove(&card.key);
                cx.notify();
            }
        }
        for (at, card) in self.cards.iter().enumerate() {
            let key = card.key.clone();
            let allowed = self
                .runs
                .get(&key)
                .is_some_and(|run| matches!(run.approval(), Step::Allowing | Step::Allowed));
            if cards.iter().any(|c| c.key == key) || !allowed {
                continue;
            }
            cards.insert(at.min(cards.len()), card.clone());
            self.lingering.entry(key.clone()).or_insert_with(|| {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(LINGER).await;
                    this.update(cx, |this, cx| {
                        this.runs.remove(&key);
                        this.cards.retain(|card| card.key != key);
                        cx.notify();
                        // Last: it is this very task.
                        this.lingering.remove(&key);
                    })
                    .ok();
                })
            });
        }
        for card in &cards {
            // A daemon may list other files for the same card: its steps begin again, with none of
            // the marks of the files it listed before.
            match &card.needs {
                Some(needs)
                    if self
                        .runs
                        .get(&card.key)
                        .is_none_or(|run| run.needs != *needs) =>
                {
                    let run = Run::new(needs, cx);
                    self.runs.insert(card.key.clone(), run);
                }
                None => {
                    self.runs.remove(&card.key);
                }
                _ => {}
            }
        }
        self.runs.retain(|n, _| cards.iter().any(|c| c.key == *n));
        if self.cards == cards {
            return;
        }
        self.busy.retain(|n| cards.iter().any(|c| c.key == *n));
        self.errors.retain(|n, _| cards.iter().any(|c| c.key == *n));
        self.open.retain(|n| cards.iter().any(|c| c.key == *n));
        self.cards = cards;
        cx.notify();
    }

    /// The requests for a vault entry that wait now, each with who asked it; one answered leaves.
    pub fn set_asks(&mut self, asks: Vec<(RequestKey, VaultAsk, String)>, cx: &mut Context<Self>) {
        if self.asks == asks {
            return;
        }
        self.open_asks
            .retain(|n| asks.iter().any(|(key, _, _)| key == n));
        self.asks = asks;
        cx.notify();
    }

    /// The daemon's answer to Allow or Deny on a card: it leaves with the request, or says why not.
    pub fn answered(&mut self, key: RequestKey, refused: Option<String>, cx: &mut Context<Self>) {
        self.busy.remove(&key);
        if let Some(run) = self.runs.get_mut(&key)
            && run.approval() == Step::Allowing
        {
            let step = match refused {
                Some(_) => Step::NotAllowed,
                None => Step::Allowed,
            };
            run.set(None, step, cx);
        }
        match refused {
            Some(why) => {
                self.reveal_after_unfold(key.clone(), cx);
                self.errors.insert(key, why.into())
            }
            None => self.errors.remove(&key),
        };
        cx.notify();
    }

    /// The request could not be read whole: its card says why.
    pub fn unshown(&mut self, key: RequestKey, why: String, cx: &mut Context<Self>) {
        self.errors
            .insert(key, format!("It could not be read whole: {why}").into());
        cx.notify();
    }

    /// Lights a card for a moment, scrolled into sight: the user was sent to it from the
    /// conversation.
    pub fn point_at(&mut self, key: RequestKey, cx: &mut Context<Self>) {
        self.pointed = Some(key.clone());
        self.section_open = true;
        // The card is drawn already: the section measures it on the next frame and slides to it.
        self.reveal = Some((key.clone(), Reveal::Card, cx.background_executor().now()));
        self._lit = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(POINTED).await;
            this.update(cx, |this, cx| {
                if this.pointed.as_ref() == Some(&key) {
                    this.pointed = None;
                    cx.notify();
                }
            })
            .ok();
        }));
        cx.notify();
    }

    /// A step of the Allow of the card `number`: the file `at` (`None`: the approval) is now
    /// `step`; one that failed says why, and the card takes Try again or Deny.
    pub fn allowing(
        &mut self,
        key: RequestKey,
        at: Option<usize>,
        step: Step,
        why: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(run) = self.runs.get_mut(&key)
            && run.started
        {
            run.set(at, step, cx);
        }
        if let Some(why) = why {
            self.busy.remove(&key);
            self.errors.insert(key.clone(), why.into());
            self.reveal_after_unfold(key, cx);
        }
        cx.notify();
    }

    /// How many files the card `number` shared, once each one is.
    pub fn shared(&self, key: &RequestKey) -> Option<usize> {
        let run = self.runs.get(key)?;
        let files = &run.steps[..run.steps.len() - 1];
        files
            .iter()
            .all(|step| *step == Step::Shared)
            .then_some(files.len())
    }

    /// Allow on a card that needs files: its steps run from the first not done, those done keep
    /// their mark.
    fn allow_sharing(&mut self, key: RequestKey, needs: Needs, cx: &mut Context<Self>) {
        if !self.busy.insert(key.clone()) {
            return;
        }
        self.errors.remove(&key);
        let Some(run) = self.runs.get_mut(&key) else {
            return;
        };
        run.started = true;
        let files = run.steps.len() - 1;
        let from_step = run.steps[..files]
            .iter()
            .position(|step| *step != Step::Shared)
            .unwrap_or(files);
        for at in from_step..=files {
            run.set(Some(at), Step::Waiting, cx);
        }
        self.page
            .update(cx, |page, cx| page.allow_sharing(key, needs, from_step, cx))
            .ok();
        cx.notify();
    }

    /// A box of a removal card's teardown, or of a creation card's setup, clicked.
    fn toggle_teardown(&mut self, key: &RequestKey, index: usize, cx: &mut Context<Self>) {
        let steps = self.teardown_of(key);
        let checked = self
            .teardown
            .entry(key.clone())
            .or_insert_with(|| steps.iter().map(|step| step.checked).collect());
        if let Some(checked) = checked.get_mut(index) {
            *checked = !*checked;
            cx.notify();
        }
    }

    /// The teardown steps a removal's card names, or the setup steps of a creation's, each at
    /// the box the request gave it.
    fn teardown_of(&self, key: &RequestKey) -> Vec<crate::teardown::TeardownBox> {
        self.steps_of(key).1
    }

    /// The steps a card names, with their part: a creation's setup, a removal's teardown.
    fn steps_of(
        &self,
        key: &RequestKey,
    ) -> (crate::teardown::Part, Vec<crate::teardown::TeardownBox>) {
        let mut part = crate::teardown::Part::Teardown;
        let steps = self
            .cards
            .iter()
            .find(|card| &card.key == key)
            .map(|card| {
                card.says
                    .iter()
                    .filter_map(|said| crate::teardown::TeardownBox::of_card(said))
                    .map(|(of, step)| {
                        part = of;
                        step
                    })
                    .collect()
            })
            .unwrap_or_default();
        (part, steps)
    }

    /// The teardown steps the user left checked on a removal's card, once they changed one; the
    /// request's own otherwise.
    fn chosen_steps(&self, key: &RequestKey) -> Option<Vec<String>> {
        let checked = self.teardown.get(key)?;
        Some(crate::teardown::chosen(&self.teardown_of(key), checked))
    }

    fn answer(&mut self, key: RequestKey, answer: Answer, cx: &mut Context<Self>) {
        // Its answer is to the words this card shows.
        let words = self
            .cards
            .iter()
            .find(|card| card.key == key)
            .and_then(|card| card.words.clone());
        self.answer_to(key, answer, words, cx);
    }

    /// The removal `key` allowed with what it would lose, from its confirmation, which showed
    /// `words`.
    pub fn discard(&mut self, key: RequestKey, words: Option<String>, cx: &mut Context<Self>) {
        self.answer_to(key, Answer::Discard, words, cx);
    }

    fn answer_to(
        &mut self,
        key: RequestKey,
        answer: Answer,
        words: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.busy.insert(key.clone()) {
            return;
        }
        let steps = match answer {
            Answer::Once | Answer::Discard => self.chosen_steps(&key),
            Answer::Deny => None,
        };
        self.errors.remove(&key);
        let shares = self
            .cards
            .iter()
            .find(|card| card.key == key)
            .and_then(|card| card.shares_about.clone())
            .filter(|_| answer == Answer::Once);
        self.page
            .update(cx, |page, cx| match shares {
                Some(fields) => page.allow_about(key, fields, cx),
                None => page.answer(key, answer, steps, words, cx),
            })
            .ok();
        cx.notify();
    }

    /// Opens or folds the rest of a card: the judge's words, why it was held, who asked.
    pub fn toggle_details(&mut self, key: RequestKey, cx: &mut Context<Self>) {
        if !self.open.remove(&key) {
            self.open.insert(key);
        }
        cx.notify();
    }

    /// Opens or folds the rest of a request for a vault entry.
    pub fn toggle_ask_details(&mut self, key: RequestKey, cx: &mut Context<Self>) {
        if !self.open_asks.remove(&key) {
            self.open_asks.insert(key);
        }
        cx.notify();
    }

    /// A compact card: what the call does and its number, the call in one line, its class and the
    /// reason in one line, then Details, Deny and Allow. A base request stands apart by its
    /// tag and its still dot, in the same attention tone: it failed nothing.
    fn card(
        &self,
        card: &ApprovalCard,
        p: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let number = card.number;
        // Each card is told by its machine and its number: two machines' numbers never mix.
        let key = card.key.clone();
        let id = |part: &str| ElementId::Name(format!("{part}-{key}").into());
        let busy = self.busy.contains(&key);
        let open = self.open.contains(&key);
        let lit = fade(
            id("approval-lit"),
            self.pointed.as_ref() == Some(&key),
            PANEL,
            window,
            cx,
        );
        let turn = turning(id("approval-details"), open, window, cx);
        let button = |part: &str, label: &str, answer: Answer, primary: bool| {
            let button = match primary {
                true => Button::primary(id(part), label.to_owned()),
                false => Button::quiet(id(part), label.to_owned()),
            };
            let key = key.clone();
            button
                .disabled(busy)
                .on_click(cx.listener(move |this, _, _, cx| this.answer(key.clone(), answer, cx)))
        };
        let tones = held_tones(p);
        let class = match card.base {
            true => "Always asks",
            false => "To judge",
        };
        let ink = tones.ink;
        // The reason in one line: the judge's when one was asked, else the first reason it was
        // held.
        let reason = card
            .judgement
            .clone()
            .or_else(|| {
                card.why.as_deref().map(|why| {
                    why.split_inclusive(". ")
                        .next()
                        .unwrap_or(why)
                        .trim()
                        .to_owned()
                })
            })
            .unwrap_or_default();
        let stated = card.stated.as_ref();
        // The button says the action; "Allow" only for a machine of before, which names none.
        let allows = stated.map_or_else(
            || say!("waiting.allow").to_owned(),
            |stated| stated.button.clone(),
        );
        let title = stated
            .map(|stated| stated.title.clone())
            .or_else(|| card.asked.clone())
            .unwrap_or_else(|| format!("Request #{number}"));
        // The call; an action, which changes the project, says it in words instead when it has some:
        // its exact call is then in the details.
        let (line, from_says) = match (card.kind.as_str(), &card.call) {
            ("call", Some(call)) => (Some(call.clone()), false),
            // The title of a workspace's removal says what it does: the rest is in the details.
            _ if card.removes_a_workspace() => (None, false),
            (_, Some(call)) if card.says.is_empty() => (Some(call.clone()), false),
            _ => (card.says.first().cloned(), true),
        };
        let one_line = |d: gpui_kit::Stateful<gpui_kit::Div>| {
            d.min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
        };
        let head = div()
            .flex()
            .items_center()
            .gap(space::SM)
            .child(
                div()
                    .flex_none()
                    .w(px(16.))
                    .flex()
                    .justify_center()
                    .child(self.mark(card.base, p)),
            )
            .child(
                match stated {
                    // What it does is read whole.
                    Some(_) => div().id(id("approval-title")).min_w_0().whitespace_normal(),
                    None => one_line(div().id(id("approval-title"))),
                }
                .flex_1()
                .text_interface()
                .semibold()
                .reads(SharedString::from(title.clone()))
                .child(SharedString::from(title))
                .test_support(),
            )
            .child(
                div()
                    .flex_none()
                    .mono_small()
                    .text_color(p.faint)
                    .child(SharedString::from(format!("#{number}"))),
            );
        let details = div()
            .id(id("approval-more"))
            .pt(space::XS)
            .flex()
            .flex_col()
            .gap(space::SM)
            .text_detail()
            .text_color(p.mute)
            .children(
                card.call
                    .clone()
                    .filter(|_| card.removes_a_workspace() || from_says)
                    .map(|call| {
                        div()
                            .id(id("approval-call"))
                            .mono_small()
                            .reads(call.clone())
                            .child(SharedString::from(call))
                            .test_support()
                    }),
            )
            .children(
                card.says
                    .iter()
                    .enumerate()
                    .skip(usize::from(from_says))
                    // A step of the teardown or the setup is a box of the card, not a line of its
                    // details.
                    .filter(|(_, said)| crate::teardown::TeardownBox::of_card(said).is_none())
                    // Nor are the losses, which the card says.
                    .filter(|(_, said)| {
                        said.as_str() != flottille_protocol::words::LOSES
                            || card.losses().is_empty()
                    })
                    .filter(|(_, said)| !card.losses().contains(said))
                    .map(|(i, said)| {
                        div()
                            .id(ElementId::Name(format!("approval-says-{key}-{i}").into()))
                            .reads(said.clone())
                            .child(SharedString::from(said.clone()))
                            .test_support()
                    }),
            )
            .when(card.base, |d| {
                let says = card.always_says();
                d.child(
                    div()
                        .id(id("approval-base"))
                        .reads(says)
                        .text_color(p.fail)
                        .child(says)
                        .test_support(),
                )
            })
            .when_some(card.judgement.clone(), |d, judgement| {
                d.child(
                    div()
                        .id(id("approval-judge"))
                        .reads(SharedString::from(judgement.clone()))
                        .child(SharedString::from(judgement))
                        .test_support(),
                )
            })
            .when_some(card.why.clone(), |d, why| {
                d.child(
                    div()
                        .id(id("approval-why"))
                        .reads(SharedString::from(why.clone()))
                        .child(SharedString::from(why))
                        .test_support(),
                )
            })
            .when_some(card.needs.as_ref(), |d, needs| {
                let said = format!(
                    "Deny leaves on {} the entries already shared: each is bound to its file \
                     alone.",
                    needs.to
                );
                // Said once a file is shared, and only then: before, Deny leaves nothing.
                let shared = self
                    .runs
                    .get(&key)
                    .is_some_and(|run| run.steps[..run.steps.len() - 1].contains(&Step::Shared));
                let line = div()
                    .id(id("approval-shared-stay"))
                    .reads(SharedString::from(said.clone()))
                    .child(SharedString::from(said))
                    .test_support();
                d.child(presence(id("approval-shared-stay-block"), shared, line).space(space::SM))
            })
            .when_some(card.source.clone(), |d, source| {
                d.child(
                    div()
                        .id(id("approval-source"))
                        .reads(SharedString::from(source.clone()))
                        .mono_small()
                        .text_color(p.faint)
                        .child(SharedString::from(source))
                        .test_support(),
                )
            });
        let toggle = details_toggle(
            id("approval-details"),
            open,
            turn,
            p,
            cx.listener({
                let key = key.clone();
                move |this, _, _, cx| this.toggle_details(key.clone(), cx)
            }),
        );
        let body = div()
            .id(id("approval-card"))
            .role(Role::Group)
            .aria_label(SharedString::from(format!("Request #{number}")))
            .flex()
            .flex_col()
            .px(space::MD)
            .py(space::SM)
            .rounded(radius::CARD)
            .bg(p.wait_bg)
            .border_1()
            .border_color(tones.card_edge)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::XS)
                    .children(card.routine.as_deref().map(|routine| {
                        let said = flottille_protocol::words::for_routine(routine);
                        div()
                            .id(id("approval-routine"))
                            .reads(SharedString::from(said.clone()))
                            .text_small()
                            .text_color(p.mute)
                            .child(SharedString::from(said))
                            .test_support()
                    }))
                    .child(head)
                    // What Flottille states of it, then the agent's own reason under its name:
                    // two voices, never on one line.
                    .children(
                        stated
                            .filter(|stated| !stated.does.is_empty())
                            .map(|stated| {
                                div()
                                    .id(id("approval-does"))
                                    .text_detail()
                                    .text_color(p.text)
                                    .reads(SharedString::from(stated.does.clone()))
                                    .child(SharedString::from(stated.does.clone()))
                                    .test_support()
                            }),
                    )
                    .children(stated.filter(|stated| stated.undone).map(|_| {
                        div()
                            .id(id("approval-undone"))
                            .text_detail()
                            .medium()
                            .text_color(p.mute)
                            .reads(CAN_BE_UNDONE)
                            .child(CAN_BE_UNDONE)
                            .test_support()
                    }))
                    .children(card.said.clone().map(|(who, reason)| {
                        div()
                            .id(id("approval-said"))
                            .min_w_0()
                            .text_detail()
                            .reads(SharedString::from(format!("{who}: {reason}")))
                            .child(
                                div()
                                    .text_small()
                                    .text_color(p.faint)
                                    .child(SharedString::from(who)),
                            )
                            .child(
                                div()
                                    .whitespace_normal()
                                    .text_color(p.mute)
                                    .child(SharedString::from(reason)),
                            )
                            .test_support()
                    }))
                    // The whole call, wrapping over as many lines as it takes: what is allowed is
                    // read before it is allowed, never guessed from its start.
                    .children(line.map(|line| {
                        div()
                            .id(match from_says {
                                true => ElementId::Name(format!("approval-says-{key}-0").into()),
                                false => id("approval-call"),
                            })
                            .min_w_0()
                            .whitespace_normal()
                            .mono_small()
                            .text_color(p.mute)
                            .reads(SharedString::from(line.clone()))
                            .child(SharedString::from(line))
                            .test_support()
                    }))
                    // What a removal would lose is read before it is allowed, never in the details:
                    // its first lines here, all of them in its confirmation.
                    .children((!card.losses().is_empty()).then(|| {
                        let groups = flottille_protocol::words::loss_groups(card.losses());
                        let (shown, _) = flottille_protocol::words::first_losses(&groups);
                        losses_block(id("approval-losses"), &shown, p)
                    }))
                    // What is missing and what gives it are one control: `Show 3 more`.
                    .children(card.missing.clone().map(|missing| {
                        let key = key.clone();
                        div()
                            .flex()
                            .child(Button::quiet(id("show-all"), missing).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let key = key.clone();
                                    this.page.update(cx, |page, _| page.show_request(key)).ok();
                                },
                            )))
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(space::SM)
                            .min_w_0()
                            .child(
                                div()
                                    .id(id("approval-class"))
                                    .flex_none()
                                    .reads(class)
                                    .mono_small()
                                    .medium()
                                    .text_color(ink)
                                    .child(class.to_uppercase())
                                    .test_support(),
                            )
                            .child(
                                one_line(div().id(id("approval-reason")))
                                    .text_detail()
                                    .text_color(p.faint)
                                    .reads(SharedString::from(reason.clone()))
                                    .child(SharedString::from(reason))
                                    .test_support(),
                            ),
                    ),
            )
            .children(
                card.needs
                    .as_ref()
                    .zip(self.runs.get(&key))
                    .filter(|(needs, run)| run.needs == **needs)
                    .map(|(needs, run)| {
                        // Other files are another block: it unfolds and fades in as one does.
                        presence(
                            id(&format!("allow-files-block{}", files_key(needs))),
                            true,
                            files_block(&key, needs, run, p),
                        )
                        .space(space::XS)
                    }),
            )
            .children({
                let (part, steps) = self.steps_of(&key);
                (!steps.is_empty()).then(|| {
                    let checked: Vec<bool> = match self.teardown.get(&key) {
                        Some(checked) => checked.clone(),
                        None => steps.iter().map(|step| step.checked).collect(),
                    };
                    let (this, toggled) = (cx.entity().downgrade(), key.clone());
                    div().pt(space::SM).child(crate::teardown::boxes_of(
                        part,
                        &format!("approval-{key}"),
                        &steps,
                        &checked,
                        0,
                        move |index, _, cx| {
                            this.update(cx, |this, cx| this.toggle_teardown(&toggled, index, cx))
                                .ok();
                        },
                        cx,
                    ))
                })
            })
            .child(presence(id("approval-more-block"), open, details).space(space::XS))
            // The error unfolds and fades in under the card's lines and folds away with its gap.
            .child({
                let line = id("approval-error");
                presence_of(
                    id("approval-error-block"),
                    self.errors.get(&key).cloned(),
                    move |error| {
                        div()
                            .id(line)
                            .reads(error.clone())
                            .text_detail()
                            .text_color(p.fail)
                            .child(error)
                            .test_support()
                            .into_any_element()
                    },
                )
                .space(space::XS)
            })
            .child(spaced(
                space::XS,
                div()
                    .pt(space::XS)
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    // Under no toast: what is answered here is always in reach.
                    .child(uncovered(id("approval-answers-place")))
                    .child(div().flex_1().child(toggle))
                    // Where no Allow ever is: a removal that would lose something is confirmed.
                    .children((!card.losses().is_empty()).then(|| {
                        let key = key.clone();
                        Button::secondary(id("remove"), "Remove…")
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let key = key.clone();
                                this.page
                                    .update(cx, |page, cx| page.ask_removal(key, cx))
                                    .ok();
                            }))
                    }))
                    .child(button("deny", "Deny", Answer::Deny, false))
                    .child(match card.proposes_a_connection() {
                        // What it would write is read in its dialog before it is accepted, on
                        // the request's own machine.
                        true => Button::primary(id("open-request"), "Open")
                            .disabled(busy)
                            .on_click(cx.listener({
                                let key = key.clone();
                                move |this, _, _, cx| {
                                    let key = key.clone();
                                    this.page
                                        .update(cx, |page, cx| {
                                            page.open_connection_request(key, cx)
                                        })
                                        .ok();
                                }
                            }))
                            .into_any_element(),
                        false => match card.needs.clone() {
                            Some(needs) => self.allow_button(&key, needs, allows, busy, window, cx),
                            None if !card.losses().is_empty() => div().into_any_element(),
                            None => button("allow", &allows, Answer::Once, true).into_any_element(),
                        },
                    }),
            ));
        // A glow round the card the user was sent to, which fades in and out.
        div()
            .id(id("approval"))
            .p(space::XS)
            .rounded(radius::CARD)
            .bg(p.wait.opacity(0.28 * lit))
            .child(body)
            .test_support()
            .into_any_element()
    }

    /// The card of a request for a vault entry: its entry, where the secret goes, its project and
    /// its reason on lines, "Details" for the rest, then Dismiss and New entry in the place of
    /// Deny and Allow.
    fn vault_card(
        &self,
        key: &RequestKey,
        ask: &VaultAsk,
        source: &str,
        p: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let number = ask.seq;
        let open = self.open_asks.contains(key);
        let turn = turning(
            ElementId::Name(format!("vault-ask-details-{key}").into()),
            open,
            window,
            cx,
        );
        let Some((shell, machine)) = self.page.upgrade().map(|page| {
            let page = page.read(cx);
            (page.shell(), page.machine_of(key))
        }) else {
            return div().into_any_element();
        };
        let buttons = crate::vault_ask::buttons(key, machine, ask, shell, cx);
        let title = match (&ask.proposal, ask.proposes()) {
            (Some(VaultProposal::Remove { .. }), _) => "Proposes to remove a vault entry",
            (Some(VaultProposal::Merge { .. }), _) => "Proposes to merge two vault entries",
            (None, true) => "Proposes a vault edit",
            (None, false) => "Asks for a vault entry",
        };
        let head = div()
            .flex()
            .items_center()
            .gap(space::SM)
            .child(
                div()
                    .flex_none()
                    .w(px(16.))
                    .flex()
                    .justify_center()
                    .child(self.mark(false, p)),
            )
            .child(
                div()
                    .id(crate::vault_ask::part(key, "title"))
                    .flex_1()
                    .min_w_0()
                    .text_interface()
                    .semibold()
                    .reads(title)
                    .child(title)
                    .test_support(),
            )
            .child(
                div()
                    .flex_none()
                    .mono_small()
                    .text_color(p.faint)
                    .child(SharedString::from(format!("#{number}"))),
            );
        let details = div()
            .id(crate::vault_ask::part(key, "more"))
            .pt(space::XS)
            .flex()
            .flex_col()
            .gap(space::SM)
            .text_detail()
            .text_color(p.mute)
            .children(crate::vault_ask::details(
                key,
                ask,
                format!("asked by {source} · #{number}"),
                p,
            ));
        let toggle = details_toggle(
            crate::vault_ask::part(key, "details"),
            open,
            turn,
            p,
            cx.listener({
                let key = key.clone();
                move |this, _, _, cx| this.toggle_ask_details(key.clone(), cx)
            }),
        );
        let body = div()
            .id(crate::vault_ask::part(key, "card"))
            .flex()
            .flex_col()
            .px(space::MD)
            .py(space::SM)
            .rounded(radius::CARD)
            .bg(p.wait_bg)
            .border_1()
            .border_color(held_tones(p).card_edge)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::XS)
                    .child(head)
                    .children(crate::vault_ask::lines(key, ask, p)),
            )
            .child(
                presence(
                    ElementId::Name(format!("vault-ask-more-block-{key}").into()),
                    open,
                    details,
                )
                .space(space::XS),
            )
            .child(spaced(
                space::XS,
                match ask.proposes() {
                    // Three buttons and Details do not fit on one line of the rail: Details
                    // stands on a line of its own above them.
                    true => div()
                        .pt(space::XS)
                        .flex()
                        .flex_col()
                        .gap(space::SM)
                        .child(toggle)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap(space::SM)
                                .children(buttons),
                        ),
                    false => div()
                        .pt(space::XS)
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .child(div().flex_1().child(toggle))
                        .children(buttons),
                },
            ));
        div()
            .id(ElementId::Name(format!("vault-ask-{key}").into()))
            .p(space::XS)
            .rounded(radius::CARD)
            .child(body)
            .test_support()
            .into_any_element()
    }

    /// `allows`, the action, on a card that needs files: Try again once a step failed, its word
    /// fading as it changes. A device that may only view signs no share: it is off, and says why.
    fn allow_button(
        &self,
        key: &RequestKey,
        needs: Needs,
        allows: String,
        busy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = |part: &str| ElementId::Name(format!("{part}-{key}").into());
        let label: SharedString = match self.runs.get(key).is_some_and(Run::failed) {
            true => "Try again".into(),
            false => allows.into(),
        };
        let shown = changed(&id("allow-label"), &label, window, cx);
        // The shares are signed for `from`: its rights are what count, whichever machine is in
        // front.
        let viewer = self
            .page
            .upgrade()
            .map(|page| page.read(cx).shell())
            .and_then(|shell| shell.upgrade())
            .and_then(|shell| {
                let machines = shell.read(cx).machines().read(cx).machines();
                crate::machines::sharing_held(&needs.from, machines)
            });
        let key = key.clone();
        let mut button = Button::primary(id("allow"), label)
            .disabled(busy || viewer.is_some())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.allow_sharing(key.clone(), needs.clone(), cx)
            }));
        if let Some(viewer) = viewer {
            button = button.tooltip(viewer.line);
        }
        div().opacity(shown).child(button).into_any_element()
    }

    /// A step failed: the section will scroll to the card's error and buttons once the error has
    /// unfolded and the card is as tall as it will be.
    fn reveal_after_unfold(&mut self, key: RequestKey, cx: &mut Context<Self>) {
        let measured = cx.background_executor().now() + UNFOLDED;
        self.reveal = Some((key, Reveal::Buttons, measured));
    }

    /// The section scrolls, once, to a card (the buttons of a failed one, or the one the user was
    /// sent to), over `PANEL`, the way a "leads" link moves a page; what the user scrolls
    /// afterwards is left alone.
    fn scroll_to_reveal(
        &mut self,
        listed: &[(String, Held, Placement)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        if let Some(motion) = self.scrolling {
            let offset = self.scroll.offset();
            self.scroll
                .set_offset(point(offset.x, px(motion.value(now))));
            match motion.is_running(now) {
                true => window.request_animation_frame(),
                false => self.scrolling = None,
            }
        }
        let Some((key, what, measured)) = self.reveal.clone() else {
            return;
        };
        if now < measured {
            window.request_animation_frame();
            return;
        }
        self.reveal = None;
        let said = key.to_string();
        let Some(at) = listed.iter().position(|(listed, _, _)| *listed == said) else {
            return;
        };
        let Some(card) = self.scroll.bounds_for_item(at) else {
            // Its rail opens for it: it is measured once it is drawn, unfolded.
            if self.section_open {
                self.reveal = Some((key, what, now + UNFOLDED));
                window.request_animation_frame();
            }
            return;
        };
        let frame = self.scroll.bounds();
        let offset = self.scroll.offset();
        let move_by = match what {
            // The buttons are at the card's bottom: it is brought up to the section's bottom.
            Reveal::Buttons => match card.bottom() - frame.bottom() {
                below if below > px(0.) => below + space::SM,
                _ => return,
            },
            // A card in sight stays where it is; one out of it is brought to the section's top.
            Reveal::Card => match card.top() < frame.top() || card.bottom() > frame.bottom() {
                true => card.top() - frame.top(),
                false => return,
            },
        };
        let target = (offset.y - move_by)
            .min(px(0.))
            .max(-self.scroll.max_offset().y);
        let mut motion = Motion::settled(f32::from(offset.y));
        motion.animate(f32::from(target), PANEL, now, cx.reduce_motion());
        self.scrolling = Some(motion);
        window.request_animation_frame();
    }

    /// The card's mark: the pulsing dot of what waits for the user, or the still one of a base request.
    fn mark(&self, base: bool, p: Palette) -> AnyElement {
        match base {
            true => div()
                .size(px(8.))
                .rounded_full()
                .bg(p.wait)
                .into_any_element(),
            false => self.dot.clone().into_any_element(),
        }
    }
}

impl Render for Waiting {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        let at = cx.background_executor().now();
        self.list.sync(
            self.cards
                .iter()
                .map(|c| (c.key.to_string(), Held::Request(c.clone())))
                .chain(self.asks.iter().map(|(key, ask, source)| {
                    (
                        format!("vault-{key}"),
                        Held::Vault(key.clone(), ask.clone(), source.clone()),
                    )
                })),
            at,
            cx.reduce_motion(),
        );
        let p = palette(cx);
        let present = !self.list.is_empty();
        let listed: Vec<(String, Held, Placement)> = self
            .list
            .rows()
            .map(|row| (row.key.to_owned(), row.value.clone(), row.placement))
            .collect();
        self.scroll_to_reveal(&listed, window, cx);
        let cards: Vec<AnyElement> = listed
            .into_iter()
            .map(|(key, held, placement)| {
                let content = match &held {
                    Held::Request(card) => self.card(card, p, window, cx),
                    Held::Vault(key, ask, source) => {
                        self.vault_card(key, ask, source, p, window, cx)
                    }
                };
                Item::new(
                    ElementId::Name(format!("waiting-item-{key}").into()),
                    placement,
                    content,
                )
                .rising()
                .into_any_element()
            })
            .collect();
        let count = self.cards.len() + self.asks.len();
        // In a low window, a bot's cards leave the headings of its rail's sections in sight.
        let bot = self
            .page
            .upgrade()
            .is_some_and(|page| page.read(cx).is_bot());
        let most = match bot {
            true => {
                let under = window.viewport_size().height - crate::design::HEADER;
                px(WAITING_HEIGHT).min(under / 2.)
            }
            false => px(WAITING_HEIGHT),
        };
        let toggle = rail_fold(cx.entity().downgrade(), |list: &mut Self, open| {
            list.section_open = open
        });
        let section = div()
            .id("rail-waiting")
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(p.line)
            .pt(space::SM)
            .child(
                rail_section(
                    "rail-waiting-heading",
                    "Waiting for you",
                    self.section_open,
                    toggle,
                )
                // Its count stays at its end, in the colour of what waits for the user.
                .trailing(
                    div()
                        .mono_small()
                        .medium()
                        .text_color(p.wait_ink())
                        .children((count > 0).then(|| SharedString::from(count.to_string()))),
                )
                .child(
                    div()
                        .id("rail-waiting-cards")
                        .max_h(most)
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .flex()
                        .flex_col()
                        .children(cards),
                ),
            )
            .test_support();
        presence("rail-waiting-presence", present, section)
    }
}

/// What tells one list of files from another, for the id of their block.
fn files_key(needs: &Needs) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    needs
        .files
        .iter()
        .for_each(|file| (&file.path, &file.entry).hash(&mut hasher));
    format!("-{:x}", hasher.finish())
}

/// The files a held launch needs, on its card: where they go, what Allow does with them, then one
/// step each and the approval's, each with its mark and its word.
fn files_block(key: &RequestKey, needs: &Needs, run: &Run, p: Palette) -> impl IntoElement {
    let id = |part: &str| ElementId::Name(format!("{part}-{key}").into());
    let count = match needs.files.len() {
        1 => "1 file".to_owned(),
        files => format!("{files} files"),
    };
    let head = format!(
        "From {} to {} · {} · {count}",
        needs.from, needs.to, needs.project
    );
    let consent = format!(
        "Allow makes each entry on {} from its file of {} and shares it with {}, then allows the \
         launch.",
        needs.from, needs.project, needs.to
    );
    let row = |at: String, step: usize, verb: String, object: Option<String>| {
        let state = run.steps[step];
        let row = StepRow::new(
            ElementId::Name(format!("allow-step-{key}-{at}").into()),
            run.marks[step].1.clone(),
            verb,
            state.tone(),
            ElementId::Name(format!("allow-word-{key}-{at}").into()),
        )
        .wrapped(true)
        .time(state.word());
        match object {
            Some(object) => row.object(object),
            None => row,
        }
    };
    let files = needs.files.len();
    div()
        .id(id("allow-files"))
        .reads(SharedString::from(head.clone()))
        .pt(space::XS)
        .flex()
        .flex_col()
        .gap(space::XS)
        .child(
            div()
                .mono_small()
                .text_color(p.faint)
                .child(SharedString::from(head)),
        )
        .child(
            div()
                .id(id("approval-sharing"))
                .text_detail()
                .text_color(p.mute)
                .reads(SharedString::from(consent.clone()))
                .child(SharedString::from(consent))
                .test_support(),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .children(needs.files.iter().enumerate().map(|(at, file)| {
                    row(
                        at.to_string(),
                        at,
                        file.path.clone(),
                        Some(file.entry.clone()),
                    )
                }))
                .child(div().border_t_1().border_color(p.line).child(row(
                    "approve".to_owned(),
                    files,
                    format!("Allow on {}", needs.to),
                    None,
                ))),
        )
        .test_support()
}

/// The "Details" row of a card: its chevron turns as it opens, its ink fades on the hover.
fn details_toggle(
    id: ElementId,
    open: bool,
    turn: f32,
    p: Palette,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let row = div()
        .id(id)
        .aria_expanded(open)
        .aria_label("Details")
        .flex()
        .items_center()
        .gap(space::XS)
        .text_detail()
        .cursor_pointer()
        .child("Details")
        .child(
            icon(Icon::Chevron)
                .size(px(11.))
                .text_color(p.faint)
                .with_transformation(Transformation::rotate(radians(PI * (1.0 - turn)))),
        )
        .presses(on_click);
    hoverable(row, move |d, t| d.text_color(mix(p.faint, p.text, t)))
}

/// The most the cards take of the rail's height before they scroll.
const WAITING_HEIGHT: f32 = 500.;

/// What the section scrolls to on a card.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reveal {
    /// A failed card's error and buttons, at its bottom.
    Buttons,
    /// A card the user was sent to.
    Card,
}

/// How long a failure's line takes to unfold, and a frame more: the card is measured after it.
const UNFOLDED: Duration = Duration::from_millis(PANEL.as_millis() as u64 + 32);

/// The tones of a request held for the user, on the rail's card and on the conversation's line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HeldTones {
    /// The class tag.
    pub ink: gpui_kit::Hsla,
    /// The card's border.
    pub card_edge: gpui_kit::Hsla,
    /// The conversation line's border once pointed at.
    pub line_edge: gpui_kit::Hsla,
}

/// A request that waits for the user is attention, a base one too: nothing failed. The error
/// ink is for what was refused or failed.
pub(crate) fn held_tones(p: Palette) -> HeldTones {
    HeldTones {
        ink: p.wait_ink(),
        card_edge: p.wait_line,
        line_edge: p.wait_line,
    }
}

/// The ink of the one-line record a decided request folds into: a denial is a refusal.
pub(crate) fn record_ink(decision: Option<&str>, p: Palette) -> gpui_kit::Hsla {
    match decision {
        Some("deny") => p.fail,
        _ => p.faint,
    }
}

#[cfg(test)]
mod tests {
    use super::{HeldTones, NeededFile, Needs, Step, held_tones, record_ink, sentences};
    use gpui_design_system::{Palette, theme::Shade};

    fn palettes() -> [Palette; 2] {
        [Shade::Light, Shade::Dark].map(crate::design::palette)
    }

    #[test]
    fn a_held_launch_s_needs_are_read_with_their_files_and_none_without() {
        let needs = serde_json::json!({"from": "pc", "to": "server", "project": "app",
            "files": [{"path": "config/local.toml", "entry": "app-config-local.toml",
                "bound": "file:app/config/local.toml"}]});
        assert_eq!(
            Needs::of(&needs),
            Some(Needs {
                from: "pc".into(),
                to: "server".into(),
                project: "app".into(),
                files: vec![NeededFile {
                    path: "config/local.toml".into(),
                    entry: "app-config-local.toml".into(),
                }],
            })
        );
        assert_eq!(Needs::of(&serde_json::Value::Null), None);
        let none = serde_json::json!({"from": "pc", "to": "server", "project": "app", "files": []});
        assert_eq!(Needs::of(&none), None);
    }

    #[test]
    fn each_step_says_one_word_and_a_failed_one_is_drawn_as_failed() {
        let words: Vec<&str> = [
            Step::Waiting,
            Step::Making,
            Step::Sharing,
            Step::Shared,
            Step::NotMade,
            Step::NotShared,
        ]
        .map(Step::word)
        .to_vec();
        assert_eq!(
            words,
            [
                "Waiting",
                "Making…",
                "Sharing…",
                "Shared",
                "Not made",
                "Not shared"
            ]
        );
        for step in [Step::NotMade, Step::NotShared, Step::NotAllowed] {
            assert!(step.failed());
            assert_eq!(step.tone(), crate::steps::StepTone::Failed);
        }
        assert!(!Step::Shared.failed());
    }

    #[test]
    fn a_request_waiting_for_the_user_is_not_drawn_as_an_error() {
        for p in palettes() {
            let HeldTones {
                ink,
                card_edge,
                line_edge,
            } = held_tones(p);
            assert_eq!(ink, p.wait_ink(), "the tag");
            assert_ne!(ink, p.fail);
            assert_ne!(
                card_edge,
                gpui_design_system::color::mix(p.fail, p.card, 0.6)
            );
            assert_ne!(line_edge, p.fail, "the line's border");
        }
    }

    #[test]
    fn the_rail_card_and_the_conversation_line_agree() {
        for p in palettes() {
            assert_eq!(held_tones(p).line_edge, p.wait_line);
            assert_eq!(held_tones(p).ink, p.wait_ink());
        }
    }

    #[test]
    fn a_denied_request_is_drawn_as_refused() {
        for p in palettes() {
            assert_eq!(record_ink(Some("deny"), p), p.fail);
            assert_ne!(record_ink(Some("once"), p), p.fail);
            assert_ne!(record_ink(None, p), p.fail);
        }
    }

    #[test]
    fn two_reasons_are_two_sentences_with_no_doubled_word() {
        let said = sentences([
            "it copies .env into every workspace, which matches a sensitive name (.env): only the \
             user chooses to spread it",
            "it changes the setup that prepares the project's new workspaces",
        ]);
        assert_eq!(
            said,
            "It copies .env into every workspace, which matches a sensitive name (.env): only the \
             user chooses to spread it. It changes the setup that prepares the project's new \
             workspaces."
        );
        assert!(!said.contains("it it"));
    }

    #[test]
    fn a_reason_that_ends_a_sentence_keeps_its_mark_and_an_empty_one_is_left_out() {
        assert_eq!(
            sentences([
                "it is the line it sets, pnpm test: not a command.",
                "  ",
                "why?"
            ]),
            "It is the line it sets, pnpm test: not a command. Why?"
        );
        assert_eq!(sentences(Vec::<&str>::new()), "");
        assert_eq!(sentences(["émile asked"]), "Émile asked.");
    }
}

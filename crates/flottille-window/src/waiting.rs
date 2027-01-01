//! What waits for the user above the field (#2683): each request that reached them is a card that
//! says what the call does, with No and the action, and so is each request of an agent for a vault
//! entry (`vault_ask.rs`). The questions have a card of their own (`question_card.rs`), and all stand
//! in one stack, the oldest first, which the dock draws (`ask_dock.rs`): [`Waiting::rows`] gives it
//! what it holds. The conversation keeps one neutral line per request, which lights its card here;
//! an answered request leaves the stack and its line says the outcome. It is where the page says,
//! once, that the user is needed.
//!
//! A card names who asks when it is not the agent whose page it is on, and the name opens it. While
//! the machine it was asked on is off, the card stays, its buttons off, and one line says why.
//!
//! The text of a card is what the daemon gave (`says`, the class, the judge's reason, the reasons
//! it was held, who asked); the window only joins the reasons into sentences.
//!
//! A held launch that needs files the receiving machine lacks (its `needs`) lists them on its
//! card, one step each, then the approval: Allow makes each file a vault entry on the caller's
//! machine and shares it, one after the other, then allows the launch (`docs/remote.md`, "What
//! travels"). Each step's mark and word move as it goes; a step that fails says which file and why
//! and the launch stays held, Try again resuming at that step.

use crate::a11y::{Told as _, stop};
use crate::design::{Scale as _, asked, radius, step};
use crate::glyphs;
use crate::state::{AgentState, StateIcon, Status};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use std::f32::consts::PI;

use flottille_protocol::deeds::{CAN_BE_UNDONE, Stated};
use flottille_protocol::offers::NO;
use gpui_design_system::color::mix;
use gpui_design_system::motion::{HOVER, Motion, PANEL};
use gpui_design_system::toast::uncovered;
use gpui_design_system::{
    Button, Icon, Listing, Palette, Placement, Type, changed, fade, hoverable, icon, palette,
    presence, presence_of, space, turning,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, Role, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, Task, TestSupportExt as _, Transformation, WeakEntity, Window, div, point, px, radians,
};

use crate::actions::Answer;
use crate::conversation::{VaultAsk, VaultProposal};
use crate::sentences::say;
use crate::session::{ApprovalCard, Asker, RequestKey, SessionPage};
use crate::steps::{StepRow, StepTone};

/// What waits for the user, as the stack lists it.
#[derive(Clone, Debug, PartialEq)]
enum Held {
    Request(Box<ApprovalCard>),
    Vault(Box<HeldAsk>),
    /// The question the dock shows, drawn by it.
    Question,
}

/// An agent's request for a vault entry that waits.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldAsk {
    /// Its machine and its number there.
    pub key: RequestKey,
    pub ask: VaultAsk,
    /// Who asked it, as its details say it.
    pub source: String,
    /// Who asked it, when it is not the agent whose page it is on.
    pub asker: Option<Asker>,
}

/// A row of the stack, for the dock: its id, where it is as it comes and goes, and its card; none
/// for the question, whose card is the dock's own.
pub struct StackRow {
    pub id: ElementId,
    pub placement: Placement,
    pub card: Option<AnyElement>,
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
    /// The requests for a vault entry that wait.
    asks: Vec<HeldAsk>,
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
    scroll: ScrollHandle,
    /// The card the stack is to scroll to, what of it, and when to measure it: once what makes
    /// it taller (a failure's line) has unfolded, never before.
    reveal: Option<(RequestKey, Reveal, Instant)>,
    /// The stack's scroll on its way to a card, over `PANEL`.
    scrolling: Option<Motion>,
    _lit: Option<Task<()>>,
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
    pub fn new(page: WeakEntity<SessionPage>) -> Self {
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
            scroll: ScrollHandle::new(),
            reveal: None,
            scrolling: None,
            _lit: None,
        }
    }

    /// The requests that wait for the user.
    pub fn cards(&self) -> &[ApprovalCard] {
        &self.cards
    }

    /// The requests for a vault entry that wait for the user.
    pub fn asks(&self) -> impl Iterator<Item = &VaultAsk> {
        self.asks.iter().map(|held| &held.ask)
    }

    /// Whether anything waits for the user.
    pub fn waits(&self) -> bool {
        !self.cards.is_empty() || !self.asks.is_empty()
    }

    /// How many things wait for the user, but for the questions.
    pub fn count(&self) -> usize {
        self.cards.len() + self.asks.len()
    }

    /// Whether something waits that was asked on `machine` (`None`: this one).
    pub(crate) fn waits_on(&self, machine: Option<&str>, cx: &gpui_kit::App) -> bool {
        let Some(page) = self.page.upgrade() else {
            return false;
        };
        let keys =
            (self.cards.iter().map(|card| &card.key)).chain(self.asks.iter().map(|held| &held.key));
        let page = page.read(cx);
        keys.into_iter()
            .any(|key| page.machine_of(key).as_deref() == machine)
    }

    /// The stack opens: what it holds comes with it, and not one by one.
    pub(crate) fn at_rest(&mut self) {
        self.list = Listing::default().at_rest();
    }

    /// Where the stack is scrolled.
    pub(crate) fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// How far the stack is scrolled, as a distance down from their top.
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

    /// The requests for a vault entry that wait now; one answered leaves.
    pub fn set_asks(&mut self, asks: Vec<HeldAsk>, cx: &mut Context<Self>) {
        if self.asks == asks {
            return;
        }
        self.open_asks
            .retain(|n| asks.iter().any(|held| held.key == *n));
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
        // The stack measures it on the next frame it draws it, and slides to it.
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

    /// A card: the icon of what the call does, what it does and whether it can be undone, who asks
    /// and why, then the call itself, the details, No and the action. What Flottille states and what
    /// the agent says are two voices, never on one line.
    fn card(
        &self,
        card: &ApprovalCard,
        off: Option<&str>,
        p: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let number = card.number;
        // Each card is told by its machine and its number: two machines' numbers never mix.
        let key = card.key.clone();
        let id = |part: &str| ElementId::Name(format!("{part}-{key}").into());
        let busy = self.busy.contains(&key) || off.is_some();
        let open = self.open.contains(&key);
        let lit = fade(
            id("approval-lit"),
            self.pointed.as_ref() == Some(&key),
            PANEL,
            window,
            cx,
        );
        let turn = turning(id("approval-details"), open, window, cx);
        // Each of its controls is a stop of the Tab key, those that wait for an answer left out.
        let mut stops = |part: &str| stop(id(&format!("{part}-stop")), window, cx).tab_stop(!busy);
        let (on_deny, on_act) = (stops("deny"), stops("allow"));
        let (on_details, on_all) = (
            stop(id("details-stop"), window, cx),
            stop(id("show-all-stop"), window, cx),
        );
        let ringed = ring(id("approval-details"), &on_details, window, cx);
        let answers = |button: Button, answer: Answer| {
            let key = key.clone();
            button
                .disabled(busy)
                .on_click(cx.listener(move |this, _, _, cx| this.answer(key.clone(), answer, cx)))
        };
        let stated = card.stated.as_ref();
        let deletes = card.removes_a_workspace() || stated.is_some_and(Stated::deletes);
        // The button says the action; "Allow" only for a machine of before, which names none.
        let allows = stated.map_or_else(
            || say!("waiting.allow").to_owned(),
            |stated| stated.button.clone(),
        );
        let title = stated
            .map(|stated| stated.title.clone())
            .or_else(|| card.asked.clone())
            .unwrap_or_else(|| say!("waiting.request", number = number));
        // The call; an action, which changes the project, says it in words instead when it has some:
        // its exact call is then in the details.
        let (line, from_says) = match (card.kind.as_str(), &card.call) {
            ("call", Some(call)) => (Some(call.clone()), false),
            // The title of a workspace's removal says what it does: the rest is in the details.
            _ if card.removes_a_workspace() => (None, false),
            (_, Some(call)) if card.says.is_empty() => (Some(call.clone()), false),
            _ => (card.says.first().cloned(), true),
        };
        let head = head(
            match deletes {
                true => Icon::Trash,
                false => glyphs::deed(stated.map_or("", |stated| stated.code.as_str())),
            },
            div()
                .id(id("approval-title"))
                .min_w_0()
                .whitespace_normal()
                .text_reading()
                .semibold()
                .reads(SharedString::from(title.clone()))
                .child(SharedString::from(title))
                .test_support(),
            stated
                .filter(|stated| !stated.does.is_empty())
                .map(|stated| {
                    div()
                        .id(id("approval-does"))
                        .text_interface()
                        .text_color(p.mute)
                        .reads(SharedString::from(stated.does.clone()))
                        .child(SharedString::from(stated.does.clone()))
                        .test_support()
                }),
            p,
        )
        .children(stated.filter(|stated| stated.undone).map(|_| {
            div()
                .id(id("approval-undone"))
                .flex_none()
                .flex()
                .items_center()
                .gap(step::TIGHT)
                .text_small()
                .text_color(p.mute)
                .reads(CAN_BE_UNDONE)
                .child(
                    icon(glyphs::UNDO)
                        .size(asked::UNDO)
                        .flex_none()
                        .text_color(p.mute),
                )
                .child(CAN_BE_UNDONE)
                .test_support()
        }));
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
                    "Saying no leaves on {} the entries already shared: each is bound to its file \
                     alone.",
                    needs.to
                );
                // Said once a file is shared, and only then: before, saying no leaves nothing.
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
            ringed,
            &on_details,
            cx.listener({
                let key = key.clone();
                move |this, _, _, cx| this.toggle_details(key.clone(), cx)
            }),
        );
        let deny = answers(
            Button::quiet(id("deny"), NO).track_focus(&on_deny),
            Answer::Deny,
        );
        let action: AnyElement = match (card.proposes_a_connection(), card.needs.clone()) {
            // What it would write is read in its dialog before it is accepted, on the request's own
            // machine.
            (true, _) => Button::primary(id("open-request"), say!("waiting.open"))
                .track_focus(&on_act)
                .disabled(busy)
                .on_click(cx.listener({
                    let key = key.clone();
                    move |this, _, _, cx| {
                        let key = key.clone();
                        this.page
                            .update(cx, |page, cx| page.open_connection_request(key, cx))
                            .ok();
                    }
                }))
                .into_any_element(),
            (false, Some(needs)) => {
                self.allow_button(&key, needs, allows, busy, &on_act, window, cx)
            }
            // Where no Allow ever is: a removal that would lose something is confirmed.
            (false, None) if !card.losses().is_empty() => {
                Button::danger(id("remove"), say!("waiting.remove"))
                    .track_focus(&on_act)
                    .disabled(busy)
                    .on_click(cx.listener({
                        let key = key.clone();
                        move |this, _, _, cx| {
                            let key = key.clone();
                            this.page
                                .update(cx, |page, cx| page.ask_removal(key, cx))
                                .ok();
                        }
                    }))
                    .into_any_element()
            }
            (false, None) => {
                let button = match deletes {
                    true => Button::danger(id("allow"), allows),
                    false => Button::primary(id("allow"), allows),
                };
                answers(button.track_focus(&on_act), Answer::Once).into_any_element()
            }
        };
        let ends = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space::SM)
            .pt(step::WIDE)
            // Under no toast: what is answered here is always in reach.
            .child(uncovered(id("approval-answers-place")))
            // The whole call, wrapping over as many lines as it takes: what is allowed is read
            // before it is allowed, never guessed from its start.
            .child(div().flex_1().min_w(asked::LINE).children(line.map(|line| {
                div()
                    .id(match from_says {
                        true => ElementId::Name(format!("approval-says-{key}-0").into()),
                        false => id("approval-call"),
                    })
                    .min_w_0()
                    .whitespace_normal()
                    .mono_small()
                    .text_color(p.faint_over(1.))
                    .reads(SharedString::from(line.clone()))
                    .child(SharedString::from(line))
                    .test_support()
            })))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(space::SM)
                    .ml_auto()
                    // A base request stands apart: it always comes back, whatever the mode.
                    .children(card.base.then(|| {
                        div()
                            .id(id("approval-class"))
                            .text_small()
                            .text_color(p.mute)
                            .reads(say!("waiting.always"))
                            .child(say!("waiting.always"))
                            .test_support()
                    }))
                    .child(toggle)
                    .child(deny)
                    .child(action),
            );
        let routine = card.routine.as_deref().map(|routine| {
            let said = flottille_protocol::words::for_routine(routine);
            div()
                .id(id("approval-routine"))
                .flex()
                .items_center()
                .gap(step::TIGHT)
                .reads(SharedString::from(said.clone()))
                .text_color(p.mute)
                .child(
                    icon(Icon::Clock)
                        .size(asked::UNDO)
                        .flex_none()
                        .text_color(p.mute),
                )
                .child(SharedString::from(said))
                .test_support()
        });
        let said = self.said(
            (id("approval-said"), id("approval-asker")),
            card.who.as_ref(),
            card.said.as_ref(),
            p,
            window,
            cx,
        );
        let voice = (routine.is_some() || said.is_some()).then(|| {
            div().pt(space::MD).child(
                div()
                    .border_t_1()
                    .border_color(p.text.opacity(asked::RULE))
                    .pt(step::SNUG)
                    .text_interface()
                    .children(routine)
                    .children(said),
            )
        });
        let body = div()
            .id(id("approval-card"))
            .role(Role::Group)
            .capture_any_mouse_down(keep_the_focus)
            .aria_label(say!("waiting.request", number = number))
            .relative()
            .flex()
            .flex_col()
            .p(space::LG)
            .rounded(radius::CARD)
            .bg(p.wait_bg)
            .border_1()
            .border_color(held_tones(p).card_edge)
            .child(head)
            .child(
                div()
                    .pl(asked::INSET)
                    .flex()
                    .flex_col()
                    .children(voice)
                    // What a removal would lose is read before it is allowed, never in the details:
                    // its first lines here, all of them in its confirmation.
                    .children((!card.losses().is_empty()).then(|| {
                        let groups = flottille_protocol::words::loss_groups(card.losses());
                        let (shown, _) = flottille_protocol::words::first_losses(&groups);
                        div()
                            .pt(space::SM)
                            .child(losses_block(id("approval-losses"), &shown, p))
                    }))
                    // What is missing and what gives it are one control: `Show 3 more`.
                    .children(card.missing.clone().map(|missing| {
                        let key = key.clone();
                        div().pt(space::XS).flex().child(
                            Button::quiet(id("show-all"), missing)
                                .track_focus(&on_all)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let key = key.clone();
                                    this.page.update(cx, |page, _| page.show_request(key)).ok();
                                })),
                        )
                    }))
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
                                    this.update(cx, |this, cx| {
                                        this.toggle_teardown(&toggled, index, cx)
                                    })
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
                    .child(ends)
                    .child(off_line(
                        id("approval-off"),
                        off,
                        self.page.clone(),
                        p,
                        window,
                        cx,
                    )),
            )
            // Round the card the user was sent to, which fades in and out.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(radius::CARD)
                    .border_2()
                    .border_color(p.wait.opacity(lit)),
            );
        div()
            .id(id("approval"))
            .child(body)
            .test_support()
            .into_any_element()
    }

    /// Who asks and the reason they gave, under what Flottille states: nothing for the agent whose
    /// page it is on when it gave none. Any other is always named, and its name opens it.
    fn said(
        &self,
        (id, name): (ElementId, ElementId),
        asker: Option<&Asker>,
        said: Option<&(String, String)>,
        p: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let who = match (asker, said) {
            (_, Some((who, _))) => who.clone(),
            (Some(asker), None) => asker.asks.clone(),
            (None, None) => return None,
        };
        let reason = said.map(|(_, reason)| reason.clone());
        let label = match &reason {
            Some(reason) => format!("{who}: {reason}"),
            None => who.clone(),
        };
        let who = match asker {
            None => div()
                .flex_none()
                .text_color(p.mute)
                .child(SharedString::from(who))
                .into_any_element(),
            Some(asker) => {
                // A name that is not said leaves the whole phrase to open it.
                let (before, shown, after) = match who.split_once(&format!("“{}”", asker.name))
                {
                    Some((before, after)) => (
                        format!("{before}“"),
                        asker.name.clone(),
                        format!("”{after}"),
                    ),
                    None => (String::new(), who.clone(), String::new()),
                };
                let words = |said: String| {
                    (!said.is_empty()).then(|| {
                        div()
                            .flex_none()
                            .text_color(p.mute)
                            .child(SharedString::from(said))
                    })
                };
                let opens = asker.clone();
                let focus = ElementId::NamedChild(std::sync::Arc::new(name.clone()), "stop".into());
                let focus = stop(focus, window, cx);
                let ring = ring(name.clone(), &focus, window, cx);
                let link = div()
                    .id(name)
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .medium()
                    .cursor_pointer()
                    .aria_label(say!("waiting.open_asker", name = shown))
                    .track_focus(&focus)
                    .rounded(radius::SMALL)
                    .border_1()
                    .border_color(p.ring_ink().opacity(ring))
                    .child(SharedString::from(shown))
                    .presses(cx.listener(move |this, _, window, cx| {
                        let opens = opens.clone();
                        // The page brings this stack up to what it shows then: once it is free.
                        let page = this.page.clone();
                        window.defer(cx, move |window, cx| {
                            page.update(cx, |page, cx| page.open_asker(&opens, window, cx))
                                .ok();
                        });
                    }));
                div()
                    .min_w_0()
                    .flex()
                    .children(words(before))
                    .child(hoverable(link, move |d, t| {
                        d.text_color(mix(p.text, p.mute, t))
                    }))
                    .children(words(after))
                    .into_any_element()
            }
        };
        // The page's own agent and its reason on one line, as they are short; another's under it.
        let line = div()
            .id(id)
            .min_w_0()
            .flex()
            .reads(SharedString::from(label));
        let line = match asker {
            None => line.gap(space::SM),
            Some(_) => line.flex_col().gap(step::HAIR),
        };
        Some(
            line.child(who)
                .children(reason.map(|reason| {
                    div()
                        .min_w_0()
                        .whitespace_normal()
                        .child(SharedString::from(reason))
                }))
                .test_support()
                .into_any_element(),
        )
    }

    /// The card of a request for a vault entry: its entry, where the secret goes, its project and
    /// its reason on lines, "Details" for the rest, then Dismiss and New entry in the place of No
    /// and the action.
    fn vault_card(
        &self,
        held: &HeldAsk,
        off: Option<&str>,
        p: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let HeldAsk {
            key,
            ask,
            source,
            asker,
        } = held;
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
        let on_details = stop(crate::vault_ask::part(key, "details-stop"), window, cx);
        let buttons = crate::vault_ask::buttons(key, machine, ask, off.is_some(), shell, cx);
        let buttons: Vec<Button> = (buttons.into_iter().enumerate())
            .map(|(at, button)| {
                let focus = crate::vault_ask::part(key, &format!("stop-{at}"));
                button.track_focus(&stop(focus, window, cx))
            })
            .collect();
        let title = match (&ask.proposal, ask.proposes()) {
            (Some(VaultProposal::Remove { .. }), _) => say!("waiting.vault.remove"),
            (Some(VaultProposal::Merge { .. }), _) => say!("waiting.vault.merge"),
            (None, true) => say!("waiting.vault.edit"),
            (None, false) => say!("waiting.vault.ask"),
        };
        let head = head(
            match &ask.proposal {
                Some(VaultProposal::Remove { .. }) => Icon::Trash,
                _ => glyphs::LOCK,
            },
            div()
                .id(crate::vault_ask::part(key, "title"))
                .min_w_0()
                .text_reading()
                .semibold()
                .reads(title)
                .child(title)
                .test_support(),
            Some(
                div()
                    .pt(space::XS)
                    .flex()
                    .flex_col()
                    .gap(space::XS)
                    .children(crate::vault_ask::lines(key, ask, p)),
            ),
            p,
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
                say!("waiting.vault.source", who = source, number = number),
                p,
            ));
        let toggle = details_toggle(
            crate::vault_ask::part(key, "details"),
            open,
            turn,
            p,
            ring(
                crate::vault_ask::part(key, "details"),
                &on_details,
                window,
                cx,
            ),
            &on_details,
            cx.listener({
                let key = key.clone();
                move |this, _, _, cx| this.toggle_ask_details(key.clone(), cx)
            }),
        );
        let said = self.said(
            (
                crate::vault_ask::part(key, "said"),
                crate::vault_ask::part(key, "asker"),
            ),
            asker.as_ref(),
            None,
            p,
            window,
            cx,
        );
        let body = div()
            .id(crate::vault_ask::part(key, "card"))
            .capture_any_mouse_down(keep_the_focus)
            .flex()
            .flex_col()
            .p(space::LG)
            .rounded(radius::CARD)
            .bg(p.wait_bg)
            .border_1()
            .border_color(held_tones(p).card_edge)
            .child(head)
            .child(
                div()
                    .pl(asked::INSET)
                    .flex()
                    .flex_col()
                    .children(said.map(|said| div().pt(space::SM).child(said)))
                    .child(
                        presence(
                            ElementId::Name(format!("vault-ask-more-block-{key}").into()),
                            open,
                            details,
                        )
                        .space(space::XS),
                    )
                    .child(
                        div()
                            .pt(step::WIDE)
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(space::SM)
                            .child(div().flex_1().child(toggle))
                            .children(buttons),
                    )
                    .child(off_line(
                        crate::vault_ask::part(key, "off"),
                        off,
                        self.page.clone(),
                        p,
                        window,
                        cx,
                    )),
            );
        div()
            .id(ElementId::Name(format!("vault-ask-{key}").into()))
            .child(body)
            .test_support()
            .into_any_element()
    }

    /// `allows`, the action, on a card that needs files: Try again once a step failed, its word
    /// fading as it changes. A device that may only view signs no share: it is off, and says why.
    #[allow(clippy::too_many_arguments)]
    fn allow_button(
        &self,
        key: &RequestKey,
        needs: Needs,
        allows: String,
        busy: bool,
        on_act: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = |part: &str| ElementId::Name(format!("{part}-{key}").into());
        let label: SharedString = match self.runs.get(key).is_some_and(Run::failed) {
            true => say!("waiting.again").into(),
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
            .track_focus(on_act)
            .disabled(busy || viewer.is_some())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.allow_sharing(key.clone(), needs.clone(), cx)
            }));
        if let Some(viewer) = viewer {
            button = button.tooltip(viewer.line);
        }
        div().opacity(shown).child(button).into_any_element()
    }

    /// A step failed: the stack will scroll to the card's error and buttons once the error has
    /// unfolded and the card is as tall as it will be.
    fn reveal_after_unfold(&mut self, key: RequestKey, cx: &mut Context<Self>) {
        let measured = cx.background_executor().now() + UNFOLDED;
        self.reveal = Some((key, Reveal::Buttons, measured));
    }

    /// The stack scrolls, once, to a card (the buttons of a failed one, or the one the user was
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
            // It is measured once it is drawn.
            self.reveal = Some((key, what, now + UNFOLDED));
            window.request_animation_frame();
            return;
        };
        let frame = self.scroll.bounds();
        let offset = self.scroll.offset();
        let move_by = match what {
            // The buttons are at the card's bottom: it is brought up to the stack's bottom.
            Reveal::Buttons => match card.bottom() - frame.bottom() {
                below if below > px(0.) => below + space::SM,
                _ => return,
            },
            // A card in sight stays where it is; one out of it is brought to the stack's top.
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

    /// What the stack draws, the oldest first, with the place of the question the dock shows, asked
    /// at `question` (`None`: it shows none). `leaving`: the stack goes down with what it held.
    pub(crate) fn rows(
        &mut self,
        question: Option<u64>,
        leaving: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<StackRow> {
        if !leaving {
            let mut held: Vec<(u64, String, Held)> = (self.cards.iter())
                .map(|card| {
                    (
                        card.at,
                        card.key.to_string(),
                        Held::Request(Box::new(card.clone())),
                    )
                })
                .chain(self.asks.iter().map(|held| {
                    let key = format!("vault-{}", held.key);
                    (held.ask.at, key, Held::Vault(Box::new(held.clone())))
                }))
                .collect();
            held.extend(question.map(|at| (at, "question".to_owned(), Held::Question)));
            // Of one instant, they stay as they were listed.
            held.sort_by_key(|(at, ..)| *at);
            self.list.sync(
                held.into_iter().map(|(_, key, held)| (key, held)),
                cx.background_executor().now(),
                cx.reduce_motion(),
            );
        }
        let p = palette(cx);
        let listed: Vec<(String, Held, Placement)> = self
            .list
            .rows()
            .map(|row| (row.key.to_owned(), row.value.clone(), row.placement))
            .collect();
        self.scroll_to_reveal(&listed, window, cx);
        listed
            .into_iter()
            .map(|(key, held, placement)| StackRow {
                id: ElementId::Name(format!("waiting-item-{key}").into()),
                placement,
                card: match &held {
                    Held::Request(card) => {
                        let off = self.off(&card.key, cx);
                        Some(self.card(card, off.as_deref(), p, window, cx))
                    }
                    Held::Vault(held) => {
                        let off = self.off(&held.key, cx);
                        Some(self.vault_card(held, off.as_deref(), p, window, cx))
                    }
                    Held::Question => None,
                },
            })
            .collect()
    }

    /// The machine `key` was asked on, while it is off.
    fn off(&self, key: &RequestKey, cx: &gpui_kit::App) -> Option<String> {
        let page = self.page.upgrade()?;
        let page = page.read(cx);
        page.off(page.machine_of(key), cx)
    }
}

/// A press on a card leaves the focus where it is: in the words being typed.
fn keep_the_focus(_: &gpui_kit::MouseDownEvent, window: &mut Window, _: &mut gpui_kit::App) {
    window.prevent_default();
}

/// The head of a card: the icon of its kind in its seat, its title, and what is said under it.
fn head(
    kind: Icon,
    title: impl IntoElement,
    under: Option<impl IntoElement>,
    p: Palette,
) -> gpui_kit::Div {
    div()
        .flex()
        .flex_wrap()
        .items_start()
        .gap(asked::BESIDE)
        .child(
            div()
                .flex_none()
                .size(asked::SEAT)
                .rounded(asked::CORNER)
                .bg(p.wait.opacity(asked::TINT))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(kind).size(asked::ICON).text_color(p.wait)),
        )
        .child(
            div()
                .flex_1()
                .min_w(asked::LINE)
                .child(title)
                .children(under.map(|under| div().pt(step::HAIR).child(under))),
        )
}

/// Why the buttons of a card are off, while its machine is: it unfolds under them, and folds away
/// once the machine is back.
pub(crate) fn off_line(
    id: ElementId,
    off: Option<&str>,
    page: WeakEntity<SessionPage>,
    p: Palette,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) -> impl IntoElement + use<> {
    let focus = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "stop".into());
    let focus = stop(focus, window, cx);
    let said = off.map(|machine| SharedString::from(say!("waiting.off", machine = machine)));
    let block = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "block".into());
    let machines = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "machines".into());
    presence_of(block, said, move |said| {
        div()
            .pt(step::WIDE)
            .child(
                div()
                    .border_t_1()
                    .border_color(p.text.opacity(asked::RULE))
                    .pt(step::SNUG)
                    .flex()
                    .items_center()
                    .gap(step::SNUG)
                    .text_interface()
                    .child(
                        icon(glyphs::MACHINES)
                            .size(asked::OFF)
                            .flex_none()
                            .text_color(p.mute),
                    )
                    .child(
                        div()
                            .id(id)
                            .flex_1()
                            .min_w_0()
                            .reads(said.clone())
                            .child(said)
                            .test_support(),
                    )
                    .child(
                        Button::quiet(machines, say!("bot_page.off.machines"))
                            .track_focus(&focus)
                            .on_click(move |_, window, cx| {
                                let shell = page.upgrade().map(|page| page.read(cx).shell());
                                if let Some(shell) = shell.and_then(|shell| shell.upgrade()) {
                                    shell.update(cx, |shell, cx| {
                                        shell.open_settings_at(
                                            crate::settings::Reveal::Machines,
                                            window,
                                            cx,
                                        )
                                    });
                                }
                            }),
                    ),
            )
            .into_any_element()
    })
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

/// How far the ring of the keyboard is shown around what `focus` is on: a click shows none.
fn ring(id: ElementId, focus: &FocusHandle, window: &mut Window, cx: &mut gpui_kit::App) -> f32 {
    let on = focus.is_focused(window) && window.last_input_was_keyboard();
    let id = ElementId::NamedChild(std::sync::Arc::new(id), "ring".into());
    fade(id, on, HOVER, window, cx)
}

/// The "Details" row of a card: its chevron turns as it opens, its ink fades on the hover.
fn details_toggle(
    id: ElementId,
    open: bool,
    turn: f32,
    p: Palette,
    ring: f32,
    focus: &FocusHandle,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let row = div()
        .id(id)
        .aria_expanded(open)
        .aria_label(say!("waiting.details"))
        .track_focus(focus)
        .rounded(radius::SMALL)
        .border_1()
        .border_color(p.ring_ink().opacity(ring))
        .flex()
        .items_center()
        .gap(space::XS)
        .text_detail()
        .cursor_pointer()
        .child(say!("waiting.details"))
        .child(
            icon(Icon::Chevron)
                .size(px(11.))
                .text_color(p.faint)
                .with_transformation(Transformation::rotate(radians(PI * (1.0 - turn)))),
        )
        .presses(on_click);
    hoverable(row, move |d, t| d.text_color(mix(p.faint, p.text, t)))
}

/// What the stack scrolls to on a card.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reveal {
    /// A failed card's error and buttons, at its bottom.
    Buttons,
    /// A card the user was sent to.
    Card,
}

/// How long a failure's line takes to unfold, and a frame more: the card is measured after it.
const UNFOLDED: Duration = Duration::from_millis(PANEL.as_millis() as u64 + 32);

/// The tones of a request held for the user, on its card and on the conversation's line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HeldTones {
    /// Its words.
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
    fn the_card_and_the_conversation_line_agree() {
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

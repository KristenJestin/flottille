//! The update of another machine of the user's, from this one (`docs/remote.md`, "The version"):
//! what each says of its own (`update.show`, read by its bell link), what is asked of it
//! (`update.download`, then `update.restart` once nothing works there), and the button that says it
//! on the machine's row, in place of its number.
//!
//! What moves: the button fades in and out over `PANEL`, its words fade to the next ones
//! (`changing`), what it opens is the kit's `Popover`.

use std::collections::HashMap;
use std::time::Duration;

use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Align, Button, Icon, Popover, Toast, changing, fade, icon, palette, space, toast,
};
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Role,
    SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _, WeakEntity, Window,
    div, px,
};
use serde_json::{Value, json};

use crate::a11y::Told as _;
use crate::design::{Scale as _, radius, step};
use crate::machines::{Ask, Machine, Machines};
use crate::machines_page::MachinesSection;
use crate::sentences::say;
use crate::settings::card::part;

/// A restart that has not begun after this waits for what goes on there.
const AT_ONCE: Duration = Duration::from_secs(3);
/// How long a machine that answers again may take to say its new version.
const LINKED: Duration = Duration::from_secs(30);
/// How long a machine that restarts may be away: its bots may compact before it goes.
const BACK: Duration = Duration::from_secs(5 * 60);

/// What `update.show` of a machine says, as far as its row needs it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Told {
    latest: Option<String>,
    /// What its restart applies.
    staged: Option<String>,
    downloading: bool,
    download_failed: Option<String>,
    refused: Option<String>,
    /// Its restart waits until nothing works there.
    waits: bool,
    /// It takes the update from another machine: one of before says nothing of what it can install.
    takes: bool,
    cannot_install: Option<String>,
}

impl Told {
    fn of(value: &Value) -> Self {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        Self {
            latest: text("latest"),
            staged: text("staged").or_else(|| text("installed")),
            downloading: value["downloading"].is_object(),
            download_failed: text("download_failed"),
            refused: text("refused"),
            waits: value["restart"] == "idle",
            takes: value.get("cannot_install").is_some(),
            cannot_install: text("cannot_install"),
        }
    }

    /// The version ready for it in its own channel.
    fn ready(&self) -> Option<&String> {
        self.latest.as_ref().or(self.staged.as_ref())
    }

    fn is_staged(&self) -> bool {
        self.staged.is_some()
            && self
                .latest
                .as_ref()
                .is_none_or(|l| Some(l) == self.staged.as_ref())
    }

    fn failure(&self) -> Option<Failure> {
        match (&self.download_failed, &self.refused) {
            (Some(why), _) => Some(Failure::of_download(why)),
            (None, Some(why)) => Some(Failure::Other(Some(why.clone()))),
            _ => None,
        }
    }
}

/// Why a machine was not updated.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Failure {
    Download,
    /// What it received is not what was published.
    File,
    /// Anything else, in the words of its daemon when it said some.
    Other(Option<String>),
}

impl Failure {
    fn of_download(why: &str) -> Self {
        let file = ["SHA-256", "binary", "unpack"];
        match file.iter().any(|said| why.contains(said)) {
            true => Self::File,
            false => Self::Download,
        }
    }
}

/// Why a machine is updated by hand.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Hand {
    /// Linked, and of before the call.
    TooOld,
    /// It speaks an older protocol: it is not linked.
    Apart,
    /// It cannot install a version by itself, in the words of its daemon.
    Cannot(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum State {
    Ready,
    ByHand(Hand),
    Going,
    Waits,
    Failed(Failure),
}

/// What was asked of a machine, until it is at its new version or is not.
#[derive(Debug)]
struct Asked {
    /// The version it had.
    from: Option<String>,
    began: bool,
    restarting: bool,
    /// It was seen waiting to restart, or gone: what it says next is of after.
    left: bool,
    /// It did not restart at once: it waits.
    settled: bool,
    gone: bool,
    back: bool,
}

/// What comes next for what was asked.
#[derive(Debug, PartialEq)]
enum Next {
    Wait,
    Restart,
    /// It answers again: its new version is to come.
    Back,
    Stop,
    Fail(Failure),
}

impl Asked {
    fn next(&mut self, told: &Told) -> Next {
        if self.restarting {
            if told.waits {
                self.left = true;
                return Next::Wait;
            }
            return match (self.left, &told.refused) {
                (false, _) => Next::Wait,
                (true, Some(why)) => Next::Fail(Failure::Other(Some(why.clone()))),
                (true, None) => Next::Back,
            };
        }
        if told.downloading {
            self.began = true;
            return Next::Wait;
        }
        if told.is_staged() || self.began && told.staged.is_some() {
            return Next::Restart;
        }
        match (&told.download_failed, self.began) {
            (Some(why), _) => Next::Fail(Failure::of_download(why)),
            // Cancelled there.
            (None, true) => Next::Stop,
            (None, false) => Next::Wait,
        }
    }
}

/// The updates of the other machines, by their names.
#[derive(Default)]
pub(crate) struct Updates {
    told: HashMap<String, Told>,
    asked: HashMap<String, Asked>,
    failed: HashMap<String, Failure>,
}

impl Updates {
    fn state(&self, machine: &Machine) -> Option<State> {
        if machine.is_apart() {
            return (machine.behind == Some(true)).then_some(State::ByHand(Hand::Apart));
        }
        let told = self.told.get(&machine.name);
        if let Some(asked) = self.asked.get(&machine.name) {
            let waits = asked.settled && told.is_some_and(|told| told.waits);
            return Some(if waits { State::Waits } else { State::Going });
        }
        let told = told.filter(|_| machine.online())?;
        if told.waits {
            return Some(State::Waits);
        }
        if told.downloading {
            return Some(State::Going);
        }
        let ready = told.ready().is_some();
        if !told.takes {
            return ready.then_some(State::ByHand(Hand::TooOld));
        }
        if let Some(why) = told.cannot_install.as_ref().filter(|_| ready) {
            return Some(State::ByHand(Hand::Cannot(why.clone())));
        }
        let failed = self.failed.get(&machine.name).cloned();
        match failed.or_else(|| told.failure()) {
            Some(why) => Some(State::Failed(why)),
            None => ready.then_some(State::Ready),
        }
    }
}

/// What the button of a row and what it opens say.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Said {
    pub(crate) state: State,
    name: String,
    /// Its version, this computer's, and the one ready for it.
    was: String,
    this: String,
    next: String,
    behind: bool,
}

impl MachinesSection {
    /// What the row of `machine` says of its update. Only a machine that runs the user's bots may
    /// update another: of this one, when it does not, there is nothing to press.
    pub(crate) fn update_of(&self, machine: &Machine) -> Option<Said> {
        let read = self.machines()?;
        let state = self.updates.state(machine)?;
        let presses = matches!(state, State::Ready | State::Going | State::Failed(_));
        if presses && !may_update(read) {
            return None;
        }
        let told = self.updates.told.get(&machine.name);
        Some(Said {
            state,
            name: machine.name.clone(),
            was: machine.version.clone().unwrap_or_default(),
            this: read.this_version.clone().unwrap_or_default(),
            next: told.and_then(Told::ready).cloned().unwrap_or_default(),
            behind: machine.behind == Some(true),
        })
    }

    /// Whether the number of `machine` is said: it is an old one, or a newer one is ready for it.
    pub(crate) fn is_older(&self, machine: &Machine) -> bool {
        let told = self.updates.told.get(&machine.name);
        machine.behind == Some(true) || told.is_some_and(|told| told.ready().is_some())
    }

    /// How many machines are to be updated: those that wait for their work to end ask nothing.
    pub(crate) fn to_update(&self) -> usize {
        let Some(read) = self.machines().filter(|read| read.off.is_none()) else {
            return 0;
        };
        let machines = read.machines.iter();
        machines
            .filter_map(|machine| self.updates.state(machine))
            .filter(|state| *state != State::Waits)
            .count()
    }

    /// Updates `name`: its next version is downloaded there, then it restarts once nothing works.
    pub(crate) fn start_update(&mut self, name: &str, cx: &mut Context<Self>) {
        let machine = self.machines().and_then(|read| read.machine(name));
        let Some(from) = machine.map(|machine| machine.version.clone()) else {
            return;
        };
        self.updates.failed.remove(name);
        let staged = self.updates.told.get_mut(name).is_some_and(|told| {
            told.download_failed = None;
            told.refused = None;
            told.is_staged()
        });
        self.updates.asked.insert(
            name.to_owned(),
            Asked {
                from,
                began: false,
                restarting: false,
                left: false,
                settled: false,
                gone: false,
                back: false,
            },
        );
        match staged {
            true => self.restart_there(name, cx),
            false => self.ask_update(name, "update.download", json!({})),
        }
        cx.notify();
    }

    fn ask_update(&self, name: &str, method: &'static str, params: Value) {
        self.remote().ask(Ask::Update {
            name: name.to_owned(),
            method,
            params,
        });
    }

    fn restart_there(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(asked) = self.updates.asked.get_mut(name) else {
            return;
        };
        asked.restarting = true;
        self.ask_update(name, "update.restart", json!({"when": "idle"}));
        self.later(name, AT_ONCE, cx, |this, name| {
            if let Some(asked) = this.updates.asked.get_mut(name) {
                asked.settled = true;
            }
        });
    }

    /// Does `then` of what was asked of `name`, once `wait` has passed.
    fn later(
        &self,
        name: &str,
        wait: Duration,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &str) + 'static,
    ) {
        let name = name.to_owned();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| {
                then(this, &name);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn not_updated(&mut self, name: &str, why: Failure) {
        if self.updates.asked.remove(name).is_some() {
            self.updates.failed.insert(name.to_owned(), why);
        }
    }

    /// What was asked of `name` was taken, or why not.
    pub(crate) fn update_answered(&mut self, name: &str, done: Result<(), String>) {
        if let Err(why) = done {
            self.not_updated(name, Failure::Other(Some(why)));
        }
    }

    /// `name` said what its update is at.
    pub(crate) fn update_told(&mut self, name: &str, shown: &Value, cx: &mut Context<Self>) {
        let told = Told::of(shown);
        let next = self
            .updates
            .asked
            .get_mut(name)
            .map(|asked| asked.next(&told));
        let same = self.updates.told.get(name) == Some(&told);
        if told.downloading {
            self.updates.failed.remove(name);
        }
        self.updates.told.insert(name.to_owned(), told);
        match next {
            None | Some(Next::Wait) if same => return,
            None | Some(Next::Wait) => {}
            Some(Next::Restart) => self.restart_there(name, cx),
            Some(Next::Stop) => {
                self.updates.asked.remove(name);
            }
            Some(Next::Fail(why)) => self.not_updated(name, why),
            Some(Next::Back) => {
                let asked = self.updates.asked.get_mut(name);
                if asked.is_some_and(|asked| !std::mem::replace(&mut asked.back, true)) {
                    self.later(name, LINKED, cx, |this, name| {
                        let waits = this.updates.told.get(name).is_some_and(|told| told.waits);
                        if !waits {
                            this.not_updated(name, Failure::Other(None));
                        }
                    });
                }
            }
        }
        cx.notify();
    }

    /// The machines were read again: one that was being updated has its new version, or is gone.
    pub(crate) fn updates_read(&mut self, cx: &mut Context<Self>) {
        let Some(read) = self.machines().filter(|read| read.off.is_none()) else {
            return;
        };
        let now: HashMap<String, (bool, Option<String>)> = (read.machines.iter())
            .map(|m| (m.name.clone(), (m.online(), m.version.clone())))
            .collect();
        let online = |name: &String| now.get(name).is_some_and(|(online, _)| *online);
        self.updates.told.retain(|name, _| online(name));
        self.updates.failed.retain(|name, _| online(name));
        let asked: Vec<String> = self.updates.asked.keys().cloned().collect();
        for name in asked {
            let version = now.get(&name).and_then(|(_, version)| version.clone());
            let Some(asked) = self.updates.asked.get_mut(&name) else {
                continue;
            };
            match version {
                Some(version) if asked.from.as_ref() != Some(&version) => {
                    self.updates.asked.remove(&name);
                    // What it said was of the version it had.
                    self.updates.told.remove(&name);
                    let title = say!("settings.subjects.machines.update.done", name = name);
                    let line = say!(
                        "settings.subjects.machines.update.version",
                        version = version
                    );
                    toast(Toast::success(title).detail(line), cx);
                }
                _ if online(&name) => asked.gone = false,
                _ if !asked.restarting => {
                    self.updates.asked.remove(&name);
                }
                _ => {
                    asked.left = true;
                    if !std::mem::replace(&mut asked.gone, true) {
                        self.later(&name, BACK, cx, |this, name| {
                            let asked = this.updates.asked.get(name);
                            if asked.is_some_and(|asked| asked.gone) {
                                this.updates.asked.remove(name);
                            }
                        });
                    }
                }
            }
        }
    }
}

/// Whether this machine may update another: as it runs the user's bots.
fn may_update(read: &Machines) -> bool {
    let this = read
        .members
        .iter()
        .find(|m| Some(&m.name) == read.this.as_ref());
    this.is_some_and(|member| member.role == "runner")
}

/// What the button says last, and what it opens: kept while they fade out.
struct Kept {
    now: Said,
    panel: Said,
}

/// The width of what the button opens.
const WIDTH: Pixels = px(330.);

/// The button of the row of `name`, which says `said` and opens what it means; nothing once it has
/// faded out.
pub(crate) fn control(
    section: WeakEntity<MachinesSection>,
    name: &str,
    said: Option<Said>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let there = part("member-update-there", name);
    let shown = fade(there, said.is_some(), PANEL, window, cx);
    if said.is_none() && shown == 0. {
        return None;
    }
    let first = said.clone();
    let kept = window.use_keyed_state(part("member-update-kept", name), cx, |_, _| {
        first.map(|said| Kept {
            now: said.clone(),
            panel: said,
        })
    });
    if let Some(said) = said
        && (kept.read(cx).as_ref()).is_none_or(|kept| kept.now != said)
    {
        kept.update(cx, |kept, _| {
            let before = kept.take().map(|kept| kept.panel);
            let panel = match said.state {
                State::Going => before.unwrap_or_else(|| said.clone()),
                _ => said.clone(),
            };
            *kept = Some(Kept { now: said, panel });
        });
    }
    let going = kept.read(cx).as_ref()?.now.state == State::Going;
    let (held, holds, named, button) = (
        kept.clone(),
        kept,
        name.to_owned(),
        part("member-update", name),
    );
    let popover = window.use_keyed_state(part("member-update-popover", name), cx, |_, cx| {
        let popover = cx.entity().downgrade();
        let (panel, label) = (part("member-update-panel", &named), named.clone());
        Popover::new(
            panel,
            move |open, toggle, _, cx| {
                let Some(said) = held.read(cx).as_ref().map(|kept| kept.now.clone()) else {
                    return div().into_any_element();
                };
                let button = button.clone();
                let change = part("member-update-change", &said.name);
                let words = said.word();
                changing(change, words, move |words| {
                    let button = match said.state {
                        State::Going | State::Waits => Button::quiet(button, words),
                        _ => Button::secondary(button, words),
                    };
                    let button = match said.state {
                        State::Waits => button.leading(Icon::Clock),
                        State::Failed(_) => button.leading(Icon::Warning),
                        _ => button,
                    };
                    button
                        .expanded(open)
                        .disabled(said.state == State::Going)
                        .track_focus(toggle.focus())
                        .on_click(move |_, window, cx| toggle.call(window, cx))
                        .into_any_element()
                })
                .into_any_element()
            },
            move |window, cx| {
                let said = holds.read(cx).as_ref().map(|kept| kept.panel.clone());
                match said {
                    Some(said) => panel_of(said, &section, &popover, window, cx),
                    None => div().into_any_element(),
                }
            },
            cx,
        )
        .align(Align::Start)
        .label(label)
    });
    // What it said is no more: it goes on.
    if going && popover.read(cx).is_open() {
        let popover = popover.clone();
        window.defer(cx, move |window, cx| {
            popover.update(cx, |popover, cx| popover.close(window, cx));
        });
    }
    Some(
        div()
            .flex_none()
            .opacity(shown)
            .child(popover)
            .into_any_element(),
    )
}

impl Said {
    fn word(&self) -> &'static str {
        match self.state {
            State::Ready => say!("settings.subjects.machines.update.ready"),
            State::ByHand(_) => say!("settings.subjects.machines.update.by_hand"),
            State::Going => say!("settings.subjects.machines.update.going"),
            State::Waits => say!("settings.subjects.machines.update.waits"),
            State::Failed(_) => say!("settings.subjects.machines.update.failed"),
        }
    }

    fn title(&self) -> String {
        let name = &self.name;
        match self.state {
            State::Ready | State::Going => {
                say!("settings.subjects.machines.update.ready_title", name = name)
            }
            State::ByHand(_) => {
                say!(
                    "settings.subjects.machines.update.by_hand_title",
                    name = name
                )
            }
            State::Waits => say!("settings.subjects.machines.update.waits_title", name = name),
            State::Failed(_) => {
                say!(
                    "settings.subjects.machines.update.failed_title",
                    name = name
                )
            }
        }
    }

    fn sentences(&self) -> Vec<SharedString> {
        let (was, this) = (&self.was, &self.this);
        let first: String = match &self.state {
            State::Ready | State::Going if self.behind => say!(
                "settings.subjects.machines.update.ready_line",
                was = was,
                this = this
            ),
            State::Ready | State::Going => say!(
                "settings.subjects.machines.update.ready_newer",
                was = was,
                next = self.next
            ),
            State::ByHand(Hand::TooOld) => {
                say!("settings.subjects.machines.update.too_old", was = was)
            }
            State::ByHand(Hand::Apart) => {
                say!("settings.subjects.machines.update.apart", was = was)
            }
            State::ByHand(Hand::Cannot(_)) => {
                say!("settings.subjects.machines.update.cannot", was = was)
            }
            State::Waits => say!("settings.subjects.machines.update.waits_line").to_owned(),
            State::Failed(Failure::Download) => {
                say!("settings.subjects.machines.update.not_downloaded").to_owned()
            }
            State::Failed(Failure::File) => {
                say!("settings.subjects.machines.update.not_checked").to_owned()
            }
            State::Failed(Failure::Other(_)) => {
                say!("settings.subjects.machines.update.not_finished").to_owned()
            }
        };
        let works = matches!(self.state, State::Failed(_))
            .then(|| say!("settings.subjects.machines.update.still_works", was = was));
        let said = [Some(first), works].into_iter().flatten();
        said.map(SharedString::from).collect()
    }

    /// Under the sentences, smaller: what it costs, or the words of its daemon.
    fn small(&self) -> Option<SharedString> {
        match &self.state {
            State::Ready | State::Going => {
                Some(say!("settings.subjects.machines.update.restarts").into())
            }
            State::ByHand(Hand::Cannot(why)) | State::Failed(Failure::Other(Some(why))) => {
                Some(why.clone().into())
            }
            _ => None,
        }
    }

    /// What to do there, a step after the other, with the picture of what is pressed.
    fn steps(&self) -> Vec<(SharedString, Option<Icon>)> {
        if !matches!(self.state, State::ByHand(Hand::TooOld | Hand::Apart)) {
            return Vec::new();
        }
        let open = say!("settings.subjects.machines.update.open", name = self.name);
        let mut steps = vec![(open.into(), None)];
        match has_the_arrow(&self.was) {
            true => steps.extend([
                (
                    say!("settings.subjects.machines.update.arrow").into(),
                    Some(crate::glyphs::UPDATE),
                ),
                (
                    say!("settings.subjects.machines.update.download").into(),
                    None,
                ),
            ]),
            false => steps.push((say!("settings.subjects.machines.update.press").into(), None)),
        }
        steps
    }

    /// What its button does, when there is something to press.
    fn verb(&self) -> Option<&'static str> {
        match self.state {
            State::Ready | State::Going => Some(say!("settings.subjects.machines.update.ready")),
            State::Failed(_) => Some(say!("settings.subjects.machines.update.again")),
            _ => None,
        }
    }
}

/// Whether the window of the version `was` has its update under an arrow at its top: those before
/// 0.8.
fn has_the_arrow(was: &str) -> bool {
    let mut numbers = was.split(['.', '-']).map(|n| n.parse::<u64>().unwrap_or(0));
    (numbers.next(), numbers.next()) < (Some(0), Some(8))
}

fn panel_of(
    said: Said,
    section: &WeakEntity<MachinesSection>,
    popover: &WeakEntity<Popover>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let name = said.name.clone();
    let title = SharedString::from(said.title());
    let text = |id: String, words: SharedString| {
        div()
            .id(gpui_kit::ElementId::Name(id.into()))
            .reads(words.clone())
            .child(words)
            .test_support()
    };
    let sentences = said.sentences().into_iter().enumerate();
    let sentences = sentences.map(|(n, words)| {
        text(format!("member-update-says-{name}-{n}"), words)
            .text_interface()
            .text_color(p.text)
    });
    let small = said.small().map(|words| {
        text(format!("member-update-small-{name}"), words)
            .text_detail()
            .text_color(p.mute)
    });
    let steps = said.steps();
    let by_hand = (!steps.is_empty()).then(|| {
        let steps = steps.into_iter().enumerate().map(|(n, (words, glyph))| {
            div()
                .flex()
                .items_start()
                .gap(space::SM)
                .text_interface()
                .text_color(p.text)
                .child(
                    div()
                        .flex_none()
                        .text_color(p.faint)
                        .child(format!("{}.", n + 1)),
                )
                .child(text(format!("member-update-step-{name}-{n}"), words).min_w_0())
                .children(glyph.map(|glyph| {
                    icon(glyph)
                        .flex_none()
                        .mt(step::HAIR)
                        .size(space::LG)
                        .text_color(p.text)
                }))
        });
        let command = crate::programs::command_row(
            format!("member-update-command-{name}"),
            say!("settings.subjects.machines.update.command").into(),
            p,
        );
        div()
            .flex()
            .flex_col()
            .gap(step::TIGHT)
            .children(steps)
            .child(
                div()
                    .pt(step::TIGHT)
                    .text_detail()
                    .text_color(p.mute)
                    .child(say!("settings.subjects.machines.update.terminal")),
            )
            .child(
                div()
                    .px(space::MD)
                    .py(space::SM)
                    .rounded(radius::CONTROL)
                    .bg(p.card2)
                    .child(command),
            )
    });
    let go = said.verb().map(|verb| {
        let focus = window
            .use_keyed_state(part("member-update-go-focus", &name), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let (section, popover, name) = (section.clone(), popover.clone(), name.clone());
        let button = Button::primary(part("member-update-go", &name), verb)
            .track_focus(&focus)
            .on_click(move |_, window, cx| {
                popover
                    .update(cx, |popover, cx| popover.close(window, cx))
                    .ok();
                section
                    .update(cx, |section, cx| section.start_update(&name, cx))
                    .ok();
            });
        div().pt(step::TIGHT).flex().justify_end().child(button)
    });
    div()
        .id(part("member-update-body", &name))
        .w(WIDTH)
        .p(space::SM)
        .flex()
        .flex_col()
        .gap(space::SM)
        .child(
            div()
                .id(part("member-update-title", &name))
                .role(Role::Heading)
                .aria_label(title.clone())
                .aria_level(3)
                .text_heading()
                .text_color(p.text)
                .child(title)
                .test_support(),
        )
        .children(sentences)
        .children(small)
        .children(by_hand)
        .children(go)
        .test_support()
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine(state: &str, behind: Option<bool>) -> Machine {
        Machine {
            name: "server".to_owned(),
            fingerprint: String::new(),
            state: state.to_owned(),
            since: None,
            reason: None,
            role: Some("runner".to_owned()),
            linked: state == "online",
            projects: None,
            version: Some("0.7.10".to_owned()),
            behind,
        }
    }

    fn told(shown: Value) -> Updates {
        let told = HashMap::from([("server".to_owned(), Told::of(&shown))]);
        Updates {
            told,
            ..Updates::default()
        }
    }

    fn asked() -> Asked {
        Asked {
            from: Some("0.7.10".to_owned()),
            began: false,
            restarting: false,
            left: false,
            settled: false,
            gone: false,
            back: false,
        }
    }

    #[test]
    fn a_machine_says_its_update_only_when_a_version_is_ready_for_it() {
        let online = machine("online", Some(true));
        let of = |shown: Value| told(shown).state(&online);
        // Another build than this one is no reason by itself.
        assert_eq!(of(json!({"latest": null, "cannot_install": null})), None);
        let ready = json!({"latest": "0.8.0", "cannot_install": null});
        assert_eq!(of(ready.clone()), Some(State::Ready));
        assert_eq!(told(ready).state(&machine("offline", Some(true))), None);
        // One of before says nothing of what it can install.
        assert_eq!(
            of(json!({"latest": "0.8.0"})),
            Some(State::ByHand(Hand::TooOld))
        );
        assert_eq!(
            of(json!({"staged": "0.8.0", "restart": "idle", "cannot_install": null})),
            Some(State::Waits)
        );
        let why = "no build is published for it";
        assert_eq!(
            of(json!({"latest": "0.8.0", "cannot_install": why})),
            Some(State::ByHand(Hand::Cannot(why.to_owned())))
        );
    }

    #[test]
    fn a_machine_of_an_older_protocol_is_updated_by_hand_and_one_of_a_newer_one_is_not() {
        let none = Updates::default();
        let apart = |behind| none.state(&machine("needs an update", Some(behind)));
        assert_eq!(apart(true), Some(State::ByHand(Hand::Apart)));
        assert_eq!(apart(false), None);
    }

    #[test]
    fn a_failure_says_what_failed() {
        let of = |why: &str| {
            let shown = json!({"latest": "0.8.0", "download_failed": why, "cannot_install": null});
            told(shown).state(&machine("online", None))
        };
        assert_eq!(
            of("cannot read https://example.net/x: timed out"),
            Some(State::Failed(Failure::Download))
        );
        let file = "the SHA-256 sum of x is not the one published: nothing was staged";
        assert_eq!(of(file), Some(State::Failed(Failure::File)));
    }

    #[test]
    fn what_was_asked_goes_from_the_download_to_the_restart() {
        let mut asked = asked();
        let mut next = |shown: Value| {
            let next = asked.next(&Told::of(&shown));
            asked.restarting |= next == Next::Restart;
            next
        };
        assert_eq!(next(json!({"latest": "0.8.0"})), Next::Wait);
        let downloading = json!({"latest": "0.8.0", "downloading": {"done": 1, "total": null}});
        assert_eq!(next(downloading), Next::Wait);
        let staged = json!({"latest": "0.8.0", "staged": "0.8.0"});
        assert_eq!(next(staged.clone()), Next::Restart);
        // Said before it took the restart.
        assert_eq!(next(staged), Next::Wait);
        assert_eq!(
            next(json!({"staged": "0.8.0", "restart": "idle"})),
            Next::Wait
        );
        assert_eq!(next(json!({"latest": null})), Next::Back);
        assert_eq!(
            next(json!({"refused": "it does not start"})),
            Next::Fail(Failure::Other(Some("it does not start".to_owned())))
        );
    }

    #[test]
    fn a_download_cancelled_there_stops_what_was_asked() {
        let mut asked = asked();
        asked.next(&Told::of(&json!({"latest": "0.8.0", "downloading": {}})));
        assert_eq!(
            asked.next(&Told::of(&json!({"latest": "0.8.0"}))),
            Next::Stop
        );
    }

    #[test]
    fn the_steps_are_those_of_the_version_it_has() {
        for (was, arrow) in [
            ("0.6.2", true),
            ("0.7.9", true),
            ("0.7.10-beta.3", true),
            ("0.8.0-next.3", false),
            ("0.8.0", false),
            ("1.0.0", false),
        ] {
            assert_eq!(has_the_arrow(was), arrow, "{was}");
        }
    }
}

//! What a session did, a line for each step: what it read, ran or changed, which opens in place.

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius, step, steps};
use crate::glyphs;
use crate::state::AgentState;
use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;

use gpui_design_system::color::mix;
use gpui_design_system::{
    Button, Icon, Item, TextStep, changing, hoverable, icon, palette, path_line, presence,
    presence_of, space, tipped_when_cut, turning,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt as _, Transformation,
    WeakEntity, Window, div, px, radians,
};
use serde_json::Value;

use super::{Row, copy_path, cut_said, thumbnails};
use crate::conversation::{Call, CallState, path_in};
use crate::design::list::BETWEEN;
use crate::sentences::{say, say_count};
use crate::session::SessionPage;
use crate::session::edit::Edit;
use crate::session::rail::workspace::memory_step;
use crate::session::words::seconds;

/// Where a sentence of a step holds what the step is of, which is drawn as code.
const WHAT: char = '\u{1}';

/// A line of a block of steps: one call, or several files read one after the other.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct StepLine {
    /// Its calls, by their place in the block.
    calls: Vec<usize>,
}

/// The lines of a block of steps, each by the id of its first call. A step whose row comes after it
/// (an edit, a command) has none, nor has a link shown, which its card says.
pub(super) fn lines_of(calls: &[Call]) -> Vec<(String, StepLine)> {
    let mut lines: Vec<(String, StepLine)> = Vec::new();
    for (at, call) in calls.iter().enumerate() {
        if call.hidden() || call.is_told() {
            continue;
        }
        match lines.last_mut() {
            Some((_, line)) if together(&calls[line.calls[0]], call) => line.calls.push(at),
            _ => lines.push((call.id.clone(), StepLine { calls: vec![at] })),
        }
    }
    lines
}

/// Whether two calls are one line: files read, or folders listed, with nothing else to say.
fn together(first: &Call, next: &Call) -> bool {
    let plain = |call: &Call| {
        matches!(call.state, CallState::Running | CallState::Done)
            && call.allowed_by.is_none()
            && call.cut.is_none()
            && call.pictures.is_empty()
            && call.path.is_some()
    };
    first.name == next.name
        && matches!(first.name.as_str(), "fs_read" | "fs_list")
        && plain(first)
        && plain(next)
}

/// What a step did, as a sentence with a place for what it is of. None for a tool it has no words
/// for: its line is the tool's name and what it was called with.
fn sentence(call: &Call) -> Option<String> {
    let done = call.state == CallState::Done;
    Some(match (call.name.as_str(), done) {
        ("fs_read", true) => say!("steps.read.done", what = WHAT),
        ("fs_read", false) => say!("steps.read.going", what = WHAT),
        ("fs_list", true) => say!("steps.listed.done", what = WHAT),
        ("fs_list", false) => say!("steps.listed.going", what = WHAT),
        ("fs_write", true) if call.made.is_some() => say!("steps.made", what = WHAT),
        ("fs_write", true) => say!("steps.wrote.done", what = WHAT),
        ("fs_write", false) => say!("steps.wrote.going", what = WHAT),
        ("fs_edit", true) => say!("steps.changed.done", what = WHAT),
        ("fs_edit", false) => say!("steps.changed.going", what = WHAT),
        ("search", true) => say!("steps.searched.done", what = WHAT),
        ("search", false) => say!("steps.searched.going", what = WHAT),
        ("run", true) => say!("steps.ran.done", what = WHAT),
        ("run", false) => say!("steps.ran.going", what = WHAT),
        _ => return None,
    })
}

/// What a step does, in one sentence; none for a tool it has no words for.
pub(crate) fn said(call: &Call) -> Option<String> {
    sentence(call).map(|said| said.replace(WHAT, &what(call)))
}

/// What a step is of: its file, the line it ran, the words it looked for.
fn what(call: &Call) -> String {
    if let Some(path) = &call.path {
        return path.clone();
    }
    let key = match call.name.as_str() {
        "run" => "line",
        "search" => "pattern",
        _ => return call.args.clone(),
    };
    // Arguments cut for their length are no longer JSON: they are said as they are.
    serde_json::from_str::<Value>(&call.args)
        .ok()
        .and_then(|input| input[key].as_str().map(str::to_owned))
        .unwrap_or_else(|| call.args.clone())
}

fn icon_of(call: &Call) -> Icon {
    match call.name.as_str() {
        "fs_read" | "fs_write" | "fs_edit" => Icon::File,
        "fs_list" => Icon::Folder,
        "search" => Icon::Search,
        "run" | "run_status" => Icon::Play,
        "web" => glyphs::GLOBE,
        "forge" | "workspace" => Icon::Branch,
        "tickets" => glyphs::TICKET,
        "memory" | "skills" | "notebook" => glyphs::BOOK,
        "session_send" | "tell" | "ask" | "ask_user" => glyphs::MESSAGE,
        "agent_launch" | "agent_send" | "agent_status" | "agent_stop" => glyphs::AGENTS,
        name if name.starts_with("conn_") => glyphs::PLUG,
        _ => Icon::Settings,
    }
}

/// What makes the buttons of a line, as they show.
type Buttons = Box<dyn FnOnce() -> Vec<Button>>;

/// The line of a step, its parts given: what it opens is under it, in the same block.
pub(in crate::session) struct Line {
    /// The ids of its parts are made from it.
    pub(in crate::session) id: String,
    /// What a click on it is told as.
    pub(in crate::session) toggle: ElementId,
    pub(in crate::session) label: SharedString,
    pub(in crate::session) lead: AnyElement,
    pub(in crate::session) words: AnyElement,
    /// What can be done with it, shown while the pointer is on it or it is open: how many buttons,
    /// and what makes them.
    pub(in crate::session) actions: Option<(usize, Buttons)>,
    pub(in crate::session) ends: Vec<AnyElement>,
    /// Whether it opens on something.
    pub(in crate::session) opens: bool,
    pub(in crate::session) open: bool,
}

impl Line {
    /// The block: its line, then `below`, which is always there, then `body` while it is open, on
    /// one ground.
    pub(in crate::session) fn drawn(
        self,
        below: Vec<AnyElement>,
        body: impl IntoElement,
        press: impl Fn(&mut Window, &mut App) + 'static,
        ground: gpui_kit::Hsla,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = palette(cx);
        let part = |part: &str| ElementId::Name(format!("{}-{part}", self.id).into());
        let open = self.opens && self.open;
        let folded = turning(self.toggle.clone(), open, window, cx);
        let opens = self.opens;
        let chevron = div()
            .id(part("chevron"))
            .flex_none()
            .w(steps::CHEVRON)
            .when(opens, |d| {
                d.child(
                    icon(Icon::Chevron)
                        .size(steps::CHEVRON)
                        .text_color(p.faint)
                        .with_transformation(Transformation::rotate(radians(-FRAC_PI_2 * folded))),
                )
            })
            .test_support();
        let line = div()
            .id(self.toggle)
            .w_full()
            .min_h(steps::LINE)
            .flex()
            .items_center()
            .gap(step::SNUG)
            .px(space::SM)
            .rounded(radius::CONTROL)
            .text_interface()
            .child(
                div()
                    .flex_none()
                    .w(steps::ICON)
                    .flex()
                    .justify_center()
                    .child(self.lead),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(step::TIGHT)
                    .child(self.words),
            );
        let (actions, ends) = (self.actions, self.ends);
        let paint = move |d: gpui_kit::Stateful<gpui_kit::Div>, t: f32| {
            let shown = t.max(1. - folded);
            d.when(opens, |d| {
                // Open, its block is lit already: the line alone is not.
                d.bg(p.hover.opacity(t * folded))
            })
            .text_color(mix(p.mute, p.text, shown))
            .children(actions.map(|(count, make)| {
                div()
                    .flex_none()
                    .w(design::BUTTON * count as f32)
                    .h(design::BUTTON)
                    .flex()
                    .opacity(shown)
                    // Hidden, it holds nothing to click.
                    .when(shown > 0., |d| d.children(make()))
            }))
            .children(ends)
            .child(chevron)
        };
        let line = match opens {
            true => hoverable(
                line.cursor_pointer()
                    .aria_label(self.label)
                    .aria_expanded(open)
                    .presses(move |_, window, cx| press(window, cx)),
                paint,
            ),
            false => hoverable(line.noted(self.label), paint),
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(radius::CARD)
            .bg(ground.opacity(1. - folded))
            .child(line)
            .children(below)
            .child(presence(part("body"), open, body))
            .into_any_element()
    }
}

/// The time a step took, the state it stopped in, who let it through: what its line ends on.
fn ends(call: &Call, id: &dyn Fn(&str) -> ElementId, cx: &App) -> Vec<AnyElement> {
    let p = palette(cx);
    let faint = |part: &str, said: SharedString| {
        div()
            .id(id(part))
            .flex_none()
            .text_small()
            .text_color(p.faint)
            .reads(said.clone())
            .child(said)
            .test_support()
            .into_any_element()
    };
    let allowed = (call.allowed_by.as_ref())
        .map(|by| faint("allowed", say!("steps.allowed_by", who = by).into()));
    let interrupted = (call.state == CallState::Interrupted)
        .then(|| faint("interrupted", say!("steps.interrupted").into()));
    let time = call.duration_ms().map(|ms| {
        div()
            .flex_none()
            .mono_small()
            .text_color(p.faint)
            .child(SharedString::from(seconds(ms)))
            .into_any_element()
    });
    allowed.into_iter().chain(interrupted).chain(time).collect()
}

/// A text a step was given, or gave back, under its line.
fn told(id: ElementId, text: SharedString, ink: gpui_kit::Hsla) -> AnyElement {
    div()
        .id(id)
        .px(space::LG)
        .mono_small()
        .text_color(ink)
        .whitespace_normal()
        .reads(text.clone())
        .child(text)
        .test_support()
        .into_any_element()
}

/// The button that opens the change of `path` beside the talk.
pub(in crate::session) fn beside(
    id: ElementId,
    path: String,
    page: WeakEntity<SessionPage>,
) -> Button {
    Button::icon(id, Icon::PanelRight, say!("steps.beside")).on_click(move |_, _, cx| {
        cx.stop_propagation();
        page.update(cx, |page, cx| page.open_change(Some(&path), cx))
            .ok();
    })
}

impl Row {
    /// A block of steps: a line for each, one under the other.
    pub(super) fn render_steps(
        &mut self,
        calls: &[Call],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        self.step_lines.sync(lines_of(calls), now, reduce);
        let lines: Vec<_> = self
            .step_lines
            .rows()
            .map(|row| (row.key.to_owned(), row.value.clone(), row.placement))
            .collect();
        let rows: Vec<AnyElement> = lines
            .into_iter()
            // A page read again may hold fewer calls than a line that folds away.
            .filter(|(_, line, _)| line.calls.iter().all(|at| *at < calls.len()))
            .map(|(key, line, placement)| {
                let drawn = match line.calls.as_slice() {
                    [at] => self.step(*at, &calls[*at], window, cx),
                    many => self.reads_together(&key, many, calls, window, cx),
                };
                Item::new(
                    ElementId::Name(format!("step-{}-{key}-item", self.at).into()),
                    placement,
                    drawn,
                )
                .gap(BETWEEN)
                .into_any_element()
            })
            .collect();
        div()
            .id(ElementId::Name(format!("row-{}-steps", self.at).into()))
            .role(Role::List)
            .w_full()
            .flex()
            .flex_col()
            .gap(BETWEEN)
            .children(rows)
            .test_support()
            .into_any_element()
    }

    /// What a click on the line `key` does: it opens, or folds away.
    fn turns(&self, key: String, cx: &mut Context<Self>) -> impl Fn(&mut Window, &mut App) + use<> {
        let row = cx.entity().downgrade();
        move |_, cx| {
            let key = key.clone();
            row.update(cx, |row, cx| {
                if !row.opened.remove(&key) {
                    row.opened.insert(key);
                }
                cx.notify();
            })
            .ok();
        }
    }

    /// The ground of what is open.
    fn ground(&self, cx: &App) -> gpui_kit::Hsla {
        let p = palette(cx);
        match self.home.raised {
            true => design::on_raised(p).card,
            false => p.card,
        }
    }

    /// Files read one after the other, or folders listed: one line, which opens on a line for each.
    fn reads_together(
        &mut self,
        key: &str,
        places: &[usize],
        calls: &[Call],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let first = &calls[places[0]];
        // A long file is read by pages: it counts once.
        let mut paths: Vec<&str> = (places.iter())
            .filter_map(|at| calls[*at].path.as_deref())
            .collect();
        paths.sort_unstable();
        paths.dedup();
        let count = paths.len() as u64;
        let said = SharedString::from(match first.name.as_str() {
            "fs_list" => say_count!("steps.folders", count),
            _ => say_count!("steps.files", count),
        });
        let running = (places.iter()).find(|at| calls[**at].state == CallState::Running);
        let (id, open) = (
            format!("steps-{}-{}", self.at, places[0]),
            self.opened.contains(&together_key(key)),
        );
        let lead = match running {
            Some(at) => self.calls[*at].1.clone().into_any_element(),
            None => icon(icon_of(first))
                .size(steps::ICON)
                .text_color(p.faint)
                .into_any_element(),
        };
        let words = changing(
            ElementId::Name(format!("{id}-said").into()),
            said.clone(),
            |said| div().child(said).into_any_element(),
        )
        .into_any_element();
        let toggle = ElementId::Name(format!("{id}-toggle").into());
        // Folded whole, its lines are not made.
        let folded = turning(toggle.clone(), open, window, cx) == 1.;
        let inside: Vec<AnyElement> = (places.iter())
            .filter(|_| open || !folded)
            .map(|at| self.step(*at, &calls[*at], window, cx))
            .collect();
        let body = div()
            .id(ElementId::Name(format!("{id}-list").into()))
            .pl(steps::INDENT - space::SM)
            .pb(space::SM)
            .flex()
            .flex_col()
            .gap(BETWEEN)
            .children(inside)
            .test_support();
        let press = self.turns(together_key(key), cx);
        let ground = self.ground(cx);
        Line {
            toggle,
            id,
            label: said,
            lead,
            words,
            actions: None,
            ends: Vec::new(),
            opens: true,
            open,
        }
        .drawn(Vec::new(), body, press, ground, window, cx)
    }

    /// The call `at` of the block: its line, what is always said of it, and what it opens on.
    fn step(
        &mut self,
        at: usize,
        call: &Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let row = self.at;
        let name = format!("step-{row}-{at}");
        let id = |part: &str| ElementId::Name(format!("step-{row}-{at}-{part}").into());
        let of = what(call);
        let sentence = sentence(call);
        let label = SharedString::from(match &sentence {
            Some(said) => said.replace(WHAT, &of),
            None => format!("{} {of}", call.name),
        });
        let shown = match (&call.path, &sentence) {
            (Some(path), _) => path_line(
                id("path"),
                path,
                design::size_of(TextStep::Code),
                window,
                cx,
            )
            .into_any_element(),
            (None, said) => {
                let line = tipped_when_cut(
                    div()
                        .id(id("args"))
                        .min_w_0()
                        .mono_code()
                        .when(said.is_none(), |d| d.text_color(p.faint))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(SharedString::from(of.clone())),
                    SharedString::from(of.clone()),
                    window,
                    cx,
                )
                .into_any_element();
                // A step of the memory fades to its new words as it answers: `Recalls` becomes
                // `Recalled 6 entries`.
                match call.memory.is_some() {
                    true => changing(
                        id("args-change"),
                        SharedString::from(of.clone()),
                        move |_| line,
                    )
                    .into_any_element(),
                    false => line,
                }
            }
        };
        let words = match &sentence {
            Some(said) => {
                let (before, after) = said.split_once(WHAT).unwrap_or((said, ""));
                let word = |said: &str| {
                    let said = said.trim().to_owned();
                    (!said.is_empty()).then(|| div().flex_none().child(SharedString::from(said)))
                };
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap(step::TIGHT)
                    .children(word(before))
                    .child(shown)
                    .children(word(after))
            }
            // The words of a memory's step say it whole.
            None if call.memory.is_some() => div().flex().min_w_0().child(shown),
            None => div()
                .flex()
                .items_center()
                .min_w_0()
                .gap(step::TIGHT)
                .child(
                    div()
                        .flex_none()
                        .mono_code()
                        .child(SharedString::from(call.name.clone())),
                )
                .child(shown),
        };
        // Its state takes the place of its icon while it is not done.
        let state = self.calls[at].0.read(cx).state();
        let (mark, kind) = (self.calls[at].1.clone(), icon_of(call));
        let lead = changing(id("mark"), format!("{state:?}"), move |_| match state {
            AgentState::Completed => icon(kind)
                .size(steps::ICON)
                .text_color(p.faint)
                .into_any_element(),
            _ => mark.into_any_element(),
        })
        .into_any_element();
        let made = self.made.get(&call.id).cloned();
        let asked = (sentence.is_none() && call.memory.is_none() && !call.args.is_empty())
            .then(|| SharedString::from(call.args.clone()));
        let why = (call.reason.clone())
            .filter(|_| call.state == CallState::Failed && !call.retried && !call.unknown)
            .map(SharedString::from);
        let answer = (call.answer.as_ref())
            .filter(|_| made.is_none())
            .map(|answer: &Arc<str>| SharedString::from(answer.clone()));
        let opens = made.is_some() || why.is_some() || answer.is_some() || asked.is_some();
        let body = div()
            .id(id("opened"))
            .flex()
            .flex_col()
            .gap(space::SM)
            .pb(space::MD)
            .children(asked.map(|asked| told(id("asked"), asked, p.text)))
            .children(why.map(|why| told(id("why"), why, p.fail)))
            .children(answer.map(|answer| told(id("answer"), answer, p.mute)))
            .children(
                made.as_ref()
                    .map(|made| made.drawn(&format!("{name}-made"))),
            )
            .test_support();
        let mut ends = ends(call, &id, cx);
        if let Some(made) = &made {
            ends.insert(0, lines_count(id("added"), made, cx));
        }
        let actions = call.path.clone().map(|path| {
            let page = self.page.clone();
            let whole = (call.made.as_ref()).map(|made| path_in(made.repository.as_deref(), &path));
            let (copy, open) = (id("copy"), id("beside"));
            let count = 1 + usize::from(whole.is_some());
            let make: Buttons = Box::new(move || {
                let beside = whole.map(|whole| beside(open, whole, page));
                [copy_path(copy, &path)].into_iter().chain(beside).collect()
            });
            (count, make)
        });
        let below = self.step_says(at, call, cx);
        let press = self.turns(call.id.clone(), cx);
        let ground = self.ground(cx);
        let drawn = Line {
            id: name.clone(),
            toggle: id("toggle"),
            label: label.clone(),
            lead,
            words: words.into_any_element(),
            actions,
            ends,
            opens,
            open: self.opened.contains(&call.id),
        }
        .drawn(below, body, press, ground, window, cx);
        div()
            .id(ElementId::Name(name.into()))
            .role(Role::ListItem)
            .aria_label(label)
            .w_full()
            .child(drawn)
            .test_support()
            .into_any_element()
    }

    /// What is said of a step under its line, open or not: what became of a note, why it was
    /// refused, what was cut, the pictures it gave.
    fn step_says(&mut self, at: usize, call: &Call, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = palette(cx);
        let row = self.at;
        let id = move |part: &str| ElementId::Name(format!("step-{row}-{at}-{part}").into());
        let under = || div().pl(steps::INDENT).pr(space::SM);
        let memory = call.memory.is_some().then(|| {
            let toggle = self.turns(format!("memory:{}", call.id), cx);
            let open = self.opened.contains(&format!("memory:{}", call.id));
            under()
                .child(memory_step(&self.page, call, &id, open, toggle, p, cx))
                .into_any_element()
        });
        let refusal = presence_of(
            id("refusal-line"),
            (call.reason.clone())
                .filter(|_| call.retried || call.unknown)
                .map(SharedString::from),
            {
                let (id, ink) = (id("refusal"), p.faint);
                move |why| {
                    div()
                        .pl(steps::INDENT)
                        .pr(space::SM)
                        .pb(space::XS)
                        .child(
                            div()
                                .id(id)
                                .mono_small()
                                .text_color(ink)
                                .reads(why.clone())
                                .child(why)
                                .test_support(),
                        )
                        .into_any_element()
                }
            },
        )
        .into_any_element();
        let cut = presence(
            id("cut-line"),
            call.cut.is_some(),
            under()
                .pb(space::XS)
                .child(cut_said(id("cut"), call.cut, p.faint)),
        )
        .into_any_element();
        let page = self.page.upgrade();
        let pictures: Vec<Option<Arc<gpui_kit::Image>>> = (call.pictures.iter())
            .map(|name| page.as_ref()?.read(cx).pictures.get(name).cloned())
            .collect();
        // They unfold once the first is read.
        let pictures = presence(
            id("pictures-line"),
            pictures.iter().any(Option::is_some),
            under().py(space::XS).child(thumbnails(
                &id,
                "pictures",
                &pictures,
                page.as_ref(),
                (px(120.), px(72.), 1.0),
                &p,
                cx,
            )),
        )
        .into_any_element();
        memory.into_iter().chain([refusal, cut, pictures]).collect()
    }

    /// The edit of a file, on its line: a click opens what it changed.
    pub(super) fn render_edit(
        &mut self,
        path: &str,
        repository: Option<&str>,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(edit) = self.edit.clone() else {
            return div().into_any_element();
        };
        let p = palette(cx);
        let name = format!("row-{}-diff", self.at);
        let id = |part: &str| ElementId::Name(format!("{name}-{part}").into());
        // Held, nothing is changed yet.
        let said = match held {
            true => say!("steps.changed.asked", what = WHAT),
            false => say!("steps.changed.done", what = WHAT),
        };
        let (before, after) = said.split_once(WHAT).unwrap_or((&said, ""));
        let word = |said: &str| {
            let said = said.trim().to_owned();
            (!said.is_empty()).then(|| div().flex_none().child(SharedString::from(said)))
        };
        let words = div()
            .flex()
            .items_center()
            .min_w_0()
            .gap(step::TIGHT)
            .children(word(before))
            .child(path_line(
                id("path"),
                path,
                design::size_of(TextStep::Code),
                window,
                cx,
            ))
            .children(word(after))
            .into_any_element();
        let words = changing(id("said"), if held { "asked" } else { "done" }, move |_| {
            words
        });
        let (copied, page) = (path.to_owned(), self.page.clone());
        let (copy, open, whole) = (id("copy"), id("beside"), path_in(repository, path));
        let make: Buttons = Box::new(move || {
            // What is only asked is no change to show with the others.
            let beside = (!held).then(|| beside(open, whole, page));
            [copy_path(copy, &copied)]
                .into_iter()
                .chain(beside)
                .collect()
        });
        let row = cx.entity().downgrade();
        let press = move |_: &mut Window, cx: &mut App| {
            row.update(cx, |row, cx| {
                row.open = !row.open;
                cx.notify();
            })
            .ok();
        };
        let ground = self.ground(cx);
        let drawn = Line {
            id: name.clone(),
            toggle: id("toggle"),
            label: said.replace(WHAT, path).into(),
            lead: icon(Icon::File)
                .size(steps::ICON)
                .text_color(p.faint)
                .into_any_element(),
            words: words.into_any_element(),
            actions: Some((2, make)),
            ends: vec![lines_count(id("count"), &edit, cx)],
            opens: true,
            open: self.open,
        }
        .drawn(Vec::new(), edit.drawn(&name), press, ground, window, cx);
        div()
            .id(ElementId::Name(name.clone().into()))
            .w_full()
            .child(drawn)
            .test_support()
            .into_any_element()
    }
}

/// What tells that files read together are open, apart from the first of them being so.
fn together_key(first: &str) -> String {
    format!("together:{first}")
}

/// How many lines an edit adds and removes: `+4 −2`, a count of none left out.
pub(in crate::session) fn lines_count(id: ElementId, edit: &Edit, cx: &App) -> AnyElement {
    counted(id, edit.added, edit.removed, cx)
}

pub(in crate::session) fn counted(
    id: ElementId,
    added: usize,
    removed: usize,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let more = (added > 0 || removed == 0).then(|| format!("+{added}"));
    let less = (removed > 0).then(|| format!("−{removed}"));
    let said = (more.iter().chain(&less).cloned())
        .collect::<Vec<_>>()
        .join(" ");
    div()
        .id(id)
        .flex_none()
        .flex()
        .gap(step::TIGHT)
        .mono_small()
        .reads(said)
        .children(more.map(|more| div().text_color(p.ok).child(more)))
        .children(less.map(|less| div().text_color(p.fail).child(less)))
        .test_support()
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::call_allowed_by;

    fn read(id: &str, path: &str) -> Call {
        Call {
            id: id.into(),
            name: "fs_read".into(),
            path: Some(path.into()),
            ..call_allowed_by(None)
        }
    }

    fn places(calls: &[Call]) -> Vec<Vec<usize>> {
        let lines = lines_of(calls).into_iter();
        lines.map(|(_, line)| line.calls).collect()
    }

    #[test]
    fn files_read_one_after_the_other_are_one_line_and_what_has_more_to_say_its_own() {
        let listed = Call {
            name: "fs_list".into(),
            ..read("c", "src")
        };
        assert_eq!(
            places(&[read("a", "a.rs"), read("b", "b.rs"), listed]),
            [vec![0, 1], vec![2]]
        );
        let failed = Call {
            state: CallState::Failed,
            ..read("b", "b.rs")
        };
        let allowed = Call {
            allowed_by: Some("the judge".into()),
            ..read("d", "d.rs")
        };
        assert_eq!(
            places(&[read("a", "a.rs"), failed, read("c", "c.rs"), allowed]),
            [[0], [1], [2], [3]]
        );
    }

    #[test]
    fn a_step_whose_row_comes_after_it_has_no_line() {
        let told = Call {
            told: true,
            ..call_allowed_by(None)
        };
        assert_eq!(places(&[read("a", "a.rs"), told]), [[0]]);
        // What was cut of its answer is said nowhere else.
        let cut = Call {
            told: true,
            cut: Some(12),
            ..call_allowed_by(None)
        };
        assert_eq!(places(&[cut]), [[0]]);
    }

    #[test]
    fn a_step_says_what_it_did_and_what_it_is_of() {
        let run = |args: &str| Call {
            args: args.into(),
            ..call_allowed_by(None)
        };
        assert_eq!(what(&run(r#"{"line":"npm test"}"#)), "npm test");
        assert_eq!(what(&run(r#"{"line":"npm te…"#)), r#"{"line":"npm te…"#);
        assert_eq!(sentence(&read("a", "a.rs")).as_deref(), Some("Read \u{1}"));
        let other = Call {
            name: "tickets".into(),
            ..call_allowed_by(None)
        };
        assert_eq!(sentence(&other), None);
    }
}

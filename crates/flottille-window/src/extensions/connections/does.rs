//! What a service may do (#2704, `docs/extensions.md`, "The three groups"): one window, whether it
//! just came, just changed or is only looked at. Its actions stand in three groups, what it reads,
//! what it changes and what cannot be undone, as the daemon classed them; a group is set at once,
//! which one press undoes, or unfolded and set action by action. When the service changed, what
//! moved is marked and shown first, and nothing uses it until it is accepted.
//!
//! What moves: a group, an action and the details unfold and fold away, their chevrons turn; what
//! was set at once and its Undo unfold under the group; the count of a group fades to the next one.

use std::collections::{BTreeMap, HashMap, HashSet};

use gpui_design_system::motion::{HOVER, PANEL};
use gpui_design_system::{
    Button, DiffLines, Disclosure, Modal, SearchField, Select, SelectOption, Skeleton, Unfolding,
    awaiting, changing, fade, palette, presence, presence_of, space,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, HighlightStyle, InteractiveElement, IntoElement,
    ParentElement, SharedString, Styled, StyledText, TestSupportExt as _, WeakEntity, Window, div,
    px,
};
use serde_json::Value;

use super::{ActionDiff, ConnectionsSection, Diff, Line, REVIEW_MODAL, Review, Server, line_diff};
use crate::a11y::Told as _;
use crate::commands::{line_field, problem_line};
use crate::design::{self, Scale as _, radius, step};
use crate::glyphs;
use crate::message_times;
use crate::sentences::{say, say_count};
use crate::settings::subjects::usage::figures::day_said;

/// The groups by the daemon's words, in the order they are drawn.
pub(super) const GROUPS: [&str; 3] = ["reads", "changes", "final"];

/// Who decides when an action is used, by the daemon's words, from the least it may do to the most.
const ANSWERS: [&str; 4] = ["off", "asked", "judged", "passes"];

/// Past this many actions, they can be searched.
const MANY: usize = 12;

fn group_said(group: &str) -> &'static str {
    match group {
        "reads" => say!("settings.subjects.connections.group.reads"),
        "changes" => say!("settings.subjects.connections.group.changes"),
        _ => say!("settings.subjects.connections.group.undone"),
    }
}

fn answer_said(setting: &str) -> &'static str {
    match setting {
        "off" => say!("settings.subjects.connections.answer.never"),
        "asked" => say!("settings.subjects.connections.answer.asks"),
        "passes" => say!("settings.subjects.connections.answer.always"),
        _ => say!("settings.subjects.connections.answer.mode"),
    }
}

fn answer_line(setting: &str) -> &'static str {
    match setting {
        "off" => say!("settings.subjects.connections.answer.never_line"),
        "asked" => say!("settings.subjects.connections.answer.asks_line"),
        "passes" => say!("settings.subjects.connections.answer.always_line"),
        _ => say!("settings.subjects.connections.answer.mode_line"),
    }
}

fn answers() -> impl Iterator<Item = SelectOption> {
    ANSWERS
        .into_iter()
        .map(|key| SelectOption::new(key, answer_said(key)))
}

fn slot_of(setting: &str) -> usize {
    let at = |word: &str| ANSWERS.iter().position(|key| *key == word);
    at(setting).or_else(|| at("judged")).unwrap_or_default()
}

fn id(part: &str, of: &str) -> ElementId {
    ElementId::Name(format!("service-{part}-{of}").into())
}

/// An action as its service says it: all that a bot reads of it, and the service's own hints.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    lines: Vec<String>,
}

impl Said {
    /// Nothing for an action that is not there.
    pub(super) fn of(action: &Value) -> Option<Self> {
        action.as_object()?;
        let about = action["description"].as_str().unwrap_or_default().trim();
        let mut lines: Vec<String> = about.lines().map(str::to_owned).collect();
        let required = |name: &str| {
            let required = action["schema"]["required"].as_array();
            required.is_some_and(|required| required.iter().any(|one| one == name))
        };
        for (name, schema) in action["schema"]["properties"]
            .as_object()
            .into_iter()
            .flatten()
        {
            let kind = schema["type"].as_str().unwrap_or("any");
            let about = schema["description"].as_str().unwrap_or_default();
            let line = match (required(name), about.is_empty()) {
                (true, true) => say!(
                    "settings.subjects.connections.does.given.always",
                    name = name,
                    kind = kind
                ),
                (true, false) => say!(
                    "settings.subjects.connections.does.given.always_about",
                    name = name,
                    kind = kind,
                    about = about
                ),
                (false, true) => say!(
                    "settings.subjects.connections.does.given.maybe",
                    name = name,
                    kind = kind
                ),
                (false, false) => say!(
                    "settings.subjects.connections.does.given.maybe_about",
                    name = name,
                    kind = kind,
                    about = about
                ),
            };
            lines.push(line);
        }
        for (hint, said) in [
            (
                "readOnlyHint",
                say!("settings.subjects.connections.hint.reads"),
            ),
            (
                "destructiveHint",
                say!("settings.subjects.connections.hint.destroys"),
            ),
            (
                "idempotentHint",
                say!("settings.subjects.connections.hint.repeats"),
            ),
            (
                "openWorldHint",
                say!("settings.subjects.connections.hint.outside"),
            ),
        ] {
            if action["annotations"][hint] == true {
                lines.push(said.to_owned());
            }
        }
        Some(Self { lines })
    }
}

/// What a group was before it was set at once.
struct Undo {
    before: Vec<(String, String)>,
    to: &'static str,
}

/// What the window holds of its own, beside the review it is drawn from.
#[derive(Default)]
pub(super) struct State {
    /// The service was just added: its window says so, and nothing is to be saved.
    pub(super) arrived: bool,
    /// The settings as they were read.
    before: BTreeMap<String, String>,
    groups: HashSet<&'static str>,
    /// The groups whose unchanged actions show beside those that moved.
    others: HashSet<&'static str>,
    undo: HashMap<&'static str, Undo>,
    details: bool,
}

impl State {
    /// The daemon answered `diff`: a group that holds what moved is open.
    pub(super) fn read(&mut self, diff: &Diff, settings: &BTreeMap<String, String>) {
        self.before = settings.clone();
        self.groups = GROUPS
            .into_iter()
            .filter(|group| {
                let mut actions = diff.actions.iter();
                actions.any(|action| action.group == *group && moved(diff, action))
            })
            .collect();
    }
}

/// Whether the action is new, changed or gone since the service was accepted.
fn moved(diff: &Diff, action: &ActionDiff) -> bool {
    !diff.first && action.change != "unchanged"
}

/// Whether the user sets it: one that is gone, or that Flottille keeps off, is not.
fn settable(action: &ActionDiff) -> bool {
    action.change != "removed" && action.locked.is_none()
}

/// What an action will be.
fn setting_of<'a>(review: &'a Review, action: &ActionDiff) -> &'a str {
    match action.locked {
        Some(_) => "off",
        None => review.setting_of(&action.name),
    }
}

/// Whether the service waits for the user's yes, and not only for a change of what it may do.
/// Another version of it that changes nothing else waits for nobody.
fn is_due(diff: &Diff, server: Option<&Server>) -> bool {
    diff.first
        || diff.declaration_changed
        || diff.instructions_pinned != diff.instructions_now
        || diff.actions.iter().any(|action| moved(diff, action))
        || server.is_some_and(|server| server.cut_off.is_some())
}

impl ConnectionsSection {
    /// Sets the actions of `group` at once, those the search hides too: what each was is kept for
    /// one press.
    fn set_group(&mut self, group: &'static str, to: &'static str, cx: &mut Context<Self>) {
        let Some(mut review) = self.review_mut() else {
            return;
        };
        let Some(Ok(diff)) = &review.answer else {
            return;
        };
        let before: Vec<(String, String)> = diff
            .actions
            .iter()
            .filter(|action| action.group == group && settable(action))
            .map(|action| {
                let was = review.setting_of(&action.name).to_owned();
                (action.name.clone(), was)
            })
            .filter(|(_, was)| was != to)
            .collect();
        if before.is_empty() {
            return;
        }
        for (name, _) in &before {
            review.settings.insert(name.clone(), to.to_owned());
        }
        review.does.undo.insert(group, Undo { before, to });
        drop(review);
        cx.notify();
    }

    fn undo_group(&mut self, group: &'static str, cx: &mut Context<Self>) {
        let Some(mut review) = self.review_mut() else {
            return;
        };
        if let Some(undo) = review.does.undo.remove(group) {
            review.settings.extend(undo.before);
        }
        drop(review);
        cx.notify();
    }

    fn set_action(&mut self, action: &str, group: &str, to: &str, cx: &mut Context<Self>) {
        let Some(mut review) = self.review_mut() else {
            return;
        };
        review.settings.insert(action.to_owned(), to.to_owned());
        // What the group was is no longer what one press would give back.
        review.does.undo.remove(group);
        drop(review);
        cx.notify();
    }

    fn on_review(this: &WeakEntity<Self>, cx: &mut App, f: impl FnOnce(&mut Review)) {
        this.update(cx, |this, cx| {
            if let Some(mut review) = this.review_mut() {
                f(&mut review);
            }
            cx.notify();
        })
        .ok();
    }
}

/// Whether what `key` unfolds is drawn: open, or still folding away. A long list draws no more.
fn is_drawn(review: &Review, key: &str, open: bool, cx: &App) -> bool {
    let now = cx.background_executor().now();
    let folding = review.folding.get(key);
    open || (!cx.reduce_motion()
        && folding.is_some_and(|since| now.saturating_duration_since(*since) < PANEL + HOVER))
}

fn text(id: ElementId, words: impl Into<SharedString>, ink: gpui_kit::Hsla) -> AnyElement {
    let words = words.into();
    div()
        .id(id)
        .reads(words.clone())
        .text_detail()
        .text_color(ink)
        .child(words)
        .test_support()
        .into_any_element()
}

/// What happened to an action, or to what the service tells, since it was accepted: what is new has
/// a ground of the accent, what changed its edge, what is gone neither.
fn mark(id: ElementId, change: &str, cx: &App) -> AnyElement {
    let p = palette(cx);
    let none = p.acc.opacity(0.);
    let (said, ground, edge, ink) = match change {
        "added" => (
            say!("settings.subjects.connections.does.new"),
            p.acc.opacity(0.2),
            none,
            p.text,
        ),
        "removed" => (
            say!("settings.subjects.connections.does.gone"),
            p.card2,
            none,
            p.mute,
        ),
        _ => (
            say!("settings.subjects.connections.does.changed"),
            none,
            p.acc.opacity(0.55),
            p.text,
        ),
    };
    div()
        .id(id)
        .reads(said)
        .flex_none()
        .px(step::TIGHT)
        .rounded_full()
        .border_1()
        .border_color(edge)
        .bg(ground)
        .text_small()
        .text_color(ink)
        .child(said)
        .test_support()
        .into_any_element()
}

/// Who decides, at the end of its line: as wide on each of them.
fn choice(select: Select) -> AnyElement {
    div()
        .py(step::TIGHT)
        .child(select.width(design::ANSWER))
        .into_any_element()
}

/// The words of a line that unfolds, and its sentence under them.
fn head(
    part: &'static str,
    of: &str,
    words: SharedString,
    mark: Option<AnyElement>,
    dim: f32,
    under: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let name = div()
        .id(id(part, of))
        .reads(words.clone())
        .min_w_0()
        .text_interface()
        .text_color(p.text)
        .opacity(1. - 0.45 * dim)
        .child(words)
        .test_support();
    div()
        .py(step::TIGHT)
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(space::SM)
                .child(name)
                .children(mark),
        )
        .children(under)
        .into_any_element()
}

/// One action: its name, what happened to it, who decides, and unfolded all that is said of it.
fn action_line(
    this: &WeakEntity<ConnectionsSection>,
    diff: &Diff,
    review: &Review,
    action: &ActionDiff,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let of = action.name.as_str();
    let gone = action.change == "removed";
    let setting = setting_of(review, action);
    let mark = moved(diff, action).then(|| mark(id("action-change", of), &action.change, cx));
    let said = action.words.as_deref().unwrap_or(of);
    let dim = fade(
        id("action-dim", of),
        gone || setting == "off",
        HOVER,
        window,
        cx,
    );
    let open = review.opened.contains(of);
    let mut body = div().flex().flex_col().gap(space::XS).pb(space::SM);
    if is_drawn(review, of, open, cx) {
        body = body.child(action_body(diff, action, cx));
    }
    let toggled = this.clone();
    let key = action.name.clone();
    let mut line = Unfolding::new(id("action", of), open)
        .label(said.to_owned())
        .line(head(
            "action-name",
            of,
            said.to_owned().into(),
            mark,
            dim,
            None,
            cx,
        ))
        .body(body)
        .on_toggle(move |open, _, cx| {
            let now = cx.background_executor().now();
            ConnectionsSection::on_review(&toggled, cx, |review| {
                match open {
                    true => {
                        review.folding.remove(&key);
                        review.opened.insert(key.clone());
                    }
                    false => {
                        review.opened.remove(&key);
                        review.folding.insert(key.clone(), now);
                    }
                };
            });
        });
    if !gone {
        let (this, name, group) = (this.clone(), action.name.clone(), action.group.clone());
        line = line.trailing(choice(
            Select::new(id("action-answer", of), answers(), slot_of(setting))
                .disabled(action.locked.is_some())
                .on_choose(move |at, _, cx| {
                    this.update(cx, |this, cx| {
                        this.set_action(&name, &group, ANSWERS[at], cx)
                    })
                    .ok();
                }),
        ));
    }
    div()
        .border_t_1()
        .border_color(p.line)
        .child(line)
        .into_any_element()
}

/// All that is said of an action: by Flottille when it did not class it or keeps it off, then by
/// its service, both texts when it changed, then its name in the code when it is shown in words.
fn action_body(diff: &Diff, action: &ActionDiff, cx: &App) -> AnyElement {
    let p = palette(cx);
    let of = action.name.as_str();
    let ours = match (&action.locked, action.classed) {
        (Some(why), _) => Some(say!(
            "settings.subjects.connections.does.kept_off",
            why = why
        )),
        (None, false) => Some(say!("settings.subjects.connections.does.unknown").to_owned()),
        (None, true) => None,
    };
    let lines = |said: &Option<Said>| said.as_ref().map_or(Vec::new(), |said| said.lines.clone());
    let (was, is) = (lines(&action.was), lines(&action.is));
    let said = match action.change.as_str() {
        "changed" if !diff.first => {
            let lines = line_diff(&was.join("\n"), &is.join("\n"));
            match lines.iter().all(|line| matches!(line, Line::Same(_))) {
                // A detail of what it is given that no line says.
                true => text(
                    id("action-unsaid", of),
                    say!("settings.subjects.connections.does.unsaid"),
                    p.mute,
                ),
                false => DiffLines::new(id("action-text", of), lines.iter().map(Line::diff_line))
                    .into_any_element(),
            }
        }
        change => {
            let lines = if change == "removed" { was } else { is };
            div()
                .flex()
                .flex_col()
                .gap(space::XS)
                .children(
                    lines.into_iter().enumerate().map(|(at, line)| {
                        text(id("action-text", &format!("{of}-{at}")), line, p.mute)
                    }),
                )
                .into_any_element()
        }
    };
    div()
        .flex()
        .flex_col()
        .gap(space::XS)
        .children(ours.map(|said| text(id("action-ours", of), said, p.text)))
        .child(said)
        .children(action.words.is_some().then(|| {
            let said = say!("settings.subjects.connections.does.code", name = of);
            text(id("action-code", of), said, p.mute)
        }))
        .into_any_element()
}

/// How many of a group are each way: "6 actions", or "2 never, 5 always".
fn counted(settings: &[&str]) -> String {
    let counts: Vec<(&str, u64)> = ANSWERS
        .into_iter()
        .map(|answer| {
            let count = settings.iter().filter(|setting| **setting == answer);
            (answer, count.count() as u64)
        })
        .filter(|(_, count)| *count > 0)
        .collect();
    if counts.len() < 2 {
        return say_count!(
            "settings.subjects.connections.does.actions",
            settings.len() as u64
        );
    }
    let said = counts.into_iter().map(|(answer, count)| match answer {
        "off" => say!(
            "settings.subjects.connections.does.count.never",
            count = count
        ),
        "asked" => say!(
            "settings.subjects.connections.does.count.asks",
            count = count
        ),
        "passes" => say!(
            "settings.subjects.connections.does.count.always",
            count = count
        ),
        _ => say!(
            "settings.subjects.connections.does.count.mode",
            count = count
        ),
    });
    said.collect::<Vec<_>>().join(", ")
}

/// A group: who decides for all of it, and its actions, those that moved first.
fn group_line(
    this: &WeakEntity<ConnectionsSection>,
    diff: &Diff,
    review: &Review,
    group: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let p = palette(cx);
    let actions = || diff.actions.iter().enumerate();
    let actions = || actions().filter(move |(_, action)| action.group == group);
    let shown: Vec<&ActionDiff> = actions()
        .filter(|(at, _)| review.found(*at))
        .map(|(_, action)| action)
        .collect();
    if shown.is_empty() {
        return None;
    }
    let settings: Vec<&str> = actions()
        .filter(|(_, action)| action.change != "removed")
        .map(|(_, action)| setting_of(review, action))
        .collect();
    let free: Vec<&str> = actions()
        .filter(|(_, action)| settable(action))
        .map(|(_, action)| review.setting_of(&action.name))
        .collect();
    // What the search finds is seen without a click.
    let searching = shown.len() < actions().count();
    let open = searching || review.does.groups.contains(group);
    let mut body = div().flex().flex_col();
    if is_drawn(review, group, open, cx) {
        let (hot, calm): (Vec<_>, Vec<_>) =
            shown.into_iter().partition(|action| moved(diff, action));
        let beside = !hot.is_empty() && !calm.is_empty() && !searching;
        let all = !beside || review.does.others.contains(group);
        let count = calm.len() as u64;
        for action in hot {
            body = body.child(action_line(this, diff, review, action, window, cx));
        }
        let others = {
            let this = this.clone();
            Button::quiet(
                id("others", group),
                say_count!("settings.subjects.connections.does.others", count),
            )
            .on_click(move |_, _, cx| {
                ConnectionsSection::on_review(&this, cx, |review| {
                    review.does.others.insert(group);
                });
            })
        };
        let mut rest = div().flex().flex_col();
        if all {
            for action in calm {
                rest = rest.child(action_line(this, diff, review, action, window, cx));
            }
        }
        body = body
            .child(presence(
                id("others-block", group),
                !all,
                div().flex().child(others),
            ))
            .child(presence(id("rest-block", group), all, rest));
    }
    let toggled = this.clone();
    let count = changing(id("count-fade", group), counted(&settings), {
        let mute = p.mute;
        move |said| text(id("count", group), said, mute)
    });
    let mut line = Unfolding::new(id("group", group), open)
        .label(group_said(group))
        .line(head(
            "group-name",
            group,
            group_said(group).into(),
            None,
            0.,
            Some(count.into_any_element()),
            cx,
        ))
        .body(body)
        .on_toggle(move |open, _, cx| {
            let now = cx.background_executor().now();
            ConnectionsSection::on_review(&toggled, cx, |review| {
                match open {
                    true => {
                        review.folding.remove(group);
                        review.does.groups.insert(group);
                    }
                    false => {
                        review.does.groups.remove(group);
                        review.folding.insert(group.to_owned(), now);
                    }
                };
            });
        });
    if let Some(first) = free.first() {
        let one = free.iter().all(|setting| setting == first);
        let this = this.clone();
        line = line.trailing(choice(
            Select::new(id("group-answer", group), answers(), slot_of(first))
                .when(!one, |select| {
                    select.mixed(say!("settings.subjects.connections.does.set_all"))
                })
                .on_choose(move |at, _, cx| {
                    this.update(cx, |this, cx| this.set_group(group, ANSWERS[at], cx))
                        .ok();
                }),
        ));
    }
    let undone = review.does.undo.get(group).map(|undo| {
        SharedString::from(say_count!(
            "settings.subjects.connections.does.set",
            undo.before.len() as u64,
            answer = answer_said(undo.to)
        ))
    });
    let undo = presence_of(id("set-block", group), undone, {
        let (this, ink) = (this.clone(), p.text);
        move |said| {
            let this = this.clone();
            div()
                .pl(space::XL)
                .pb(space::SM)
                .flex()
                .items_center()
                .gap(space::SM)
                .child(text(id("set", group), said, ink))
                .child(
                    Button::quiet(id("undo", group), say!("common.undo")).on_click(
                        move |_, _, cx| {
                            this.update(cx, |this, cx| this.undo_group(group, cx)).ok();
                        },
                    ),
                )
                .into_any_element()
        }
    });
    Some(
        div()
            .flex()
            .flex_col()
            .child(line)
            .child(undo)
            .into_any_element(),
    )
}

/// The lines of a card of the window, parted by a thin rule.
fn card(key: &'static str, lines: Vec<AnyElement>, cx: &App) -> AnyElement {
    let p = palette(cx);
    div()
        .id(key)
        .w_full()
        .px(space::SM)
        .py(space::XS)
        .rounded(radius::CARD)
        .bg(p.card)
        .flex()
        .flex_col()
        .children(lines.into_iter().enumerate().map(|(at, line)| {
            div()
                .when(at > 0, |d| d.border_t_1().border_color(p.line))
                .child(line)
        }))
        .test_support()
        .into_any_element()
}

/// What the service tells the bots of itself, in its own words.
fn told(
    this: &WeakEntity<ConnectionsSection>,
    diff: &Diff,
    review: &Review,
    cx: &App,
) -> Option<AnyElement> {
    let p = palette(cx);
    let (was, is) = (&diff.instructions_pinned, &diff.instructions_now);
    let changed = !diff.first && was != is;
    if is.is_none() && !changed {
        return None;
    }
    let words = |text: &Option<String>| text.clone().unwrap_or_default();
    let body = match changed {
        true => DiffLines::new(
            "service-told-text",
            line_diff(&words(was), &words(is))
                .iter()
                .map(Line::diff_line),
        )
        .into_any_element(),
        false => {
            let words = words(is);
            let lines = words.lines().enumerate();
            div()
                .flex()
                .flex_col()
                .children(lines.map(|(at, line)| {
                    text(id("told-text", &at.to_string()), line.to_owned(), p.mute)
                }))
                .into_any_element()
        }
    };
    let mark = changed.then(|| mark("service-told-change".into(), "changed", cx));
    let this = this.clone();
    let line = Unfolding::new("service-told", review.instructions_open)
        .label(say!("settings.subjects.connections.does.told"))
        .line(head(
            "told-name",
            "words",
            say!("settings.subjects.connections.does.told").into(),
            mark,
            0.,
            Some(text(
                "service-told-line".into(),
                say!("settings.subjects.connections.does.told_line"),
                p.mute,
            )),
            cx,
        ))
        .body(div().pb(space::SM).child(body))
        .on_toggle(move |open, _, cx| {
            ConnectionsSection::on_review(&this, cx, |review| review.instructions_open = open);
        });
    Some(card("service-told-card", vec![line.into_any_element()], cx))
}

/// What each answer does, then what only someone who knows how it works looks for: its version, what
/// Flottille's own support of it changes, the limits the user set, and the names never offered.
fn details(
    this: &WeakEntity<ConnectionsSection>,
    diff: &Diff,
    review: &Review,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let server = match &diff.pinned {
        Some(was) if *was != diff.now => say!(
            "settings.subjects.connections.does.server_was",
            now = diff.now,
            was = was
        ),
        _ => say!("settings.subjects.connections.does.server", now = diff.now),
    };
    let mut lines: Vec<(&str, String)> = ANSWERS
        .into_iter()
        .map(|answer| {
            let said = say!(
                "settings.subjects.connections.answer.does",
                answer = answer_said(answer),
                line = answer_line(answer)
            );
            ("answer", said)
        })
        .collect();
    lines.push(("server", server));
    lines.extend(diff.changes.iter().map(|change| ("change", change.clone())));
    if let Some(adapter) = &diff.adapter {
        lines.push(("adapter", adapter.said.clone()));
        lines.extend(adapter.changed.iter().map(|line| ("adapter", line.clone())));
    }
    for limit in &diff.limits {
        let values = limit.values.join(", ");
        if !limit.covers.is_empty() {
            lines.push((
                "limit",
                say!(
                    "settings.subjects.connections.does.limit",
                    argument = limit.argument,
                    values = values,
                    actions = limit.covers.join(", ")
                ),
            ));
        }
        if !limit.not.is_empty() {
            lines.push((
                "limit",
                say!(
                    "settings.subjects.connections.does.not_limited",
                    argument = limit.argument,
                    actions = limit.not.join(", ")
                ),
            ));
        }
    }
    if !diff.refused.is_empty() {
        lines.push((
            "refused",
            say!(
                "settings.subjects.connections.does.refused",
                names = diff.refused.join(", ")
            ),
        ));
    }
    let lines = lines.into_iter().enumerate();
    let body =
        div().flex().flex_col().gap(space::XS).children(
            lines.map(|(at, (kind, line))| text(id(kind, &at.to_string()), line, p.mute)),
        );
    let this = this.clone();
    Disclosure::new(
        "service-details",
        say!("settings.subjects.connections.details"),
        review.does.details,
    )
    .body(body)
    .on_toggle(move |open, _, cx| {
        ConnectionsSection::on_review(&this, cx, |review| review.does.details = open);
    })
    .into_any_element()
}

/// What happened to the service since it was accepted, and when: what is read first.
fn what_changed(diff: &Diff, at: Option<u64>, now: u64) -> Option<String> {
    let count = |change: &str| {
        let moved = diff.actions.iter().filter(|action| action.change == change);
        moved.count() as u64
    };
    let moved: Vec<String> = [
        (count("added"), "added"),
        (count("changed"), "changed"),
        (count("removed"), "removed"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, change)| match change {
        "added" => say!(
            "settings.subjects.connections.does.moved.new",
            count = count
        ),
        "removed" => say!(
            "settings.subjects.connections.does.moved.gone",
            count = count
        ),
        _ => say!(
            "settings.subjects.connections.does.moved.changed",
            count = count
        ),
    })
    .collect();
    if moved.is_empty() {
        return None;
    }
    let what = moved.join(", ");
    // The day it was seen, on this machine's clock.
    let Some(at) = at else {
        return Some(say!(
            "settings.subjects.connections.does.it_changed",
            what = what
        ));
    };
    if message_times::day(at) == message_times::day(now) {
        return Some(say!(
            "settings.subjects.connections.does.it_changed_today",
            time = message_times::clock(at),
            what = what
        ));
    }
    let day = jiff::Timestamp::from_millisecond(at as i64)
        .map(|at| day_said(at.to_zoned(jiff::tz::TimeZone::system()).date()));
    Some(match day {
        Ok(day) => say!(
            "settings.subjects.connections.does.it_changed_on",
            day = day,
            what = what
        ),
        Err(_) => say!("settings.subjects.connections.does.it_changed", what = what),
    })
}

/// What the window says under its title.
fn sentence(diff: &Diff, due: bool, arrived: bool) -> &'static str {
    match (diff.first, due, arrived) {
        (true, ..) => say!("settings.subjects.connections.does.first"),
        (_, true, _) => say!("settings.subjects.connections.does.paused"),
        (_, false, true) => say!("settings.subjects.connections.does.arrived"),
        (_, false, false) => say!("settings.subjects.connections.does.decides"),
    }
}

/// What changed, heavier, then what follows from it: one text.
fn changed_line(changed: &str, then: &str, cx: &App) -> AnyElement {
    let p = palette(cx);
    let whole = SharedString::from(format!("{changed} {then}"));
    let strong = HighlightStyle {
        color: Some(p.text),
        font_weight: Some(gpui_kit::FontWeight::SEMIBOLD),
        ..Default::default()
    };
    div()
        .id("service-changed")
        .reads(whole.clone())
        .text_interface()
        .text_color(p.mute)
        .child(StyledText::new(whole).with_highlights([(0..changed.len(), strong)]))
        .test_support()
        .into_any_element()
}

/// Why there is nothing to read yet, in plain words, and what the server itself said.
struct Unread {
    said: &'static str,
    why: String,
    /// The vault's entries it was given and refused.
    entries: Vec<String>,
    signs_in: bool,
}

impl Unread {
    fn of(why: &str, named: Vec<String>) -> Self {
        let entries = match flottille_core::vault::refused_entry(why) {
            true => named,
            false => Vec::new(),
        };
        let signs_in = flottille_core::vault::asks_sign_in(why);
        Self {
            said: match (flottille_core::vault::refused_entry(why), signs_in) {
                (true, _) => say!("settings.subjects.connections.does.unread.key"),
                (false, true) => say!("settings.subjects.connections.does.unread.sign_in"),
                (false, false) => say!("settings.subjects.connections.does.unread.silent"),
            },
            why: why.to_owned(),
            entries,
            signs_in,
        }
    }
}

/// The window of what the service of the review may do.
pub(super) fn dialog(
    this: &Entity<ConnectionsSection>,
    window: &mut Window,
    cx: &mut App,
) -> Modal {
    let s = this.read(cx);
    let (name, arrived) = s
        .review_ref()
        .map(|review| (review.name.clone(), review.does.arrived))
        .unwrap_or_default();
    let title = match arrived {
        true => say!("settings.subjects.connections.does.here", name = name),
        false => say!("settings.subjects.connections.does.title", name = name),
    };
    let (open, shared) = (s.review_open, s.review.clone());
    let signing = s.signing.contains(&name);
    let mut named: Vec<String> = Vec::new();
    let server = s.server(&name);
    if let Some(server) = &server {
        let headers = server.headers.values().cloned();
        for entry in headers.chain(server.secrets.iter().map(|secret| secret.entry.clone())) {
            if !named.contains(&entry) {
                named.push(entry);
            }
        }
    }
    let closed = this.downgrade();
    let modal = crate::dialogs::modal_of(REVIEW_MODAL, title, open, this, cx)
        .crossed()
        .takes_focus()
        .on_close(move |_, cx| {
            closed.update(cx, |this, cx| this.review_left(cx)).ok();
        });
    let Some(shared) = shared else {
        return modal;
    };
    let weak = this.downgrade();
    let p = palette(cx);
    let mut review = shared.borrow_mut();
    let search = review
        .search
        .get_or_insert_with(|| {
            line_field(
                say!("settings.subjects.connections.does.search"),
                window,
                cx,
            )
        })
        .clone();
    let query = search.read(cx).value().to_string();
    let now = cx.background_executor().now();
    review
        .folding
        .retain(|_, since| now.saturating_duration_since(*since) < PANEL + HOVER);
    // Out of the review while the frame is drawn: borrowed, not copied on every frame.
    let answer = review.answer.take();
    let mut said = None;
    let mut unread = None;
    let mut save = None;
    let content = match &answer {
        None => div().into_any_element(),
        Some(Err(why)) => {
            let why = Unread::of(why, named);
            said = Some(why.said.to_owned());
            let this = weak.clone();
            let shown = Disclosure::new(
                "service-details",
                say!("settings.subjects.connections.details"),
                review.does.details,
            )
            .body(text(
                "connection-review-error".into(),
                why.why.clone(),
                p.mute,
            ))
            .on_toggle(move |open, _, cx| {
                ConnectionsSection::on_review(&this, cx, |review| review.does.details = open);
            })
            .into_any_element();
            unread = Some(why);
            shown
        }
        Some(Ok(diff)) => {
            review.found.of(diff, &query);
            let due = is_due(diff, server.as_ref());
            let at = server.as_ref().and_then(|server| server.cut_off_at);
            let changed = (!diff.first && due)
                .then(|| what_changed(diff, at, crate::shell::now_ms()))
                .flatten();
            // What changed is the first thing of what is looked at, not a word on the title.
            said = changed
                .is_none()
                .then(|| sentence(diff, due, arrived).to_owned());
            let changed = changed.map(|changed| {
                let then = say!("settings.subjects.connections.does.until_accepted");
                changed_line(&changed, then, cx)
            });
            save = Some((
                match (due, arrived) {
                    (true, _) => say!("settings.subjects.connections.does.accept"),
                    (false, true) => say!("settings.subjects.connections.does.done"),
                    (false, false) => say!("common.save"),
                },
                due || arrived || review.does.before != review.settings,
            ));
            let groups: Vec<AnyElement> = GROUPS
                .into_iter()
                .filter_map(|group| group_line(&weak, diff, &review, group, window, cx))
                .collect();
            let none = groups.is_empty();
            let actions = match none {
                true => text(
                    "service-no-action".into(),
                    match query.trim().is_empty() {
                        true => say!("settings.subjects.connections.does.nothing"),
                        false => say!("settings.subjects.connections.does.not_found"),
                    },
                    p.mute,
                ),
                false => card("service-groups", groups, cx),
            };
            let field = (diff.actions.len() > MANY).then(|| {
                SearchField::new(
                    "connection-review-search",
                    &search,
                    say!("settings.subjects.connections.does.search"),
                )
            });
            div()
                .flex()
                .flex_col()
                .gap(space::LG)
                .children(changed)
                .children(field)
                .child(actions)
                .children(told(&weak, diff, &review, cx))
                .child(details(&weak, diff, &review, cx))
                .into_any_element()
        }
    };
    let pending = answer.is_none();
    let error = problem_line("connection-accept-error", review.error.clone(), px(0.), cx);
    let accepting = review.accepting;
    review.answer = answer;
    drop(review);
    let skeleton = div()
        .flex()
        .flex_col()
        .gap(space::MD)
        .child(Skeleton::new("connection-review-skeleton-0").h(space::XXXL))
        .child(Skeleton::new("connection-review-skeleton-1").h(space::XXXL));
    let body = div().id("connection-review-body").w_full().child(awaiting(
        "connection-review-waiting",
        pending,
        skeleton,
        content,
    ));
    let mut modal = modal.child(body).kept(error);
    if let Some(said) = said {
        modal = modal.sentence(said);
    }
    if let Some(why) = unread {
        let several = why.entries.len() > 1;
        for entry in &why.entries {
            let (label, key) = match several {
                true => (
                    say!(
                        "settings.subjects.connections.does.change_key_of",
                        entry = entry
                    ),
                    format!("connection-review-edit-{entry}"),
                ),
                false => (
                    say!("settings.subjects.connections.does.change_key").to_owned(),
                    "connection-review-edit-entry".to_owned(),
                ),
            };
            let entry = entry.clone();
            modal = modal.action(
                Button::primary(SharedString::from(key), label)
                    .leading(glyphs::LOCK)
                    .on_click(window.listener_for(this, move |this, _, window, cx| {
                        this.edit_entry(&entry, window, cx)
                    })),
            );
        }
        if why.signs_in {
            let name = name.clone();
            modal = modal.action(
                Button::primary(
                    "connection-review-sign-in",
                    say!("settings.subjects.connections.sign_in"),
                )
                .disabled(signing)
                .on_click(window.listener_for(this, move |this, _, _, cx| this.sign_in(&name, cx))),
            );
        } else if why.entries.is_empty() {
            modal = modal.action(
                Button::primary(
                    "connection-review-again",
                    say!("settings.subjects.connections.again"),
                )
                .on_click(window.listener_for(this, move |this, _, _, cx| {
                    this.open_review(&name, cx);
                    if let Some(mut review) = this.review_mut() {
                        review.does.arrived = arrived;
                    }
                })),
            );
        }
    }
    if let Some((label, ready)) = save {
        modal = modal.action(
            Button::primary("accept-connection", label)
                .disabled(accepting || !ready)
                .on_click(window.listener_for(this, |this, _, _, cx| this.accept(cx))),
        );
    }
    modal
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_group_says_how_many_are_each_way() {
        assert_eq!(counted(&["passes"]), "1 action");
        assert_eq!(counted(&["judged", "judged"]), "2 actions");
        assert_eq!(
            counted(&["passes", "asked", "asked", "off"]),
            "1 never, 2 asking you, 1 always"
        );
    }

    #[test]
    fn a_service_that_changed_says_what_and_when() {
        let diff = |changes: &[&str]| {
            let actions: Vec<Value> = changes
                .iter()
                .map(|change| json!({"name": "search", "change": change}))
                .collect();
            Diff::of(&json!({"actions": actions}))
        };
        let moved = diff(&["added", "added", "changed", "removed", "unchanged"]);
        let what = "2 new, 1 changed, 1 gone.";
        let now = crate::shell::now_ms();
        assert_eq!(
            what_changed(&moved, None, now),
            Some(format!("It changed: {what}"))
        );
        assert_eq!(
            what_changed(&moved, Some(now), now),
            Some(format!(
                "It changed today at {}: {what}",
                message_times::clock(now)
            ))
        );
        let before = now - 3 * 86_400_000;
        let said = what_changed(&moved, Some(before), now).unwrap();
        assert!(
            said.starts_with("It changed on ") && said.ends_with(what),
            "{said}"
        );
        assert_eq!(what_changed(&diff(&["unchanged"]), Some(now), now), None);
    }

    #[test]
    fn an_action_says_all_that_a_bot_reads_of_it_and_the_hints_of_its_service() {
        let said = Said::of(&json!({"description": "Deletes a page.\nFor everyone.",
            "schema": {"required": ["page"], "properties": {
                "page": {"type": "string", "description": "Its address."}, "why": {}}},
            "annotations": {"readOnlyHint": true, "destructiveHint": false}}))
        .unwrap();
        assert_eq!(
            said.lines,
            [
                "Deletes a page.",
                "For everyone.",
                "It is given: page (string). Its address.",
                "It may be given: why (any).",
                "The service says that it only reads. Flottille does not take its word for it.",
            ]
        );
        assert_eq!(Said::of(&Value::Null), None);
    }
}

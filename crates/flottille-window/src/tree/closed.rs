//! The list closed to its faces (#2680): the user's sessions, the projects and the usage limits are
//! one button each there, which opens beside it what the open list has under their headings; and the
//! edge that closes the list and opens it.

use gpui_design_system::{
    Align, Badge, Button, DotKind, Icon, Popover, changed, hoverable, icon, palette, space, tipped,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, InteractiveElement,
    IntoElement, ParentElement, Pixels, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, TestSupportExt as _, WeakEntity, Window, div, px, relative,
};

use super::{OwnSessions, Sidebar, TreeLevel, lines, sessions_scroll_id};
use crate::a11y::Told as _;
use crate::design::{self, Scale as _, list};
use crate::glyphs;
use crate::sentences::{say, say_count};
use crate::slide::At;
use crate::state::AgentState;

/// The element id of the edge that closes the list and opens it.
pub fn edge_id() -> ElementId {
    ElementId::Name("list-edge".into())
}

/// A section of the open list that is a button of the closed one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Limits,
    Sessions,
    Projects,
}

impl Part {
    /// The element id of its button.
    pub fn button_id(self) -> ElementId {
        ElementId::Name(format!("{}-button", self.name()).into())
    }

    /// The element id of its panel, as the kit draws it.
    pub fn panel_id(self) -> ElementId {
        ElementId::Name(format!("{}-panel-menu", self.name()).into())
    }

    fn name(self) -> &'static str {
        match self {
            Part::Limits => "list-limits",
            Part::Sessions => "list-sessions",
            Part::Projects => "list-projects",
        }
    }
}

/// What the user's own sessions say all together, once the list is closed: the strongest of it is a
/// dot on their button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnSays {
    pub waiting: usize,
    pub new: usize,
    pub working: usize,
}

impl OwnSays {
    pub(super) fn of(own: &OwnSessions, cx: &App) -> Self {
        let mut says = Self::default();
        for row in own.sessions() {
            let row = row.read(cx);
            match (row.mark(), row.unread()) {
                (Some(AgentState::NeedsYou), _) => says.waiting += 1,
                (Some(AgentState::Running), _) => says.working += 1,
                (None, Some(_)) => says.new += 1,
                _ => {}
            }
        }
        says
    }

    fn dot(self) -> Option<DotKind> {
        match self {
            Self { waiting: 1.., .. } => Some(DotKind::Needs),
            Self { new: 1.., .. } => Some(DotKind::Ink),
            Self { working: 1.., .. } => Some(DotKind::Run),
            _ => None,
        }
    }

    fn said(self) -> String {
        let count = |count: usize| count as u64;
        match self {
            Self {
                waiting: held @ 1..,
                ..
            } => say_count!("list.sessions_waiting", count(held)),
            Self {
                new: held @ 1.., ..
            } => say_count!("list.sessions_new", count(held)),
            Self {
                working: held @ 1..,
                ..
            } => say_count!("list.sessions_working", count(held)),
            _ => say!("list.sessions").to_owned(),
        }
    }
}

/// What a button of the closed list shows.
enum Face {
    Limits(String),
    Sessions(OwnSays),
    /// The first projects, by their titles.
    Projects(Vec<SharedString>),
}

/// The panels of the closed list's buttons.
pub(super) struct Panels {
    limits: Entity<Popover>,
    sessions: Entity<Popover>,
    projects: Entity<Popover>,
    sessions_scroll: ScrollHandle,
}

impl Panels {
    pub(super) fn new(cx: &mut Context<Sidebar>) -> Self {
        // What the list holds changed: a panel that is open says it too.
        cx.observe_self(|this, cx| {
            if this.slide.read(cx).is_closed() {
                for panel in this.panels.each() {
                    panel.update(cx, |_, cx| cx.notify());
                }
            }
        })
        .detach();
        Self {
            limits: panel(Part::Limits, say!("list.limits"), cx),
            sessions: panel(Part::Sessions, say!("list.sessions"), cx),
            projects: panel(Part::Projects, say!("list.projects"), cx),
            sessions_scroll: ScrollHandle::new(),
        }
    }

    fn each(&self) -> [Entity<Popover>; 3] {
        [&self.limits, &self.sessions, &self.projects].map(Clone::clone)
    }

    fn of(&self, part: Part) -> &Entity<Popover> {
        match part {
            Part::Limits => &self.limits,
            Part::Sessions => &self.sessions,
            Part::Projects => &self.projects,
        }
    }

    /// Whether one is open: it draws the rows the list would.
    pub(super) fn any_open(&self, cx: &App) -> bool {
        self.each().iter().any(|panel| panel.read(cx).is_open())
    }
}

/// How far the panel is from its button, and the empty line its popover hangs from.
const APART: Pixels = design::step::SNUG;
const LINE: Pixels = px(1.);

/// The kit's popover opens under its trigger, and under this one it would hide the buttons that
/// follow: its trigger is an empty line past the button, a step over it, and what opens under that
/// line is beside the button.
fn panel(part: Part, label: &'static str, cx: &mut Context<Sidebar>) -> Entity<Popover> {
    let (sidebar, held): (WeakEntity<Sidebar>, _) = (cx.weak_entity(), cx.weak_entity());
    let id = ElementId::Name(format!("{}-panel", part.name()).into());
    cx.new(|cx| {
        Popover::new(
            id,
            move |open, toggle, window, cx| {
                let face = (sidebar.upgrade()).map(|sidebar| sidebar.read(cx).face(part, cx));
                let button = face.map(|face| {
                    let focus = toggle.focus().clone();
                    drawn(part, face, open, window, cx, |button| {
                        button
                            .track_focus(&focus)
                            .on_click(move |_, window, cx| toggle.call(window, cx))
                    })
                });
                div()
                    .relative()
                    .w(px(0.))
                    .h(LINE)
                    .child(
                        div()
                            .absolute()
                            .top(LINE + design::step::TIGHT)
                            .left(-(list::INSIDE_CLOSED + APART))
                            .w(list::INSIDE_CLOSED)
                            .children(button),
                    )
                    .into_any_element()
            },
            move |window, cx| {
                held.update(cx, |sidebar, cx| sidebar.held(part, window, cx))
                    .unwrap_or_else(|_| div().into_any_element())
            },
            cx,
        )
        .align(Align::Start)
        .label(label)
    })
}

/// The button of `part`, whose click `wired` gives it.
fn drawn(
    part: Part,
    face: Face,
    open: bool,
    window: &mut Window,
    cx: &mut App,
    wired: impl FnOnce(Button) -> Button,
) -> AnyElement {
    let (glyph, said) = match &face {
        Face::Limits(said) => (Icon::Clock, SharedString::from(said.clone())),
        Face::Sessions(says) => (glyphs::MESSAGE, SharedString::from(says.said())),
        Face::Projects(_) => (glyphs::BLANK, SharedString::from(say!("list.projects"))),
    };
    let mut button = Button::icon(part.button_id(), glyph, said)
        .full_width()
        .ghost()
        .chosen(open)
        .expanded(open)
        .tooltip_hidden(open);
    if let Face::Sessions(says) = &face
        && let Some(dot) = says.dot()
    {
        button = button.badge(Badge::dot(dot));
    }
    let button = wired(button);
    let Face::Projects(titles) = face else {
        return button.into_any_element();
    };
    div()
        .relative()
        .child(button)
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(tiles(&titles, window, cx)),
        )
        .into_any_element()
}

/// The icon of the projects: four tiles, the pictures of the first four on them, and an empty tile
/// where there is none.
fn tiles(titles: &[SharedString], window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
    let p = palette(cx);
    let far = list::TILES - list::TILE - design::step::HAIR;
    let near = design::step::HAIR;
    let places = [(near, near), (far, near), (near, far), (far, far)];
    let tiles = places.into_iter().enumerate().map(|(at, (left, top))| {
        let title = titles.get(at).cloned().unwrap_or_default();
        let shown = changed(
            &ElementId::Name(format!("list-projects-tile-{at}").into()),
            &title,
            window,
            cx,
        );
        let tile = div().absolute().left(left).top(top).opacity(shown);
        match title.is_empty() {
            false => tile.child(crate::project_picture::drawn(&title, list::TILE, cx)),
            true => tile.child(
                div()
                    .size(list::TILE)
                    .rounded(list::TILE * 0.3)
                    .border_1()
                    .border_color(p.mute)
                    .bg(p.mute.opacity(0.2)),
            ),
        }
    });
    let tiles = tiles.collect::<Vec<_>>();
    div().relative().size(list::TILES).children(tiles)
}

/// The title of a panel, with what it offers at its end.
fn titled(label: &'static str, offers: Option<AnyElement>, cx: &App) -> Div {
    let p = palette(cx);
    div()
        .flex_none()
        .h(list::HEADING)
        .pl(space::SM)
        .flex()
        .items_center()
        .text_detail()
        .text_color(p.faint)
        .child(div().flex_1().child(label))
        .children(offers)
}

/// The last line of a panel, which makes one more of what it holds.
fn adds(
    id: &'static str,
    label: &'static str,
    cx: &App,
    adds: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let plus = icon(Icon::Plus).size(px(18.)).text_color(palette(cx).mute);
    let row = TreeLevel::Session
        .row(id, label)
        .leading(plus)
        .on_click(move |_, window, cx| adds(window, cx));
    let row = div().flex_none().pt(list::BETWEEN).child(row);
    row.into_any_element()
}

/// The most of the window's height the sessions take in their panel, and the projects in theirs.
const SESSIONS_SHARE: f32 = 0.4;
const PROJECTS_SHARE: f32 = 0.6;

/// How much the line of the edge shows under the pointer, and how much shorter it starts at each end.
const EDGE_SHOWN: f32 = 0.6;
const EDGE_SHORT: f32 = 0.07;

impl Sidebar {
    /// Closes the panel that is open, its button taking the focus back.
    pub(crate) fn close_panels(&self, window: &mut Window, cx: &mut Context<Self>) {
        for panel in self.panels.each() {
            if panel.read(cx).is_open() {
                panel.update(cx, |panel, cx| panel.close(window, cx));
            }
        }
    }

    /// Opens the panel of `part`, as its button does.
    pub fn open_panel(&self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        self.panels
            .of(part)
            .update(cx, |panel, cx| panel.open(window, cx));
    }

    /// Whether the panel of `part` is open.
    pub fn panel_is_open(&self, part: Part, cx: &App) -> bool {
        self.panels.of(part).read(cx).is_open()
    }

    /// What the user's own sessions say once the list is closed.
    pub fn own_says(&self) -> OwnSays {
        self.own_says
    }

    /// The button of `part`, where the list has its heading while it is open.
    pub(super) fn button(&self, part: Part, at: At) -> Div {
        div()
            .relative()
            .flex_none()
            .w(list::INSIDE_CLOSED)
            .h(design::BUTTON)
            .left(at.between(-design::step::SNUG, px(0.)))
            .opacity(at.marks)
            .child(
                div()
                    .absolute()
                    .top(-(LINE + design::step::TIGHT))
                    .left(list::INSIDE_CLOSED + APART)
                    .child(self.panels.of(part).clone()),
            )
    }

    fn face(&self, part: Part, cx: &App) -> Face {
        match part {
            Part::Limits => {
                let said = self.limits.iter().map(super::limit_said);
                Face::Limits(said.collect::<Vec<_>>().join("\n"))
            }
            Part::Sessions => Face::Sessions(self.own_says),
            Part::Projects => {
                let nodes: Vec<_> = match self.by_machine {
                    true => (self.sections.iter())
                        .flat_map(|section| section.read(cx).projects(cx))
                        .collect(),
                    false => (self.arranged.groups.iter())
                        .flat_map(|group| &group.rows)
                        .chain(&self.arranged.loose)
                        .cloned()
                        .collect(),
                };
                let mut titles: Vec<SharedString> = Vec::new();
                for node in nodes {
                    let title = &node.read(cx).title;
                    if titles.len() < 4 && !titles.contains(title) {
                        titles.push(title.clone());
                    }
                }
                Face::Projects(titles)
            }
        }
    }

    /// What the panel of `part` holds. Nothing once the list is open again: it draws them.
    fn held(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.slide.read(cx).is_closed() {
            return div().into_any_element();
        }
        let tall = window.viewport_size().height;
        let shell = self.shell.clone();
        match part {
            Part::Limits => div()
                .w(list::SESSIONS_PANEL)
                .children(self.limit_lines(window, cx))
                .into_any_element(),
            Part::Sessions => {
                let ended = (self.ended.clone()).filter(|(_, present)| *present);
                div()
                    .w(list::SESSIONS_PANEL)
                    .flex()
                    .flex_col()
                    .child(titled(say!("list.sessions"), None, cx))
                    .child(
                        div()
                            .id(sessions_scroll_id())
                            .max_h(tall * SESSIONS_SHARE)
                            .overflow_y_scroll()
                            .track_scroll(&self.panels.sessions_scroll)
                            .child(self.own.clone())
                            .test_support(),
                    )
                    .children(ended.map(|(group, _)| {
                        div()
                            .id("ended-footer")
                            .pt(list::BETWEEN)
                            .child(group)
                            .test_support()
                    }))
                    .child(adds(
                        "new-session",
                        say!("list.new_session"),
                        cx,
                        move |window, cx| {
                            shell
                                .update(cx, |shell, cx| shell.new_session(window, cx))
                                .ok();
                        },
                    ))
                    .into_any_element()
            }
            Part::Projects => {
                let arrange = self.arrange.clone().map(IntoElement::into_any_element);
                let title = titled(say!("list.projects"), arrange, cx);
                let (projects, sections) = self.project_rows(cx);
                div()
                    .w(list::PROJECTS_PANEL)
                    .flex()
                    .flex_col()
                    .child(title)
                    .child(
                        div()
                            .id("list-projects-scroll")
                            .max_h(tall * PROJECTS_SHARE)
                            .overflow_y_scroll()
                            .child(projects)
                            .child(lines(sections))
                            .test_support(),
                    )
                    .child(adds(
                        "add-project",
                        say!("list.add_project"),
                        cx,
                        move |window, cx| {
                            shell
                                .update(cx, |shell, cx| shell.add_project(window, cx))
                                .ok();
                        },
                    ))
                    .into_any_element()
            }
        }
    }

    /// The edge that closes the list, or opens it: a line comes under the pointer. A narrow window has
    /// none, as it has no room for the list open.
    pub(super) fn edge(
        &self,
        at: At,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.slide.read(cx).can_open() {
            return None;
        }
        let p = palette(cx);
        let said = match at.shut {
            true => say!("list.open"),
            false => say!("list.close"),
        };
        let shell = self.shell.clone();
        let edge = div()
            .id(edge_id())
            .size_full()
            .cursor_pointer()
            .aria_label(said)
            .aria_expanded(!at.shut)
            .presses(move |_, window, cx| {
                shell
                    .update(cx, |shell, cx| shell.toggle_list(window, cx))
                    .ok();
            });
        let edge = hoverable(edge, move |edge, hover| {
            // It grows to its height as it comes.
            let short = relative(EDGE_SHORT * (1. - hover));
            edge.child(
                div()
                    .absolute()
                    .right(list::EDGE_PAST)
                    .w(list::EDGE_LINE)
                    .top(short)
                    .bottom(short)
                    .rounded_full()
                    .bg(p.faint)
                    .opacity(EDGE_SHOWN * hover),
            )
        });
        let tall = window.viewport_size().height / 2. - list::EDGE_INSET;
        let told = div().id("list-edge-tip").size_full().child(edge);
        let edge = div()
            .absolute()
            .top(list::EDGE_INSET)
            .bottom(list::EDGE_INSET)
            .right(-list::EDGE_PAST)
            .w(list::EDGE)
            .child(tipped(told, said, f32::from(tall), window, cx));
        Some(edge.into_any_element())
    }
}

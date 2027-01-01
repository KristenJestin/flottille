//! The page of the settings: its subjects at the left, in groups, what the chosen one holds beside
//! them, and a search that finds a setting and lights its line. In a narrow page the subjects are a
//! list, and each opens in its place. The page knows nothing of what a subject holds
//! ([`super::subject`]): a machine's settings and a project's are the same page, whose subjects
//! differ ([`Framed`]).
//!
//! It is not shown to the user yet: the dialog of before is ([`SettingsAsPage`]).

use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::{
    Button, FollowFocus, Icon, KeyList, ListKeys, ListRow, Listing, SearchField, enter, fade,
    follow_theme, hoverable, icon, palette, space,
};
use gpui_kit::base::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, EventEmitter, FocusHandle,
    Global, InteractiveElement, IntoElement, ParentElement, Pixels, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt as _, Window,
    div, point, px,
};

use super::subject::{Hit, Line, Pointed, Subject, find, path_of};
use crate::a11y::Told as _;
use crate::design::{Scale as _, step};
use crate::sentences::say;

/// Whether the settings are this page rather than the dialog: never yet but in the tests and in the
/// example of the shell. The last ticket of the settings turns it on, and it goes.
#[derive(Clone, Copy, Debug, Default)]
pub struct SettingsAsPage(pub bool);

impl Global for SettingsAsPage {}

/// Whether the settings are a page in this window.
pub fn as_page(cx: &App) -> bool {
    cx.try_global::<SettingsAsPage>().is_some_and(|page| page.0)
}

/// At this width and under, the page has one column.
pub const ONE_COLUMN: Pixels = px(800.);
/// The width of the subjects.
const SUBJECTS: Pixels = px(236.);
/// The most what a subject holds takes.
const COLUMN: Pixels = px(700.);
/// The height of the page's header, and of a heading of the list.
const HEADER: Pixels = px(64.);
const HEADING: Pixels = px(28.);

/// Settings the page can hold: those of a machine, those of a project.
pub trait Framed: Render + Sized {
    /// What the ids of its page start with.
    const KEY: &'static str;

    fn subjects() -> &'static [&'static Subject<Self>];

    /// Whose they are, for what enters again when another's are shown.
    fn whose(&self) -> SharedString;

    /// The subject asked for: it draws [`body`] of it from now on.
    fn show(&mut self, subject: &'static str, cx: &mut Context<Self>);

    /// What stands before the blocks of every subject.
    fn first(&self, cx: &mut Context<Self>) -> AnyElement;

    /// What stands at the end of the header.
    fn trailing(page: &Entity<Self>, window: &mut Window, cx: &mut App) -> Option<AnyElement>;

    /// What stands over the search and the list of subjects.
    fn over_list(_: &Entity<Self>, _: &App) -> Option<AnyElement> {
        None
    }
}

/// The subjects listed for `page`: those that have something, and are there now.
fn listed<P: Framed>(page: &P, cx: &App) -> Vec<&'static Subject<P>> {
    P::subjects()
        .iter()
        .copied()
        .filter(|subject| subject.draw.is_some() && (subject.shown)(page, cx))
        .collect()
}

/// The subject `at` of `page`, else the first one listed.
fn shown<P: Framed>(page: &P, at: &str, cx: &App) -> Option<&'static Subject<P>> {
    let listed = listed(page, cx);
    listed
        .iter()
        .find(|subject| subject.key == at)
        .or(listed.first())
        .copied()
}

fn id<P: Framed>(part: impl std::fmt::Display) -> ElementId {
    ElementId::Name(format!("{}-{part}", P::KEY).into())
}

/// What the subject `at` holds, which its settings draw: each block enters on its own.
pub fn body<P: Framed>(
    page: &mut P,
    at: &'static str,
    window: &mut Window,
    cx: &mut Context<P>,
) -> AnyElement {
    let Some((subject, draw)) =
        shown(page, at, cx).and_then(|subject| Some((subject, subject.draw?)))
    else {
        return div().into_any_element();
    };
    let whose = page.whose();
    let first = page.first(cx);
    let blocks = draw(page, window, cx);
    div()
        .w_full()
        .flex()
        .flex_col()
        .child(first)
        .children(blocks.into_iter().enumerate().map(|(n, block)| {
            div().when(n > 0, |d| d.mt(space::XXL)).child(enter(
                id::<P>(format!("enter-{whose}-{}-{n}", subject.key)),
                2 + n,
                block,
            ))
        }))
        .into_any_element()
}

/// The user went to a subject, or back to the list of a narrow page (`None`): a place of the
/// window's history.
pub struct Went(pub Option<&'static str>);

/// The page being brought to a place.
struct Seek {
    /// Runs once the place was drawn, from where the page was then.
    motion: Option<(Motion, Pixels)>,
    /// Where it was last put: anywhere else, the user scrolled, and it stops.
    at: Pixels,
    /// How many frames the place was waited for: one that is not drawn is given up.
    waited: usize,
}

/// The frames a place is waited for.
const WAIT: usize = 30;

pub struct Frame<P: Framed> {
    page: Entity<P>,
    _page: Subscription,
    at: &'static str,
    /// In one column: the subject is shown, not the list.
    inside: bool,
    one_column: bool,
    search: Entity<InputState>,
    _typed: Subscription,
    query: SharedString,
    hits: Listing<Hit<P>>,
    /// The hit the keys are on.
    marked: usize,
    keys: ListKeys,
    /// Each group's list keeps its own; so do the hits, the subjects and what one holds.
    groups: Vec<ScrollHandle>,
    hits_scroll: ScrollHandle,
    list_scroll: ScrollHandle,
    body_scroll: ScrollHandle,
    pointed: Entity<Pointed>,
    seek: Option<Seek>,
    /// The page's own: it takes the keyboard from a list or a field that goes.
    focus: FocusHandle,
}

impl<P: Framed> EventEmitter<Went> for Frame<P> {}

impl<P: Framed> Frame<P> {
    pub fn new(page: Entity<P>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            follow_theme(&mut input, cx);
            input
        });
        let _typed = cx.subscribe_in(
            &search,
            window,
            |this, input, event, window, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value();
                    if query != this.query {
                        this.query = query;
                        this.marked = 0;
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    let hit = this
                        .hits
                        .rows()
                        .filter(|row| !row.placement.is_gone())
                        .map(|row| row.value.clone())
                        .nth(this.marked);
                    if let Some(hit) = hit {
                        this.go_to_line(hit.subject, hit.line, window, cx);
                    }
                }
                _ => {}
            },
        );
        let at = P::subjects().first().map_or("", |subject| subject.key);
        page.update(cx, |page, cx| page.show(at, cx));
        Self {
            _page: cx.observe(&page, |_, _, cx| cx.notify()),
            page,
            at,
            inside: false,
            one_column: false,
            search,
            _typed,
            query: SharedString::default(),
            hits: Listing::default(),
            marked: 0,
            keys: ListKeys::new(),
            groups: Vec::new(),
            hits_scroll: ScrollHandle::new(),
            list_scroll: ScrollHandle::new(),
            body_scroll: ScrollHandle::new(),
            pointed: Pointed::of(cx),
            seek: None,
            focus: cx.focus_handle(),
        }
    }

    /// Whose settings it shows.
    pub fn page(&self) -> &Entity<P> {
        &self.page
    }

    /// The settings of another machine: the subject stays.
    pub fn set_page(&mut self, page: Entity<P>, cx: &mut Context<Self>) {
        if self.page != page {
            self._page = cx.observe(&page, |_, _, cx| cx.notify());
            self.page = page;
            self.page.update(cx, |page, cx| page.show(self.at, cx));
            cx.notify();
        }
    }

    /// The page opens, on its list when it has one column: what its rows say is asked for.
    pub fn opened(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inside = false;
        self.forget_search(window, cx);
        self.read(cx);
        cx.notify();
    }

    /// Asks for what the rows of the list say.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.page.update(cx, |page, cx| {
            for subject in P::subjects().iter().filter(|s| s.draw.is_some()) {
                (subject.read)(page, cx);
            }
        });
    }

    /// Whether the page is this wide.
    pub fn set_width(&mut self, width: Pixels, cx: &mut Context<Self>) {
        let one_column = width <= ONE_COLUMN;
        if self.one_column != one_column {
            self.one_column = one_column;
            cx.notify();
        }
    }

    /// Where the page is, for the window's history: `None` on the list of a narrow page.
    pub fn at(&self, cx: &App) -> Option<&'static str> {
        let subject = shown(self.page.read(cx), self.at, cx)?;
        (self.inside || !self.one_column).then_some(subject.key)
    }

    /// Back or forward to where the page was.
    pub fn stand(&mut self, at: Option<&'static str>, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_search(window, cx);
        match at {
            Some(subject) => self.put(subject, cx),
            None => self.inside = false,
        }
        cx.notify();
    }

    /// The user goes to a subject.
    pub fn go(&mut self, subject: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        // What was pressed goes: the list of a narrow page, or what was found. A key pressed next
        // would otherwise reach nothing.
        if self.one_column || !self.query.is_empty() {
            window.focus(&self.focus, cx);
        }
        self.forget_search(window, cx);
        self.put(subject, cx);
        cx.emit(Went(self.at(cx)));
    }

    /// The page takes the keyboard: what was pressed to come to it is gone, and a key pressed next
    /// would otherwise reach nothing.
    pub fn take_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    /// Leads to `place` of a subject, as a link does: what folds it opens, it comes into sight and
    /// lights for a moment.
    pub fn lead_to(
        &mut self,
        subject: &str,
        place: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(subject) = P::subjects().iter().find(|s| s.key == subject) else {
            return;
        };
        self.take_focus(window, cx);
        match subject.lines.iter().find(|line| line.place == place) {
            Some(line) => self.go_to_line(subject, line, window, cx),
            None => self.go(subject.key, window, cx),
        }
    }

    fn go_to_line(
        &mut self,
        subject: &'static Subject<P>,
        line: &'static Line<P>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go(subject.key, window, cx);
        self.page.update(cx, |page, cx| (line.unfold)(page, cx));
        let scroll = self.body_scroll.clone();
        self.pointed
            .update(cx, |pointed, cx| pointed.light(line.place, &scroll, cx));
        self.seek = Some(Seek {
            motion: None,
            at: self.body_scroll.offset().y,
            waited: 0,
        });
        cx.notify();
    }

    fn put(&mut self, subject: &'static str, cx: &mut Context<Self>) {
        self.inside = true;
        self.seek = None;
        self.pointed.update(cx, |pointed, cx| pointed.dim(cx));
        if self.at != subject {
            self.at = subject;
            self.body_scroll.set_offset(point(px(0.), px(0.)));
            crate::opening::forget_edit(cx);
            self.page.update(cx, |page, cx| page.show(subject, cx));
        }
        cx.notify();
    }

    fn forget_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.query.is_empty() {
            self.query = SharedString::default();
            self.search
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    /// Brings the place asked for into sight, over [`PANEL`]: one that is there already stays.
    fn glide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut seek) = self.seek.take() else {
            return;
        };
        let here = self.body_scroll.offset();
        if (here.y - seek.at).abs() > px(1.) {
            return;
        }
        let now = cx.background_executor().now();
        let Some((top, height)) = self.pointed.read(cx).spot.get() else {
            seek.waited += 1;
            if seek.waited < WAIT {
                self.seek = Some(seek);
                window.request_animation_frame();
            }
            return;
        };
        let (motion, from) = *seek.motion.get_or_insert_with(|| {
            let mut motion = Motion::settled(0.);
            motion.animate(1., PANEL, now, cx.reduce_motion());
            (motion, here.y)
        });
        let view = self.body_scroll.bounds().size.height;
        let in_sight = top + from >= px(0.) && top + height + from <= view;
        let to = match (in_sight, height < view) {
            (true, _) => from,
            (false, true) => (view - height) / 2. - top,
            (false, false) => -top,
        }
        .max(-self.body_scroll.max_offset().y)
        .min(px(0.));
        seek.at = from + (to - from) * motion.value(now);
        self.body_scroll.set_offset(point(here.x, seek.at));
        if motion.is_running(now) {
            self.seek = Some(seek);
            window.request_animation_frame();
        }
    }

    fn header(
        &self,
        subject: Option<&'static Subject<P>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<P> {
        let p = palette(cx);
        let inside = self.one_column && self.inside;
        let title = match subject {
            Some(subject) if inside => (subject.name)(),
            _ => say!("settings.page.title"),
        };
        let trailing = P::trailing(&self.page, window, cx);
        div()
            .flex_none()
            .h(HEADER)
            .pl(space::XL)
            .pr(step::WIDE)
            .flex()
            .items_center()
            .gap(space::SM)
            .when(inside, |d| {
                d.child(enter(
                    id::<P>("enter-back"),
                    0,
                    Button::icon(id::<P>("back"), Icon::Previous, say!("settings.page.back"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.inside = false;
                            window.focus(&this.focus, cx);
                            cx.notify();
                        })),
                ))
            })
            .child(
                div()
                    .id(id::<P>("title"))
                    .reads(title)
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_title()
                    .text_color(p.text)
                    .child(gpui_design_system::changing(
                        id::<P>("title-words"),
                        title,
                        |title| title.into_any_element(),
                    ))
                    .test_support(),
            )
            .children(trailing.map(|trailing| div().flex_none().child(trailing)))
    }

    /// The subjects, each group a list the arrows go through.
    fn list(
        &mut self,
        listed: &[&'static Subject<P>],
        chosen: Option<&'static Subject<P>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let mut groups: Vec<(&'static str, Vec<&'static Subject<P>>)> = Vec::new();
        for subject in listed.iter().copied() {
            let name = (subject.group)();
            match groups.last_mut() {
                Some((group, subjects)) if *group == name => subjects.push(subject),
                _ => groups.push((name, vec![subject])),
            }
        }
        self.groups
            .resize_with(groups.len().max(self.groups.len()), ScrollHandle::new);
        let mut blocks = Vec::new();
        for (n, (name, subjects)) in groups.into_iter().enumerate() {
            let at = chosen.and_then(|on| subjects.iter().position(|s| s.key == on.key));
            let keys: Vec<&'static str> = subjects.iter().map(|subject| subject.key).collect();
            let this = cx.entity().downgrade();
            let label = match name {
                "" => say!("settings.page.title"),
                name => name,
            };
            let mut list = KeyList::new(
                id::<P>(format!("group-{n}")),
                label,
                &self.groups[n],
                Pixels::MAX,
            )
            .chosen(at)
            .on_choose(move |at, window, cx| {
                let Some(key) = keys.get(at).copied() else {
                    return;
                };
                this.update(cx, |this, cx| this.go(key, window, cx)).ok();
            });
            for (at_row, subject) in subjects.iter().copied().enumerate() {
                let row = self.row(subject, at == Some(at_row), window, cx);
                list = list.child(
                    div()
                        .when(at_row > 0, |d| d.pt(step::HAIR))
                        .when(subject.within.is_some(), |d| d.pl(space::XL))
                        .child(row),
                );
            }
            let heading = (!name.is_empty()).then(|| {
                div()
                    .id(id::<P>(format!("heading-{n}")))
                    .reads(name)
                    .h(HEADING)
                    .mt(space::MD)
                    .pl(step::SNUG)
                    .flex()
                    .items_center()
                    .text_detail()
                    .text_color(p.faint)
                    .child(name)
                    .test_support()
            });
            blocks.push(enter(
                id::<P>(format!("enter-group-{n}")),
                1 + n,
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .children(heading)
                    .child(list),
            ));
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .children(blocks)
            .into_any_element()
    }

    /// The row of a subject: its icon and its name, and at its end "Off" while it is, else what
    /// waits for the user in it.
    fn row(
        &self,
        subject: &'static Subject<P>,
        chosen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<P> {
        let p = palette(cx);
        let page = self.page.read(cx);
        let is_off = (subject.off)(page, cx);
        let waits = (subject.waits)(page, cx).filter(|_| !is_off);
        let part = |part: &str| id::<P>(format!("subject-{}{part}", subject.key));
        let off = fade(part("-is-off"), is_off, PANEL, window, cx);
        let ink = match chosen {
            true => p.text,
            false => p.mute,
        };
        let said = |name: &str, words: SharedString| {
            div()
                .id(part(name))
                .reads(words.clone())
                .text_detail()
                .child(words)
                .test_support()
        };
        ListRow::new(part(""), (subject.name)())
            .leading(
                icon(subject.icon)
                    .size(space::LG)
                    .text_color(ink)
                    .opacity(1. - 0.5 * off),
            )
            .when_some(waits, |row, words| {
                let words = said("-waits", words).text_color(p.wait_ink());
                row.trailing(enter(part("-waits-enter"), 0, words))
            })
            .when(off > 0., |row| {
                let words = said("-off", say!("common.is_off").into());
                row.trailing(words.text_color(p.faint_over(1.)).opacity(off))
            })
            .selected(chosen)
            .on_click(cx.listener(move |this, _, window, cx| this.go(subject.key, window, cx)))
    }

    /// What the search found, in place of the subjects.
    fn found(&mut self, listed: &[&'static Subject<P>], cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let hits = find(listed, &self.query);
        let count = hits.len();
        self.marked = self.marked.min(count.saturating_sub(1));
        let now = cx.background_executor().now();
        self.hits.sync(
            hits.into_iter()
                .map(|hit| (format!("{}-{}", hit.subject.key, (hit.line.name)()), hit)),
            now,
            cx.reduce_motion(),
        );
        let this = cx.entity().downgrade();
        let mut list = KeyList::new(
            id::<P>("hits"),
            say!("settings.page.find"),
            &self.hits_scroll,
            Pixels::MAX,
        )
        .moved_by(&self.keys)
        .chosen((count > 0).then_some(self.marked))
        .on_choose(move |at, _, cx| {
            this.update(cx, |this, cx| {
                this.marked = at;
                cx.notify();
            })
            .ok();
        });
        let mut at = 0;
        for row in self.hits.rows() {
            let hit = row.value.clone();
            let marked = !row.placement.is_gone() && at == self.marked;
            let drawn = ListRow::new(id::<P>(format!("hit-{}", row.key)), (hit.line.name)())
                .pieces(hit.pieces)
                .line(path_of(hit.subject, listed))
                .leading(icon(hit.subject.icon).size(space::LG).text_color(p.mute))
                .marked(marked)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.go_to_line(hit.subject, hit.line, window, cx)
                }));
            list = list.item(
                id::<P>(format!("hit-item-{}", row.key)),
                row.placement,
                div().when(at > 0, |d| d.pt(step::HAIR)).child(drawn),
            );
            if !row.placement.is_gone() {
                at += 1;
            }
        }
        let none = gpui_design_system::presence(
            id::<P>("none-block"),
            count == 0,
            div()
                .id(id::<P>("none"))
                .reads(say!("settings.page.none"))
                .p(step::SNUG)
                .text_detail()
                .text_color(p.faint)
                .child(say!("settings.page.none"))
                .test_support(),
        );
        enter(
            id::<P>("enter-hits"),
            0,
            div().w_full().flex().flex_col().child(list).child(none),
        )
        .into_any_element()
    }

    /// The title of the subject, after the one it is a part of, which leads there.
    fn heading(
        &self,
        subject: &'static Subject<P>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<P> {
        let p = palette(cx);
        let outer = subject
            .within
            .and_then(|outer| P::subjects().iter().find(|s| s.key == outer))
            .filter(|outer| outer.draw.is_some());
        let outer = outer.map(|outer| {
            let name = (outer.name)();
            hoverable(
                div()
                    .id(id::<P>("outer"))
                    .aria_label(name)
                    .cursor_pointer()
                    .presses(cx.listener(move |this, _, window, cx| this.go(outer.key, window, cx)))
                    .child(name),
                move |d, t| d.text_color(gpui_design_system::color::mix(p.faint, p.text, t)),
            )
        });
        let inside = outer.is_some();
        div()
            .flex()
            .gap(space::SM)
            .pl(space::LG)
            .pb(space::LG)
            .text_title()
            .children(outer)
            .when(inside, |d| d.child(div().text_color(p.faint).child("/")))
            .child(
                div()
                    .id(id::<P>("subject-title"))
                    .reads((subject.name)())
                    .child((subject.name)())
                    .test_support(),
            )
    }
}

impl<P: Framed> Render for Frame<P> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _frame = crate::timings::frame("settings", cx);
        crate::timings::shown_once_drawn("settings", window, cx);
        self.glide(window, cx);
        let listed = listed(self.page.read(cx), cx);
        let subject = shown(self.page.read(cx), self.at, cx);
        let one = self.one_column;
        let header = self.header(subject, window, cx);
        let nav = (!one || !self.inside).then(|| {
            let list = match self.query.trim().is_empty() {
                true => self.list(&listed, subject, window, cx),
                false => self.found(&listed, cx),
            };
            let field =
                SearchField::new(id::<P>("search"), &self.search, say!("settings.page.find"))
                    .placeholder(say!("settings.page.find"))
                    .moves(&self.keys);
            let over = P::over_list(&self.page, cx);
            let over = over.map(|over| enter(id::<P>("enter-over"), 0, over));
            let column = div()
                .id(id::<P>("subjects"))
                .track_scroll(&self.list_scroll)
                .h_full()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .pl(space::MD)
                .pr(if one { space::MD } else { space::SM })
                .pb(space::XL)
                .children(over.map(|over| div().flex_none().child(over)))
                .child(div().flex_none().pb(step::SNUG).child(field))
                .child(div().flex_none().child(list))
                .test_support();
            div()
                .h_full()
                .map(|d| match one {
                    true => d.w_full(),
                    false => d.w(SUBJECTS).flex_none(),
                })
                .child(FollowFocus::new(
                    id::<P>("subjects-focus"),
                    &self.list_scroll,
                    column,
                ))
        });
        let body = (!one || self.inside).then(|| {
            let heading = subject.filter(|_| !one).map(|subject| {
                enter(
                    id::<P>(format!("enter-title-{}", subject.key)),
                    1,
                    self.heading(subject, cx),
                )
            });
            let column = div()
                .id(id::<P>("body"))
                .track_scroll(&self.body_scroll)
                .size_full()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .when(one, |d| d.items_center())
                .px(if one { space::LG } else { space::XL })
                .pt(step::HAIR)
                .pb(space::XXXL);
            // Held after what it holds: a machine that is off says so, and takes no change.
            let column = column.child(
                div()
                    .w_full()
                    .max_w(COLUMN)
                    .flex_none()
                    .children(heading)
                    .child(self.page.clone()),
            );
            let column = crate::machines::hold(column, window, cx).test_support();
            div().flex_1().min_w_0().h_full().child(FollowFocus::new(
                id::<P>("body-focus"),
                &self.body_scroll,
                column,
            ))
        });
        div()
            .id(id::<P>("frame"))
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .text_color(palette(cx).text)
            .child(header)
            .child(div().flex_1().min_h_0().flex().children(nav).children(body))
            .test_support()
    }
}

//! What a page of settings is made of (`docs/reference/gpui.md`, "A subject of the settings"): a
//! [`Subject`] is one file, which says its name, its group, whether it is off, and its [`Line`]s
//! with the words the search knows them by. The page that holds them is [`super::frame`]'s.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_design_system::motion::PANEL;
use gpui_design_system::{fade, fuzzy, palette};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, Global,
    InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce, ScrollHandle, SharedString,
    Styled, Task, TestSupportExt as _, Window, canvas, div,
};

use crate::design::radius;
use crate::sentences::say;

/// A sentence of the window, said when it is shown: the language is known only then.
pub type Say = fn() -> &'static str;

/// What a subject holds: its blocks, one under the other, each entering on its own.
pub type Draw<P> = fn(&mut P, &mut Window, &mut Context<P>) -> Vec<AnyElement>;

/// One subject of the page of settings `P`.
pub struct Subject<P: 'static> {
    /// Its name in the code: its row is `<page>-subject-<key>`.
    pub key: &'static str,
    /// The heading it is listed under; nothing for the first ones.
    pub group: Say,
    pub icon: gpui_design_system::Icon,
    pub name: Say,
    /// The subject it is a part of, by its key: it is listed under it, set in.
    pub within: Option<&'static str>,
    /// What the search finds in it, and where a link to a setting leads.
    pub lines: &'static [Line<P>],
    /// What it holds. A subject that has nothing yet is neither listed nor found.
    pub draw: Option<Draw<P>>,
    /// Whether it is turned off as a whole: its row says "Off".
    pub off: fn(&P, &App) -> bool,
    /// What waits for the user in it, in a few words its row says ("1 to look at").
    pub waits: fn(&P, &App) -> Option<SharedString>,
    /// Whether it is there now: some are of one machine alone.
    pub shown: fn(&P, &App) -> bool,
    /// Asks for what its row says, as the page opens: the rest is asked as it is drawn.
    pub read: fn(&mut P, &mut Context<P>),
}

impl<P> Subject<P> {
    pub const fn new(
        key: &'static str,
        group: Say,
        icon: gpui_design_system::Icon,
        name: Say,
        lines: &'static [Line<P>],
    ) -> Self {
        Self {
            key,
            group,
            icon,
            name,
            within: None,
            lines,
            draw: None,
            off: |_, _| false,
            waits: |_, _| None,
            shown: |_, _| true,
            read: |_, _| {},
        }
    }

    pub const fn draw(mut self, draw: Draw<P>) -> Self {
        self.draw = Some(draw);
        self
    }

    pub const fn within(mut self, subject: &'static str) -> Self {
        self.within = Some(subject);
        self
    }

    pub const fn off(mut self, off: fn(&P, &App) -> bool) -> Self {
        self.off = off;
        self
    }

    pub const fn waits(mut self, waits: fn(&P, &App) -> Option<SharedString>) -> Self {
        self.waits = waits;
        self
    }

    pub const fn shown(mut self, shown: fn(&P, &App) -> bool) -> Self {
        self.shown = shown;
        self
    }

    pub const fn read(mut self, read: fn(&mut P, &mut Context<P>)) -> Self {
        self.read = read;
        self
    }
}

/// A setting the search finds: its name, and the [`place`] of its subject that lights up.
pub struct Line<P: 'static> {
    pub place: &'static str,
    pub name: Say,
    /// Other words it is found by: the name it had before, what people call it.
    pub also: Say,
    /// Opens what folds it.
    pub unfold: fn(&mut P, &mut Context<P>),
}

impl<P> Line<P> {
    pub const fn new(place: &'static str, name: Say) -> Self {
        Self {
            place,
            name,
            also: || "",
            unfold: |_, _| {},
        }
    }

    pub const fn also(mut self, also: Say) -> Self {
        self.also = also;
        self
    }

    pub const fn unfold(mut self, unfold: fn(&mut P, &mut Context<P>)) -> Self {
        self.unfold = unfold;
        self
    }
}

/// A line the search found.
pub struct Hit<P: 'static> {
    pub subject: &'static Subject<P>,
    pub line: &'static Line<P>,
    /// Its name in pieces, each with whether it was typed.
    pub pieces: Vec<(String, bool)>,
    /// How well it matches: the higher, the better.
    pub score: u32,
}

impl<P> Clone for Hit<P> {
    fn clone(&self) -> Self {
        Self {
            subject: self.subject,
            line: self.line,
            pieces: self.pieces.clone(),
            score: self.score,
        }
    }
}

/// The most lines a search lists.
const MOST: usize = 12;

/// The lines of `subjects` that `query` names, the best first: by their name, their other words
/// or their subject's.
pub fn find<P>(subjects: &[&'static Subject<P>], query: &str) -> Vec<Hit<P>> {
    let mut hits = find_all(subjects, query, "");
    hits.truncate(MOST);
    hits
}

/// All the lines [`find`] finds, where `also` names each of them besides: `settings`, in a search of
/// more than the settings.
pub fn find_all<P>(subjects: &[&'static Subject<P>], query: &str, also: &str) -> Vec<Hit<P>> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<Hit<P>> = Vec::new();
    for subject in subjects.iter().copied() {
        for line in subject.lines {
            let name = (line.name)();
            let around = format!("{} {} {also}", (line.also)(), (subject.name)());
            if let Some(found) = fuzzy::find(query, name, &around) {
                hits.push(Hit {
                    subject,
                    line,
                    pieces: found.pieces(name),
                    score: found.score,
                });
            }
        }
    }
    // Equal ones stay in the order of the page.
    hits.sort_by_key(|hit| std::cmp::Reverse(hit.score));
    hits
}

/// `Sessions / Reviews`: the name of a subject with the one it is a part of.
pub fn path_of<P>(subject: &Subject<P>, subjects: &[&'static Subject<P>]) -> SharedString {
    let outer = subject
        .within
        .and_then(|outer| subjects.iter().find(|s| s.key == outer));
    match outer {
        Some(outer) => say!(
            "settings.page.inside",
            outer = (outer.name)(),
            inner = (subject.name)()
        )
        .into(),
        None => (subject.name)().into(),
    }
}

/// How long a place stays lit once it is found.
pub const LIT: Duration = Duration::from_millis(1240);

/// Where a place is in what scrolls it: how far down, and how tall.
pub(super) type Spot = Rc<Cell<Option<(Pixels, Pixels)>>>;

/// The place a link or the search leads to. One for the window: a page of settings is shown at a
/// time, and a section that is a view of its own reads it as it draws.
pub(super) struct Pointed {
    place: Option<&'static str>,
    lit: bool,
    pub(super) spot: Spot,
    /// What scrolls the page the place is on.
    scroll: ScrollHandle,
    _dim: Task<()>,
}

struct PointedNow(Entity<Pointed>);

impl Global for PointedNow {}

impl Pointed {
    /// The window's, made with the first page of settings.
    pub(super) fn of(cx: &mut App) -> Entity<Self> {
        if let Some(PointedNow(pointed)) = cx.try_global() {
            return pointed.clone();
        }
        let pointed = cx.new(|_| Self {
            place: None,
            lit: false,
            spot: Spot::default(),
            scroll: ScrollHandle::new(),
            _dim: Task::ready(()),
        });
        cx.set_global(PointedNow(pointed.clone()));
        pointed
    }

    /// Lights `place`, for a moment.
    pub(super) fn light(
        &mut self,
        place: &'static str,
        scroll: &ScrollHandle,
        cx: &mut Context<Self>,
    ) {
        self.place = Some(place);
        self.lit = true;
        self.spot = Spot::default();
        self.scroll = scroll.clone();
        self._dim = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LIT).await;
            this.update(cx, |this, cx| {
                this.lit = false;
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    /// Nothing is lit: another subject was opened.
    pub(super) fn dim(&mut self, cx: &mut Context<Self>) {
        if self.place.take().is_some() {
            self.lit = false;
            cx.notify();
        }
    }
}

/// `content` is the place `key` of its subject: a [`Line`] that names it leads there, which
/// brings it into sight and lights it. It is drawn as it is otherwise.
pub fn place(key: &'static str, content: impl IntoElement) -> Place {
    Place {
        key,
        content: content.into_any_element(),
    }
}

#[derive(IntoElement)]
pub struct Place {
    key: &'static str,
    content: AnyElement,
}

impl RenderOnce for Place {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = ElementId::Name(format!("settings-place-{}", self.key).into());
        let pointed = cx
            .try_global::<PointedNow>()
            .map(|now| now.0.read(cx))
            .filter(|pointed| pointed.place == Some(self.key));
        let lit = pointed.is_some_and(|pointed| pointed.lit);
        let seen = pointed.map(|pointed| (pointed.spot.clone(), pointed.scroll.clone()));
        let t = fade(id.clone(), lit, PANEL, window, cx);
        let light = palette(cx).acc.opacity(0.16 * t);
        div()
            .id(id.clone())
            .relative()
            .w_full()
            .child(self.content)
            .children(seen.map(|(spot, scroll)| {
                canvas(
                    move |bounds: Bounds<Pixels>, _, _| {
                        let top = bounds.top() - scroll.bounds().top() - scroll.offset().y;
                        spot.set(Some((top, bounds.size.height)));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full()
            }))
            // Over the place, whose card is opaque; it takes no click.
            .when(t > 0., |d| {
                d.child(
                    div()
                        .id(ElementId::Name(
                            format!("settings-place-{}-lit", self.key).into(),
                        ))
                        .absolute()
                        .inset_0()
                        .rounded(radius::CARD)
                        .bg(light)
                        .test_support(),
                )
            })
            .test_support()
    }
}

//! What is out of sight in a long column is not built (#2426).
//!
//! A column that scrolls (the sidebar's sessions, a project's workspaces) holds all its rows, and
//! GPUI goes over everything a frame holds, whatever moved in it: with some hundred rows under the
//! edge, a bot's blink cost ten times what is seen of it. [`in_sight`] draws a row while it is in
//! what its column draws or near it, and keeps its place with a blank of its height
//! otherwise. A row that comes near is built in the frame that brings it, so that no scroll shows
//! the blank.
//!
//! What a column draws is not what it shows: scrolled, GPUI Fast paints it into a layer, two
//! heights of it on each side, and shows other parts of that layer without drawing again.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, App, Bounds, Div, ElementId, FocusHandle, Global, InteractiveElement as _,
    IntoElement, ParentElement, Pixels, RenderOnce, ScrollEvent, ScrollHandle, Styled, WeakEntity,
    Window, canvas, div,
};

use crate::shell::Shell;

/// How many times the user scrolled, in any column.
#[derive(Default)]
struct Scrolls(Cell<u64>);

impl Global for Scrolls {}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Scrolls::default());
}

/// The user turns the wheel.
pub(crate) fn scrolled(cx: &App) {
    let scrolls = &cx.global::<Scrolls>().0;
    scrolls.set(scrolls.get() + 1);
}

/// Around a block that scrolls by `scroll` inside a column that scrolls too, which GPUI would move
/// both: while the block can go the way the wheel turns, its column stays where it is.
pub(crate) fn scrolls_alone(scroll: &ScrollHandle, shell: &WeakEntity<Shell>) -> Div {
    let (scroll, shell) = (scroll.clone(), shell.clone());
    div().on_scroll(move |event: &ScrollEvent, window, cx| {
        let by = event.delta.pixel_delta(window.line_height()).y;
        // The block took the wheel already, past its end when it was there.
        let before = scroll.offset().y - by;
        let goes = match by < Pixels::ZERO {
            true => before > -scroll.max_offset().y,
            false => by > Pixels::ZERO && before < Pixels::ZERO,
        };
        if goes {
            cx.stop_propagation();
            // The window counts its scrolls where this one would have ended.
            shell
                .update(cx, |shell, cx| shell.wheel_turned(window, cx))
                .ok();
        }
    })
}

/// Where a row was last laid out, for what goes to it.
pub(crate) type Placed = Rc<Cell<Option<Bounds<Pixels>>>>;

/// `content`, a row of a column that scrolls, built only while it is in sight or near.
pub(crate) fn in_sight(id: impl Into<ElementId>, content: impl IntoElement) -> InSight {
    InSight {
        id: id.into(),
        content: content.into_any_element(),
        placed: None,
        asks: None,
        returns: None,
        tall: None,
    }
}

type Returns = Box<dyn FnOnce(&mut App)>;

#[derive(IntoElement)]
pub(crate) struct InSight {
    id: ElementId,
    content: AnyElement,
    placed: Option<Placed>,
    asks: Option<Rc<Cell<bool>>>,
    returns: Option<Returns>,
    tall: Option<Pixels>,
}

impl InSight {
    /// How tall it is, as far as is known before it is built: a column that comes back whole then
    /// builds the rows in sight alone, and not all of them once to measure them.
    pub(crate) fn tall(mut self, tall: Pixels) -> Self {
        self.tall = Some(tall);
        self
    }

    /// Keeps where the row is in `placed`, built or not.
    pub(crate) fn placed(mut self, placed: Placed) -> Self {
        self.placed = Some(placed);
        self
    }

    /// Builds it wherever it is while `asks` is set: it has a dialog open.
    pub(crate) fn asks(mut self, asks: Rc<Cell<bool>>) -> Self {
        self.asks = Some(asks);
        self
    }

    /// Told as the row is built again: its elements remember nothing, and what it had must not
    /// enter as if it were new.
    pub(crate) fn returns(mut self, returns: impl FnOnce(&mut App) + 'static) -> Self {
        self.returns = Some(Box::new(returns));
        self
    }
}

/// What a row's place remembers.
struct Kept {
    /// The height it had when it was last built; `None` while it is built.
    out: Cell<Option<Pixels>>,
    /// Since when it is cut whole: what unfolds is too, for a frame, and stays built.
    cut: Cell<Option<Instant>>,
    /// Whether it was built once: one whose height is known before starts as a blank.
    built: Cell<bool>,
    /// At which of the user's scrolls it was last built again.
    came: Cell<Option<u64>>,
    /// Around the row: one that holds the focus is built wherever it is, or it would lose it.
    focus: FocusHandle,
}

/// How far from what its column draws a row is built, in heights of the window, and from how far a
/// built one is let go: further, so that a small scroll back does not build it again.
const BUILT: f32 = 0.5;
const LET_GO: f32 = 0.75;

/// How long what is cut whole is still built: longer than a fold takes to open or close.
const SHUT: Duration = Duration::from_millis(600);

/// Whether nothing of what is drawn here shows: it is in a fold that is closed.
fn is_cut(window: &Window) -> bool {
    window.content_mask().bounds.size.height <= Pixels::ZERO
}

/// Whether `bounds` is in what its column draws, or `within` heights of the window from it.
/// Nothing is near what is cut whole.
fn near(bounds: Bounds<Pixels>, within: f32, window: &Window) -> bool {
    let drawn = window.content_mask().bounds;
    let ahead = window.viewport_size().height * within;
    !is_cut(window)
        && bounds.bottom() >= drawn.top() - ahead
        && bounds.top() <= drawn.bottom() + ahead
}

impl Kept {
    /// Whether a built row at `bounds` is let go.
    fn lets_go(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> bool {
        if !is_cut(window) {
            self.cut.set(None);
            // A row turns because the user scrolled, never because a turn moved it: a blank is not
            // always as tall as the row in its place, and at the end of a column what one gains or
            // loses moves all the others. Built again, a row stays so until the next scroll; it is
            // never kept from being built, so that a scroll nobody counted shows no blank.
            let stays = self.came.get() == Some(cx.global::<Scrolls>().0.get());
            return !stays && !near(bounds, LET_GO, window);
        }
        let now = cx.background_executor().now();
        let Some(since) = self.cut.get() else {
            self.cut.set(Some(now));
            // At rest nothing draws it again: once, to let it go.
            let view = window.current_view();
            window
                .spawn(cx, async move |cx| {
                    cx.background_executor().timer(SHUT).await;
                    cx.update(|_, cx| cx.notify(view)).ok();
                })
                .detach();
            return false;
        };
        now.saturating_duration_since(since) >= SHUT
    }
}

/// Notes whether the row is built from the next frame on, and asks for that frame.
fn turn(kept: &Kept, out: Option<Pixels>, window: &Window, cx: &mut App) {
    kept.out.set(out);
    let view = window.current_view();
    // Once this frame is drawn: a view cannot be asked again while one is.
    cx.defer(move |cx| cx.notify(view));
}

impl RenderOnce for InSight {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = ElementId::NamedChild(Arc::new(self.id), "sight".into());
        // Cells, not the entity's own state: what is found while a frame is drawn changes no view
        // that read it.
        let tall = self.tall;
        let kept = window
            .use_keyed_state(key, cx, |_, cx| {
                Rc::new(Kept {
                    out: Cell::new(tall),
                    cut: Cell::new(None),
                    built: Cell::new(tall.is_none()),
                    came: Cell::new(None),
                    focus: cx.focus_handle(),
                })
            })
            .read(cx)
            .clone();
        let (content, placed) = (self.content, self.placed);
        let asks = move |asked: &Option<Rc<Cell<bool>>>| asked.as_ref().is_some_and(|a| a.get());
        let asked = self.asks;
        let place = move |bounds| {
            if let Some(placed) = &placed {
                placed.set(Some(bounds));
            }
        };
        let returns = self.returns;
        match kept.out.get().filter(|_| !asks(&asked)) {
            None => {
                kept.built.set(true);
                if kept.out.take().is_some()
                    && let Some(returns) = returns
                {
                    returns(cx);
                }
                let focus = kept.focus.clone();
                div()
                    .track_focus(&focus)
                    .w_full()
                    .relative()
                    .child(content)
                    .child(
                        canvas(
                            move |bounds, window, cx| {
                                place(bounds);
                                let held = asks(&asked) || kept.focus.contains_focused(window, cx);
                                if !held && kept.lets_go(bounds, window, cx) {
                                    turn(&kept, Some(bounds.size.height), window, cx);
                                }
                            },
                            |_, (), _, _| {},
                        )
                        // Over the row: with no place said, it would be laid out under it.
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .into_any_element()
            }
            Some(height) => canvas(
                move |bounds, window, cx| {
                    place(bounds);
                    near(bounds, BUILT, window).then(|| {
                        // The first time is no return: it is let go as any row built.
                        if kept.built.replace(true) {
                            kept.came.set(Some(cx.global::<Scrolls>().0.get()));
                        }
                        turn(&kept, None, window, cx);
                        if let Some(returns) = returns {
                            returns(cx);
                        }
                        // As wide as its place: a row alone would be as wide as what it says.
                        let mut row = div().w(bounds.size.width).child(content).into_any_element();
                        row.layout_as_root(bounds.size.into(), window, cx);
                        row.prepaint_at(bounds.origin, window, cx);
                        row
                    })
                },
                |_, row, window, cx| {
                    if let Some(mut row) = row {
                        row.paint(window, cx);
                    }
                },
            )
            .w_full()
            .h(height)
            .flex_none()
            .into_any_element(),
        }
    }
}

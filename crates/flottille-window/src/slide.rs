//! How far the list at the left is closed to its faces (#2680), which every part of the list reads:
//! its width moves over `PANEL`; as it closes, the words fade first, then what stands for them comes,
//! and the other way as it opens. It closes by hand (its edge, Ctrl B), which is kept, or because the
//! window is narrow. At rest nothing is drawn.

use gpui_design_system::motion::{HOVER, MODAL, Motion, PANEL, PRESS};
use gpui_kit::{Context, Entity, Pixels, Window};

use crate::design::list;

/// The list, open or closed.
pub struct Slide {
    /// The user closed it.
    chosen: bool,
    /// The window has no room for it open.
    narrow: bool,
    /// How wide it is open.
    full: Pixels,
    width: Motion,
    words: Motion,
    marks: Motion,
}

impl Default for Slide {
    fn default() -> Self {
        Self {
            chosen: false,
            narrow: false,
            full: list::WIDTH,
            width: Motion::settled(0.),
            words: Motion::settled(1.),
            marks: Motion::settled(0.),
        }
    }
}

impl Slide {
    /// Whether it is closed, or closing.
    pub fn is_closed(&self) -> bool {
        self.chosen || self.narrow
    }

    /// Whether the user can open and close it: a narrow window has no room for it open.
    pub fn can_open(&self) -> bool {
        !self.narrow
    }

    /// How wide it is once it no longer moves.
    pub(crate) fn rests_at(&self) -> Pixels {
        match self.is_closed() {
            true => list::CLOSED,
            false => self.full,
        }
    }

    /// The user closed it or opened it; `at_once` when it is only as it was left.
    pub(crate) fn choose(&mut self, closed: bool, at_once: bool, cx: &mut Context<Self>) {
        let was = self.is_closed();
        self.chosen = closed;
        self.follow(was, at_once, cx);
    }

    /// The window has room for it open, `full` wide, or has not; `at_once` as the window opens.
    pub(crate) fn fit(
        &mut self,
        narrow: bool,
        full: Pixels,
        at_once: bool,
        cx: &mut Context<Self>,
    ) {
        let was = self.is_closed();
        if (self.narrow, self.full) != (narrow, full) {
            (self.narrow, self.full) = (narrow, full);
            cx.notify();
        }
        self.follow(was, at_once, cx);
    }

    fn follow(&mut self, was: bool, at_once: bool, cx: &mut Context<Self>) {
        let closed = self.is_closed();
        if was == closed {
            return;
        }
        let (now, jumps) = (
            cx.background_executor().now(),
            at_once || cx.reduce_motion(),
        );
        let (leaves, comes) = match closed {
            true => (&mut self.words, &mut self.marks),
            false => (&mut self.marks, &mut self.words),
        };
        leaves.animate(0., HOVER, now, jumps);
        comes.animate_after(1., PRESS, MODAL, now, jumps);
        let width = if closed { 1. } else { 0. };
        self.width.animate(width, PANEL, now, jumps);
        cx.notify();
    }

    /// Where it is in the frame being drawn, for the view that draws it: that view is drawn again
    /// until nothing moves.
    pub(crate) fn at<V: 'static>(slide: &Entity<Self>, window: &Window, cx: &Context<V>) -> At {
        let now = cx.background_executor().now();
        let slide = slide.read(cx);
        let motions = [&slide.width, &slide.words, &slide.marks];
        if motions.iter().any(|motion| motion.is_running(now)) {
            window.request_animation_frame();
        }
        At {
            shut: slide.is_closed(),
            closed: slide.width.value(now),
            words: slide.words.value(now),
            marks: slide.marks.value(now),
            full: slide.full,
        }
    }
}

/// Where the list is between open and closed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct At {
    /// It is closed, or closing.
    pub shut: bool,
    /// How far its width is from open (0) to closed (1).
    pub closed: f32,
    /// How much its words show.
    pub words: f32,
    /// How much what stands for them, once closed, shows.
    pub marks: f32,
    full: Pixels,
}

impl At {
    /// What goes from `open` to `closed` with the width.
    pub fn between(&self, open: Pixels, closed: Pixels) -> Pixels {
        open + (closed - open) * self.closed
    }

    /// How wide the list is.
    pub fn width(&self) -> Pixels {
        self.between(self.full, list::CLOSED)
    }

    /// The room between its two sides.
    pub fn inside(&self) -> Pixels {
        self.width() - list::SIDES
    }

    /// The same once it is open: its words keep that width as it closes, so that none is cut nor
    /// goes to the line.
    pub fn inside_open(&self) -> Pixels {
        self.full - list::SIDES
    }
}

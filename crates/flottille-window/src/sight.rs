//! What is out of sight in a long column is not built (#2426).
//!
//! A column that scrolls (the sidebar's sessions, a project's workspaces) holds all its rows, and
//! GPUI goes over everything a frame holds, whatever moved in it: with some hundred rows under the
//! edge, a bot's blink cost ten times what is seen of it. [`in_sight`] draws a row while it is
//! within half a window of the window, and keeps its place with a blank of its height otherwise. A
//! row that comes near is built in the frame that brings it, so that no scroll shows the blank.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, Bounds, ElementId, IntoElement, ParentElement, Pixels, RenderOnce, Styled,
    Window, canvas, div,
};

/// Where a row was last laid out, for what goes to it.
pub(crate) type Placed = Rc<Cell<Option<Bounds<Pixels>>>>;

/// `content`, a row of a column that scrolls, built only while it is in sight or near.
pub(crate) fn in_sight(id: impl Into<ElementId>, content: impl IntoElement) -> InSight {
    InSight {
        id: id.into(),
        content: content.into_any_element(),
        placed: None,
        always: false,
    }
}

#[derive(IntoElement)]
pub(crate) struct InSight {
    id: ElementId,
    content: AnyElement,
    placed: Option<Placed>,
    always: bool,
}

impl InSight {
    /// Keeps where the row is in `placed`, built or not.
    pub(crate) fn placed(mut self, placed: Placed) -> Self {
        self.placed = Some(placed);
        self
    }

    /// Builds it wherever it is, while `always`: it has a dialog open.
    pub(crate) fn always(mut self, always: bool) -> Self {
        self.always = always;
        self
    }
}

/// The height a row out of sight had when it was last built; `None` while it is built.
type Out = Rc<Cell<Option<Pixels>>>;

/// Whether `bounds` is in the window, or half a window from it.
fn near(bounds: Bounds<Pixels>, window: &Window) -> bool {
    let height = window.viewport_size().height;
    bounds.bottom() >= -height * 0.5 && bounds.top() <= height * 1.5
}

impl RenderOnce for InSight {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = ElementId::NamedChild(Arc::new(self.id), "sight".into());
        // A cell, not the entity's own state: what is found while a frame is drawn changes no
        // view that read it.
        let out: Out = window
            .use_keyed_state(key, cx, |_, _| Out::default())
            .read(cx)
            .clone();
        let view = window.current_view();
        let placed = self.placed;
        let turn = move |to: Option<Pixels>, out: &Out, cx: &mut App| {
            out.set(to);
            // Once this frame is drawn: a view cannot be asked again while one is.
            cx.defer(move |cx| cx.notify(view));
        };
        let (content, always) = (self.content, self.always);
        if always {
            out.set(None);
        }
        match out.get() {
            None => div()
                .w_full()
                .relative()
                .child(content)
                .child(
                    canvas(
                        move |bounds, window, cx| {
                            if let Some(placed) = &placed {
                                placed.set(Some(bounds));
                            }
                            if !always && !near(bounds, window) {
                                turn(Some(bounds.size.height), &out, cx);
                            }
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .into_any_element(),
            Some(height) => canvas(
                move |bounds, window, cx| {
                    if let Some(placed) = &placed {
                        placed.set(Some(bounds));
                    }
                    near(bounds, window).then(|| {
                        turn(None, &out, cx);
                        let mut content = content;
                        content.layout_as_root(bounds.size.into(), window, cx);
                        content.prepaint_at(bounds.origin, window, cx);
                        content
                    })
                },
                |_, content, window, cx| {
                    if let Some(mut content) = content {
                        content.paint(window, cx);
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

//! What the window says to an accessibility client (a screen reader, an agent that drives the
//! window) of what it draws itself: the kit's components say their own. GPUI tells an element
//! only when it has an id and a role, and a client's click on an element of the window's is its
//! own handler, never a press at its middle, which may be scrolled out of sight or covered
//! (`docs/reference/gpui.md`, "Accessibility").

use std::cell::Cell;
use std::rc::Rc;

use gpui_design_system::keys_held;
use gpui_kit::accesskit::Node;
use gpui_kit::{
    AccessibleAction, AnyElement, App, ClickEvent, ElementId, FocusHandle, InteractiveElement as _,
    IntoElement, KeyboardClickEvent, ParentElement, Role, SharedString, StatefulInteractiveElement,
    Styled as _, Window, canvas, div,
};

/// The id every dialog of the window is drawn under (`modals.rs`).
pub(crate) const DIALOGS: &str = "dialogs";

pub(crate) trait Told: StatefulInteractiveElement {
    /// A text that is read whole, however much of it is drawn.
    fn reads(self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        // A client takes the words of a label from its value.
        self.role(Role::Label)
            .aria_label(text.clone())
            .aria_value(text)
    }

    /// A label a client is **not** told: what it is in says these words already, or they are kept
    /// from it (a one-time code). It has no role, so GPUI makes no node of it; the window's tests
    /// read it.
    fn noted(self, text: impl Into<SharedString>) -> Self {
        self.aria_label(text)
    }

    /// A button, named by its `aria_label`: a person's click and a client's are `f`. What an open
    /// dialog or list covers is out of a client's reach, as it is of the pointer's.
    fn presses(self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self
    where
        Self: ParentElement,
    {
        let f = Rc::new(f);
        let asked = f.clone();
        // Where it ends up, known once it is laid out: in a dialog, or on the page under one.
        let in_dialog = Rc::new(Cell::new(false));
        let found = in_dialog.clone();
        let probe = canvas(
            move |_, window, _| {
                if window.is_a11y_active() {
                    found.set(window.with_global_id(ElementId::Integer(0), |path, _| {
                        path.contains(&ElementId::from(DIALOGS))
                    }));
                }
            },
            |_, _, _, _| {},
        );
        self.role(Role::Button)
            .child(probe.absolute().size_0())
            .on_click(move |event, window, cx| f(event, window, cx))
            .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                if in_dialog.get() || !keys_held(cx) {
                    let event = ClickEvent::Keyboard(KeyboardClickEvent::default());
                    asked(&event, window, cx);
                }
            })
    }
}

impl<E: StatefulInteractiveElement> Told for E {}

/// The message a frame of the conversation told last, and the piece of it that told it.
pub(crate) type LastTold = Rc<Cell<Option<(usize, usize)>>>;

/// A piece of a message of the conversation: an article named by its author, whose text is the
/// whole message's. A long reply is several items of the list, which draws those in view
/// alone: the first one drawn is the article, and those after it say no more than what they hold
/// (a copy button). `row` and `piece` tell the message and its piece from the others, and `text`
/// copies the message for the one piece that tells it.
pub(crate) fn article(
    id: ElementId,
    (row, piece): (usize, usize),
    author: SharedString,
    text: impl FnOnce() -> String + 'static,
    last: &LastTold,
    window: &Window,
    content: AnyElement,
) -> AnyElement {
    let article = div().id(id).w_full().child(content);
    if !window.is_a11y_active() {
        return article.into_any_element();
    }
    let last = last.clone();
    article
        .role(Role::Article)
        .aria_label(author)
        // Called as the list places its items, from the first drawn to the last.
        .a11y_synthetic_children(move |builder| {
            let again = last
                .get()
                .is_some_and(|(told, first)| told == row && first != piece);
            if again {
                let node = builder.parent_node();
                node.set_role(Role::GenericContainer);
                node.clear_label();
                return;
            }
            last.set(Some((row, piece)));
            let mut words = Node::new(Role::Label);
            words.set_value(text());
            if let Some(bounds) = builder.parent_node().bounds() {
                words.set_bounds(bounds);
            }
            builder.push_child(builder.synthetic_node_id("text"), words);
        })
        .into_any_element()
}

/// A stop of the Tab key, kept by the element `id`: a button of a page is none by itself.
pub(crate) fn stop(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state(id.into(), cx, |_, cx| cx.focus_handle().tab_stop(true))
        .read(cx)
        .clone()
}

//! Where a setting shared by all machines gets its value, said on the setting itself
//! (`docs/design.md`, "Settings for all machines"): "All machines" while it shows the value every
//! machine uses, "This machine" once this machine changed it, with the way back to all machines'
//! value beside it. The mark is the kit's `Tag`, which fades to its new word (`changing`); the way
//! back fades in and out. It is drawn only on a machine that has a hub, and sits on the field's
//! label line over the field's width, so that it pushes nothing.

use std::rc::Rc;

use gpui_design_system::color::mix;
use gpui_design_system::motion::HOVER;
use gpui_design_system::{Tag, changing, fade, hoverable, palette, space};
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::about::USE_ALL;

/// What the mark says of a value all machines share.
pub const ALL: &str = "All machines";
/// What the mark says of a value this machine changed.
pub const THIS: &str = "This machine";

type OnReset = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// The mark `<id>` of one setting: its word is the element `<id>-mark` (the tag `<id>-mark-tag`,
/// labelled with it), the way back `<id>-reset`.
#[derive(IntoElement)]
pub struct SharedMark {
    id: String,
    shown: bool,
    own: bool,
    on_reset: Option<OnReset>,
}

impl SharedMark {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            shown: true,
            own: false,
            on_reset: None,
        }
    }

    /// Whether the mark is drawn at all: a machine with no hub has none. It fades in and out.
    pub fn shown(mut self, shown: bool) -> Self {
        self.shown = shown;
        self
    }

    /// Whether this machine changed the value: the mark says so and offers the way back.
    pub fn own(mut self, own: bool) -> Self {
        self.own = own;
        self
    }

    /// Called when the way back is clicked.
    pub fn on_reset(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_reset = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for SharedMark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let id = self.id;
        let name = |tail: &str| ElementId::Name(format!("{id}-{tail}").into());
        let visible = fade(name("shown"), self.shown, HOVER, window, cx);
        let back_in = fade(name("back-in"), self.shown && self.own, HOVER, window, cx);
        if visible <= 0.0 {
            return div().into_any_element();
        }
        let tag_id = format!("{id}-mark-tag");
        let word = if self.own { THIS } else { ALL };
        let mark = changing(name("mark"), word, move |word| {
            Tag::new(ElementId::Name(tag_id.into()), word).into_any_element()
        });
        let back = (back_in > 0.0).then(|| {
            let back = div()
                .id(name("reset"))
                .aria_label(USE_ALL)
                .opacity(back_in)
                .text_size(px(12.))
                .child(USE_ALL);
            let back = match self.on_reset {
                Some(on_reset) => back
                    .cursor_pointer()
                    .on_click(move |_: &ClickEvent, window, cx| on_reset(window, cx)),
                None => back,
            };
            hoverable(back, move |link, hover| {
                link.text_color(mix(p.faint, p.text, hover))
            })
        });
        div()
            .id(name("line"))
            .flex()
            .items_center()
            .gap(space::SM)
            .opacity(visible)
            .child(mark)
            .children(back)
            .into_any_element()
    }
}

/// `field` with `mark` on its label line, at its right edge. The mark floats over the field's
/// width: nothing moves when it comes, goes or changes its word.
pub fn on_label_line(field: impl IntoElement, mark: SharedMark) -> AnyElement {
    div()
        .relative()
        .child(field)
        .child(
            div()
                .absolute()
                .top_0()
                .right_0()
                .h(px(18.))
                .flex()
                .items_center()
                .child(mark),
        )
        .into_any_element()
}

//! Where a setting shared by all machines gets its value, said on the setting itself
//! (`docs/design.md`, "Settings for all machines"): "All machines" while it shows the value every
//! machine uses, "This machine" once this machine changed it (the machine's name on another
//! machine's page, where "This machine" would read as the window's own), with the way back to all
//! machines' value beside it. It is the kit's `SetHere` in its label-line form: the tag fades to
//! its new word and the way back unfolds sideways, so the tag slides. It is drawn only on a
//! machine that has a hub; on a field it goes in `Field::trailing`, which keeps the label's room.

use std::rc::Rc;

use gpui_design_system::motion::HOVER;
use gpui_design_system::{SetHere, Tag, fade};
use gpui_kit::{App, ElementId, IntoElement, ParentElement, RenderOnce, Styled, Window, div};

use crate::about::USE_ALL;

/// What the mark says of a value all machines share.
pub const ALL: &str = "All machines";
/// What the mark says of a value this machine changed.
pub const THIS: &str = "This machine";

type OnReset = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// The mark `<id>` of one setting: its word is the tag `<id>-mark-tag`, the way back `<id>-reset`.
#[derive(IntoElement)]
pub struct SharedMark {
    id: String,
    shown: bool,
    own: bool,
    machine: Option<String>,
    on_reset: Option<OnReset>,
}

impl SharedMark {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            shown: true,
            own: false,
            machine: None,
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

    /// The other machine whose page this is, by name: the mark says it instead of This machine.
    pub fn machine(mut self, machine: Option<String>) -> Self {
        self.machine = machine;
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
        let id = self.id;
        let visible = fade(
            ElementId::Name(format!("{id}-shown").into()),
            self.shown,
            HOVER,
            window,
            cx,
        );
        if visible <= 0.0 {
            return div().into_any_element();
        }
        let word = match (self.own, self.machine) {
            (true, Some(machine)) => machine,
            (true, None) => THIS.to_owned(),
            (false, _) => ALL.to_owned(),
        };
        let tag = Tag::new(ElementId::Name(format!("{id}-mark-tag").into()), word);
        let mark = SetHere::new(ElementId::Name(id.into()), div(), "", USE_ALL)
            .tag(tag)
            .set(self.own);
        let mark = match self.on_reset {
            Some(on_reset) => mark.on_reset(move |window, cx| on_reset(window, cx)),
            None => mark,
        };
        div().opacity(visible).child(mark).into_any_element()
    }
}

/// The mark `<id>` of a section that is the machine's alone: a tag of the same kind beside its
/// heading, which says it once (`docs/remote.md`, "Settings for all machines"). It fades in and
/// out with the hub.
#[derive(IntoElement)]
pub struct OnlyMark {
    id: String,
    word: &'static str,
    shown: bool,
}

impl OnlyMark {
    pub fn new(id: impl Into<String>, word: &'static str, shown: bool) -> Self {
        Self {
            id: id.into(),
            word,
            shown,
        }
    }
}

impl RenderOnce for OnlyMark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id;
        let visible = fade(
            ElementId::Name(format!("{id}-shown").into()),
            self.shown,
            HOVER,
            window,
            cx,
        );
        if visible <= 0.0 {
            return div().into_any_element();
        }
        div()
            .opacity(visible)
            .child(Tag::new(ElementId::Name(id.into()), self.word))
            .into_any_element()
    }
}

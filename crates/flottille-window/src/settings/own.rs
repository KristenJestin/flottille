//! A setting that follows the one of every project, or is the project's own: the one way the ten
//! subjects of a project's settings draw it. Its control shows the value that holds. Under its name,
//! that it is "As everywhere", a link to its line in Settings; or that it is "Only here", with what it
//! is everywhere, and "Follow it", the way back.
//!
//! What moves: the line under the name fades as it changes; its links fade under the mouse.

use std::rc::Rc;

use gpui_design_system::color::mix;
use gpui_design_system::{Palette, changing, hoverable, palette};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div,
};

use super::card::{part, setting_over};
use crate::a11y::Told as _;
use crate::commands::ShellOf;
use crate::design::{Scale as _, step};
use crate::sentences::say;
use crate::settings::Reveal;

/// How much of the ink the line under a link takes.
const UNDER: f32 = 0.22;

pub(crate) type Goes = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) struct Own {
    id: String,
    name: SharedString,
    /// The value is the project's own.
    own: bool,
    /// The value of every project, in the words of its control.
    everywhere: SharedString,
    /// Why the project has no say in it now: it is off for every project.
    held: Option<SharedString>,
    base: Option<Goes>,
    follow: Option<Goes>,
}

impl Own {
    /// The line `<id>`: `own` whether its value is the project's, `everywhere` what it is for the
    /// others.
    pub(crate) fn new(
        id: impl Into<String>,
        name: impl Into<SharedString>,
        own: bool,
        everywhere: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            own,
            everywhere: everywhere.into(),
            held: None,
            base: None,
            follow: None,
        }
    }

    /// Said in place of "As everywhere", while the project has no say in it.
    pub(crate) fn held(mut self, held: Option<&'static str>) -> Self {
        self.held = held.map(SharedString::from);
        self
    }

    /// Where the value of every project is set: a line of Settings.
    pub(crate) fn base(mut self, shell: &ShellOf, at: Reveal) -> Self {
        let shell = shell.clone();
        self.base = Some(Rc::new(move |window, cx| {
            let at = at.clone();
            shell
                .update(cx, |shell, cx| shell.open_settings_at(at, window, cx))
                .ok();
        }));
        self
    }

    /// Takes the project's own value away.
    pub(crate) fn on_follow(mut self, follow: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.follow = Some(Rc::new(follow));
        self
    }

    pub(crate) fn line(self, control: impl IntoElement, cx: &App) -> Div {
        let (id, name) = (self.id.clone(), self.name.clone());
        setting_over(&id, name, Some(self.mark(cx)), control, cx)
    }

    /// What is under the name: `<id>-own`.
    fn mark(self, cx: &App) -> AnyElement {
        let p = palette(cx);
        let Self {
            id,
            own,
            everywhere,
            held,
            base,
            follow,
            ..
        } = self;
        let held = held.filter(|_| !own);
        let only = say!("project_settings.own.only");
        let other = say!("project_settings.own.everywhere", value = everywhere);
        let said = match (&held, own) {
            (Some(held), _) => held.clone(),
            (None, true) => format!("{only}, {other}").into(),
            (None, false) => say!("project_settings.own.follows").into(),
        };
        let change = part(&id, "own-change");
        changing(change, said, move |said| {
            let row = div()
                .id(part(&id, "own"))
                .reads(said.clone())
                .flex()
                .flex_wrap()
                .items_center()
                .gap(step::TIGHT)
                .text_detail()
                .text_color(p.mute);
            let goes = |words: SharedString| match base {
                Some(base) => link(part(&id, "base"), words, base, p),
                None => div().child(words).into_any_element(),
            };
            match own {
                false => row.child(goes(said)),
                true => row
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(step::TIGHT)
                            .text_color(p.text)
                            .child(div().size(step::TIGHT).rounded_full().bg(p.text))
                            .child(only),
                    )
                    .child(goes(other.into()))
                    .when_some(follow, |row, follow| {
                        let words = say!("project_settings.own.follow").into();
                        row.child(link(part(&id, "follow"), words, follow, p))
                    }),
            }
            .test_support()
            .into_any_element()
        })
        .into_any_element()
    }
}

/// A few words of the line that lead somewhere.
fn link(id: ElementId, words: SharedString, goes: Goes, p: Palette) -> AnyElement {
    hoverable(
        div()
            .id(id)
            .aria_label(words.clone())
            .cursor_pointer()
            .underline()
            .text_decoration_color(p.text.opacity(UNDER))
            .child(words)
            .presses(move |_, window, cx| goes(window, cx)),
        move |link, t| link.text_color(mix(p.mute, p.text, t)),
    )
    .into_any_element()
}

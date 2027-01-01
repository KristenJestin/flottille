//! A project's settings as a page (`settings/frame.rs`): the ten subjects of `subjects/`, in the
//! frame of the machine's. Over their list, the way back to the projects, and whose they are.

use gpui_design_system::{Button, Icon, palette, space};
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, TestSupportExt as _, Window, div,
};
use serde_json::json;

use super::{ProjectSettingsPage, Reveal, subjects};
use crate::a11y::Told as _;
use crate::design::{Scale as _, step};
use crate::model::{Bot, Home};
use crate::opening::For;
use crate::providers::Providers;
use crate::sentences::say;
use crate::settings::card::folded;
use crate::settings::frame::Framed;
use crate::settings::subject::Subject;

/// What the window knows that the page draws: who has the project, who works in it, and the models
/// its sessions may start on. Given by the shell, which the page never reads for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct People {
    /// The machines that have it; none while there is one machine alone.
    pub homes: Vec<Home>,
    pub bots: Vec<Bot>,
    pub providers: Providers,
    /// Left out of this machine's list; none for the project of another machine.
    pub hidden: Option<bool>,
}

impl Framed for ProjectSettingsPage {
    const KEY: &'static str = "project-settings";

    fn subjects() -> &'static [&'static Subject<Self>] {
        &subjects::SUBJECTS
    }

    fn whose(&self) -> SharedString {
        self.name.clone().into()
    }

    fn show(&mut self, subject: &'static str, cx: &mut Context<Self>) {
        self.subject = Some(subject);
        self.read_again(cx);
        cx.notify();
    }

    fn first(&self, cx: &mut Context<Self>) -> AnyElement {
        self.notices(cx).px(space::LG).into_any_element()
    }

    fn trailing(page: &Entity<Self>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        Self::machine_chooser(page, window, cx)
    }

    fn over_list(page: &Entity<Self>, cx: &App) -> Option<AnyElement> {
        let p = palette(cx);
        let page = page.read(cx);
        let (shell, name) = (page.shell.clone(), SharedString::from(page.name.clone()));
        let back = Button::quiet("project-settings-projects", say!("project_settings.back"))
            .leading(Icon::Previous)
            .on_click(move |_, window, cx| {
                let at = crate::settings::Reveal::Line("projects", "projects");
                shell
                    .update(cx, |shell, cx| shell.open_settings_at(at, window, cx))
                    .ok();
            });
        let whose = div()
            .id("project-settings-whose")
            .reads(name.clone())
            .pl(space::MD)
            .pb(space::MD)
            .flex()
            .items_center()
            .gap(step::SNUG)
            .text_heading()
            .text_color(p.text)
            .child(crate::project_picture::drawn(
                &page.name,
                crate::design::list::PICTURE,
                cx,
            ))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(name),
            )
            .test_support();
        let drawn = div()
            .flex()
            .flex_col()
            .child(div().flex().pb(space::SM).child(back))
            .child(whose);
        Some(drawn.into_any_element())
    }
}

impl Reveal {
    /// Where it is on the page: its subject, and the place that lights up.
    pub fn place(&self) -> (&'static str, &'static str) {
        match self {
            Reveal::Repository(_) => ("repositories", "repositories"),
            Reveal::Tracker => ("tickets", "tickets"),
            Reveal::Tasks => ("runs", "tasks"),
            Reveal::Feature(_) => ("ends", "reviewed"),
            Reveal::Vault => ("vault", "vault"),
        }
    }
}

impl ProjectSettingsPage {
    /// What the window knows of who has the project, and of what its sessions may start on.
    pub fn set_people(&mut self, people: People, cx: &mut Context<Self>) {
        if self.people != people {
            self.people = people;
            cx.notify();
        }
    }

    /// The fold "More" of a subject, what few need under it: `<subject>-more`.
    pub(super) fn more(
        &self,
        subject: &'static str,
        body: impl IntoElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity().downgrade();
        folded(
            &format!("project-{subject}-more"),
            say!("project_settings.more"),
            self.unfolded.contains(subject),
            body,
            move |open, _, cx| {
                this.update(cx, |this, cx| {
                    match open {
                        true => this.unfolded.insert(subject),
                        false => this.unfolded.remove(subject),
                    };
                    cx.notify();
                })
                .ok();
            },
            window,
            cx,
        )
    }

    /// Unfolds "More" of `subject`: a setting found in it is led to.
    pub(super) fn open_more(&mut self, subject: &'static str, cx: &mut Context<Self>) {
        self.unfolded.insert(subject);
        cx.notify();
    }

    /// A value chosen among a few: `keys` of `project.set_settings`, saved at once.
    pub(super) fn choose_key(
        &mut self,
        key: &'static str,
        value: impl Into<serde_json::Value>,
        cx: &mut Context<Self>,
    ) {
        let keys = json!({key: value.into()});
        self.save_keys(keys, For::no_form(super::Saving::Key(key)), cx);
    }

    /// Deletes the branch of a pull request of that repository once it is merged, or keeps it.
    pub fn delete_branches(&mut self, path: &str, on: bool, cx: &mut Context<Self>) {
        let saving = super::Saving::Forge {
            path: path.to_owned(),
        };
        let keys = json!({"delete_branch_on_merge": on});
        self.save_repository(path, keys, For::no_form(saving), cx);
    }
}

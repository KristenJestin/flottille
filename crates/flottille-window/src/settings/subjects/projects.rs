//! Projects: those of the machine shown, a row each, which opens the project's own settings.
//!
//! What moves: a row unfolds as its project comes, folds away as it goes and slides; its chevron
//! goes right and its ground lights under the mouse; the line that says there is none folds.

use gpui_design_system::color::mix;
use gpui_design_system::motion::HOVER;
use gpui_design_system::{
    Button, Icon, Item, Listing, Placement, fade, hoverable, icon, palette, presence, space,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Pixels, Render, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _,
    Window, div, px,
};

use super::groups;
use crate::a11y::Told as _;
use crate::commands::ShellOf;
use crate::design::{Scale as _, radius, step};
use crate::model::Project;
use crate::sentences::{say, say_count};
use crate::settings::SettingsPage;
use crate::settings::card::{SettingsCard, line, part};
use crate::settings::subject::{Line, Subject, place};
use crate::shell::Selection;

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "projects",
    groups::top,
    Icon::Folder,
    || say!("settings.subjects.projects.title"),
    LINES,
)
.shown(|page, cx| !page.is_of_all(cx))
.draw(draw);

const LINES: &[Line<SettingsPage>] =
    &[
        Line::new("projects", || say!("settings.subjects.projects.list"))
            .also(|| say!("settings.subjects.projects.words")),
    ];

/// A project's picture in its row.
const PICTURE: Pixels = px(24.);

fn draw(
    page: &mut SettingsPage,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> Vec<AnyElement> {
    let shell = page.shell.clone();
    let machine = shell.machine();
    let of = machine.unwrap_or_default();
    let key = ElementId::Name(format!("settings-projects-of-{of}").into());
    // The shell has the page drawn again once it read other projects.
    let listed = shell.upgrade().and_then(|shell| {
        let projects = shell.read(cx).projects_of(machine)?;
        Some(projects.iter().map(Listed::of).collect::<Vec<_>>())
    });
    let view = window.use_keyed_state(key, cx, {
        let shell = shell.clone();
        |_, _| ProjectsPage {
            shell,
            listed: None,
            rows: Listing::default().at_rest(),
        }
    });
    if view.read(cx).listed != listed {
        view.update(cx, |view, cx| {
            view.listed = listed;
            cx.notify();
        });
    }
    vec![view.into_any_element()]
}

/// A project as its row says it.
#[derive(Clone, PartialEq)]
struct Listed {
    name: String,
    folder: String,
    repositories: usize,
}

/// The projects of a machine.
struct ProjectsPage {
    shell: ShellOf,
    /// None until its machine said them.
    listed: Option<Vec<Listed>>,
    rows: Listing<Listed>,
}

impl Listed {
    fn of(project: &Project) -> Self {
        Self {
            name: project.name.clone(),
            folder: crate::workspaces_folder::relative_to_home(&project.folder),
            repositories: project.repositories.len(),
        }
    }
}

impl ProjectsPage {
    fn row(&self, listed: &Listed, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let name = listed.name.clone();
        let id = part("settings-project", &name);
        let focus = window
            .use_keyed_state(part("settings-project-focus", &name), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let lit = reached(&id, &focus, window, cx);
        let shell = self.shell.clone();
        let opened = name.clone();
        let said = say_count!(
            "settings.subjects.projects.repositories",
            listed.repositories as u64,
            folder = listed.folder
        );
        let picture = crate::project_picture::drawn(&name, PICTURE, cx).into_any_element();
        let row = div()
            .id(id)
            .aria_label(SharedString::from(name.clone()))
            .cursor_pointer()
            .track_focus(&focus)
            .rounded(radius::CONTROL)
            .presses(move |_, window, cx| {
                shell
                    .update(cx, |shell, cx| {
                        shell.open(Selection::ProjectSettings(opened.clone()), window, cx)
                    })
                    .ok();
            });
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_interface()
                    .text_color(p.text)
                    .child(name.clone()),
            )
            .child(
                div()
                    .id(part("settings-project-line", &name))
                    .reads(said.clone())
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_detail()
                    .text_color(p.mute)
                    .child(said)
                    .test_support(),
            );
        hoverable(row, move |row, over| {
            let over = over.max(lit);
            row.child(
                line().child(picture).child(words).child(
                    div().flex_none().w(space::LG).pl(step::HAIR * over).child(
                        icon(Icon::Next)
                            .size(space::MD)
                            .text_color(mix(p.faint, p.text, over)),
                    ),
                ),
            )
        })
        .into_any_element()
    }
}

/// How far a row is lit because the keyboard is on it.
fn reached(
    id: &ElementId,
    focus: &FocusHandle,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) -> f32 {
    let on = focus.is_focused(window) && window.last_input_was_keyboard();
    let key = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "reached".into());
    fade(key, on, HOVER, window, cx)
}

impl Render for ProjectsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        if let Some(listed) = self.listed.clone() {
            let listed = listed.into_iter().map(|one| (one.name.clone(), one));
            self.rows.sync(listed, now, reduce);
        }
        let drawn: Vec<(String, Placement, Listed)> = (self.rows.rows())
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut rows = Vec::new();
        for (n, (name, placement, listed)) in drawn.into_iter().enumerate() {
            let row = self.row(&listed, window, cx);
            let row = div()
                .when(n > 0, |d| d.border_t_1().border_color(p.line))
                .child(row);
            rows.push(Item::new(
                part("settings-project-item", &name),
                placement,
                row,
            ));
        }
        let none = self.listed.as_ref().is_some_and(Vec::is_empty);
        let empty = line().child(
            div()
                .id("settings-projects-none")
                .reads(say!("settings.subjects.projects.none"))
                .text_interface()
                .text_color(p.mute)
                .child(say!("settings.subjects.projects.none"))
                .test_support(),
        );
        let shell = self.shell.clone();
        let add = Button::secondary(
            "settings-add-project",
            say!("settings.subjects.projects.add"),
        )
        .leading(Icon::Plus)
        .on_click(move |_, window, cx| {
            shell
                .update(cx, |shell, cx| shell.add_project(window, cx))
                .ok();
        });
        place(
            "projects",
            SettingsCard::new("settings-projects")
                .sentence(say!("settings.subjects.projects.line"))
                .trailing(add)
                .line(div().flex().flex_col().children(rows).child(presence(
                    "settings-projects-none-block",
                    none,
                    empty,
                ))),
        )
    }
}

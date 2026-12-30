//! The workspace in the panel: its lines, its skeleton, its pull requests, its menu.

use crate::a11y::Told as _;

use gpui_design_system::color::mix;
use gpui_design_system::typography::BODY;
use gpui_design_system::{
    Disclosure, Icon, Menu, Palette, Skeleton, Type, changing, hoverable, icon, palette,
    presence_of, space,
};
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled, TestSupportExt as _, WeakEntity,
    Window, div, px,
};

use super::SessionRail;
use crate::conversation::{Call, MemoryCall};
use crate::session::SessionPage;
use crate::session::removal::{WorkspaceAction, WorkspaceActions, workspace_menu};
use crate::session_link::PullRequest;
use crate::shell::Shell;

/// The size of every value in the Workspace section's facts (From, Ticket, Pull request).
pub(super) const FACT_SIZE: f32 = 12.;

/// The width of the icon column of the Workspace section's lines.
pub(super) const FACT_ICON: f32 = 14.;

/// A fact line that waits for its read: blocks where its icon, its label and its value will be.
pub(super) fn skeleton_line(id: String, value: f32) -> impl IntoElement {
    let part = |what: &str| ElementId::Name(format!("{id}-{what}").into());
    div()
        .id(ElementId::Name(id.clone().into()))
        .reads("Reading…")
        .px(space::XS)
        .min_h(px(24.))
        .flex()
        .items_center()
        .gap(space::SM)
        .child(
            Skeleton::new(part("icon"))
                .w(px(FACT_ICON))
                .h(px(FACT_ICON)),
        )
        .child(
            Skeleton::new(part("label"))
                .w(px(72.))
                .h(px(FACT_LABEL_SIZE)),
        )
        .child(div().flex_1())
        .child(Skeleton::new(part("value")).w(px(value)).h(px(FACT_SIZE)))
        .test_support()
}

/// The size of a fact's label.
pub(super) const FACT_LABEL_SIZE: f32 = 12.5;

/// The size of a repository's name in the Workspace section, and of its status under it.
pub(super) const REPOSITORY_SIZE: f32 = 13.;
pub(super) const STATUS_SIZE: f32 = 11.5;

/// The Workspace section before the daemon first answered, shaped as what replaces it: the
/// ticket's line when the session is about one, then each repository's, its name over its status,
/// one when the window does not know them yet, then the base they started from when they have
/// one. Each bar is of its text's size, in a line of its height.
pub(super) fn workspace_skeleton(
    repositories: usize,
    ticket: bool,
    from: bool,
) -> impl IntoElement {
    let bar = |id: String, width: f32, size: f32| {
        Skeleton::new(ElementId::Name(id.into()))
            .w(px(width))
            .h(px(size))
    };
    div()
        .id("rail-workspace-skeleton")
        .flex()
        .flex_col()
        .children(ticket.then(|| skeleton_line("rail-skeleton-ticket".to_owned(), 150.)))
        .children((0..repositories.max(1)).map(|n| {
            let id = |part: &str| format!("rail-skeleton-repository-{n}-{part}");
            div()
                .id(ElementId::Name(id("line").into()))
                .flex()
                .flex_col()
                .px(space::XS)
                .py(space::XS)
                .child(
                    div()
                        .h(px(BODY * 1.5))
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .child(bar(id("icon"), FACT_ICON, FACT_ICON))
                        .child(bar(id("name"), 96., REPOSITORY_SIZE)),
                )
                .child(
                    div()
                        .mt(space::XS)
                        .pl(space::XL)
                        .h(px((STATUS_SIZE * 1.4).round()))
                        .flex()
                        .items_center()
                        .child(bar(id("status"), 140., STATUS_SIZE)),
                )
                .test_support()
        }))
        // The facts sit under the lines after a space of their own, whether there is one or not.
        .child(
            div()
                .pt(space::SM)
                .children(from.then(|| skeleton_line("rail-skeleton-from".to_owned(), 60.))),
        )
        .test_support()
}

/// One fact of the Workspace section: the icon column, the label, then the value at the right
/// edge. Every line of the section sits in the same columns: a fact with no icon keeps the
/// column empty, so that its label starts where the others do. `said` is the value in words.
/// What a step of `memory` says under its line (`docs/memory.md`, "In the window"): what became of
/// a note once the memory writer filed it, `filed as M-230` or `updated M-230` (a link to the
/// entry) or `dropped: <why>`, unfolding when it is known; or, for a recall, "What it read",
/// which unfolds to what the agent was given. Nothing for any other call.
#[allow(clippy::too_many_arguments)]
pub(in crate::session) fn memory_step(
    page: &WeakEntity<SessionPage>,
    call: &Call,
    id: &dyn Fn(&str) -> ElementId,
    open: bool,
    toggle: impl Fn(&mut Window, &mut App) + 'static,
    p: Palette,
    cx: &mut App,
) -> AnyElement {
    match &call.memory {
        Some(MemoryCall::Note { note }) => {
            let page = page.upgrade();
            let outcome = note
                .as_ref()
                .and_then(|note| page.as_ref()?.read(cx).memory_outcome(note).cloned());
            let project = page
                .as_ref()
                .map(|page| page.read(cx).project().to_owned())
                .unwrap_or_default();
            let shell = page.as_ref().map(|page| page.read(cx).shell());
            let said = outcome
                .as_ref()
                .map(|outcome| SharedString::from(outcome.said()));
            let entry = outcome
                .as_ref()
                .and_then(|outcome| outcome.entry().map(str::to_owned));
            let (line_id, change_id) = (id("memory"), id("memory-change"));
            // It unfolds once known, and fades to its new words as the note moves on (waiting,
            // then filed or updated).
            presence_of(id("memory-line"), said, move |said| {
                changing(change_id, said, move |said| {
                    memory_outcome_line(line_id, said, entry, project, shell, p)
                })
                .into_any_element()
            })
            .into_any_element()
        }
        Some(MemoryCall::Read { read: Some(read) }) => {
            // The kit's fold, as an entry's revisions are: "What it read", the text under it.
            let said = SharedString::from(read.clone());
            Disclosure::new(id("read-toggle"), "What it read", open)
                .body(
                    div()
                        .id(id("read"))
                        .reads(said.clone())
                        .px(space::MD)
                        .py(space::SM)
                        .rounded(px(8.))
                        .bg(p.field)
                        .border_1()
                        .border_color(p.line)
                        .mono(11.5)
                        .text_color(p.mute)
                        .whitespace_normal()
                        .child(said)
                        .test_support(),
                )
                .on_toggle(move |_, window, cx| toggle(window, cx))
                .into_any_element()
        }
        _ => div().into_any_element(),
    }
}

/// What became of a note, on its step: a link to its entry once it was filed in one.
fn memory_outcome_line(
    id: ElementId,
    said: SharedString,
    entry: Option<String>,
    project: String,
    shell: Option<WeakEntity<Shell>>,
    p: Palette,
) -> AnyElement {
    let line = div()
        .id(id)
        .reads(said.clone())
        .mono(11.5)
        .text_color(p.faint)
        .child(said);
    match (entry, shell) {
        (Some(entry), Some(shell)) => hoverable(
            line.cursor_pointer().presses(move |_, window, cx| {
                shell
                    .update(cx, |shell, cx| {
                        shell.open_memory_entry(&project, &entry, window, cx)
                    })
                    .ok();
            }),
            move |d, t| d.text_color(mix(p.faint, p.text, t)),
        )
        .into_any_element(),
        _ => line.test_support().into_any_element(),
    }
}

pub(super) fn fact_line(
    id: String,
    glyph: Option<Icon>,
    label: impl Into<SharedString>,
    said: impl Into<SharedString>,
    value: impl IntoElement,
    p: Palette,
) -> impl IntoElement {
    let label = label.into();
    let slot = div()
        .id(ElementId::Name(format!("{id}-icon").into()))
        .w(px(FACT_ICON))
        .flex_none()
        .children(glyph.map(|glyph| icon(glyph).size(px(FACT_ICON)).text_color(p.faint)))
        .test_support();
    div()
        .id(ElementId::Name(id.clone().into()))
        .role(Role::Group)
        .aria_label(SharedString::from(format!("{label} {}", said.into())))
        .px(space::XS)
        .min_h(px(24.))
        .flex()
        .items_center()
        .gap(space::SM)
        .text_size(px(FACT_LABEL_SIZE))
        .child(slot)
        .child(
            div()
                .id(ElementId::Name(format!("{id}-label").into()))
                .flex_none()
                .text_color(p.faint)
                .child(label)
                .test_support(),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_end()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(value),
        )
        .test_support()
}

/// The rail's Workspace "⋯" menu, for a ticket linked or not.
pub(super) fn workspace_menu_of(
    page: &WeakEntity<SessionPage>,
    rail: &WeakEntity<SessionRail>,
    removable: bool,
    linked: bool,
    cx: &mut Context<Menu>,
) -> Menu {
    let editor = page.clone();
    let (linking, unlinks, removes) = (rail.clone(), rail.clone(), rail.clone());
    workspace_menu(
        "workspace-menu",
        WorkspaceActions {
            open_in_editor: Box::new(move |cx| {
                editor.update(cx, |page, _| page.open_in_editor()).ok();
            }),
            ticket_linked: linked,
            // A ticket is linked to a workspace: a session in the project's folder has none to
            // link, as it has none to remove.
            link_ticket: removable.then(|| -> WorkspaceAction {
                Box::new(move |cx| {
                    linking.update(cx, |rail, cx| rail.start_linking(cx)).ok();
                })
            }),
            unlink_ticket: removable.then(|| -> WorkspaceAction {
                Box::new(move |cx| {
                    unlinks
                        .update(cx, |rail, cx| rail.link_ticket(None, cx))
                        .ok();
                })
            }),
            prepare: None,
            remove: removable.then(|| -> WorkspaceAction {
                Box::new(move |cx| {
                    removes.update(cx, |rail, cx| rail.ask_removal(cx)).ok();
                })
            }),
        },
        cx,
    )
}

/// A pull request's row: its number and state, and its checks' mark, drawn by shape as well as
/// colour. The project page's place draws the same.
pub(crate) fn pull_row(id: ElementId, pull: &PullRequest, cx: &App) -> Stateful<Div> {
    let p = palette(cx);
    let (mark, color, said) = match pull.mark.as_deref() {
        Some("passing") => (Some(Icon::Check), p.ok, "checks passing"),
        Some("failing") => (Some(Icon::Close), p.fail, "checks failing"),
        Some("stopped") => (Some(Icon::Stopped), p.faint, "checks stopped"),
        Some(_) => (Some(Icon::Running), p.run, "checks pending"),
        None => (None, p.faint, "no checks"),
    };
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(space::SM)
        .cursor_pointer()
        .mono(FACT_SIZE)
        .reads(SharedString::from(format!("{}, {said}", pull.label())))
        .child(SharedString::from(pull.label()))
        .children(mark.map(|mark| icon(mark).size(px(12.)).text_color(color)))
}

/// A [`pull_row`] once its handlers and children are on: its hover fades in.
pub(crate) fn pull_hover(row: Stateful<Div>, cx: &App) -> gpui_design_system::Hoverable {
    let p = palette(cx);
    hoverable(row, move |d, t| d.text_color(mix(p.mute, p.text, t)))
}

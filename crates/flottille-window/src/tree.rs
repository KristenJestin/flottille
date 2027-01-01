//! The list at the left: the bots (`bots/list.rs`), the user's own sessions in one flat list, the one
//! that moved last on top, with the ended ones folded at their foot, then the projects, each with
//! its picture. Every row is its own view, so one session changing redraws its row and nothing else.
//! Closed (`tree/closed.rs`), it keeps the bots' faces, and a button for each of the others.

mod closed;

pub use closed::{OwnSays, Part, edge_id};

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius};
use crate::glyphs;
use crate::sight::{in_sight, scrolls_alone};
use crate::state::{AgentState, StateIcon, Status};
use std::collections::{HashMap, HashSet};
use std::f32::consts::FRAC_PI_2;

use gpui_design_system::TextStep;
use gpui_design_system::color::mix;
use gpui_design_system::motion::{ENTER, PANEL};
use gpui_design_system::{
    Button, Fold, Icon, Item, Listing, MachineMark, MarkSize, Menu, Progress, ReorderGroup,
    Reorderable, Toast, TreeRow, changed, changing, fade, growing, hoverable, meta, palette,
    presence, presence_of, space, tipped, tipped_when_cut, turning,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, ClickEvent, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, TestSupportExt as _, Transformation, WeakEntity, Window, div, px, radians,
};

use crate::end_led::{self, LedEnd};
use crate::machines::shade;
use crate::model::{Home, Place, ago};
use crate::project_removal::ProjectRemoval;
use crate::sentences::say;
use crate::session::end_sentence;
use crate::session_link::PullRequest;
use crate::shell::{Selection, Shell, TopBar};
use crate::slide::{At, Slide};
use flottille_core::leads::{Kind, Part as LedPart};
use flottille_protocol::usage_limits::{AccountLine, Room};

/// The levels of Flottille's left tree: what a row stands for, drawn with the parts of the tree
/// the kit has: a project is a first-level row, a session a plain row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeLevel {
    Project,
    Session,
}

impl TreeLevel {
    /// The row of this level.
    pub fn row(self, id: impl Into<ElementId>, title: impl Into<SharedString>) -> TreeRow {
        let row = TreeRow::new(id, title);
        match self {
            Self::Project => row.top(),
            Self::Session => row,
        }
    }
}

/// The element id of a project's row.
pub fn project_id(name: &str) -> ElementId {
    ElementId::Name(format!("project-{name}").into())
}

/// The element id of a project's row in a machine's section (Group by machine).
pub fn project_on_id(name: &str, machine: &str) -> ElementId {
    ElementId::Name(format!("project-{name}-on-{machine}").into())
}

/// The element id of the mark of `machine` on a project's row: its icon in its colour, which says
/// the machine's name and state when it is hovered.
pub fn project_mark_id(name: &str, machine: &str) -> ElementId {
    ElementId::Name(format!("project-mark-{name}-{machine}").into())
}

/// The element id of the machine's name a project row says after its own, in small, when it
/// shares its name with a project of another repository.
pub fn project_apart_id(name: &str) -> ElementId {
    ElementId::Name(format!("project-apart-{name}").into())
}

/// The element id of the line under a project's row that says since when its machine is off.
pub fn project_offline_id(name: &str) -> ElementId {
    ElementId::Name(format!("project-offline-{name}").into())
}

/// What a row key of a project whose settings file is gone starts with: no project name holds a
/// colon, so such a row is never the node, the key or the element ids of another machine's
/// project of the same name.
pub const GONE: &str = "gone:";

/// The element id of the row of a project whose settings file is gone.
pub fn project_gone_id(name: &str) -> ElementId {
    ElementId::Name(format!("project-{GONE}{name}").into())
}

/// The element id of the row of a project whose settings file is gone, in a machine's section.
pub fn project_gone_on_id(name: &str, machine: &str) -> ElementId {
    ElementId::Name(format!("project-{GONE}{name}-on-{machine}").into())
}

/// The words on the row of a project whose settings file is gone.
pub fn project_unconfigured_id(name: &str) -> ElementId {
    ElementId::Name(format!("project-unconfigured-{name}").into())
}

/// The menu of the row of a project whose settings file is gone.
pub fn project_menu_id(name: &str) -> ElementId {
    ElementId::Name(format!("project-menu-{name}").into())
}

/// Remove, in that menu.
pub fn project_remove_id(name: &str) -> ElementId {
    ElementId::Name(format!("project-remove-{name}").into())
}

/// The menu of the row of a project that has its settings file: Hide on this machine. `key` is
/// what the row's ids are made from (its name, and its machine in a machine's section); it is
/// not [`project_menu_id`], the menu of a project with no file, which one of its name may sit
/// beside.
pub fn project_options_id(key: &str) -> ElementId {
    ElementId::Name(format!("project-options-{key}").into())
}

/// Hide on this machine, in the menu of a project's row (`key` is what the row's ids are made
/// from: its name, and its machine in a machine's section).
pub fn project_hide_id(key: &str) -> ElementId {
    ElementId::Name(format!("project-hide-{key}").into())
}

/// What the menu of a project's row says of hiding it.
pub const HIDE_LABEL: &str = "Hide on this machine";

/// Settings…, first in the menu of a project's row: the project's settings, as a modal (#1145).
pub fn project_open_settings_id(key: &str) -> ElementId {
    ElementId::Name(format!("project-open-settings-{key}").into())
}

/// What the menu of a project's row says of its settings.
pub const SETTINGS_LABEL: &str = "Settings…";

/// The element id of the picture of a project, on its row.
pub fn project_picture_id(name: &str) -> ElementId {
    ElementId::Name(format!("project-picture-{name}").into())
}

/// The element id of the heading of the user's sessions, whose `-fold` part folds them.
pub const SESSIONS_HEADING: &str = "sessions-heading";
/// The element id of the heading of the projects.
pub const PROJECTS_HEADING: &str = "projects-heading";

/// The part of a section's heading that folds it: its name, how many it holds and its chevron.
pub fn heading_fold_id(heading: &str) -> ElementId {
    ElementId::Name(format!("{heading}-fold").into())
}

/// The block that holds the user's sessions, which scrolls when the list has no room for them all.
pub fn sessions_scroll_id() -> ElementId {
    ElementId::Name("sessions-rows".into())
}

/// What folds under the projects' heading.
pub fn projects_fold_id() -> ElementId {
    ElementId::Name("fold-projects".into())
}

/// The heading of a machine's sessions among the user's, while the list is grouped by machine.
pub fn sessions_machine_id(machine: &str) -> ElementId {
    ElementId::Name(format!("sessions-machine-{machine}").into())
}

/// The element id of what a session's row says of its project, on its second line.
pub fn session_project_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-project-{id}").into())
}

/// The element id of how long ago a session was last active, whose tooltip says where it works.
pub fn session_when_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-when-{id}").into())
}

/// The element id of a machine's section header (Group by machine).
pub fn machine_id(machine: &str) -> ElementId {
    ElementId::Name(format!("machine-{machine}").into())
}

/// The element id of the icon of a machine's section header.
pub fn machine_mark_id(machine: &str) -> ElementId {
    ElementId::Name(format!("machine-mark-{machine}").into())
}

/// The element id of the state a machine's section header says.
pub fn machine_state_id(machine: &str) -> ElementId {
    ElementId::Name(format!("machine-state-{machine}").into())
}

/// The element id of the projects' list: its rows and groups are parts of it.
pub fn projects_list_id() -> ElementId {
    ElementId::Name("projects-list".into())
}

/// The element id of a project's place in the list (the row, and its fold, as the list moves
/// it).
pub fn project_slot_id(name: &str) -> ElementId {
    ElementId::Name(format!("projects-list-row-{name}").into())
}

/// The element id of a group of the user's.
pub fn group_id(group: &str) -> ElementId {
    ElementId::Name(format!("projects-list-group-{group}").into())
}

/// The element id of a group's heading, which folds it and is dragged.
pub fn group_header_id(group: &str) -> ElementId {
    ElementId::Name(format!("projects-list-group-{group}-header").into())
}

/// The element id of the number of projects a group holds.
pub fn group_count_id(group: &str) -> ElementId {
    ElementId::Name(format!("projects-list-group-{group}-count").into())
}

/// The element id of what a folded group's heading says of the rows it hides.
pub fn group_mark_id(group: &str) -> ElementId {
    ElementId::Name(format!("projects-list-group-{group}-mark").into())
}

/// The element id of the menu a group's heading opens with a right click.
pub fn group_menu_id(group: &str) -> ElementId {
    ElementId::Name(format!("projects-group-menu-{group}").into())
}

/// The element id of Rename… in a group's menu.
pub fn group_rename_id(group: &str) -> ElementId {
    ElementId::Name(format!("projects-group-rename-{group}").into())
}

/// The element id of Remove in a group's menu.
pub fn group_remove_id(group: &str) -> ElementId {
    ElementId::Name(format!("projects-group-remove-{group}").into())
}

/// Why New group… cannot be picked while the projects are shown by machine.
const SHOWN_BY_MACHINE: &str = "Shown by machine";
/// Why Group by machine cannot be switched on: there is nothing to group by.
const ONE_MACHINE: &str = "One machine";

/// The element id of New group… in the Projects header's menu.
pub fn new_group_id() -> ElementId {
    ElementId::Name("projects-new-group".into())
}

/// The element id of the Projects header's "⋯" menu.
pub fn projects_menu_id() -> ElementId {
    ElementId::Name("projects-menu".into())
}

/// The element id of Group by machine in that menu: a switch.
pub fn by_machine_id() -> ElementId {
    ElementId::Name("projects-by-machine".into())
}

/// The element id of the "Ended" group, at the foot of the user's sessions.
pub fn ended_id() -> ElementId {
    ElementId::Name("ended".into())
}

/// The element id of the "Ended" group of the sessions a bot launched, in its page's rail.
pub fn bot_ended_id(bot: &str) -> ElementId {
    ElementId::Name(format!("ended-of-{bot}").into())
}

/// The element id of the block inside the "Ended" group that holds its rows and scrolls.
pub fn ended_scroll_id() -> ElementId {
    ElementId::Name("ended-sessions".into())
}

/// The element id of the machine a session on another machine runs on, and its state, on its
/// row's second line: `server · running`.
pub fn session_machine_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-machine-{id}").into())
}

/// The element id of the menu a session's row opens with a right click.
pub fn session_menu_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-menu-{id}").into())
}

/// The element id of End session in a session's row menu.
pub fn session_end_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-row-end-{id}").into())
}

/// The element id of Resume in an ended session's row menu.
pub fn session_resume_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-row-resume-{id}").into())
}

/// The element id of "Rename…" in a session's row menu.
pub fn session_rename_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-row-rename-{id}").into())
}

/// The element id of "Stays open: never closed for inactivity" in a session's row menu.
pub fn session_pin_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-row-pin-{id}").into())
}

/// The element id of the pin after a pinned session's title.
pub fn session_pinned_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-pinned-{id}").into())
}

/// The element id of "Detach from …" in the row menu of a session an agent started.
pub fn session_detach_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-row-detach-{id}").into())
}

/// The element id of a session's row.
pub fn session_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-{id}").into())
}

pub fn place_name(place: &Place) -> &str {
    place.as_deref().unwrap_or("main")
}

/// The element id of a session row's second line, which holds its place and its pull request.
pub fn session_line_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-line-{id}").into())
}

/// The element id of the place a session works in, on its second line: labelled `main` or the
/// workspace's name.
pub fn session_place_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-place-{id}").into())
}

/// The element id of what a waiting session waits for, on its second line after the place:
/// labelled `waits for checks of #12`, `resumes Sun 27 Dec, 13:00`.
pub fn session_waits_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-waits-{id}").into())
}

/// The element id of what a led session runs on, on its second line after the place: labelled
/// `Sonnet 5.5 · medium`, the model and the effort by name.
pub fn session_runs_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-runs-{id}").into())
}

/// The element id of the icon before the place's name: a folder (`Project folder`) or a branch
/// (`Workspace`).
pub fn session_place_icon_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-place-icon-{id}").into())
}

/// The element id of a session's pull request on its second line, labelled with its number and
/// its checks.
pub fn session_pull_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-pull-{id}").into())
}

/// The element id of the globe on a session's second line while a browser its agents drive is
/// open (#1691).
pub fn session_browsers_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-browsers-{id}").into())
}

/// The globe that says a browser is open.
pub const GLOBE: gpui_design_system::Icon = glyphs::GLOBE;

/// The width the globe and its count take on the second line, unfolded.
const BROWSERS_WIDTH: f32 = 36.;

/// What the globe says: `Browser open`, `2 browsers open`; nothing with none.
pub fn browsers_said(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("Browser open".to_owned()),
        count => Some(format!("{count} browsers open")),
    }
}

/// The element id of the key of what a session is about, on its row's second line: it never goes
/// on the first, which the title keeps whole.
pub fn session_key_beside_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-key-beside-{id}").into())
}

/// The element id of the icon that says a command runs in a project.
pub fn project_commands_id(name: &str) -> ElementId {
    ElementId::Name(format!("commands-project-{name}").into())
}

/// The element id of the dot a session's row shows while something new in it waits to be seen.
pub fn session_unread_id(id: &str) -> ElementId {
    ElementId::Name(format!("unread-session-{id}").into())
}

/// The small dot that says something new was not seen: a session's row's, and a bot's. It is in the
/// text's ink, as nothing waits for the user: the orange is for what does.
pub fn unread_dot(side: Pixels, cx: &App) -> gpui_kit::Div {
    div().size(side).rounded_full().bg(palette(cx).text)
}

/// The rows of a list, each apart from the next: [`design::list::BETWEEN`], which each
/// [`Item`] takes away with it.
pub(crate) fn lines(rows: Vec<gpui_kit::AnyElement>) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap(design::list::BETWEEN)
        .children(rows)
}

/// The element id of the one mark at the right of a session's row, a state or the unread dot:
/// its label and its tooltip say what it means.
pub fn session_mark_id(id: &str) -> ElementId {
    ElementId::Name(format!("mark-session-{id}").into())
}

/// The element id of the pencil a session's row shows while its composer holds a draft the user
/// has not sent and has left.
pub fn session_draft_id(id: &str) -> ElementId {
    ElementId::Name(format!("draft-session-{id}").into())
}

/// The element id of the icon that says a command runs in a session.
pub fn session_commands_id(id: &str) -> ElementId {
    ElementId::Name(format!("commands-session-{id}").into())
}

/// What ends a row: the small terminal icon while a command of the project or the session runs,
/// so that no server is forgotten, then the row's own mark.
fn trailing(id: ElementId, commands: usize, last: impl IntoElement, cx: &App) -> impl IntoElement {
    let p = palette(cx);
    let said = match commands {
        1 => "A command is running".to_owned(),
        n => format!("{n} commands are running"),
    };
    div()
        .flex()
        .items_center()
        .gap(space::SM)
        .when(commands > 0, |d| {
            d.child(
                div()
                    .id(id)
                    .flex_none()
                    .reads(SharedString::from(said))
                    .child(
                        gpui_design_system::icon(Icon::Terminal)
                            .size(px(12.))
                            .text_color(p.run),
                    )
                    .test_support(),
            )
        })
        .child(last)
}

/// The height of the one mark at the right of a session's row, which its tooltip hangs from.
const MARK: f32 = 16.;

/// A mark shown on a row: a state icon over its own model, shown or not.
struct Mark {
    shown: Option<AgentState>,
    status: Entity<Status>,
    icon: Entity<StateIcon>,
    /// Puts the model at rest once the icon has folded away: it keeps its state while it does.
    settling: Option<Task<()>>,
}

impl Mark {
    fn new<V: 'static>(cx: &mut Context<V>) -> Self {
        let status = cx.new(|_| Status::new(AgentState::Idle));
        let icon = cx.new(|cx| StateIcon::new(status.clone(), cx));
        Self {
            shown: None,
            status,
            icon,
            settling: None,
        }
    }

    /// Whether the row must be drawn again: only when the mark appears or goes away. A change
    /// from one mark to another redraws the icon alone.
    fn set<V: 'static>(&mut self, mark: Option<AgentState>, cx: &mut Context<V>) -> bool {
        let changed = self.shown.is_some() != mark.is_some();
        self.shown = mark;
        match mark {
            Some(state) => {
                self.settling = None;
                // GPUI Fast takes any update of an entity for a change: touch it only when it is
                // one.
                if self.status.read(cx).state() != state {
                    self.status.update(cx, |status, cx| status.set(state, cx));
                }
            }
            // A row at rest holds a still state, so that no ticker runs for it: once the icon,
            // which keeps the state it had, has folded away.
            None if changed => {
                let status = self.status.clone();
                self.settling = Some(cx.spawn(async move |_, cx| {
                    cx.background_executor().timer(PANEL).await;
                    status.update(cx, |status, cx| status.set(AgentState::Idle, cx));
                }));
            }
            None => {}
        }
        changed
    }

    /// The icon, folding in when the mark appears and away when it goes.
    fn icon(&self, id: &str) -> impl IntoElement {
        presence(
            ElementId::Name(format!("mark-{id}").into()),
            self.shown.is_some(),
            div().flex().items_center().child(self.icon.clone()),
        )
    }
}

/// What a folded group's heading says of the projects it hides: their strongest mark, which comes
/// in and goes with a fade. A heading that leaves draws it once more, as it was: this holds
/// nothing the group's removal clears.
struct GroupMark {
    mark: Mark,
    /// The mark that went while the group stays folded is still drawn while it fades out: the kit
    /// keeps the heading's slot and fades the mark as the group folds and opens, but this fade
    /// (the icon's own `presence`) is the only one when the mark goes with the group still folded.
    leaving: Option<Task<()>>,
}

impl GroupMark {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            mark: Mark::new(cx),
            leaving: None,
        }
    }

    /// Whether it says this already.
    fn says(&self, state: Option<AgentState>) -> bool {
        self.mark.shown == state
    }

    fn set(&mut self, state: Option<AgentState>, cx: &mut Context<Self>) {
        let changed = self.mark.set(state, cx);
        match state {
            Some(_) => self.leaving = None,
            None if changed => {
                self.leaving = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(PANEL).await;
                    this.update(cx, |this, cx| {
                        this.leaving = None;
                        cx.notify();
                    })
                    .ok();
                }));
            }
            None => {}
        }
        if changed {
            cx.notify();
        }
    }

    /// Whether the heading has a mark to draw: one that is shown, or one that folds away.
    fn drawn(&self) -> bool {
        self.mark.shown.is_some() || self.leaving.is_some()
    }
}

/// A group's heading: its menu (Rename…, Remove) and its mark.
struct GroupParts {
    menu: Entity<Menu>,
    mark: Entity<GroupMark>,
    /// The sidebar is drawn again as the mark comes and goes.
    _watch: Subscription,
}

impl GroupParts {
    fn new(id: &str, shell: WeakEntity<Shell>, cx: &mut Context<Sidebar>) -> Self {
        let menu = cx.new(|cx| {
            let (renames, removes) = (shell.clone(), shell);
            let (rename, remove) = (id.to_owned(), id.to_owned());
            Menu::new(group_menu_id(id), "Group actions", cx)
                .context()
                .entry(
                    group_rename_id(id),
                    crate::rename::RENAME_LABEL,
                    None,
                    move |window, cx| {
                        let id = rename.clone();
                        renames
                            .update(cx, |shell, cx| shell.ask_rename_group(&id, window, cx))
                            .ok();
                    },
                )
                .entry(
                    group_remove_id(id),
                    "Remove",
                    Some(Icon::Trash),
                    move |window, cx| {
                        let id = remove.clone();
                        removes
                            .update(cx, |shell, cx| shell.remove_group(&id, window, cx))
                            .ok();
                    },
                )
        });
        let mark = cx.new(GroupMark::new);
        let _watch = cx.observe(&mark, |_, _, cx| cx.notify());
        Self { menu, mark, _watch }
    }
}

/// The list at the left: its head (the window's name, the update, New bot, the search), the bots, the
/// user's sessions with the ended ones at their foot, the projects, and at its own foot what opens
/// Settings, Machines and Services. It closes to its faces, by hand or in a narrow window.
pub struct Sidebar {
    shell: WeakEntity<Shell>,
    /// How far it is closed.
    slide: Entity<Slide>,
    panels: closed::Panels,
    /// What the user's sessions say together, on their button.
    own_says: OwnSays,
    projects: Vec<Entity<ProjectNode>>,
    /// The rows as drawn: a project that went folds away before it is gone. Fed in the order the
    /// daemon lists them, never the user's: a row the user moved is the reorderable list's to
    /// slide.
    list: Listing<Entity<ProjectNode>>,
    /// The projects as the user arranged them: the groups, then the rows outside any group.
    arranged: Arranged,
    /// The places of the rows as last drawn (a project's name and its group), so that a row that
    /// is going stays where it was while it folds away.
    drawn: Vec<(String, Option<String>)>,
    /// The rows the list opened with: they rise into place, the rows that come after unfold.
    opening: Option<HashSet<String>>,
    /// The machines' sections, which replace the projects' list while they are shown by machine.
    sections: Vec<Entity<MachineNode>>,
    section_list: Listing<Entity<MachineNode>>,
    /// The projects are shown by machine, one section each.
    by_machine: bool,
    /// The user's sessions, under their heading.
    own: Entity<OwnSessions>,
    own_scroll: ScrollHandle,
    /// How tall their rows are, all of them.
    own_needed: Pixels,
    /// How tall their block was when it was last wholly unfolded: what it folds from.
    own_full: Pixels,
    /// Whether the sessions and the projects are unfolded under their headings.
    own_open: bool,
    projects_open: bool,
    /// How many times the daemon said how they were left: what it says is drawn as it is, with no
    /// motion, which the ids of what folds hold.
    restored: usize,
    /// What heads it.
    head: Entity<TopBar>,
    /// The Projects header's "⋯": Group by machine, offered once there are machines to group by.
    arrange: Option<Entity<Menu>>,
    /// What each group's heading holds, by the group's id: its menu and the mark it shows
    /// while folded. They outlive the group while its heading folds away.
    group_parts: HashMap<String, GroupParts>,
    offered: bool,
    /// The "Ended" group, and whether it holds a session: it folds away when it holds none.
    ended: Option<(Entity<EndedNode>, bool)>,
    /// The session whose ending the user is asked to confirm, and how many agents end.
    ending: Option<(String, usize)>,
    /// The count the confirmation said last, which it still shows while it fades out.
    said: usize,
    /// The led sessions that end with the session asked, as the daemon read them; they stay while
    /// the confirmation fades out.
    led: Vec<LedEnd>,
    /// The sessions asked of the daemon from here: an answer that refuses is said here only for
    /// them (the session's page says its own).
    asked: HashSet<String>,
    /// What the daemon refused of what was asked from a row.
    refused: Option<SharedString>,
    /// Whether the daemon has not told yet what the tree shows: a skeleton stands in until then,
    /// but only while there is no row to show.
    loading: bool,
    /// How many of the user's other machines are to be updated.
    older: usize,
    /// The usage limits several wait on, each one line for them all.
    limits: Vec<AccountLine>,
    limit_list: Listing<AccountLine>,
    /// The lines unfolded to the usage of every account, by their key.
    limits_open: HashSet<String>,
}

impl Sidebar {
    pub fn new(
        shell: WeakEntity<Shell>,
        head: Entity<TopBar>,
        slide: Entity<Slide>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&slide, |_, _, cx| cx.notify()).detach();
        Self {
            shell,
            slide,
            panels: closed::Panels::new(cx),
            own_says: OwnSays::default(),
            own: cx.new(|_| OwnSessions::default()),
            own_scroll: ScrollHandle::new(),
            own_needed: Pixels::ZERO,
            own_full: Pixels::ZERO,
            own_open: true,
            projects_open: true,
            restored: 0,
            head,
            projects: Vec::new(),
            list: Listing::default(),
            arranged: Arranged::default(),
            drawn: Vec::new(),
            opening: None,
            sections: Vec::new(),
            section_list: Listing::default(),
            by_machine: false,
            arrange: None,
            group_parts: HashMap::new(),
            offered: false,
            ended: None,
            ending: None,
            said: 0,
            led: Vec::new(),
            asked: HashSet::new(),
            refused: None,
            loading: true,
            older: 0,
            limits: Vec::new(),
            limit_list: Listing::default(),
            limits_open: HashSet::new(),
        }
    }

    pub fn limits(&self) -> &[AccountLine] {
        &self.limits
    }

    /// The user's own sessions, as the list draws them.
    pub fn own(&self) -> &Entity<OwnSessions> {
        &self.own
    }

    /// The user's sessions changed: their block has the height their rows need.
    pub fn measure_own(&mut self, cx: &mut Context<Self>) {
        let needed = self.own.read(cx).needed(cx);
        if self.own_needed != needed {
            self.own_needed = needed;
            cx.notify();
        }
        self.say_own(cx);
    }

    /// What one of the user's sessions says changed: their button says them all.
    pub fn say_own(&mut self, cx: &mut Context<Self>) {
        let says = OwnSays::of(self.own.read(cx), cx);
        if self.own_says != says {
            self.own_says = says;
            // Open, the list has no such button: none of its rows is drawn again for it.
            if self.slide.read(cx).is_closed() {
                cx.notify();
            }
        }
    }

    /// The list is as it was left, open or closed: what folds with it is there at once.
    pub(crate) fn jump(&mut self, cx: &mut Context<Self>) {
        self.restored += 1;
        cx.notify();
    }

    /// Whether the user's sessions are unfolded, and the projects.
    pub fn sections_open(&self) -> (bool, bool) {
        (self.own_open, self.projects_open)
    }

    /// Folds or unfolds them as the daemon keeps them.
    pub fn set_sections_open(&mut self, own: bool, projects: bool, cx: &mut Context<Self>) {
        if (self.own_open, self.projects_open) != (own, projects) {
            (self.own_open, self.projects_open) = (own, projects);
            self.restored += 1;
            cx.notify();
        }
    }

    /// The sessions' heading was clicked.
    pub fn toggle_own(&mut self, cx: &mut Context<Self>) {
        self.own_open = !self.own_open;
        cx.notify();
        kept_changed(&self.shell, cx);
    }

    /// The projects' heading was clicked.
    pub fn toggle_projects(&mut self, cx: &mut Context<Self>) {
        self.projects_open = !self.projects_open;
        cx.notify();
        kept_changed(&self.shell, cx);
    }

    pub fn set_limits(&mut self, limits: Vec<AccountLine>, cx: &mut Context<Self>) {
        self.limits_open
            .retain(|key| limits.iter().any(|line| &line.key == key));
        self.limits = limits;
        cx.notify();
    }

    /// The lines of the usage limits several wait on, each unfolding as a second one waits and
    /// folding away as they go.
    fn limit_lines(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui_kit::AnyElement> {
        let now = cx.background_executor().now();
        let lines = self.limits.iter();
        let lines = lines.map(|line| (line.key.clone(), line.clone()));
        self.limit_list
            .sync(lines.collect::<Vec<_>>(), now, cx.reduce_motion());
        let p = palette(cx);
        let mut drawn = Vec::new();
        for row in self.limit_list.rows() {
            let line = &row.value;
            let open = self.limits_open.contains(row.key);
            let part =
                |part: &str| ElementId::Name(format!("limit-line-{part}-{}", row.key).into());
            let said = limit_said(line);
            let small = |id: ElementId, text: &str| {
                changing(id, text.to_owned(), move |text| {
                    div()
                        .text_detail()
                        .text_color(p.mute)
                        .child(text)
                        .into_any_element()
                })
            };
            let title = div()
                .text_interface()
                .text_color(p.text)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(SharedString::from(line.title.clone()));
            // Where there is room left: one line and its bar for each account.
            let places = line.places.iter().map(|place| {
                let of = format!("{}-{}", place.provider, place.account);
                let used = place.used_said();
                div()
                    .id(part(&format!("place-{of}")))
                    .flex()
                    .flex_col()
                    .gap(space::XS)
                    .text_detail()
                    .text_color(p.mute)
                    .reads(format!("{}: {used}", place.title))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .gap(space::SM)
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(SharedString::from(place.title.clone())),
                            )
                            .child(div().flex_none().child(SharedString::from(used))),
                    )
                    .children(place.used.map(|used| {
                        Progress::new(part(&format!("used-{of}")), used as f32 / 100.)
                            .label(format!("{} used", place.title))
                    }))
                    .test_support()
            });
            let places = presence(
                part("places"),
                open,
                div()
                    .pt(space::SM)
                    .flex()
                    .flex_col()
                    .gap(space::SM)
                    .children(places),
            );
            let turned = turning(part("chevron"), open, window, cx);
            let key = row.key.to_owned();
            let card = div()
                .id(part("card"))
                .cursor_pointer()
                .aria_expanded(open)
                .px(space::MD)
                .py(space::SM)
                .flex()
                .gap(space::SM)
                .rounded(radius::CONTROL)
                .border_1()
                .border_color(mix(p.line, p.pend, 0.3))
                .aria_label(SharedString::from(said))
                .presses(cx.listener(move |this, _, _, cx| {
                    if !this.limits_open.remove(&key) {
                        this.limits_open.insert(key.clone());
                    }
                    cx.notify();
                }))
                .child(
                    div().flex_none().h(px(20.)).flex().items_center().child(
                        gpui_design_system::icon(Icon::Clock)
                            .size(px(14.))
                            .text_color(p.pend),
                    ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(space::SM)
                                .child(title.min_w_0())
                                .child(
                                    gpui_design_system::icon(Icon::Chevron)
                                        .size(px(12.))
                                        .flex_none()
                                        .text_color(p.faint)
                                        .with_transformation(Transformation::rotate(radians(
                                            -FRAC_PI_2 * turned,
                                        ))),
                                ),
                        )
                        .child(small(part("who"), &line.who))
                        .child(small(part("when"), &line.when))
                        .child(places),
                );
            let card = hoverable(card, move |d, t| d.bg(mix(p.side, p.pend, 0.07 + 0.05 * t)));
            // The space under it folds away with it.
            let card = div().pb(space::SM).child(card);
            drawn.push(Item::new(part("item"), row.placement, card).into_any_element());
        }
        drawn
    }

    /// The projects' rows as the user arranged them.
    pub fn arranged(&self) -> &Arranged {
        &self.arranged
    }

    pub fn projects(&self) -> &[Entity<ProjectNode>] {
        &self.projects
    }

    /// The projects as the user arranged them: while the projects are shown by machine, the list
    /// keeps what it was, folding away as a whole.
    pub fn set_arranged(&mut self, arranged: Arranged, cx: &mut Context<Self>) {
        if !self.by_machine && self.arranged != arranged {
            self.group_parts_for(&arranged, cx);
            self.arranged = arranged;
            cx.notify();
        }
    }

    /// Each group has its menu and its mark from the first time it is drawn, and a mark that
    /// changed says it.
    fn group_parts_for(&mut self, arranged: &Arranged, cx: &mut Context<Self>) {
        self.group_parts
            .retain(|id, _| arranged.groups.iter().any(|group| &group.id == id));
        for group in &arranged.groups {
            if !self.group_parts.contains_key(&group.id) {
                let parts = GroupParts::new(&group.id, self.shell.clone(), cx);
                self.group_parts.insert(group.id.clone(), parts);
            }
            let parts = &self.group_parts[&group.id];
            if !parts.mark.read(cx).says(group.mark) {
                parts.mark.update(cx, |mark, cx| mark.set(group.mark, cx));
            }
        }
    }

    pub fn set_projects(&mut self, projects: Vec<Entity<ProjectNode>>, cx: &mut Context<Self>) {
        if !self.by_machine && self.projects != projects {
            self.projects = projects;
            cx.notify();
        }
    }

    pub fn sections(&self) -> &[Entity<MachineNode>] {
        &self.sections
    }

    pub fn set_sections(&mut self, sections: Vec<Entity<MachineNode>>, cx: &mut Context<Self>) {
        if self.sections != sections {
            self.sections = sections;
            cx.notify();
        }
    }

    /// Whether the projects are shown by machine.
    pub fn is_by_machine(&self) -> bool {
        self.by_machine
    }

    /// Whether the Projects header's menu is made.
    pub fn has_menu(&self) -> bool {
        self.arrange.is_some()
    }

    /// Whether the header offers Group by machine now.
    pub fn offers_grouping(&self) -> bool {
        self.offered
    }

    /// How the projects are shown, and whether the user may group them by machine (there is
    /// another machine): the Projects header's "⋯" menu always offers New group…, and Group by
    /// machine, a switch that slides, once there is a machine to group by.
    pub fn set_arrangement(&mut self, by_machine: bool, offered: bool, cx: &mut Context<Self>) {
        if self.arrange.is_none() {
            let shell = self.shell.clone();
            let toggles = self.shell.clone();
            self.arrange = Some(cx.new(|cx| {
                let menu = Menu::new(projects_menu_id(), "Arrange projects", cx)
                    .width(px(210.))
                    .entry(
                        new_group_id(),
                        crate::group_name::NEW_GROUP_LABEL,
                        Some(Icon::Plus),
                        move |window, cx| {
                            shell
                                .update(cx, |shell, cx| shell.new_group(window, cx))
                                .ok();
                        },
                    );
                // The groups are the user's own list: shown by machine, there is none to add to.
                let menu = match by_machine {
                    true => menu.disabled(SHOWN_BY_MACHINE),
                    false => menu,
                };
                // Always there: a machine that comes or goes enables or disables it in place, so
                // that a menu that is open stays open.
                let menu = menu.switch(
                    by_machine_id(),
                    "Group by machine",
                    Some(glyphs::device("desktop")),
                    by_machine,
                    move |window, cx| {
                        toggles
                            .update(cx, |shell, cx| shell.toggle_by_machine(window, cx))
                            .ok();
                    },
                );
                // Switched on, it stays one to switch off.
                match offered || by_machine {
                    true => menu,
                    false => menu.disabled(ONE_MACHINE),
                }
            }));
        } else if (self.by_machine != by_machine || self.offered != offered)
            && let Some(menu) = &self.arrange
        {
            menu.update(cx, |menu, cx| {
                menu.set_disabled(
                    &new_group_id(),
                    by_machine.then(|| SHOWN_BY_MACHINE.into()),
                    cx,
                );
                menu.set_disabled(
                    &by_machine_id(),
                    (!offered && !by_machine).then(|| ONE_MACHINE.into()),
                    cx,
                );
                menu.set_switch(&by_machine_id(), by_machine, cx);
            });
        }
        if self.by_machine != by_machine || self.offered != offered {
            self.by_machine = by_machine;
            self.offered = offered;
            cx.notify();
        }
    }

    /// The "Ended" group, and whether it holds a session now.
    pub fn set_ended(&mut self, group: Entity<EndedNode>, present: bool, cx: &mut Context<Self>) {
        let same = self
            .ended
            .as_ref()
            .is_some_and(|(held, shown)| *held == group && *shown == present);
        if !same {
            self.ended = Some((group, present));
            cx.notify();
        }
    }

    /// Asks the user to confirm ending `session`, which ends `count` agents.
    pub fn ask_end(&mut self, session: String, count: usize, cx: &mut Context<Self>) {
        self.ending = Some((session, count));
        self.said = count;
        self.led.clear();
        self.refused = None;
        cx.notify();
    }

    /// The daemon read the led sessions ending `session` would end: the confirmation lists them
    /// if it is still asked for that session.
    pub fn led_read(&mut self, session: &str, led: Vec<LedEnd>, cx: &mut Context<Self>) {
        if self.ending() == Some(session) && self.led != led {
            self.led = led;
            cx.notify();
        }
    }

    /// The session whose ending is asked.
    pub fn ending(&self) -> Option<&str> {
        self.ending.as_ref().map(|(session, _)| session.as_str())
    }

    fn cancel_end(&mut self, cx: &mut Context<Self>) {
        if self.ending.take().is_some() {
            cx.notify();
        }
    }

    fn confirm_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((session, _)) = self.ending.take() else {
            return;
        };
        self.asked.insert(session.clone());
        let shell = self.shell.clone();
        // Once this update is done: the shell draws the tree again, this sidebar's included.
        window.defer(cx, move |window, cx| {
            shell
                .update(cx, |shell, cx| shell.end_confirmed(session, window, cx))
                .ok();
        });
        cx.notify();
    }

    /// A resume asked from a row.
    pub fn resuming(&mut self, session: &str, cx: &mut Context<Self>) {
        self.asked.insert(session.to_owned());
        self.refused = None;
        cx.notify();
    }

    /// The daemon answered what was asked of `session` from a row: a refusal is said.
    pub fn answered(&mut self, session: &str, refused: Option<String>, cx: &mut Context<Self>) {
        if !self.asked.remove(session) {
            return;
        }
        let Some(refused) = refused.map(SharedString::from) else {
            return;
        };
        // Closed, the list has no room for a line of words.
        if self.slide.read(cx).is_closed() {
            gpui_design_system::toast(Toast::failure(refused), cx);
            return;
        }
        self.refused = Some(refused);
        cx.notify();
    }

    /// What the daemon refused of what was asked from a row.
    pub fn refused(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    /// Whether the sidebar has a row to show, from any machine: a skeleton stands for what is not
    /// there yet, never beside what is.
    fn has_rows(&self, cx: &App) -> bool {
        !self.projects.is_empty() || !self.sections.is_empty() || !self.own.read(cx).is_empty()
    }

    /// The daemon answered (or cannot be reached): the tree is not waiting for it any more.
    pub fn set_older(&mut self, older: usize, cx: &mut Context<Self>) {
        if self.older != older {
            self.older = older;
            cx.notify();
        }
    }

    pub fn set_loading(&mut self, loading: bool, cx: &mut Context<Self>) {
        if self.loading != loading {
            self.loading = loading;
            cx.notify();
        }
    }
}

/// The line of a usage limit in words.
fn limit_said(line: &AccountLine) -> String {
    format!("{}: {}, {}", line.title, line.who, line.when)
}

/// The rows of a level inside their frames: one that comes rises, one that goes folds away.
///
/// A row rises into place as it comes, at its full size.
fn framed<V: Render>(
    list: &mut Listing<Entity<V>>,
    rows: &[Entity<V>],
    scope: &str,
    cx: &mut App,
) -> Vec<gpui_kit::AnyElement> {
    framed_as(list, rows, scope, cx, |_, row| row.into_any_element())
}

/// [`framed`], each row's view drawn by `draws`, given its key.
fn framed_as<V: Render>(
    list: &mut Listing<Entity<V>>,
    rows: &[Entity<V>],
    scope: &str,
    cx: &mut App,
    draws: impl Fn(&str, Entity<V>) -> gpui_kit::AnyElement,
) -> Vec<gpui_kit::AnyElement> {
    let now = cx.background_executor().now();
    let reduce = cx.reduce_motion();
    list.sync(
        rows.iter()
            .map(|row| (row.entity_id().as_u64().to_string(), row.clone())),
        now,
        reduce,
    );
    list.rows()
        .map(|row| {
            let item = Item::new(
                ElementId::Name(format!("{scope}-{}", row.key).into()),
                row.placement,
                draws(row.key, row.value.clone()),
            );
            item.rising().gap(design::list::BETWEEN).into_any_element()
        })
        .collect()
}

/// A group of the user's as the list draws it: its projects' rows, in order.
#[derive(Clone, PartialEq)]
pub struct ArrangedGroup {
    pub id: String,
    pub name: String,
    pub open: bool,
    pub rows: Vec<Entity<ProjectNode>>,
    /// The strongest mark of what its projects hold, which its heading shows while it is folded.
    pub mark: Option<AgentState>,
}

/// The projects' rows as the user arranged them: the groups, then the rows outside any group.
#[derive(Clone, Default, PartialEq)]
pub struct Arranged {
    pub groups: Vec<ArrangedGroup>,
    pub loose: Vec<Entity<ProjectNode>>,
}

/// The place the list says a row was dropped at, among the rows of `group` once the row has left
/// its own, as a place among the rows the arrangement holds: the rows still folding away
/// (`going`) are drawn, and counted by the list, but are not the arrangement's.
fn counted(
    drawn: &[(String, Option<String>)],
    going: &HashSet<String>,
    moved: &str,
    group: Option<&str>,
    index: usize,
) -> usize {
    drawn
        .iter()
        .filter(|(key, place)| key != moved && place.as_deref() == group)
        .take(index)
        .filter(|(key, _)| !going.contains(key))
        .count()
}

impl Sidebar {
    /// The user's list: the groups and the rows outside any, dragged to their place. The rows
    /// are the listing's items (one that comes unfolds, one that goes folds away), the list as a
    /// whole folds away while the projects are shown by machine.
    fn project_list(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        self.list.sync(
            self.projects
                .iter()
                .map(|row| (row.entity_id().as_u64().to_string(), row.clone())),
            now,
            reduce,
        );
        // Each row by its project's name, which the list keys it by; two rows of one name (one
        // going, one coming) are told apart by the node. A new row unfolds from nothing, at the
        // end of the list.
        let mut items: HashMap<String, gpui_kit::AnyElement> = HashMap::new();
        let mut canonical: Vec<String> = Vec::new();
        for row in self.list.rows() {
            let mut key = row.value.read(cx).list_key();
            if items.contains_key(&key) {
                key = format!("{key}~{}", row.key);
            }
            let item = Item::new(
                ElementId::Name(format!("tree-project-{}", row.key).into()),
                row.placement,
                row.value.clone(),
            );
            // The rows the window opens with rise into place; one that comes later unfolds.
            let item = match self.opening.as_ref().is_none_or(|rows| rows.contains(&key)) {
                true => item.rising(),
                false => item,
            };
            canonical.push(key.clone());
            items.insert(key, item.into_any_element());
        }
        let name = |node: &Entity<ProjectNode>| node.read(cx).name().to_owned();
        let mut order: Vec<(String, Option<String>)> = Vec::new();
        for group in &self.arranged.groups {
            for node in &group.rows {
                order.push((name(node), Some(group.id.clone())));
            }
        }
        for node in &self.arranged.loose {
            order.push((name(node), None));
        }
        // A row that is going stays where it was while it folds away.
        let last = std::mem::take(&mut self.drawn);
        for (at, (key, place)) in last.iter().enumerate() {
            if order.iter().any(|(held, _)| held == key) || !items.contains_key(key) {
                continue;
            }
            let after = last[..at]
                .iter()
                .rev()
                .find_map(|(before, _)| order.iter().position(|(held, _)| held == before));
            let place = place
                .clone()
                .filter(|id| self.arranged.groups.iter().any(|group| &group.id == id));
            order.insert(after.map_or(0, |at| at + 1), (key.clone(), place));
        }
        // What the arrangement does not name is at the end.
        for key in canonical {
            if !order.iter().any(|(held, _)| *held == key) {
                order.push((key, None));
            }
        }
        self.drawn = order.clone();
        // The list counts the rows that are still folding away; the arrangement does not.
        let arranged: HashSet<String> = self
            .arranged
            .groups
            .iter()
            .flat_map(|group| group.rows.iter())
            .chain(&self.arranged.loose)
            .map(name)
            .collect();
        let going: HashSet<String> = order
            .iter()
            .filter(|(key, _)| !arranged.contains(key))
            .map(|(key, _)| key.clone())
            .collect();
        let drawn = order.clone();
        if self.opening.is_none() && !order.is_empty() {
            self.opening = Some(order.iter().map(|(key, _)| key.clone()).collect());
        }
        // A project that left is no longer one the window opened with: the same name coming back
        // is a new row, which unfolds.
        if let Some(rows) = &mut self.opening {
            rows.retain(|key| order.iter().any(|(held, _)| held == key));
        }

        let mut list = Reorderable::new(projects_list_id()).gap(design::list::BETWEEN);
        for group in &self.arranged.groups {
            let mut held = ReorderGroup::new(group.id.clone(), group.name.clone()).open(group.open);
            // Built again at each frame, up to a moment after the group is gone: both hold
            // entities of their own, never what the group's removal clears.
            if let Some(parts) = self.group_parts.get(&group.id) {
                let (menu, mark) = (parts.menu.clone(), parts.mark.clone());
                if mark.read(cx).drawn() {
                    let id = group.id.clone();
                    held = held.mark(move |_, cx| mark.read(cx).mark.icon(&id).into_any_element());
                }
                held = held.menu(menu);
            }
            for (key, place) in &order {
                if place.as_deref() == Some(group.id.as_str())
                    && let Some(item) = items.remove(key)
                {
                    held = held.row(key.clone(), item);
                }
            }
            list = list.group(held);
        }
        for (key, place) in &order {
            if place.is_none()
                && let Some(item) = items.remove(key)
            {
                list = list.row(key.clone(), item);
            }
        }
        let (moved, groups, toggled) = (self.shell.clone(), self.shell.clone(), self.shell.clone());
        let list = list
            .on_move_row(move |row, window, cx| {
                let name = row.row.to_string();
                let group = row.group.clone();
                let index = counted(&drawn, &going, &name, group.as_deref(), row.index);
                moved
                    .update(cx, |shell, cx| {
                        shell.project_moved(&name, group.as_deref(), index, window, cx)
                    })
                    .ok();
            })
            .on_move_group(move |id, index, window, cx| {
                groups
                    .update(cx, |shell, cx| shell.group_moved(id, index, window, cx))
                    .ok();
            })
            .on_toggle(move |id, open, window, cx| {
                toggled
                    .update(cx, |shell, cx| shell.group_opened(id, open, window, cx))
                    .ok();
            });
        presence("sidebar-projects-list", !self.by_machine, list)
    }
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let at = Slide::at(&self.slide, window, cx);
        // Closed, the rows are drawn by the panels alone, once they have folded away here.
        let rows = !at.shut || (at.closed < 1. && !self.panels.any_open(cx));
        // The words of the open list keep its width as it closes: they fade where they are.
        let wide = |block: gpui_kit::Div| block.flex_none().w(at.inside_open()).opacity(at.words);
        let (projects, sections) = match rows {
            true => self.project_rows(cx),
            false => (div().into_any_element(), Vec::new()),
        };
        let limits = match rows {
            true => self.limit_lines(window, cx),
            false => Vec::new(),
        };
        let ended = self.ended.clone().map(|(group, present)| {
            presence(
                "sidebar-ended",
                present && self.own_open && !at.shut,
                div()
                    .id("ended-footer")
                    .pt(design::list::BETWEEN)
                    .when(rows, |foot| foot.child(group))
                    .test_support(),
            )
        });
        let sessions = (at.words > 0.).then(|| self.own_heading(window, cx));
        let own = rows.then(|| self.own_block(at, window, cx));
        let headed = (at.words > 0.).then(|| self.projects_heading(window, cx));
        // A section's heading, and its button in its place once the list is closed.
        let heading = |part: Part, heading: Option<gpui_kit::AnyElement>| {
            div()
                .relative()
                .flex_none()
                .h(design::step::WIDE + design::list::HEADING)
                .children(
                    heading.map(|heading| wide(div()).absolute().top_0().left_0().child(heading)),
                )
                .when(at.marks > 0., |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(design::step::WIDE)
                            .left_0()
                            .child(self.button(part, at)),
                    )
                })
        };
        let sessions = heading(Part::Sessions, sessions);
        let headed = heading(Part::Projects, headed);
        let limited = presence(
            "limits-closed",
            at.shut && !self.limits.is_empty(),
            self.button(Part::Limits, at),
        );
        let feet = self.feet(at);
        let edge = self.edge(at, window, cx);
        let count = self.ending.as_ref().map_or(self.said, |(_, count)| *count);
        let this = cx.entity().downgrade();
        let modal = crate::dialogs::modal(
            "sidebar-end-modal",
            "End the session?",
            self.ending.is_some(),
            cx,
        )
        .on_close(move |_, cx| {
            this.update(cx, |this, cx| this.cancel_end(cx)).ok();
        })
        .child(
            div()
                .id("sidebar-end-question")
                .text_detail()
                .text_color(p.mute)
                .child(SharedString::from(end_sentence(count)))
                .test_support(),
        )
        .child(end_led::block("sidebar-end", &self.led, cx))
        .action(
            Button::danger("sidebar-end-confirm", end_led::end_label(count, &self.led))
                .on_click(cx.listener(|this, _, window, cx| this.confirm_end(window, cx))),
        );
        let bots = self
            .shell
            .upgrade()
            .map(|shell| shell.read(cx).bots_section().clone());
        // What is wider than the list as it closes is cut by its side, and the edge is past it.
        let list = div()
            .size_full()
            .overflow_hidden()
            .pt(design::step::SNUG)
            .pl(design::step::SNUG)
            .pr(space::SM)
            .pb(space::SM)
            .flex()
            .flex_col()
            .child(self.head.clone())
            .child(
                // The sessions alone give way when all of it has no room, down to a share of the
                // window: what is under them stays in sight. Past that, the whole scrolls.
                div()
                    .id("tree")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    // A usage limit several wait on is said over them all.
                    .child(div().flex_none().child(limited))
                    .child(div().flex_none().child(presence(
                        ElementId::Name(format!("sidebar-limits-{}", self.restored).into()),
                        !at.shut,
                        wide(div()).children(limits),
                    )))
                    .child(div().flex_none().children(bots))
                    .child(div().flex_none().child(presence(
                        "sidebar-loading",
                        self.loading && !self.has_rows(cx),
                        crate::loading::sidebar(),
                    )))
                    .child(sessions)
                    .children(own)
                    .child(wide(div()).children(ended))
                    .child(headed)
                    .child(
                        wide(div())
                            .id(projects_fold_id())
                            .child(presence(
                                ElementId::Name(
                                    format!("sidebar-projects-{}", self.restored).into(),
                                ),
                                self.projects_open && !at.shut,
                                div().child(projects).child(lines(sections)),
                            ))
                            .test_support(),
                    ),
            )
            .child(presence_of(
                "sidebar-refused-line",
                self.refused.clone().filter(|_| !at.shut),
                move |line| {
                    div()
                        .id("sidebar-refused")
                        .reads(line.clone())
                        .px(space::LG)
                        .pb(space::MD)
                        .text_detail()
                        .text_color(p.fail)
                        .child(line)
                        .test_support()
                        .into_any_element()
                },
            ))
            .child(feet);
        div()
            .id("sidebar")
            .relative()
            .h_full()
            .w(at.width() - design::list::BORDER)
            .bg(p.side)
            .child(list)
            .children(edge)
            .child(modal)
            .test_support()
    }
}

/// The share of the window's height the user's sessions keep at least, when they need it.
const SESSIONS_SHARE: f32 = 1. / 3.;

impl Sidebar {
    /// The projects' list and the machines' sections: shown by machine, the first folds away and the
    /// others come in, and back.
    fn project_rows(
        &mut self,
        cx: &mut Context<Self>,
    ) -> (gpui_kit::AnyElement, Vec<gpui_kit::AnyElement>) {
        let projects = self.project_list(cx).into_any_element();
        let sectioned: &[Entity<MachineNode>] = match self.by_machine {
            true => &self.sections,
            false => &[],
        };
        let sections = framed(&mut self.section_list, sectioned, "tree-machine", cx);
        (projects, sections)
    }

    /// Settings, the machines and the services at its foot: side by side in its middle, one under the
    /// other once it is closed.
    fn feet(&self, at: At) -> impl IntoElement + use<> {
        let places = crate::shell::places(&self.shell, self.older);
        let step = design::BUTTON + design::list::BETWEEN;
        let all = step * (places.len() - 1) as f32 + design::BUTTON;
        let first = (at.inside() - all) / 2.;
        let places = places.into_iter().enumerate().map(|(place, button)| {
            let past = step * place as f32;
            div()
                .absolute()
                .left(at.between(first + past, px(0.)))
                .top(space::SM + at.between(px(0.), past))
                .w(at.between(design::BUTTON, design::list::INSIDE_CLOSED))
                .child(button.full_width())
        });
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(space::SM + at.between(design::BUTTON, all))
            .children(places.collect::<Vec<_>>())
    }

    fn own_heading(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let shell = self.shell.clone();
        let new = Button::icon("new-session", Icon::Plus, say!("list.new_session")).on_click(
            move |_, window, cx| {
                shell
                    .update(cx, |shell, cx| shell.new_session(window, cx))
                    .ok();
            },
        );
        let held = self.own.read(cx).count();
        let toggles = cx.listener(|this, _, _, cx| this.toggle_own(cx));
        section_heading(
            SESSIONS_HEADING,
            say!("list.sessions"),
            held,
            (self.own_open, self.restored),
            toggles,
            new,
            window,
            cx,
        )
    }

    fn projects_heading(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let shell = self.shell.clone();
        let held = match self.by_machine {
            false => self.projects.len(),
            true => {
                let sections = self.sections.iter();
                let names = sections.flat_map(|section| section.read(cx).projects(cx));
                let names = names.map(|node| node.read(cx).name().to_owned());
                names.collect::<HashSet<_>>().len()
            }
        };
        let actions = div()
            .flex()
            .items_center()
            .gap(design::list::BETWEEN)
            .children(self.arrange.clone())
            .child(
                Button::icon("add-project", Icon::Plus, say!("list.add_project")).on_click(
                    move |_, window, cx| {
                        shell
                            .update(cx, |shell, cx| shell.add_project(window, cx))
                            .ok();
                    },
                ),
            );
        let toggles = cx.listener(|this, _, _, cx| this.toggle_projects(cx));
        section_heading(
            PROJECTS_HEADING,
            say!("list.projects"),
            held,
            (self.projects_open, self.restored),
            toggles,
            actions,
            window,
            cx,
        )
    }

    /// The user's sessions in their block, which folds with its heading.
    fn own_block(
        &mut self,
        at: At,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let shown = fade(
            ElementId::Name(format!("sessions-folds-{}", self.restored).into()),
            self.own_open && !at.shut,
            PANEL,
            window,
            cx,
        );
        let kept = self
            .own_needed
            .min(window.viewport_size().height * SESSIONS_SHARE);
        let laid = self.own_scroll.bounds().size.height;
        if shown >= 1. && laid > Pixels::ZERO {
            self.own_full = laid;
        }
        let full = self.own_full.max(kept);
        // Once its words are gone, no row is drawn while what is under it comes up.
        let block = (at.words > 0.).then(|| {
            div()
                .id(sessions_scroll_id())
                .overflow_y_scroll()
                .track_scroll(&self.own_scroll)
                .min_h_0()
                .opacity(shown)
                .child(self.own.clone())
                .test_support()
        });
        let frame = scrolls_alone(&self.own_scroll, &self.shell)
            .w(at.inside_open())
            .opacity(at.words)
            .flex()
            .flex_col();
        match shown < 1. {
            // As it folds, nothing else decides of its height.
            true => frame.flex_none().h(full * shown),
            false => frame.flex_shrink_1().min_h(kept),
        }
        .children(block)
    }
}

/// The user's own sessions, of every project, in one flat list; by machine, those of each under its
/// heading.
#[derive(Default)]
pub struct OwnSessions {
    rows: Vec<OwnLine>,
    list: Listing<OwnLine>,
}

/// A line of [`OwnSessions`].
#[derive(Clone, PartialEq)]
pub enum OwnLine {
    Machine(Home),
    Session(Entity<SessionRow>),
}

impl OwnSessions {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// How tall its rows are.
    fn needed(&self, cx: &App) -> Pixels {
        let rows = self.rows.iter().map(|line| match line {
            OwnLine::Session(row) => row.read(cx).tall(),
            OwnLine::Machine(_) => design::list::LINE,
        });
        let between = design::list::BETWEEN * self.rows.len().saturating_sub(1) as f32;
        rows.fold(between, |all, row| all + row)
    }

    /// How many sessions it lists.
    pub fn count(&self) -> usize {
        self.sessions().count()
    }

    /// The sessions' rows, as they are drawn.
    pub fn sessions(&self) -> impl Iterator<Item = &Entity<SessionRow>> {
        self.rows.iter().filter_map(|line| match line {
            OwnLine::Session(row) => Some(row),
            OwnLine::Machine(_) => None,
        })
    }

    /// The ids of the sessions under the heading of `machine`, while they are grouped by machine.
    pub fn ids_on(&self, machine: &str, cx: &App) -> Vec<String> {
        let heads =
            |line: &&OwnLine| matches!(line, OwnLine::Machine(home) if home.machine == machine);
        (self.rows.iter())
            .skip_while(|line| !heads(line))
            .skip(1)
            .map_while(|line| match line {
                OwnLine::Session(row) => Some(row.read(cx).id().to_owned()),
                OwnLine::Machine(_) => None,
            })
            .collect()
    }

    pub fn rows(&self) -> &[OwnLine] {
        &self.rows
    }

    pub fn set(&mut self, rows: Vec<OwnLine>, cx: &mut Context<Self>) {
        if self.rows != rows {
            self.rows = rows;
            cx.notify();
        }
    }
}

impl Render for OwnSessions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let keyed = self.rows.iter().map(|line| match line {
            OwnLine::Machine(home) => (format!("machine:{}", home.machine), line.clone()),
            OwnLine::Session(row) => (row.entity_id().as_u64().to_string(), line.clone()),
        });
        let now = cx.background_executor().now();
        self.list
            .sync(keyed.collect::<Vec<_>>(), now, cx.reduce_motion());
        let mut rows = Vec::new();
        for row in self.list.rows() {
            let drawn = match row.value {
                OwnLine::Machine(home) => {
                    let id = sessions_machine_id(&home.machine);
                    crate::bots::machine_heading(id, "sessions", home, window, cx)
                }
                // Out of sight, a row is not built: there may be hundreds.
                OwnLine::Session(session) => in_sight(
                    ElementId::Name(format!("tree-sight-{}", row.key).into()),
                    session.clone(),
                )
                .tall(session.read(cx).tall())
                .into_any_element(),
            };
            let id = ElementId::Name(format!("tree-row-{}", row.key).into());
            rows.push(
                Item::new(id, row.placement, drawn)
                    .rising()
                    .gap(design::list::BETWEEN)
                    .into_any_element(),
            );
        }
        lines(rows)
    }
}

/// A project's row: its picture and its name, a dot while one of the user's sessions there waits for
/// them, and the machines that have it.
pub struct ProjectNode {
    name: String,
    /// The machine whose section it is in, when the projects are shown by machine.
    machine: Option<String>,
    /// What the row says: the name, without what tells it from another of the same name.
    title: SharedString,
    /// The machine that has a project of this name which this is not: said in small after it.
    apart: Option<SharedString>,
    /// The machines that have it, each marked after the name; none while this machine is alone.
    homes: Vec<Home>,
    /// Its page is the one open.
    selected: bool,
    /// One of the user's sessions there needs them: the only state its row says.
    mark: Mark,
    /// How many commands its agents run now.
    commands: usize,
    /// Its settings file is gone, and the daemon still holds sessions or workspaces of it: the
    /// row says so, and its menu offers Remove, with the confirmation (`docs/projects.md`,
    /// "Removing a project").
    unconfigured: bool,
    removal: Option<Entity<ProjectRemoval>>,
    menu: Option<(Entity<Menu>, Subscription)>,
    shell: WeakEntity<Shell>,
}

impl ProjectNode {
    /// The node of a project. `machine` is the section it is in, when the projects are shown by
    /// machine.
    pub fn new(
        name: String,
        machine: Option<String>,
        shell: WeakEntity<Shell>,
        cx: &mut Context<Self>,
    ) -> Self {
        let key = match &machine {
            Some(machine) => format!("{name}-on-{machine}"),
            None => name.clone(),
        };
        // Its settings and hiding work on any project of the list, whichever machine has it: the
        // same entries, the row's (Machines are one).
        let menu = {
            let (shell, name, key) = (shell.clone(), name.clone(), key.clone());
            let (settings_of, settings_name) = (shell.clone(), name.clone());
            cx.new(|cx| {
                Menu::new(project_options_id(&key), "Project actions", cx)
                    .context()
                    .entry(
                        project_open_settings_id(&key),
                        SETTINGS_LABEL,
                        Some(glyphs::SLIDERS),
                        move |window, cx| {
                            let name = settings_name.clone();
                            settings_of
                                .update(cx, |shell, cx| {
                                    shell.open_project_settings_of_row(&name, window, cx)
                                })
                                .ok();
                        },
                    )
                    .entry(
                        project_hide_id(&key),
                        HIDE_LABEL,
                        None,
                        move |window, cx| {
                            let name = name.clone();
                            shell
                                .update(cx, |shell, cx| shell.hide_project(&name, window, cx))
                                .ok();
                        },
                    )
            })
        };
        // The row keeps the menu in sight while it is open: it draws again as it changes.
        let watch = cx.observe(&menu, |_, _, cx| cx.notify());
        Self {
            title: name.clone().into(),
            name,
            machine,
            apart: None,
            homes: Vec::new(),
            selected: false,
            mark: Mark::new(cx),
            commands: 0,
            unconfigured: false,
            removal: None,
            menu: Some((menu, watch)),
            shell,
        }
    }

    /// The row of a project whose settings file is gone, which the daemon still holds sessions or
    /// workspaces of: this machine's, with its menu and Remove. It is a node of its own from its
    /// first frame to its last, never another machine's project of the same name.
    pub fn gone(
        name: String,
        machine: Option<String>,
        shell: WeakEntity<Shell>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut node = Self::new(name, machine, shell, cx);
        node.unconfigured = true;
        let removal = cx.new(|_| ProjectRemoval::new(node.shell.clone().into(), node.name.clone()));
        node.removal = Some(removal.clone());
        let name = node.name.clone();
        let menu = cx.new(|cx| {
            Menu::new(project_menu_id(&name), "Project actions", cx)
                .context()
                .danger(project_remove_id(&name), "Remove…", move |_, cx| {
                    removal.update(cx, |removal, cx| removal.ask(cx))
                })
        });
        // The row keeps the menu in sight while it is open: it draws again as it changes.
        let watch = cx.observe(&menu, |_, _, cx| cx.notify());
        node.menu = Some((menu, watch));
        node
    }

    /// The project's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The menu its row opens with a right click: what a test reads of it.
    pub fn menu(&self) -> Option<&Entity<Menu>> {
        self.menu.as_ref().map(|(menu, _)| menu)
    }

    /// What its ids are made from: its name, and its machine in a machine's section; a row of a
    /// project with no file is [`GONE`] before.
    fn key(&self) -> String {
        let key = match &self.machine {
            Some(machine) => format!("{}-on-{machine}", self.name),
            None => self.name.clone(),
        };
        match self.unconfigured {
            true => format!("{GONE}{key}"),
            false => key,
        }
    }

    /// What the list of projects tells its rows by: the name, [`GONE`] before it on a row of a
    /// project with no file.
    fn list_key(&self) -> String {
        match self.unconfigured {
            true => format!("{GONE}{}", self.name),
            false => self.name.clone(),
        }
    }

    /// What the ids that are not the key's are made from: the name, [`GONE`] before it on a row
    /// of a project with no file.
    fn id_name(&self) -> String {
        self.list_key()
    }

    /// The machine whose section it is in.
    pub fn machine(&self) -> Option<&str> {
        self.machine.as_deref()
    }

    /// What its row says of its sessions: that one of the user's needs them, or nothing.
    pub fn mark(&self) -> Option<AgentState> {
        self.mark.shown
    }

    /// One of the user's sessions there needs them, or none does.
    pub fn set_waits(&mut self, waits: bool, cx: &mut Context<Self>) {
        if self.mark.set(waits.then_some(AgentState::NeedsYou), cx) {
            cx.notify();
        }
    }

    pub fn is_selected(&self) -> bool {
        self.selected
    }

    pub fn set_selected(&mut self, selected: bool, cx: &mut Context<Self>) {
        if self.selected != selected {
            self.selected = selected;
            cx.notify();
        }
    }

    /// The machines that have it, as the row marks them.
    pub fn homes(&self) -> &[Home] {
        &self.homes
    }

    /// The machine said in small after its name, when it has a namesake that is not it.
    pub fn apart(&self) -> Option<&str> {
        self.apart.as_deref()
    }

    /// Whether every machine that has it is off: the row is greyed.
    pub fn offline(&self) -> bool {
        !self.homes.is_empty() && self.homes.iter().all(|home| home.offline)
    }

    /// Whether it says this already.
    pub fn says(&self, title: &str, apart: Option<&str>, homes: &[Home]) -> bool {
        self.title.as_ref() == title && self.apart.as_deref() == apart && self.homes == homes
    }

    /// What the row says of where the project lives: its title, the machine that tells it from a
    /// namesake, and the machines that have it.
    pub fn set_look(
        &mut self,
        title: &str,
        apart: Option<&str>,
        homes: Vec<Home>,
        cx: &mut Context<Self>,
    ) {
        if !self.says(title, apart, &homes) {
            self.title = title.to_owned().into();
            self.apart = apart.map(|apart| apart.to_owned().into());
            self.homes = homes;
            cx.notify();
        }
    }

    /// How many commands its agents run now.
    pub fn commands(&self) -> usize {
        self.commands
    }

    pub fn set_commands(&mut self, commands: usize, cx: &mut Context<Self>) {
        if self.commands != commands {
            self.commands = commands;
            cx.notify();
        }
    }

    /// Whether its settings file is gone.
    pub fn unconfigured(&self) -> bool {
        self.unconfigured
    }

    /// The confirmation of its removal, while its settings file is gone.
    pub fn removal(&self) -> Option<&Entity<ProjectRemoval>> {
        self.removal.as_ref()
    }
}

/// What a row says of a project whose settings file is gone.
const MISSING: &str = "settings file missing";

/// A machine's mark (the kit's `MachineMark`): its icon in its colour, a badge whose shape says
/// its state, and its name and state in words in its tooltip and label, for the eyes that do not
/// see colours. On a row that fills (a heading, which `leading_with` hands its fill), the badge's
/// cut-out takes that fill: on the tree's own colour it would show as a ring on a hovered row.
pub(crate) fn machine_mark(
    id: ElementId,
    home: &Home,
    size: MarkSize,
    on: Option<gpui_kit::Hsla>,
) -> gpui_kit::AnyElement {
    let mark = MachineMark::new(
        id,
        glyphs::device(&home.icon),
        shade(&home.colour),
        home.presence(),
        home.said(),
    )
    .size(size);
    let mark = match on {
        Some(fill) => mark.on(fill),
        None => mark,
    };
    // The badge hangs out of the icon by a quarter of its side at most (4 px at 16): the room
    // left for it beside the next element.
    div()
        .flex_none()
        .flex()
        .items_center()
        .pr(space::XS)
        .child(mark)
        .into_any_element()
}

impl Render for ProjectNode {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shell = self.shell.clone();
        let name = self.name.clone();
        let key = self.key();
        let p = palette(cx);
        let id = match (&self.machine, self.unconfigured) {
            (Some(machine), false) => project_on_id(&self.name, machine),
            (None, false) => project_id(&self.name),
            (Some(machine), true) => project_gone_on_id(&self.name, machine),
            (None, true) => project_gone_id(&self.name),
        };
        // The machines' marks fade over each other as the machines that have the project change.
        let marks_said = SharedString::from(
            self.homes
                .iter()
                .map(|home| format!("{}:{}:{}", home.machine, home.icon, home.colour))
                .collect::<Vec<_>>()
                .join(","),
        );
        let shown = changed(
            &ElementId::Name(format!("project-marks-{key}").into()),
            &marks_said,
            window,
            cx,
        );
        // Inside a machine's group, the heading has the machine's mark: its projects do not repeat it.
        let marks: Vec<_> = self
            .homes
            .iter()
            .filter(|_| self.machine.is_none())
            .map(|home| {
                machine_mark(
                    project_mark_id(&self.name, &home.machine),
                    home,
                    MarkSize::Medium,
                    None,
                )
            })
            .collect();
        let apart = self.apart.clone().map(|machine| {
            div()
                .id(project_apart_id(&self.id_name()))
                .flex_none()
                .reads(machine.clone())
                .child(meta(machine, cx))
                .test_support()
        });
        // The last thing of the row, after the project's own state mark: a mark that comes or goes
        // unfolds or folds away to its left, so the machine icons stay in one column (#1697).
        let marks = (!marks.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(space::XS)
                .opacity(shown)
                .children(marks)
        });
        let trailing = div()
            .flex()
            .items_center()
            .gap(space::SM)
            .children(apart)
            .child(trailing(
                project_commands_id(&key),
                self.commands,
                self.mark.icon(&format!("project-{key}")),
                cx,
            ))
            .children(marks);
        // A project with no file has no page: its row has its menu alone.
        let picture = div()
            .id(project_picture_id(&key))
            .flex_none()
            .child(crate::project_picture::drawn(
                &self.title,
                design::list::PICTURE,
                cx,
            ))
            .test_support();
        let row = TreeLevel::Session
            .row(id, self.title.clone())
            .leading(picture)
            .selected(self.selected)
            .trailing(trailing)
            .when_some(self.menu.as_ref(), |row, (menu, _)| row.menu(menu.clone()))
            // Not a `cx.listener`: that runs inside this node's update, and opening a page may
            // update this node again (#993).
            .when(!self.unconfigured, |row| {
                row.on_click(move |_, window, cx| {
                    let project = name.clone();
                    shell
                        .update(cx, |shell, cx| {
                            shell.open(Selection::Project(project), window, cx)
                        })
                        .ok();
                })
            });
        // A project only machines that are off have: its row fades its ink, and says since when.
        let greyed = fade(
            ElementId::Name(format!("project-greyed-fade-{key}").into()),
            self.offline(),
            PANEL,
            window,
            cx,
        );
        let since = match self.homes.as_slice() {
            [home] => home.state.clone(),
            _ => "offline".to_owned(),
        };
        let offline = presence(
            ElementId::Name(format!("project-offline-fade-{key}").into()),
            self.offline(),
            div()
                .id(project_offline_id(&self.id_name()))
                .pl(space::XXL)
                .pb(space::XS)
                .text_small()
                .text_color(p.faint)
                .reads(SharedString::from(since.clone()))
                .child(SharedString::from(since))
                .test_support(),
        );
        // What is wrong with it, in words, under its name; it unfolds when the file goes and folds
        // away when it comes back.
        let missing = presence(
            ElementId::Name(format!("project-unconfigured-fade-{key}").into()),
            self.unconfigured,
            div()
                .id(project_unconfigured_id(&self.name))
                .pl(space::XXL)
                .pb(space::XS)
                .text_small()
                .text_color(p.faint)
                .reads(SharedString::from(MISSING))
                .child(SharedString::from(MISSING))
                .test_support(),
        );
        div()
            .flex()
            .flex_col()
            .flex_none()
            .child(
                div()
                    .opacity(1.0 - GREYED * greyed)
                    .flex()
                    .flex_col()
                    .child(row)
                    .child(missing)
                    .child(offline),
            )
            .children(self.removal.clone().filter(|_| self.unconfigured))
    }
}

/// The projects of a machine's section.
pub struct Projects {
    rows: Vec<Entity<ProjectNode>>,
    list: Listing<Entity<ProjectNode>>,
}

impl Projects {
    fn new() -> Self {
        Self {
            rows: Vec::new(),
            list: Listing::default(),
        }
    }

    fn set(&mut self, rows: Vec<Entity<ProjectNode>>, cx: &mut Context<Self>) {
        if self.rows != rows {
            self.rows = rows;
            cx.notify();
        }
    }
}

impl Render for Projects {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = framed(&mut self.list, &self.rows, "tree-on-machine", cx);
        lines(rows)
    }
}

/// A machine's section, when the projects are shown by machine: its icon in its colour, its name
/// and its state, folding over the projects it has.
pub struct MachineNode {
    machine: String,
    home: Home,
    open: bool,
    projects: Entity<Projects>,
    fold: Entity<Fold>,
    shell: WeakEntity<Shell>,
}

impl MachineNode {
    /// The section of `home`, unfolded or folded as the user left it.
    pub fn new(home: Home, shell: WeakEntity<Shell>, open: bool, cx: &mut Context<Self>) -> Self {
        let projects = cx.new(|_| Projects::new());
        let fold = cx.new(|_| {
            Fold::new(
                format!("fold-machine-{}", home.machine),
                projects.clone(),
                open,
            )
        });
        Self {
            machine: home.machine.clone(),
            home,
            open,
            projects,
            fold,
            shell,
        }
    }

    pub fn machine(&self) -> &str {
        &self.machine
    }

    pub fn home(&self) -> &Home {
        &self.home
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Its projects' rows, in order.
    pub fn projects(&self, cx: &App) -> Vec<Entity<ProjectNode>> {
        self.projects.read(cx).rows.clone()
    }

    pub fn set(&mut self, home: Home, projects: Vec<Entity<ProjectNode>>, cx: &mut Context<Self>) {
        if self.projects.read(cx).rows != projects {
            self.projects
                .update(cx, |level, cx| level.set(projects, cx));
        }
        if self.home != home {
            self.home = home;
            cx.notify();
        }
    }

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        self.open = !self.open;
        let open = self.open;
        self.fold.update(cx, |fold, cx| fold.set_open(open, cx));
        cx.notify();
        kept_changed(&self.shell, cx);
    }
}

impl Render for MachineNode {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Its state is the mark's badge, said in its tooltip: the heading ends with no words.
        let (id, home) = (machine_mark_id(&self.machine), self.home.clone());
        let row = TreeLevel::Project
            .row(machine_id(&self.machine), self.machine.clone())
            .expanded(self.open)
            .leading_with(move |fill| machine_mark(id, &home, MarkSize::Large, Some(fill)))
            .on_toggle(cx.listener(|this, _, _, cx| this.toggle(cx)))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(cx)));
        // A machine that is off fades its ink, and takes it back when it is online.
        let greyed = fade(
            ElementId::Name(format!("machine-greyed-fade-{}", self.machine).into()),
            self.home.offline,
            PANEL,
            window,
            cx,
        );
        div()
            .flex()
            .flex_col()
            .flex_none()
            .child(div().opacity(1.0 - GREYED * greyed).child(row))
            .child(self.fold.clone())
    }
}

/// The rows of the "Ended" group, which scroll inside themselves past [`ENDED_ROWS`] rows, or
/// [`ENDED_SHARE`] of the window when that is less, in the block `id`.
pub struct Level {
    rows: Vec<Entity<SessionRow>>,
    list: Listing<Entity<SessionRow>>,
    id: ElementId,
    scroll: ScrollHandle,
    shell: WeakEntity<Shell>,
}

/// How many rows the "Ended" group shows before it scrolls.
const ENDED_ROWS: f32 = 8.;
/// The share of the window's height the "Ended" group takes at most, when that is less than
/// [`ENDED_ROWS`] rows.
const ENDED_SHARE: f32 = 0.35;

impl Level {
    fn new(id: ElementId, shell: WeakEntity<Shell>) -> Self {
        Self {
            rows: Vec::new(),
            list: Listing::default(),
            id,
            scroll: ScrollHandle::new(),
            shell,
        }
    }

    fn set(&mut self, rows: Vec<Entity<SessionRow>>, cx: &mut Context<Self>) {
        if self.rows != rows {
            self.rows = rows;
            cx.notify();
        }
    }
}

impl Render for Level {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = framed_as(&mut self.list, &self.rows, "tree-row", cx, |key, row| {
            in_sight(ElementId::Name(format!("tree-sight-{key}").into()), row)
                .tall(design::list::LINE)
                .into_any_element()
        });
        if rows.is_empty() {
            return div().into_any_element();
        }
        let row = design::list::LINE + design::list::BETWEEN;
        let most = (row * ENDED_ROWS).min(window.viewport_size().height * ENDED_SHARE);
        let block = div()
            .id(self.id.clone())
            .max_h(most)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(lines(rows))
            .test_support();
        scrolls_alone(&self.scroll, &self.shell)
            .child(block)
            .into_any_element()
    }
}

/// A node was folded or unfolded: the shell keeps what the sidebar has folded, once the node's
/// own update is over (the shell reads the nodes).
fn kept_changed<T: 'static>(shell: &WeakEntity<Shell>, cx: &mut Context<T>) {
    let shell = shell.clone();
    cx.defer(move |cx| {
        shell.update(cx, |shell, cx| shell.sidebar_changed(cx)).ok();
    });
}

/// The "Ended" group: at the foot of the user's sessions, those that ended of every project; at the
/// foot of a bot's, those it launched. Folded until the user opens it.
pub struct EndedNode {
    /// The bot whose sessions it gathers; `None` for the user's own.
    bot: Option<String>,
    open: bool,
    /// Why the ended sessions of a machine are not listed (one that is off), said once (#1280).
    unlisted: Option<SharedString>,
    sessions: Entity<Level>,
    fold: Entity<Fold>,
    shell: WeakEntity<Shell>,
}

impl EndedNode {
    /// The group, folded unless the user left it unfolded.
    pub fn new(shell: WeakEntity<Shell>, open: bool, cx: &mut Context<Self>) -> Self {
        Self::made(shell, None, open, cx)
    }

    /// The group of the sessions the bot `bot` launched, folded.
    pub fn of_bot(shell: WeakEntity<Shell>, bot: &str, cx: &mut Context<Self>) -> Self {
        Self::made(shell, Some(bot.to_owned()), false, cx)
    }

    fn made(
        shell: WeakEntity<Shell>,
        bot: Option<String>,
        open: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let named = |id: ElementId| match &bot {
            Some(bot) => ElementId::Name(format!("{id}-of-{bot}").into()),
            None => id,
        };
        let sessions = cx.new(|_| Level::new(named(ended_scroll_id()), shell.clone()));
        let fold = cx.new(|_| Fold::new(named("fold-ended".into()), sessions.clone(), open));
        Self {
            bot,
            open,
            unlisted: None,
            sessions,
            fold,
            shell,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// What its line says of the machines whose ended sessions are not listed.
    pub fn unlisted(&self) -> Option<&str> {
        self.unlisted.as_deref()
    }

    pub fn set_unlisted(&mut self, said: Option<String>, cx: &mut Context<Self>) {
        self.unlisted = said.map(SharedString::from);
        cx.notify();
    }

    /// Its sessions' rows, newest first.
    pub fn sessions(&self, cx: &gpui_kit::App) -> Vec<Entity<SessionRow>> {
        self.sessions.read(cx).rows.clone()
    }

    /// Whether it holds these sessions already.
    pub fn holds(&self, sessions: &[Entity<SessionRow>], cx: &App) -> bool {
        self.sessions.read(cx).rows == sessions
    }

    pub fn set(&mut self, sessions: Vec<Entity<SessionRow>>, cx: &mut Context<Self>) {
        if self.sessions.read(cx).rows != sessions {
            self.sessions
                .update(cx, |level, cx| level.set(sessions, cx));
            // The row counts them.
            cx.notify();
        }
    }

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        self.open = !self.open;
        let open = self.open;
        self.fold.update(cx, |fold, cx| fold.set_open(open, cx));
        cx.notify();
        if self.bot.is_none() {
            kept_changed(&self.shell, cx);
        }
        // Opened, it asks every other machine for its ended sessions (#1280).
        if open {
            let shell = self.shell.clone();
            cx.defer(move |cx| {
                shell.update(cx, |shell, cx| shell.ended_opened(cx)).ok();
            });
        }
    }
}

impl Render for EndedNode {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.sessions.read(cx).rows.len();
        let id = match &self.bot {
            Some(bot) => bot_ended_id(bot),
            None => ended_id(),
        };
        // Its chevron folds as a click on the row does.
        let row = TreeLevel::Session
            .row(id, say!("list.ended"))
            .trailing(meta(count.to_string(), cx))
            .expanded(self.open)
            .on_toggle(cx.listener(|this, _, _, cx| this.toggle(cx)))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(cx)));
        let p = palette(cx);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .child(row)
            .child(self.fold.clone())
            .child(presence_of(
                "ended-unlisted-line",
                self.unlisted.clone().filter(|_| self.open),
                move |line| {
                    div()
                        .id("ended-unlisted")
                        .reads(line.clone())
                        .px(space::LG)
                        .pb(space::SM)
                        .text_detail()
                        .text_color(p.faint)
                        .child(line)
                        .test_support()
                        .into_any_element()
                },
            ))
    }
}

/// What ends a session's row: one mark, chosen in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trailing {
    /// The session runs, needs the user or waits.
    State(AgentState),
    /// Something new was written in it since it was last opened.
    Unread,
    /// How long ago it was last active.
    Ago,
}

/// A session's row: its title, and on the right one mark: its state when it runs, needs the user
/// or waits, else a dot when something new waits to be seen, else how long ago it was last
/// active.
pub struct SessionRow {
    id: String,
    /// How many times it was drawn: the tests count them.
    renders: usize,
    title: SharedString,
    mark: Mark,
    /// How many commands its agents run now.
    commands: usize,
    /// How many browsers its agents drive are open (#1691): a globe on its second line, with the
    /// count when there are more than one; the last count stays drawn while the globe folds away.
    browsers: usize,
    browsers_shown: usize,
    /// What is new in the session since it was last opened, the last of it in words: a small dot
    /// on the row says it until the session is opened, unless a state takes its place.
    unread: Option<SharedString>,
    /// Its composer holds something unsent: a pencil says it once the session is not the open
    /// one.
    draft: bool,
    /// What its state mark means, in words.
    said: SharedString,
    /// The words of the mark shown, kept while it folds away.
    words: SharedString,
    /// What it waits for, for the second line, and the last words it said, which stay drawn
    /// while the line folds away.
    waits: SharedString,
    waits_shown: SharedString,
    /// What a led session runs on, for the second line, and the last words it said, which stay
    /// drawn while the line folds away; empty for a session no agent leads.
    runs: SharedString,
    runs_shown: SharedString,
    active_at: u64,
    ago: SharedString,
    selected: bool,
    /// The project it belongs to, said with how long ago in the "Ended" group; a row with none is a
    /// live one, which says its place on a second line.
    scope: Option<SharedString>,
    /// The project it works in.
    project: SharedString,
    /// Whether it waits for someone else: it says who on its second line.
    blocked: bool,
    /// Where it works: `main`, or a workspace.
    place: Place,
    /// Its place's pull request, when the window has read it, and the last one it showed, which
    /// stays drawn while it fades out.
    pull: Option<PullRequest>,
    pull_shown: Option<PullRequest>,
    /// What its menu offers: End session while it lives, Resume when it ended and can.
    actions: Actions,
    /// The agent that started it, while it is not detached: its menu offers "Detach from …".
    detach: Option<SharedString>,
    /// Where its session may run, and whether it waits at its usage limit, as its menu offers them.
    places: Vec<Room>,
    waits_at_limit: bool,
    /// The user keeps it open: a pin follows its title, and its menu's switch is on.
    pinned: bool,
    menu: Option<(Entity<Menu>, Subscription)>,
    /// The state of the session itself, which the mark shows.
    own: Option<AgentState>,
    /// It runs on another machine: its second line says which and its state as last known, and
    /// opening it shows that machine.
    elsewhere: Option<crate::model::Elsewhere>,
    /// The machine it runs on, when it is another one, as the sidebar marks it.
    home: Option<Home>,
    /// The machine it runs on, when it is not this one: its second line says it.
    tag: Option<SharedString>,
    /// What it is about, as the daemon derives it, and whether the user named it (their title
    /// keeps the first line, the key goes to the second).
    subject: Option<crate::model::Subject>,
    renamed: bool,
    /// The last key its chip said, which stays drawn while the chip fades out.
    key_shown: SharedString,
    /// What it says of the sessions it leads, while it leads one (`flottille_core::leads`), and
    /// the last it said, which stays drawn while it folds away.
    summary: Option<Vec<LedPart>>,
    summary_shown: Vec<LedPart>,
    shell: WeakEntity<Shell>,
}

/// How far the ink of a session whose machine is off fades.
pub(crate) const GREYED: f32 = 0.45;

/// What a session's row offers under the pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Actions {
    #[default]
    None,
    End,
    Resume,
}

impl SessionRow {
    pub fn new(id: String, shell: WeakEntity<Shell>, cx: &mut Context<Self>) -> Self {
        Self {
            id,
            renders: 0,
            title: SharedString::default(),
            mark: Mark::new(cx),
            commands: 0,
            browsers: 0,
            browsers_shown: 0,
            unread: None,
            draft: false,
            said: SharedString::default(),
            words: SharedString::default(),
            waits: SharedString::default(),
            waits_shown: SharedString::default(),
            runs: SharedString::default(),
            runs_shown: SharedString::default(),
            active_at: 0,
            ago: SharedString::default(),
            selected: false,
            scope: None,
            project: SharedString::default(),
            blocked: false,
            place: None,
            pull: None,
            pull_shown: None,
            actions: Actions::None,
            detach: None,
            places: Vec::new(),
            waits_at_limit: false,
            pinned: false,
            menu: None,
            own: None,
            elsewhere: None,
            home: None,
            tag: None,
            subject: None,
            renamed: false,
            key_shown: SharedString::default(),
            summary: None,
            summary_shown: Vec::new(),
            shell,
        }
    }

    /// What it says of the sessions it leads; `None` while it leads none.
    pub fn summary(&self) -> Option<&[LedPart]> {
        self.summary.as_deref()
    }

    pub fn set_summary(&mut self, summary: Option<Vec<LedPart>>, cx: &mut Context<Self>) {
        if self.summary != summary {
            if let Some(parts) = &summary {
                self.summary_shown = parts.clone();
            }
            self.summary = summary;
            cx.notify();
        }
    }

    /// Whether the row says this subject already, named or not by the user.
    pub fn holds_subject(&self, subject: Option<&crate::model::Subject>, renamed: bool) -> bool {
        self.subject.as_ref() == subject && self.renamed == renamed
    }

    pub fn set_subject(
        &mut self,
        subject: Option<&crate::model::Subject>,
        renamed: bool,
        cx: &mut Context<Self>,
    ) {
        if self.holds_subject(subject, renamed) {
            return;
        }
        self.subject = subject.cloned();
        self.renamed = renamed;
        if let Some(key) = self.key() {
            self.key_shown = key;
        }
        cx.notify();
    }

    /// What it is about, as the row last read it.
    pub fn subject(&self) -> Option<&crate::model::Subject> {
        self.subject.as_ref()
    }

    /// The key of what it is about: `SHOP-60`, `#12`; none for a free session.
    fn key(&self) -> Option<SharedString> {
        // A pilot that leads keeps its own title: its second line sums up what it leads.
        let subject = self.subject.as_ref().filter(|_| self.summary.is_none())?;
        subject
            .key
            .clone()
            .filter(|_| subject.kind != "free")
            .map(SharedString::from)
    }

    /// The words of its first line: what it is about, unless the user named it.
    pub fn first_line(&self) -> SharedString {
        crate::model::first_line(
            self.subject.as_ref(),
            self.renamed,
            self.summary.is_some(),
            &self.title,
        )
        .into()
    }

    /// The key's mono word on the second line, fading in as it comes and out as it goes over
    /// `PANEL`. A key never goes on the first line: it would push the title.
    fn key_chip(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let t = fade(
            ElementId::Name(format!("session-key-beside-fade-{}", self.id).into()),
            self.key().is_some(),
            PANEL,
            window,
            cx,
        );
        if t <= 0.0 || self.key_shown.is_empty() {
            return None;
        }
        // The second line is 16 px high, a tag is taller: the key is a mono word, which fades to
        // a new one as the kit's `changing` fades words and says itself whole when cut.
        let id = session_key_beside_id(&self.id);
        let opacity = changed(&id, &self.key_shown, window, cx);
        let key = tipped_when_cut(
            div()
                .id(id)
                .reads(self.key_shown.clone())
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .mono_small()
                .opacity(opacity)
                .child(self.key_shown.clone()),
            self.key_shown.clone(),
            window,
            cx,
        );
        Some(
            div()
                .flex_none()
                .min_w_0()
                .overflow_hidden()
                .max_w(px(KEY_WIDTH * t))
                // The gap after it comes and goes with it.
                .mr(-space::SM * (1.0 - t))
                .opacity(t)
                .child(key)
                .into_any_element(),
        )
    }

    /// The machine it runs on, when it is not this one.
    pub fn tag(&self) -> Option<&str> {
        self.tag.as_deref()
    }

    pub fn set_tag(&mut self, tag: Option<&str>, cx: &mut Context<Self>) {
        if self.tag.as_deref() != tag {
            self.tag = tag.map(|tag| SharedString::from(tag.to_owned()));
            cx.notify();
        }
    }

    /// Its machine is off: the row is greyed, and does not open.
    pub fn offline(&self) -> bool {
        self.elsewhere.as_ref().is_some_and(|there| there.offline)
    }

    /// The machine it runs on and its state, for a session on another machine.
    pub fn elsewhere(&self) -> Option<&crate::model::Elsewhere> {
        self.elsewhere.as_ref()
    }

    pub fn set_elsewhere(
        &mut self,
        elsewhere: Option<&crate::model::Elsewhere>,
        cx: &mut Context<Self>,
    ) {
        if self.elsewhere.as_ref() != elsewhere {
            self.elsewhere = elsewhere.cloned();
            cx.notify();
        }
    }

    /// The machine it runs on, when it is another one, as the sidebar marks it.
    pub fn set_home(&mut self, home: Option<&Home>, cx: &mut Context<Self>) {
        if self.home.as_ref() != home {
            self.home = home.cloned();
            cx.notify();
        }
    }

    /// What its meta says of its project (the "Ended" group).
    pub fn scope(&self) -> Option<&str> {
        self.scope.as_deref()
    }

    pub fn is_blocked(&self) -> bool {
        self.blocked
    }

    pub fn set_blocked(&mut self, blocked: bool, cx: &mut Context<Self>) {
        if self.blocked != blocked {
            self.blocked = blocked;
            cx.notify();
        }
    }

    /// Says its project in its meta (the "Ended" group), or stops.
    pub fn set_scope(&mut self, scope: Option<&str>, cx: &mut Context<Self>) {
        if self.scope.as_deref() != scope {
            self.scope = scope.map(|scope| SharedString::from(scope.to_owned()));
            cx.notify();
        }
    }

    pub fn project(&self) -> &str {
        &self.project
    }

    pub fn set_project(&mut self, project: &str, cx: &mut Context<Self>) {
        if self.project.as_ref() != project {
            self.project = project.to_owned().into();
            cx.notify();
        }
    }

    /// How tall its row is.
    fn tall(&self) -> Pixels {
        match self.says_more() {
            true => design::list::TWO_LINES,
            false => design::list::LINE,
        }
    }

    /// Whether it has something to say under its title: where it works when that is not the
    /// project's own folder, what it waits for, whom or what it leads, its pull request, a browser,
    /// the machine it runs on. Else the row is its title alone.
    fn says_more(&self) -> bool {
        let elsewhere = self.elsewhere.as_ref().is_some_and(|there| !there.listed);
        self.blocked_line()
            || self.scope.is_none()
                && (self.place.is_some()
                    || self.key().is_some()
                    || !self.waits.is_empty()
                    || !self.runs.is_empty()
                    || self.summary.is_some()
                    || self.pull.is_some()
                    || self.browsers > 0
                    || self.tag.is_some()
                    || elsewhere)
    }

    /// The place it works in, `None` for the project folder.
    pub fn place(&self) -> &Place {
        &self.place
    }

    pub fn set_place(&mut self, place: &Place, cx: &mut Context<Self>) {
        if &self.place != place {
            self.place = place.clone();
            cx.notify();
        }
    }

    /// The pull request of its place, which the second line shows when there is room.
    pub fn pull(&self) -> Option<&PullRequest> {
        self.pull.as_ref()
    }

    pub fn set_pull(&mut self, pull: Option<&PullRequest>, cx: &mut Context<Self>) {
        if self.pull.as_ref() != pull {
            self.pull = pull.cloned();
            if self.pull.is_some() {
                self.pull_shown = self.pull.clone();
            }
            cx.notify();
        }
    }

    /// What the row's menu offers: End session for a session that lives, and "Detach from …"
    /// while an agent that started it (`detach`) still has it; Resume for an ended one whose
    /// agent can resume; nothing else. A session that lives may go on on each of its `places`, at
    /// once when it `waits` at its usage limit.
    pub fn set_actions(
        &mut self,
        ended: bool,
        resumable: bool,
        detach: Option<&str>,
        (places, waits): (&[Room], bool),
        cx: &mut Context<Self>,
    ) {
        let actions = match (ended, resumable) {
            (false, _) => Actions::End,
            (true, true) => Actions::Resume,
            (true, false) => Actions::None,
        };
        let detach = detach.filter(|_| actions == Actions::End);
        let places = if actions == Actions::End { places } else { &[] };
        let same = self.actions == actions && self.detach.as_deref() == detach;
        // One that is open keeps the places it opened with.
        let open = self
            .menu
            .as_ref()
            .is_some_and(|(menu, _)| menu.read(cx).is_open());
        if same && (open || (&self.places[..], self.waits_at_limit) == (places, waits)) {
            return;
        }
        (self.places, self.waits_at_limit) = (places.to_vec(), waits);
        self.actions = actions;
        self.detach = detach.map(|by| SharedString::from(by.to_owned()));
        let detach = self.detach.clone();
        let places = self.places.clone();
        let pinned = self.pinned;
        // A session another machine lists is renamed there, never from its light row.
        let renamed = self.elsewhere.is_none();
        self.menu = match actions {
            Actions::None => None,
            offered => {
                let (shell, id) = (self.shell.clone(), self.id.clone());
                let menu = cx.new(|cx| {
                    let mut menu = Menu::new(session_menu_id(&id), "Session actions", cx).context();
                    if renamed {
                        let (shell, id) = (shell.clone(), id.clone());
                        menu = menu.entry(
                            session_rename_id(&id),
                            crate::rename::RENAME_LABEL,
                            None,
                            move |window, cx| {
                                let id = id.clone();
                                shell
                                    .update(cx, |shell, cx| shell.rename_of(&id, window, cx))
                                    .ok();
                            },
                        );
                    }
                    // Any machine's session: the pin is sent to its own machine.
                    {
                        let (shell, id) = (shell.clone(), id.clone());
                        menu = menu.switch(
                            session_pin_id(&id),
                            crate::session::PIN_ENTRY,
                            None,
                            pinned,
                            move |window, cx| {
                                let id = id.clone();
                                shell
                                    .update(cx, |shell, cx| shell.pin_of(&id, window, cx))
                                    .ok();
                            },
                        );
                    }
                    {
                        let (shell, row) = (shell.clone(), id.clone());
                        let prefix = format!("session-{id}");
                        let goes = move |place: &Room, cx: &mut App| {
                            shell
                                .update(cx, |shell, cx| shell.go_on_of(&row, place, cx))
                                .ok();
                        };
                        menu = crate::limit_bar::place_entries(menu, &prefix, &places, waits, goes);
                    }
                    if let Some(by) = detach {
                        let (shell, id) = (shell.clone(), id.clone());
                        menu = menu
                            .entry(
                                session_detach_id(&id),
                                crate::session::DETACH,
                                None,
                                move |_, cx| {
                                    let id = id.clone();
                                    shell.update(cx, |shell, cx| shell.detach_of(&id, cx)).ok();
                                },
                            )
                            .detail(by.to_string());
                    }
                    match offered {
                        Actions::End => menu.entry(
                            session_end_id(&id),
                            "End session…",
                            Some(glyphs::STOP),
                            move |_, cx| {
                                let id = id.clone();
                                shell.update(cx, |shell, cx| shell.ask_end_of(&id, cx)).ok();
                            },
                        ),
                        _ => menu.entry(
                            session_resume_id(&id),
                            "Resume",
                            Some(Icon::Play),
                            move |_, cx| {
                                let id = id.clone();
                                shell.update(cx, |shell, cx| shell.resume_of(&id, cx)).ok();
                            },
                        ),
                    }
                });
                // The row keeps the menu in sight while it is open: it draws again as it changes.
                let watch = cx.observe(&menu, |_, _, cx| cx.notify());
                Some((menu, watch))
            }
        };
        cx.notify();
    }

    /// Whether the user keeps it open.
    pub fn pinned(&self) -> bool {
        self.pinned
    }

    /// The user pinned it or unpinned it: its pin unfolds or folds away, and its menu's switch,
    /// open or not, slides there.
    pub fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        if self.pinned == pinned {
            return;
        }
        self.pinned = pinned;
        if let Some((menu, _)) = &self.menu {
            let id = session_pin_id(&self.id);
            menu.update(cx, |menu, cx| menu.set_switch(&id, pinned, cx));
        }
        cx.notify();
    }

    pub fn mark(&self) -> Option<AgentState> {
        self.mark.shown
    }

    /// How many commands its agents run now.
    pub fn commands(&self) -> usize {
        self.commands
    }

    pub fn set_commands(&mut self, commands: usize, cx: &mut Context<Self>) {
        if self.commands != commands {
            self.commands = commands;
            cx.notify();
        }
    }

    /// How many browsers its agents drive are open.
    pub fn browsers(&self) -> usize {
        self.browsers
    }

    pub fn set_browsers(&mut self, browsers: usize, cx: &mut Context<Self>) {
        if self.browsers != browsers {
            self.browsers = browsers;
            if browsers > 0 {
                self.browsers_shown = browsers;
            }
            cx.notify();
        }
    }

    /// What is new in the session since it was last opened, in words.
    pub fn unread(&self) -> Option<&str> {
        self.unread.as_deref()
    }

    pub fn set_unread(&mut self, unread: Option<&str>, cx: &mut Context<Self>) {
        if self.unread() != unread {
            self.unread = unread.map(|said| SharedString::from(said.to_owned()));
            cx.notify();
        }
    }

    /// Whether its composer holds a draft, in the session being open or not.
    pub fn draft(&self) -> bool {
        self.draft
    }

    pub fn set_draft(&mut self, draft: bool, cx: &mut Context<Self>) {
        if self.draft != draft {
            self.draft = draft;
            cx.notify();
        }
    }

    /// What its state mark means, in words.
    pub fn said(&self) -> &str {
        &self.said
    }

    pub fn set_said(&mut self, said: &str, cx: &mut Context<Self>) {
        if self.said() != said {
            self.said = SharedString::from(said.to_owned());
            cx.notify();
        }
    }

    /// What it waits for, in a few words: empty unless it waits.
    pub fn waits(&self) -> &str {
        &self.waits
    }

    pub fn set_waits(&mut self, waits: &str, cx: &mut Context<Self>) {
        if self.waits() != waits {
            self.waits = SharedString::from(waits.to_owned());
            if !waits.is_empty() {
                self.waits_shown = self.waits.clone();
            }
            cx.notify();
        }
    }

    /// What it runs on, the model and the effort by name: empty unless an agent leads it.
    pub fn runs(&self) -> &str {
        &self.runs
    }

    pub fn set_runs(&mut self, runs: &str, cx: &mut Context<Self>) {
        if self.runs() != runs {
            self.runs = SharedString::from(runs.to_owned());
            if !runs.is_empty() {
                self.runs_shown = self.runs.clone();
            }
            cx.notify();
        }
    }

    /// The one mark the row ends with: its state, else the unread dot, else the time ago.
    pub fn trailing(&self) -> Trailing {
        match (self.mark.shown, &self.unread) {
            (Some(state), _) => Trailing::State(state),
            (None, Some(_)) => Trailing::Unread,
            (None, None) => Trailing::Ago,
        }
    }

    /// The session's root agent.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The menu its row opens with a right click: what a test reads of it.
    pub fn menu(&self) -> Option<&Entity<Menu>> {
        self.menu.as_ref().map(|(menu, _)| menu)
    }

    pub fn renders(&self) -> usize {
        self.renders
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// The model the row's mark reads; the session page's pill reads it too.
    pub fn status(&self) -> Entity<Status> {
        self.mark.status.clone()
    }

    /// Whether it shows this already.
    pub fn holds(&self, title: &str, mark: Option<AgentState>, active_at: u64) -> bool {
        self.title.as_ref() == title && self.own == mark && self.active_at == active_at
    }

    pub fn set(
        &mut self,
        title: &str,
        mark: Option<AgentState>,
        active_at: u64,
        now: u64,
        cx: &mut Context<Self>,
    ) {
        self.own = mark;
        let mut changed = self.mark.set(self.own, cx);
        if self.title.as_ref() != title {
            self.title = SharedString::from(title.to_owned());
            changed = true;
        }
        // Time passing alone is the clock's to show (`tick`): a read of the daemon that changed
        // nothing of this session draws nothing.
        if self.active_at != active_at || self.ago.is_empty() {
            self.active_at = active_at;
            changed |= self.set_ago(now);
        }
        if changed {
            cx.notify();
        }
    }

    /// Whether the time ago it shows is no longer the right one.
    pub fn ago_changes(&self, now: u64) -> bool {
        self.mark.shown.is_none() && self.ago.as_ref() != ago(now, self.active_at)
    }

    /// The time ago moves on by itself: drawn again only when its text changes.
    pub fn tick(&mut self, now: u64, cx: &mut Context<Self>) {
        if self.mark.shown.is_none() && self.set_ago(now) {
            cx.notify();
        }
    }

    fn set_ago(&mut self, now: u64) -> bool {
        let ago = ago(now, self.active_at);
        let changed = self.ago.as_ref() != ago;
        if changed {
            self.ago = ago.into();
        }
        changed && self.mark.shown.is_none()
    }

    pub fn is_selected(&self) -> bool {
        self.selected
    }

    pub fn set_selected(&mut self, selected: bool, cx: &mut Context<Self>) {
        if self.selected != selected {
            self.selected = selected;
            cx.notify();
        }
    }
}

impl Render for SessionRow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        let shell = self.shell.clone();
        let id = self.id.clone();
        let elsewhere = self.elsewhere.clone();
        let mut row = TreeLevel::Session
            .row(session_id(&self.id), self.first_line())
            // Nothing in hand: its words have nothing to say.
            .faint(self.first_line() == crate::model::FREE)
            .selected(self.selected)
            .on_click(move |_, window, cx| {
                let session = id.clone();
                let elsewhere = elsewhere.clone();
                shell
                    .update(cx, |shell, cx| match elsewhere {
                        // This machine's, listed while another is in front: this one comes back.
                        Some(there) if there.here => shell.open_here(there.agent, window, cx),
                        // Another machine's, on or off: its page is that machine's, on that
                        // session, shown from its ghost at once.
                        Some(there) => shell.open_elsewhere(there.machine, there.agent, window, cx),
                        None => shell.open(Selection::Session(session), window, cx),
                    })
                    .ok();
            })
            .when_some(self.menu.as_ref(), |row, (menu, _)| row.menu(menu.clone()));
        let when = match &self.scope {
            Some(scope) => SharedString::from(format!("{scope} · {}", self.ago)),
            None => self.ago.clone(),
        };
        let id = session_commands_id(&self.id);
        let trailing_now = self.trailing();
        // The mark keeps the last words it said while it folds away.
        let words = match trailing_now {
            Trailing::State(_) => Some(self.said.clone()),
            Trailing::Unread => self.unread.clone(),
            Trailing::Ago => None,
        };
        if let Some(words) = words.filter(|words| !words.is_empty()) {
            self.words = words;
        }
        let unread = presence(
            ElementId::Name(format!("session-unread-fade-{}", self.id).into()),
            trailing_now == Trailing::Unread,
            div()
                .id(session_unread_id(&self.id))
                .flex()
                .items_center()
                .justify_center()
                .w(px(14.))
                .h(px(MARK))
                .child(unread_dot(px(6.), cx))
                .test_support(),
        );
        let draft = presence(
            ElementId::Name(format!("session-draft-fade-{}", self.id).into()),
            self.draft && !self.selected,
            self.draft_mark(window, cx).into_any_element(),
        );
        // One mark: the state, the dot or the time take each other's place, one folding away as
        // the other comes. The state and the dot share the tooltip that says what they mean.
        let mark = gpui_design_system::tipped(
            div()
                .id(session_mark_id(&self.id))
                .flex()
                .items_center()
                .h(px(MARK))
                .noted(self.words.clone())
                // The state is its icon's to say; the dot has no other word than these.
                .when(trailing_now == Trailing::Unread, |d| {
                    d.reads(self.words.clone())
                })
                .child(self.mark.icon(&self.id))
                .child(unread),
            self.words.clone(),
            MARK,
            window,
            cx,
        )
        .into_any_element();
        // Where it works is said by the time, as nothing else of a row at rest does.
        let place = SharedString::from(format!("{} · {}", self.project, place_name(&self.place)));
        let when = div()
            .id(session_when_id(&self.id))
            .flex()
            .items_center()
            .h(px(MARK))
            .child(meta(when, cx));
        let when = tipped(when, place, MARK, window, cx);
        let last = div()
            .flex()
            .items_center()
            .child(draft)
            .child(mark)
            .child(presence(
                ElementId::Name(format!("meta-{}", self.id).into()),
                trailing_now == Trailing::Ago,
                when,
            ))
            .into_any_element();
        // Its second line fades out where it is, then its row takes the height of its title.
        let told = fade(
            ElementId::Name(format!("session-line-fade-{}", self.id).into()),
            self.says_more(),
            PANEL,
            window,
            cx,
        );
        if self.says_more() || told > 0. {
            let line = self.second_line(window, cx);
            row = row.second(div().min_w_0().opacity(told).child(line));
        }
        // A session whose machine is off fades its ink, and takes it back when the machine is.
        let greyed = fade(
            ElementId::Name(format!("session-greyed-fade-{}", self.id).into()),
            self.offline(),
            PANEL,
            window,
            cx,
        );
        let pin = self.pin(window, cx);
        let row = row.trailing(div().flex().items_center().children(pin).child(trailing(
            id,
            self.commands,
            last,
            cx,
        )));
        // Its second line comes and goes with what it says: the rows under it follow.
        let grows = ElementId::Name(format!("session-grows-{}", self.id).into());
        div()
            .relative()
            .opacity(1.0 - GREYED * greyed)
            .child(growing(grows, row))
    }
}

/// The heading of a section of the list: its name, how many it holds and a chevron, a click on which
/// folds it (nothing to fold while it holds none), then what it offers (its "+").
#[expect(clippy::too_many_arguments)]
fn section_heading(
    id: &'static str,
    label: &'static str,
    held: usize,
    (open, restored): (bool, usize),
    toggles: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    actions: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::AnyElement {
    let p = palette(cx);
    let part = |part: &str| ElementId::Name(format!("{id}-{part}").into());
    let turned = turning(part(&format!("chevron-{restored}")), open, window, cx);
    let foldable = fade(part("foldable"), held > 0, PANEL, window, cx);
    // Beside its name and before the chevron: a block that unfolds would take no width there.
    let said = match held {
        0 => SharedString::default(),
        held => SharedString::from(held.to_string()),
    };
    let counted = changed(&part("count"), &said, window, cx);
    let count = div()
        .id(part("count"))
        .flex_none()
        .opacity(counted)
        .child(said)
        .test_support();
    let fold = div()
        .id(heading_fold_id(id))
        .flex_1()
        .min_w_0()
        .h(design::list::FOLD)
        // Where the words of its lines start.
        .pl(space::SM)
        .rounded(radius::SMALL)
        .flex()
        .items_center()
        .gap(design::step::TIGHT)
        .text_detail()
        .font_weight(gpui_kit::FontWeight::MEDIUM);
    let fold = match held {
        0 => fold.reads(label),
        _ => fold
            .aria_label(label)
            .aria_expanded(open)
            .cursor_pointer()
            .presses(toggles),
    };
    let fold = hoverable(fold, move |fold, hover| {
        let ink = mix(p.faint, p.text, hover * foldable);
        fold.text_color(ink).child(label).child(count).child(
            gpui_design_system::icon(Icon::Chevron)
                .size(px(14.))
                .flex_none()
                .text_color(ink)
                .opacity(foldable)
                .with_transformation(Transformation::rotate(radians(-FRAC_PI_2 * turned))),
        )
    });
    div()
        .id(id)
        .flex_none()
        .mt(design::step::WIDE)
        .h(design::list::HEADING)
        .flex()
        .items_center()
        .gap(design::step::TIGHT)
        .child(fold)
        .child(div().flex_none().child(actions))
        .test_support()
        .into_any_element()
}

/// The most room the words after a pinned session's title take.
const PIN_ROOM: f32 = 120.;

impl SessionRow {
    /// "Kept open" after a pinned session's title: it unfolds and fades in as the session is pinned,
    /// folds away and fades out as it is unpinned, over `PANEL`, its gap with it, the title
    /// sliding as it does.
    fn pin(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let t = fade(
            ElementId::Name(format!("session-pinned-fade-{}", self.id).into()),
            self.pinned,
            PANEL,
            window,
            cx,
        );
        if t <= 0.0 {
            return None;
        }
        let p = palette(cx);
        Some(
            div()
                .id(session_pinned_id(&self.id))
                .flex_none()
                .overflow_hidden()
                .max_w(px(PIN_ROOM * t))
                .mr(space::SM * t)
                .opacity(t)
                .reads(crate::session::PINNED)
                .whitespace_nowrap()
                .text_small()
                .text_color(p.faint)
                .child(say!("tree.kept_open"))
                .test_support()
                .into_any_element(),
        )
    }
}

/// The words the mark of a draft says.
const DRAFT_SAID: &str = "Draft not sent";

impl SessionRow {
    /// The mark of an unsent draft, beside the row's own mark: its ink warms on the pointer.
    fn draft_mark(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let mark = hoverable(
            div()
                .id(ElementId::Name(format!("draft-ink-{}", self.id).into()))
                .flex()
                .items_center()
                .justify_center()
                .w(px(14.))
                .h(px(MARK)),
            move |element, t| {
                element.child(
                    gpui_design_system::icon(glyphs::MESSAGE)
                        .size(px(12.))
                        .text_color(mix(p.mute, p.text, t)),
                )
            },
        );
        gpui_design_system::tipped(
            div()
                .id(session_draft_id(&self.id))
                .flex_none()
                .h(px(MARK))
                .reads(DRAFT_SAID)
                .child(mark),
            DRAFT_SAID,
            MARK,
            window,
            cx,
        )
    }
}

/// How wide what a session waits for may unfold on its row, more than the sidebar holds: the
/// row cuts it.
const WAITS_WIDTH: f32 = 400.;
/// How wide the key may unfold on the second line.
const KEY_WIDTH: f32 = 160.;
/// The height of a session's second line.
const LINE: f32 = design::line_of(TextStep::Small);

/// The element id of what a pilot says of the sessions it leads, on its second line after the
/// place: labelled `4 child sessions · 1 needs you · 1 red check`.
pub fn session_summary_id(id: &str) -> ElementId {
    ElementId::Name(format!("session-summary-{id}").into())
}

/// The element id of one part of a pilot's summary, `leads`, `needs`, `red` or `blocked`, drawn
/// in the ink of what it says.
pub fn session_summary_part_id(id: &str, part: &str) -> ElementId {
    ElementId::Name(format!("session-summary-{part}-{id}").into())
}

impl SessionRow {
    /// Whether it says on its second line who it waits for: a blocked row, once the daemon has
    /// said who.
    fn blocked_line(&self) -> bool {
        self.blocked && !self.waits.is_empty()
    }

    /// The second line of a blocked row: `waits for Maya · review of
    /// #123` in the `away` ink, cut with an ellipsis inside the row and whole in a tooltip; its
    /// words fade as they change.
    fn blocked_line_of(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let p = palette(cx);
        let waits = self.waits.clone();
        let line = div()
            .id(session_line_id(&self.id))
            .flex()
            .items_center()
            .h(px(LINE))
            .overflow_hidden()
            .text_small()
            .text_color(p.away)
            .gap(space::SM)
            .children(self.key_chip(window, cx))
            .child(
                div()
                    .id(session_waits_id(&self.id))
                    .reads(waits.clone())
                    .min_w_0()
                    .h(px(LINE))
                    .child(changing(
                        ElementId::Name(format!("session-waits-words-{}", self.id).into()),
                        waits.clone(),
                        move |waits| {
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(waits)
                                .into_any_element()
                        },
                    ))
                    .test_support(),
            );
        tipped(line, waits, LINE, window, cx).into_any_element()
    }

    /// Under the title, faint: the place's icon and name, then, when there is room, its pull
    /// request and its checks' mark. The line is one line high and wraps: what does not fit goes
    /// under it, out of sight, and the name is cut with an ellipsis. The whole is in a tooltip.
    fn second_line(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        // The line is swapped for another when the row's machine tag comes (its pilot's machine
        // lists it after it was drawn), goes, or changes: the new one fades in, as the kit's
        // `changing` fades words.
        let kind = match (&self.elsewhere, &self.tag) {
            _ if self.blocked_line() => "blocked".to_owned(),
            (Some(there), _) if !there.listed => format!("machine {}", there.machine),
            (_, Some(tag)) => format!("tag {tag}"),
            _ => "place".to_owned(),
        };
        let swap = changed(
            &ElementId::Name(format!("session-line-swap-{}", self.id).into()),
            &SharedString::from(kind),
            window,
            cx,
        );
        let line = self.line_of(window, cx);
        div().min_w_0().opacity(swap).child(line).into_any_element()
    }

    /// The line itself, [`SessionRow::second_line`] without its fade.
    fn line_of(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        if self.blocked_line() {
            return self.blocked_line_of(window, cx);
        }
        let p = palette(cx);
        let (name, icon, said) = match &self.place {
            None => ("main".to_owned(), Icon::Folder, "Project folder"),
            Some(name) => (name.clone(), Icon::Branch, "Workspace"),
        };
        // It fades in when the pull request becomes known, and out when it is gone.
        let shown = fade(
            ElementId::Name(format!("session-pull-fade-{}", self.id).into()),
            self.pull.is_some(),
            ENTER,
            window,
            cx,
        );
        let pull = self
            .pull_shown
            .clone()
            .filter(|_| self.pull.is_some() || shown > 0.0);
        // What it waits for unfolds and fades in after the place, and folds away when it stops
        // or when a pilot's summary takes its place.
        let says_waits = !self.waits.is_empty() && self.summary.is_none();
        let waiting = fade(
            ElementId::Name(format!("session-waits-fade-{}", self.id).into()),
            says_waits,
            PANEL,
            window,
            cx,
        );
        let waits = Some(self.waits_shown.clone())
            .filter(|waits| !waits.is_empty() && (says_waits || waiting > 0.0));
        // What a pilot says of the sessions it leads takes that place: it unfolds and fades in
        // after the place, its words fading as they change, and folds away once it leads none.
        let summing = fade(
            ElementId::Name(format!("session-summary-fade-{}", self.id).into()),
            self.summary.is_some(),
            PANEL,
            window,
            cx,
        );
        let summary = Some(self.summary_shown.clone())
            .filter(|parts| !parts.is_empty() && (self.summary.is_some() || summing > 0.0));
        // What a led session runs on unfolds and fades in after the place too, its words fading
        // as they change.
        let running = fade(
            ElementId::Name(format!("session-runs-fade-{}", self.id).into()),
            // The key takes the model's place on this line: the model fades out as it fades in.
            !self.runs.is_empty() && self.key().is_none(),
            PANEL,
            window,
            cx,
        );
        let runs = Some(self.runs_shown.clone())
            .filter(|runs| !runs.is_empty() && (!self.runs.is_empty() || running > 0.0));
        // The session's own title stays in the tooltip when what it is about took its line.
        let own = (self.first_line() != self.title).then(|| self.title.to_string());
        // What a pilot waits for stays said in the tooltip once its summary takes the line.
        let waited = (!self.waits.is_empty()).then(|| self.waits.to_string());
        let tip = [
            own,
            Some(self.project.to_string()),
            Some(name.clone()),
            summary
                .as_ref()
                .map(|parts| flottille_core::leads::words(parts)),
            waited,
        ]
        .into_iter()
        .chain([runs.as_ref().map(|r| r.to_string())])
        .flatten()
        .chain(pull.as_ref().map(pull_said))
        .chain(browsers_said(self.browsers))
        .collect::<Vec<_>>()
        .join(" · ");
        if let Some(there) = self.elsewhere.clone().filter(|there| !there.listed) {
            return self.machine_line(there, window, cx);
        }
        if let Some(tag) = self.tag.clone() {
            return self.tag_line(tag, cx);
        }
        let place = div()
            .id(session_place_id(&self.id))
            .reads(SharedString::from(name.clone()))
            .flex()
            .items_center()
            .gap(space::XS)
            .max_w_full()
            .min_w_0()
            .h(px(LINE))
            .child(
                div()
                    .id(session_place_icon_id(&self.id))
                    .noted(said)
                    .flex_none()
                    .child(
                        gpui_design_system::icon(icon)
                            .size(px(11.))
                            .text_color(p.faint),
                    )
                    .test_support(),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(SharedString::from(name)),
            )
            .test_support();
        let line = div()
            .id(session_line_id(&self.id))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(space::SM)
            .h(px(LINE))
            .overflow_hidden()
            .text_small()
            .text_color(p.faint)
            .child(
                // One line that never wraps, so that a long wait is cut with an ellipsis instead
                // of going under the line, out of sight.
                div()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .min_w_0()
                    .max_w_full()
                    .h(px(LINE))
                    .children(self.key_chip(window, cx))
                    .child(
                        div()
                            .id(session_project_id(&self.id))
                            .reads(self.project.clone())
                            .flex_none()
                            .child(self.project.clone())
                            .test_support(),
                    )
                    .child(place)
                    .children(self.browser_mark(window, cx))
                    .children(waits.map(|waits| {
                        div()
                            .id(session_waits_id(&self.id))
                            .reads(waits.clone())
                            .flex()
                            .items_center()
                            .gap(space::SM)
                            .min_w_0()
                            .h(px(LINE))
                            .overflow_hidden()
                            .max_w(px(WAITS_WIDTH * waiting))
                            .opacity(waiting)
                            .child(div().flex_none().child("·"))
                            .child(changing(
                                ElementId::Name(format!("session-waits-words-{}", self.id).into()),
                                waits.clone(),
                                move |waits| {
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(waits)
                                        .into_any_element()
                                },
                            ))
                            .test_support()
                    }))
                    .children(summary.map(|parts| self.summary_line(parts, summing, &p)))
                    .children(runs.filter(|_| running > 0.0).map(|runs| {
                        div()
                            .id(session_runs_id(&self.id))
                            .reads(runs.clone())
                            .flex()
                            .items_center()
                            .gap(space::SM)
                            .min_w_0()
                            .h(px(LINE))
                            .overflow_hidden()
                            .max_w(px(WAITS_WIDTH * running))
                            .opacity(running)
                            .child(div().flex_none().child("·"))
                            .child(changing(
                                ElementId::Name(format!("session-runs-words-{}", self.id).into()),
                                runs.clone(),
                                move |runs| {
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(runs)
                                        .into_any_element()
                                },
                            ))
                            .test_support()
                    })),
            )
            .children(pull.map(|pull| {
                let (mark, color) = pull_mark(&pull, &p);
                div()
                    .id(session_pull_id(&self.id))
                    .reads(SharedString::from(pull_said(&pull)))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(space::XS)
                    .h(px(LINE))
                    .opacity(shown)
                    .child(SharedString::from(format!("#{}", pull.number)))
                    .children(mark.map(|mark| {
                        gpui_design_system::icon(mark)
                            .size(px(11.))
                            .text_color(color)
                    }))
                    .test_support()
            }));
        tipped(line, SharedString::from(tip), LINE, window, cx).into_any_element()
    }

    /// The globe of the browsers its agents drive, after its place: it unfolds in width and fades
    /// in when one opens, and folds away when the last closes, so the row's height never changes;
    /// the count says itself when there are more than one.
    fn browser_mark(&self, window: &mut Window, cx: &mut App) -> Option<gpui_kit::AnyElement> {
        let p = palette(cx);
        let open = fade(
            ElementId::Name(format!("session-browsers-fade-{}", self.id).into()),
            self.browsers > 0,
            PANEL,
            window,
            cx,
        );
        // Folded away, it is not there: no gap of the line's for it on a row without a browser.
        if self.browsers == 0 && open <= 0.0 {
            return None;
        }
        let count = self.browsers_shown;
        // Said while one is open: a globe folding away says nothing more.
        let said = browsers_said(self.browsers).unwrap_or_default();
        let mark = div()
            .id(session_browsers_id(&self.id))
            .reads(SharedString::from(said))
            .flex()
            .flex_none()
            .items_center()
            .gap(space::XS)
            .h(px(LINE))
            .overflow_hidden()
            .max_w(px(BROWSERS_WIDTH * open))
            .opacity(open)
            .child(div().flex_none().child("·"))
            .child(
                gpui_design_system::icon(GLOBE)
                    .size(px(11.))
                    .text_color(p.faint),
            )
            .children((count > 1).then(|| SharedString::from(count.to_string())))
            .test_support()
            .into_any_element();
        Some(mark)
    }

    /// A pilot's summary on its second line, `shown` as far as it unfolded: each part in the ink
    /// of what it says, the whole fading as its words change.
    fn summary_line(
        &self,
        parts: Vec<LedPart>,
        shown: f32,
        p: &gpui_design_system::Palette,
    ) -> gpui_kit::AnyElement {
        let words = SharedString::from(flottille_core::leads::words(&parts));
        let id = self.id.clone();
        let p = *p;
        div()
            .id(session_summary_id(&self.id))
            .reads(words.clone())
            .flex()
            .items_center()
            .gap(space::SM)
            .min_w_0()
            .h(px(LINE))
            .overflow_hidden()
            .max_w(px(WAITS_WIDTH * shown))
            .opacity(shown)
            .child(div().flex_none().child("·"))
            .child(changing(
                ElementId::Name(format!("session-summary-words-{}", self.id).into()),
                words,
                move |_| {
                    let mut line = div()
                        .flex()
                        .items_center()
                        .gap(space::XS)
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap();
                    for (at, part) in parts.into_iter().enumerate() {
                        if at > 0 {
                            line = line.child(div().flex_none().child("·"));
                        }
                        let (name, ink) = match part.kind {
                            Kind::Leads => ("leads", p.faint),
                            Kind::NeedsYou => ("needs", AgentState::NeedsYou.colors(&p).0),
                            Kind::Red => ("red", p.fail),
                            Kind::Blocked => ("blocked", p.mute),
                        };
                        let words = SharedString::from(part.words);
                        line = line.child(
                            div()
                                .id(session_summary_part_id(&id, name))
                                .noted(words.clone())
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_color(ink)
                                .child(words)
                                .test_support(),
                        );
                    }
                    line.into_any_element()
                },
            ))
            .test_support()
            .into_any_element()
    }

    /// The mark of the machine a session runs on (the kit's `MachineMark`, at its small size): its
    /// icon in its colour with the badge of its state, saying its name and state in its tooltip; a
    /// plain mark of unknown state while the member list is not read. The element around it says
    /// the machine's look in words, as the member list signs it.
    fn machine_mark(&self, p: &gpui_design_system::Palette) -> gpui_kit::AnyElement {
        let look = self.elsewhere.as_ref().and_then(|there| there.look.clone());
        let presence = ElementId::Name(format!("session-machine-presence-{}", self.id).into());
        let mark = match &self.home {
            Some(home) => machine_mark(presence, home, MarkSize::Small, None),
            None => {
                let machine = self
                    .elsewhere
                    .as_ref()
                    .map(|there| there.machine.clone())
                    .or_else(|| self.tag.as_ref().map(|tag| tag.to_string()))
                    .unwrap_or_default();
                div()
                    .flex_none()
                    .pr(space::XS)
                    .child(
                        MachineMark::new(
                            presence,
                            glyphs::MACHINES,
                            p.faint,
                            gpui_design_system::MachineState::Unknown,
                            machine,
                        )
                        .size(MarkSize::Small),
                    )
                    .into_any_element()
            }
        };
        div()
            .id(ElementId::Name(
                format!("session-machine-icon-{}", self.id).into(),
            ))
            .noted(SharedString::from(look.unwrap_or_default()))
            .flex_none()
            .child(mark)
            .test_support()
            .into_any_element()
    }

    /// The second line of a session of another machine in the one list: the machine's mark alone,
    /// its name and state (since when it is off) in the mark's words.
    fn tag_line(&self, tag: SharedString, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let p = palette(cx);
        let said = SharedString::from(match &self.home {
            Some(home) => home.said(),
            None => tag.to_string(),
        });
        div()
            .id(session_machine_id(&self.id))
            .reads(said)
            .flex()
            .items_center()
            .h(px(LINE))
            .child(self.machine_mark(&p))
            .test_support()
            .into_any_element()
    }

    /// The second line of a session on another machine: the machine's mark, then the session's
    /// state as last known, whose words fade as they change.
    fn machine_line(
        &self,
        there: crate::model::Elsewhere,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = palette(cx);
        let said = SharedString::from(format!("{} · {}", there.machine, there.state));
        let line = div()
            .id(session_machine_id(&self.id))
            .reads(said.clone())
            .flex()
            .items_center()
            .gap(space::XS)
            .min_w_0()
            .h(px(LINE))
            .overflow_hidden()
            .text_small()
            .text_color(p.faint)
            .child(self.machine_mark(&p))
            .child(changing(
                ElementId::Name(format!("session-machine-state-{}", self.id).into()),
                SharedString::from(there.state.clone()),
                move |state| {
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(state)
                        .into_any_element()
                },
            ))
            .test_support();
        let tip = div()
            .id(ElementId::Name(
                format!("session-machine-tip-{}", self.id).into(),
            ))
            .h(px(LINE))
            .child(line);
        tipped(tip, said, LINE, window, cx).into_any_element()
    }
}

/// A pull request's number and the state of its checks, said: `#12, checks passing`.
fn pull_said(pull: &PullRequest) -> String {
    let checks = match pull.mark.as_deref() {
        Some("passing") => ", checks passing",
        Some("failing") => ", checks failing",
        Some("stopped") => ", checks stopped",
        Some(_) => ", checks pending",
        None => "",
    };
    format!("#{}{checks}", pull.number)
}

/// The mark of a pull request's checks, drawn by shape as well as by colour: a check, a cross, a
/// dot; none without checks.
fn pull_mark(
    pull: &PullRequest,
    p: &gpui_design_system::Palette,
) -> (Option<Icon>, gpui_kit::Hsla) {
    match pull.mark.as_deref() {
        Some("passing") => (Some(Icon::Check), p.ok),
        Some("failing") => (Some(glyphs::FAILED), p.fail),
        Some("stopped") => (Some(glyphs::RESTS), p.faint),
        Some(_) => (Some(glyphs::RUNS), p.run),
        None => (None, p.faint),
    }
}

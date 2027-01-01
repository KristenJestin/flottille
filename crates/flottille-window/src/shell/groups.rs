//! The groups of the list at the left: made, renamed, removed, their projects moved.

use crate::state::AgentState;
use std::collections::HashMap;
use std::time::Duration;

use gpui_design_system::{Toast, toast};
use gpui_kit::{App, Context, Entity, Window};

use super::Shell;
use crate::actions::Command;
use crate::arrange::{Arrangement, Change, Listed};
use crate::group_name::GroupName;
use crate::kept::Written;
use crate::sentences::{say, say_count};
use crate::tree::ProjectNode;
use crate::tree::{Arranged, ArrangedGroup};

impl Shell {
    /// The dialog that makes a group of projects.
    pub fn group_form(&self) -> &Entity<GroupName> {
        &self.group_form
    }

    /// Whether a group has this name already, the group `besides` left out.
    pub fn group_named(&self, name: &str, besides: Option<&str>) -> bool {
        self.arrangement.names(name, besides)
    }

    /// The projects' list as the user arranged it, for the projects the window holds.
    pub fn listing(&self) -> Listed {
        self.arrangement.listed(&self.project_names())
    }

    /// Whether the Projects header's menu offers Group by machine now (there is another machine).
    pub fn offers_grouping(&self, cx: &App) -> bool {
        self.sidebar.read(cx).offers_grouping()
    }

    /// "New group…" in the Projects header's menu: the dialog.
    pub fn new_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.group_form.update(cx, |form, cx| form.open(window, cx));
    }

    /// The names of the projects the window holds, in the order the daemon lists them.
    pub(crate) fn project_names(&self) -> Vec<String> {
        self.snapshot
            .projects
            .iter()
            .filter(|project| !self.is_hidden(&project.name))
            .map(|project| project.name.clone())
            .collect()
    }

    /// The same, each with where its folder is and how many repositories it holds.
    pub(crate) fn project_lines(&self) -> Vec<(String, String)> {
        let shown = self.snapshot.projects.iter();
        let shown = shown.filter(|project| !self.is_hidden(&project.name));
        shown
            .map(|project| {
                let count = project.repositories.len() as u64;
                let holds = say_count!("new_project.repositories_there", count);
                let folder = crate::project::home_relative(&project.folder);
                let line = match folder.is_empty() {
                    true => holds,
                    false => format!("{folder} · {holds}"),
                };
                (project.name.clone(), line)
            })
            .collect()
    }

    /// A group made, from the dialog: at the end of the groups, unfolded.
    pub fn add_group(&mut self, name: &str, cx: &mut Context<Self>) {
        self.arrange(Change::add_group(name), cx);
    }

    /// "Rename…" in a group's menu: the New group dialog, its field holding the name it has.
    pub fn ask_rename_group(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self
            .arrangement
            .groups
            .iter()
            .find(|group| group.id == id)
            .map(|group| group.name.clone())
        else {
            return;
        };
        self.group_form
            .update(cx, |form, cx| form.open_rename(id, &name, window, cx));
    }

    /// A group given another name, from the dialog.
    pub fn rename_group(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        let (id, name) = (id.to_owned(), name.trim().to_owned());
        self.arrange(Change::RenameGroup { id, name }, cx);
    }

    /// A group removed: its projects go back to the list, at the end, none removed. A toast says
    /// it, with the time to put it back.
    pub fn remove_group(&mut self, id: &str, _window: &mut Window, cx: &mut Context<Self>) {
        let groups = &self.arrangement.groups;
        let Some(index) = groups.iter().position(|group| group.id == id) else {
            return;
        };
        let group = groups[index].clone();
        self.arrange(Change::RemoveGroup(id.to_owned()), cx);
        let shell = cx.entity().downgrade();
        toast(
            Toast::success(say!("shell.group_removed", name = group.name)).undo(
                say!("common.undo"),
                move |_, cx| {
                    let group = group.clone();
                    shell
                        .update(cx, |shell, cx| {
                            shell.arrange(Change::PutBack { group, index }, cx)
                        })
                        .ok();
                },
            ),
            cx,
        );
    }

    /// A project row dragged to `index` among the rows of `group` (`None`: outside any group).
    pub fn project_moved(
        &mut self,
        project: &str,
        group: Option<&str>,
        index: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A project with no file is in no arrangement: it stays after the user's list.
        if project.starts_with(crate::tree::GONE) {
            return;
        }
        let change = Change::MoveProject {
            present: self.project_names(),
            key: project.to_owned(),
            group: group.map(str::to_owned),
            index,
        };
        self.arrange(change, cx);
    }

    /// A group's heading dragged to `index` among the groups.
    pub fn group_moved(
        &mut self,
        group: &str,
        index: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = group.to_owned();
        self.arrange(Change::MoveGroup { id, index }, cx);
    }

    /// A group's heading clicked: its rows fold away or unfold.
    pub fn group_opened(
        &mut self,
        group: &str,
        open: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = group.to_owned();
        self.arrange(Change::OpenGroup { id, open }, cx);
    }

    /// The rows of the projects as the user arranged them, from the nodes the tree holds.
    pub(super) fn arranged_rows(
        &self,
        present: &[String],
        nodes: &HashMap<String, Entity<ProjectNode>>,
        cx: &App,
    ) -> Arranged {
        let layout = self.arrangement.listed(present);
        let rows = |keys: &[String]| -> Vec<Entity<ProjectNode>> {
            keys.iter()
                .filter_map(|key| nodes.get(key).cloned())
                .collect()
        };
        Arranged {
            groups: layout
                .groups
                .iter()
                .map(|group| {
                    let rows = rows(&group.projects);
                    ArrangedGroup {
                        id: group.id.clone(),
                        name: group.name.clone(),
                        open: group.open,
                        mark: AgentState::strongest(
                            rows.iter().filter_map(|row| row.read(cx).mark()),
                        ),
                        rows,
                    }
                })
                .collect(),
            loose: rows(&layout.loose),
        }
    }

    /// The list draws the arrangement.
    pub(super) fn show_arrangement(&mut self, cx: &mut Context<Self>) {
        let present = self.project_names();
        let arranged = self.arranged_rows(&present, &self.projects, cx);
        if self.sidebar.read(cx).arranged() != &arranged {
            self.sidebar
                .update(cx, |sidebar, cx| sidebar.set_arranged(arranged, cx));
        }
    }

    /// The user changed the arrangement: the list draws it, and the daemon keeps it, under its
    /// own key, by applying the change to the arrangement it holds. This is the only place it is
    /// written.
    fn arrange(&mut self, change: Change, cx: &mut Context<Self>) {
        self.arrangement.apply(&change);
        self.arrangement_queue.push_back((change, false));
        self.show_arrangement(cx);
        self.keep_arrangement();
    }

    /// The oldest change not kept yet is asked of the daemon, unless one is asked already and not
    /// answered, or it could not take one lately: the changes are applied in the order the user
    /// made them, which one asked again after a lost connection would not be if the next were
    /// already on its way.
    pub(super) fn keep_arrangement(&mut self) {
        if !self.kept_read || self.arrangement_waiting {
            return;
        }
        let Some((change, sent)) = self.arrangement_queue.front_mut() else {
            return;
        };
        if *sent {
            return;
        }
        *sent = true;
        let change = change.clone();
        self.perform_here(Command::ArrangementChange { change });
    }

    /// What the daemon holds, with what the user did since and it has not kept yet.
    pub(super) fn arrangement_now(&self) -> Arrangement {
        let mut now = self.arrangement_kept.clone();
        for (change, _) in &self.arrangement_queue {
            now.apply(change);
        }
        now
    }

    /// The daemon answered the ask of a change: the arrangement it holds now is the base of what
    /// the list shows, so that what another window arranged shows here too. A change it could not
    /// take is asked again, later.
    pub(super) fn arrangement_answered(
        &mut self,
        change: Change,
        held: Option<Arrangement>,
        result: Written,
        cx: &mut Context<Self>,
    ) {
        if let Some(held) = held {
            self.arrangement_kept = held;
        }
        let at = self
            .arrangement_queue
            .iter()
            .position(|(asked, sent)| *sent && *asked == change);
        match (result, at) {
            (Written::Retry, Some(at)) => {
                self.arrangement_queue[at].1 = false;
                let wait = (crate::kept::DEBOUNCE * 2u32.pow(self.arrangement_failures.min(6)))
                    .min(Duration::from_secs(30));
                self.arrangement_failures += 1;
                self.arrangement_waiting = true;
                self.arrangement_retry = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    this.update(cx, |shell, _| {
                        shell.arrangement_waiting = false;
                        shell.keep_arrangement()
                    })
                    .ok();
                }));
            }
            // Kept, or refused for good, or gone: asking again would be answered the same.
            (Written::Retry, None) => {}
            (_, at) => {
                self.arrangement_failures = 0;
                if let Some(at) = at {
                    self.arrangement_queue.remove(at);
                }
                self.keep_arrangement();
            }
        }
        let now = self.arrangement_now();
        if now != self.arrangement {
            self.arrangement = now;
            self.show_arrangement(cx);
        }
    }

    /// The rows again from the snapshot held, as the projects are now to be shown.
    pub(super) fn rearrange(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snapshot = self.snapshot.clone();
        self.show(snapshot, window, cx);
    }
}

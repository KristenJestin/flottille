//! The rows of the list at the left: a project's sessions, their pull requests, the folders with
//! no project.

use std::collections::HashMap;

use gpui_kit::{App, AppContext as _, Context, Entity};

use super::Shell;
use super::hidden::GoneKey;
use super::top_bar::described;
use crate::actions::Details;
use crate::bots::BotSessions;
use crate::model::{Place, Snapshot};
use crate::session_link::PullRequest;
use crate::tree::{ProjectNode, SessionRow};

impl Shell {
    /// What a project page read of its workspaces' pull requests: their sessions' rows say the
    /// first of each on their second line. A workspace the page could not read keeps what it had.
    pub(super) fn read_pulls(
        &mut self,
        machine: Option<String>,
        details: &Details,
        cx: &mut Context<Self>,
    ) {
        for (name, pulls) in &details.pulls {
            let key = (machine.clone(), details.project.clone(), name.clone());
            match pulls.first() {
                Some(pull) => self.pulls.insert(key, pull.clone()),
                None => self.pulls.remove(&key),
            };
        }
        for session in &self.snapshot.sessions {
            let Some(row) = self.sessions.get(&session.id) else {
                continue;
            };
            let pull = self.pull_of(session, &session.place).cloned();
            if row.read(cx).pull() != pull.as_ref() {
                row.update(cx, |row, cx| row.set_pull(pull.as_ref(), cx));
            }
        }
    }

    /// The sessions the session `id` leads, here and on other machines: the rows of its tree
    /// take their titles, and those its tree does not hold have a row of their own (#1537).
    pub(super) fn led_lines_of(&self, id: &str) -> Vec<crate::leads::LedLine> {
        crate::leads::led_lines_of(&self.snapshot, id)
    }

    /// The pull request of a session: the daemon's, with what it is about, else the one of the
    /// place it works in, when a project page read it. A session of another machine's list says
    /// its own machine's.
    fn pull_of<'a>(
        &'a self,
        session: &'a crate::model::Session,
        place: &Place,
    ) -> Option<&'a PullRequest> {
        if let Some(pull) = session.subject.as_ref().and_then(|s| s.pull.as_ref()) {
            return Some(pull);
        }
        let workspace = place.as_ref()?;
        let machine = session
            .elsewhere
            .as_ref()
            .filter(|there| !there.here)
            .map(|there| there.machine.clone());
        self.pulls
            .get(&(machine, session.project.clone(), workspace.clone()))
    }

    /// The rows of `listed`, each the one the tree had or a new one, brought up to date and added to
    /// `rows`.
    pub(super) fn session_rows<'a>(
        &mut self,
        listed: impl Iterator<Item = &'a crate::model::Session>,
        homes: &[crate::model::Home],
        rows: &mut HashMap<String, Entity<SessionRow>>,
        now: u64,
        cx: &mut Context<Self>,
    ) -> Vec<Entity<SessionRow>> {
        let this = cx.entity().downgrade();
        let mut shown = Vec::new();
        for session in listed {
            let row = self.sessions.remove(&session.id).unwrap_or_else(|| {
                let this = this.clone();
                let id = session.id.clone();
                // A session opened before the tree showed it (one just started).
                let selected = self.highlighted(cx).as_deref() == Some(session.id.as_str());
                cx.new(|cx| {
                    let mut row = SessionRow::new(id, this, cx);
                    row.set_selected(selected, cx);
                    row
                })
            });
            // GPUI Fast takes any update of an entity for a change: touch only what changed.
            if !row
                .read(cx)
                .holds(&session.title, session.mark, session.active_at)
            {
                row.update(cx, |row, cx| {
                    row.set(&session.title, session.mark, session.active_at, now, cx)
                });
            }
            if row.read(cx).said() != session.mark_said {
                row.update(cx, |row, cx| row.set_said(&session.mark_said, cx));
            }
            if row.read(cx).waits() != session.waits {
                row.update(cx, |row, cx| row.set_waits(&session.waits, cx));
            }
            let blocked = session.blocked.is_some();
            if row.read(cx).is_blocked() != blocked {
                row.update(cx, |row, cx| row.set_blocked(blocked, cx));
            }
            if row.read(cx).commands() != session.commands {
                row.update(cx, |row, cx| row.set_commands(session.commands, cx));
            }
            if row.read(cx).browsers() != session.browsers {
                row.update(cx, |row, cx| row.set_browsers(session.browsers, cx));
            }
            let held = self.draft_held(&session.id, cx);
            if row.read(cx).draft() != held {
                row.update(cx, |row, cx| row.set_draft(held, cx));
            }
            if !row
                .read(cx)
                .holds_subject(session.subject.as_ref(), session.renamed)
            {
                row.update(cx, |row, cx| {
                    row.set_subject(session.subject.as_ref(), session.renamed, cx)
                });
            }
            // Ended, it sits among other projects' sessions: its row says whose it is, and the
            // machine of one of another machine (#1280).
            let scope = session.ended.then(|| {
                match session.elsewhere.as_ref().filter(|there| !there.here) {
                    Some(there) => format!("{} on {}", session.project, there.machine),
                    None => session.project.clone(),
                }
            });
            let pull = self.pull_of(session, &session.place).cloned();
            row.update(cx, |row, cx| {
                row.set_scope(scope.as_deref(), cx);
                row.set_project(&session.project, cx);
                row.set_place(&session.place, cx);
                row.set_pull(pull.as_ref(), cx);
                // A session of another machine, of its list or one an agent of this machine
                // started there, is closed from here through this machine's daemon (#1520).
                let there = session.elsewhere.as_ref();
                let closable = there.is_some_and(|there| !there.here);
                row.set_elsewhere(there, cx);
                row.set_tag(session.tag.as_deref(), cx);
                // Its machine's mark, when it is another machine's.
                let machine = there
                    .filter(|there| !there.here)
                    .map(|there| there.machine.as_str())
                    .or(session.tag.as_deref());
                let home =
                    machine.and_then(|machine| homes.iter().find(|home| home.machine == machine));
                row.set_home(home, cx);
                row.set_actions(
                    session.ended || (there.is_some() && !closable),
                    session.resumable && there.is_none(),
                    session.started_by.as_deref().filter(|_| there.is_none()),
                    (&session.places, session.quota.is_some()),
                    cx,
                );
                row.set_pinned(session.pinned, cx);
            });
            shown.push(row.clone());
            rows.insert(session.id.clone(), row);
        }
        shown
    }

    /// The rows of the sessions each bot launched, and their "Ended" group: lines of the bot's page,
    /// none of the list.
    pub(super) fn bots_sessions(
        &mut self,
        snapshot: &Snapshot,
        summaries: &HashMap<String, Vec<flottille_core::leads::Part>>,
        sessions: &mut HashMap<String, Entity<SessionRow>>,
        now: u64,
        cx: &mut Context<Self>,
    ) {
        self.bot_sessions
            .retain(|id, _| snapshot.bots.iter().any(|bot| &bot.id == id));
        let shell = cx.entity().downgrade();
        for bot in &snapshot.bots {
            let (live, ended) = snapshot.sessions_of_bot(&bot.id);
            let rows = self.session_rows(live.iter().copied(), &snapshot.homes, sessions, now, cx);
            described(&live, &rows, summaries, cx);
            let over = self.session_rows(ended.into_iter(), &snapshot.homes, sessions, now, cx);
            let list = self.bot_sessions.entry(bot.id.clone()).or_insert_with(|| {
                let (shell, id) = (shell.clone(), bot.id.clone());
                cx.new(|cx| BotSessions::new(shell, &id, cx))
            });
            if !list.read(cx).holds(&rows, &over, cx) {
                list.update(cx, |list, cx| list.set(rows, over, cx));
            }
        }
    }

    /// The rows of the user's own sessions of `project` in the list, in the order drawn.
    pub fn sessions_in(&self, project: &str, cx: &App) -> Vec<Entity<SessionRow>> {
        let own = self.sidebar.read(cx).own().read(cx);
        own.sessions()
            .filter(|row| row.read(cx).project() == project)
            .cloned()
            .collect()
    }

    /// The sessions the bot `id` launched, as its page lists them.
    pub fn sessions_of_bot(&self, id: &str) -> Option<&Entity<BotSessions>> {
        self.bot_sessions.get(id)
    }

    /// The rows of the projects whose settings file is gone, in the section of `machine` when the
    /// projects are shown by machine: this machine's alone, and never the row of another machine's
    /// project of the same name: that one is in `projects`.
    pub(super) fn unconfigured_nodes(
        &mut self,
        snapshot: &Snapshot,
        machine: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Vec<(GoneKey, Entity<ProjectNode>)> {
        let this = cx.entity().downgrade();
        let mut nodes = Vec::new();
        for gone in &snapshot.unconfigured {
            let key = (gone.name.clone(), machine.map(str::to_owned));
            let node = self.gone.remove(&key).unwrap_or_else(|| {
                let (this, (name, machine)) = (this.clone(), key.clone());
                cx.new(|cx| ProjectNode::gone(name, machine, this, cx))
            });
            // Beside the group of another machine's project of its name, the row says whose it is
            // (by machine, the sections do).
            let apart = (machine.is_none()
                && snapshot.projects.iter().any(|p| p.name == gone.name))
            .then_some(snapshot.this_machine.as_deref())
            .flatten();
            if !node.read(cx).says(&gone.name, apart, &[]) {
                node.update(cx, |node, cx| {
                    node.set_look(&gone.name, apart, Vec::new(), cx)
                });
            }
            nodes.push((key, node));
        }
        nodes
    }
}

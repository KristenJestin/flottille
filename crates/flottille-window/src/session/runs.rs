//! The runs of a session: a task started, its panel, its output followed, a command of a message.

use std::collections::{HashMap, HashSet};

use gpui_design_system::{Toast, toast};
use gpui_kit::{App, Context, WeakEntity, Window};

use super::markdown::MarkdownPiece;
use super::words::name_of;
use super::{SessionPage, THE_CONVERSATION};
use crate::actions::{Command, RunAct, RunAnswer, RunFrom};
use crate::conversation::{Ending, VaultAsk};
use crate::link::Connect;
use crate::runs::{self, CommandRow};
use crate::session_link::{self, Request, SessionLink, TreeAgent};

/// A launch of another machine than the page's, of an agent of its tree, whose requests to the
/// user the page holds as it holds its own tree's, while it is open (#1696): read on its machine,
/// answered there.
pub(super) struct Watch {
    /// Its machine (`None`: this one).
    pub(super) machine: Option<String>,
    /// The way to its machine, which the live view of its browsers reads through.
    pub(super) connect: Connect,
    /// Its id there, and its title.
    pub(super) agent: String,
    pub(super) title: String,
    pub(super) asks: crate::actions::Actions,
    pub(super) link: SessionLink,
    /// Its tree there, to place each request in its session's conversation.
    pub(super) tree: Vec<TreeAgent>,
    pub(super) requests: HashMap<u64, Request>,
    /// The requests for a vault entry its tree asked there, answered there (`docs/vault.md`).
    pub(super) vault_asks: Vec<VaultAsk>,
    /// The decisions answered from here, before its link reads them.
    pub(super) decisions: HashMap<u64, String>,
    /// A child of the tree, not a session it leads: the browsers it drives there are the page's,
    /// as a child's of this machine are (#1691).
    pub(super) child: bool,
    /// The browsers its tree drives there that are open.
    pub(super) browsers: Vec<crate::browsers::BrowserCard>,
    /// The agent of the page's tree that launched it: the runs of its tree are listed under it.
    caller: String,
    /// The runs of its tree there, as its link last read them: kept while its machine is off.
    pub(super) commands: Vec<CommandRow>,
}

impl SessionPage {
    /// The rail's Run a task: the task starts as the user's in the session's place, and its row
    /// unfolds into the Runs once the daemon lists it.
    pub fn run_task(
        &mut self,
        task: &crate::tasks::TaskInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity().downgrade();
        let name = task.name.clone();
        let run = move |params: serde_json::Map<String, serde_json::Value>, cx: &mut App| {
            this.update(cx, |this, cx| this.run_task_with(&name, params, cx))
                .ok();
        };
        if !crate::run_params::RunParams::ask(&self.shell, task, run, window, cx) {
            self.run_task_with(&task.name, serde_json::Map::new(), cx);
        }
    }

    /// Starts the task in the session's place, with the values of its parameters.
    pub fn run_task_with(
        &mut self,
        name: &str,
        params: serde_json::Map<String, serde_json::Value>,
        cx: &mut Context<Self>,
    ) {
        self.perform(
            Command::RunTask {
                project: self.opened.project.clone(),
                name: name.to_owned(),
                from: RunFrom::Session {
                    workspace: self.opened.place.clone(),
                },
                params,
            },
            cx,
        );
    }

    /// The watches of `machine`, whose numbers are that machine's.
    pub(super) fn watches_of<'a>(
        &'a self,
        machine: &Option<String>,
    ) -> impl Iterator<Item = &'a Watch> + use<'a> {
        let machine = machine.clone();
        self.watches.values().filter(move |w| w.machine == machine)
    }

    /// Opens a run's detail in its drawer, its output followed live.
    pub fn open_command(&mut self, run: &str, cx: &mut Context<Self>) {
        let via = self.via_of(run);
        self.watch_output(Some(run), via);
        let rows = self.commands(cx).read(cx).rows().to_vec();
        self.command_panel.update(cx, |panel, cx| {
            panel.open(run, cx);
            panel.set_rows(&rows, cx);
        });
        crate::timings::opened("panel", cx);
        self.run_drawer.update(cx, |drawer, cx| drawer.open(cx));
    }

    /// Closes the drawer: the output is read no more.
    pub fn close_command(&mut self, cx: &mut Context<Self>) {
        self.watch_output(None, None);
        self.command_panel.update(cx, |panel, cx| panel.close(cx));
        self.run_drawer.update(cx, |drawer, cx| drawer.close(cx));
    }

    /// The agent that started a run, from its drawer: its conversation is shown.
    pub fn show_agent(&mut self, agent: &str, _: &mut Window, cx: &mut Context<Self>) {
        if self.tree.iter().any(|a| a.id == agent) {
            self.select(agent, cx);
        }
    }

    /// The user stops a command: its whole group, and the agent that started it is told.
    pub fn stop_command(&mut self, run: &str, cx: &mut Context<Self>) {
        let list = self.commands(cx);
        list.update(cx, |list, cx| list.failed(None, cx));
        self.perform_run(run, RunAct::Stop, false, cx);
    }

    /// The user runs a command again (`repeated`, by a double-click's second click), in the same place: the daemon stops it if it runs, and
    /// the panel shows the new run once it answers.
    pub fn restart_command(&mut self, run: &str, repeated: bool, cx: &mut Context<Self>) {
        let list = self.commands(cx);
        list.update(cx, |list, cx| list.failed(None, cx));
        self.perform_run(run, RunAct::Restart, repeated, cx);
    }

    /// `act` asked of the machine of `run`: the page's own, or that of the launch of the tree it
    /// is listed from (#1907).
    fn perform_run(&mut self, run: &str, act: RunAct, repeated: bool, cx: &mut Context<Self>) {
        let read = match act {
            RunAct::Restart => self
                .restart_read
                .take()
                .and_then(|kept| kept.quoted(run, repeated, cx.background_executor().now())),
            _ => None,
        };
        let command = Command::Run {
            session: self.opened.id.clone(),
            run: run.to_owned(),
            act,
            read,
        };
        match self.via_of(run).and_then(|key| self.watches.get(&key)) {
            Some(watch) => watch.asks.send(command),
            None => self.perform(command, cx),
        }
    }

    /// The launch of another machine of the tree whose runs list `run`, by its row's key; none
    /// for a run of the page's own machine.
    fn via_of(&self, run: &str) -> Option<String> {
        self.watches
            .iter()
            .find(|(_, watch)| watch.commands.iter().any(|row| row.run == run))
            .map(|(key, _)| key.clone())
    }

    /// Reads the output of `run` (none: no more) on the link of its machine, `via` the launch it
    /// is listed from, none for the page's own; every other link reads none.
    fn watch_output(&mut self, run: Option<&str>, via: Option<String>) {
        self.watching = run.map(str::to_owned);
        self.watching_via = via;
        if let Some(link) = &self.link {
            link.watch(
                self.watching
                    .clone()
                    .filter(|_| self.watching_via.is_none()),
            );
        }
        for (key, watch) in &self.watches {
            let read = self.watching_via.as_ref() == Some(key);
            watch.link.watch(self.watching.clone().filter(|_| read));
        }
    }

    /// What the daemon answered to a stop, a restart or a dismissal: why, when it refused, and the
    /// new run when it restarted one, which takes the open command's place. A refused restart is
    /// said by its toast alone.
    pub fn command_answered(&mut self, answer: RunAnswer, cx: &mut Context<Self>) {
        let refused = answer.refusal();
        let RunAnswer {
            act,
            run,
            restarted,
            notice,
            read,
            ..
        } = answer;
        if let Some(read) = read {
            self.restart_read = Some(crate::runs::ChangedRestart {
                run: run.clone(),
                read,
                at: cx.background_executor().now(),
            });
        }
        let mut listed = refused.clone();
        if let (RunAct::Restart, Some(why)) = (act, &refused) {
            toast(
                Toast::failure("The command was not restarted").detail(why.clone()),
                cx,
            );
            listed = None;
            self.command_panel
                .update(cx, |panel, cx| panel.restart_refused(&run, cx));
        }
        if let Some(run) = restarted {
            self.follow_command(&run, cx);
        }
        if let Some(notice) = notice {
            toast(
                Toast::success("The command is now yours").detail(notice),
                cx,
            );
        }
        let list = self.commands(cx);
        list.update(cx, |list, cx| list.failed(listed, cx));
    }

    /// The machine of the conversation shown, by its name; none for this one.
    pub(crate) fn machine_there(&self) -> Option<String> {
        match &self.aside {
            Some(aside) => aside.machine.clone(),
            None => self.machine.clone(),
        }
    }

    /// What the answers to what the conversation shown asks name: the page, or the launch of
    /// another machine it shows (`Shell`).
    pub(crate) fn answers_name(&self) -> String {
        match &self.aside {
            Some(aside) => aside.launch.agent.clone(),
            None => self.opened.id.clone(),
        }
    }

    /// The number of a question the block `piece` asks its machine: its answer finds it by it.
    pub(crate) fn ask_of(&mut self, piece: WeakEntity<MarkdownPiece>) -> u64 {
        self.lines_asked += 1;
        self.blocks_asking.insert(self.lines_asked, piece);
        self.lines_asked
    }

    /// What the machine asked says a block would run.
    pub(crate) fn line_checked(
        &mut self,
        ask: u64,
        read: Result<crate::run_line::LineRead, String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(piece) = self.blocks_asking.remove(&ask) {
            // Kept by the block: one that read the page to draw would be drawn again as it is.
            let machine = self.machine_there();
            piece
                .update(cx, |piece, cx| piece.run_checked(read, machine, cx))
                .ok();
        }
    }

    /// What the daemon answered to the click on a block: its run, whose row unfolds in the Runs
    /// and which the block follows, or why there is none, which the block says.
    pub fn line_started(
        &mut self,
        ask: u64,
        started: Result<String, crate::run_line::NotStarted>,
        cx: &mut Context<Self>,
    ) {
        let Some(piece) = self.blocks_asking.remove(&ask) else {
            return;
        };
        if let Ok(run) = &started {
            self.lines_started.insert(run.clone(), piece.clone());
        }
        piece
            .update(cx, |piece, cx| piece.run_started(started, cx))
            .ok();
        self.sync_run_blocks(cx);
        self.say_lines_ended(cx);
    }

    /// Brings the shell blocks of the conversation up to the runs listed: each follows its last.
    fn sync_run_blocks(&self, cx: &mut Context<Self>) {
        let rows: Vec<runs::CommandRow> = (self.commands(cx).read(cx).rows().iter())
            .filter(|row| row.by_user)
            .cloned()
            .collect();
        if rows.is_empty() {
            return;
        }
        let (_, agent) = self.shown_there();
        self.conversation
            .clone()
            .update(cx, |view, cx| view.runs_changed(&rows, &agent, cx));
    }

    /// The commands started from the page that ended since: a toast each, but for one the user
    /// stopped or whose block, which says it, is in sight.
    fn say_lines_ended(&mut self, cx: &mut Context<Self>) {
        if self.lines_started.is_empty() {
            return;
        }
        let ended: Vec<runs::CommandRow> = (self.commands(cx).read(cx).rows().iter())
            .filter(|row| !row.running() && self.lines_started.contains_key(&row.run))
            .cloned()
            .collect();
        for row in ended {
            let block = self.lines_started.remove(&row.run);
            let now = cx.background_executor().now();
            let in_sight = block
                .and_then(|block| block.upgrade())
                .is_some_and(|block| {
                    let block = block.read(cx).run_block();
                    block.is_some_and(|block| block.in_sight(now))
                });
            if in_sight {
                continue;
            }
            let ending = row.ending();
            let said = match ending {
                Ending::Exited(0) => Toast::success("The command ended"),
                Ending::Stopped(_) => continue,
                _ => Toast::failure(format!("The command failed: {}", ending.said())),
            };
            toast(said.detail(row.line), cx);
        }
    }

    /// The new run of a restart replaces the open command, its row and its output staying drawn
    /// until its own arrive.
    fn follow_command(&mut self, run: &str, cx: &mut Context<Self>) {
        // The new run is of the machine of the one restarted, before its list says it.
        let via = self.via_of(run).or_else(|| self.watching_via.clone());
        self.watch_output(Some(run), via);
        let rows = self.commands(cx).read(cx).rows().to_vec();
        self.command_panel.update(cx, |panel, cx| {
            panel.follow(run, cx);
            panel.set_rows(&rows, cx);
        });
        crate::timings::opened("panel", cx);
        self.run_drawer.update(cx, |drawer, cx| drawer.open(cx));
    }

    /// The rail's Runs and the drawer: the runs the page's own link read, then those of the
    /// launches of other machines of its tree, read there (#1907, "Machines are one").
    pub(super) fn sync_commands(&mut self, cx: &mut Context<Self>) {
        let mut rows = self.own_commands.clone();
        let mut machines = runs::Machines::new();
        let mut watched: Vec<(&String, &Watch)> = self.watches.iter().collect();
        watched.sort_by_key(|(key, _)| key.as_str());
        for (_, watch) in watched {
            rows.extend(watch.commands.iter().cloned());
            // Its address is of its machine, not of the one the page shows.
            machines.extend(
                (watch.commands.iter()).map(|row| (row.run.clone(), watch.machine.clone())),
            );
        }
        self.command_panel.update(cx, |panel, cx| {
            panel.set_rows(&rows, cx);
            panel.set_machines(machines.clone(), cx);
        });
        let list = self.commands(cx);
        list.update(cx, |list, cx| {
            list.set(rows, cx);
            list.set_machines(machines, cx);
        });
        self.sync_command_cards(cx);
        self.sync_run_names(cx);
        self.say_lines_ended(cx);
    }

    /// How the runs and their drawer say who started each, and under whom each agent is, as the
    /// rail does: the root is the conversation, a launch of another machine of the tree is said
    /// by its title, its machine's state after it while that machine is off, and is under the
    /// agent of the tree that launched it (#1887, #1907). The runs of such a launch, while its
    /// machine is off, are held: no Stop or Restart reaches them (#1974).
    pub(super) fn sync_run_names(&mut self, cx: &mut Context<Self>) {
        let mut said: HashMap<String, String> = self
            .tree
            .iter()
            .map(|a| match a.parent {
                None => (a.id.clone(), THE_CONVERSATION.to_owned()),
                Some(_) => (a.id.clone(), name_of(a)),
            })
            .collect();
        let mut parents: HashMap<String, String> = self
            .tree
            .iter()
            .filter_map(|a| Some((a.id.clone(), a.parent.clone()?)))
            .collect();
        let remote = self.remote(cx);
        // The runs of a launch whose machine is off are as it last said them: read-only.
        let mut held = HashSet::new();
        for (key, watch) in &self.watches {
            let off = remote
                .iter()
                .find(|remote| &remote.key == key && remote.offline)
                .map(|remote| format!(" · {} · {}", remote.machine, remote.state));
            if off.is_some() {
                held.extend(watch.commands.iter().map(|row| row.run.clone()));
            }
            let off = off.as_deref().unwrap_or_default();
            said.insert(watch.agent.clone(), format!("{}{off}", watch.title));
            parents.insert(watch.agent.clone(), watch.caller.clone());
            for agent in watch.tree.iter().filter(|a| a.id != watch.agent) {
                said.insert(agent.id.clone(), format!("{}{off}", name_of(agent)));
                if let Some(parent) = &agent.parent {
                    parents.insert(agent.id.clone(), parent.clone());
                }
            }
        }
        let list = self.commands(cx);
        list.update(cx, |list, cx| {
            list.set_names(said.clone(), cx);
            list.set_parents(parents, cx);
            list.set_held(held.clone(), cx);
        });
        let session = Some(self.opened.title.clone());
        self.command_panel.update(cx, |panel, cx| {
            panel.set_names(said, session, cx);
            panel.set_held(held, cx);
        });
    }

    /// Keeps a link to each launch of another machine of the tree while the page is open, and
    /// lets go of those that left: their requests wait above the field as those of a launch of the
    /// page's own machine do (#1696, "Machines are one").
    pub(super) fn sync_watches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.remote(cx);
        let before = self.watches.len();
        self.watches
            .retain(|key, _| wanted.iter().any(|remote| &remote.key == key));
        if self.watches.len() != before {
            self.refresh_conversation(cx);
            self.sync_browsers(cx);
            self.sync_commands(cx);
            // The drawer of a run of a launch that left has nothing to read any more.
            if self
                .watching_via
                .as_ref()
                .is_some_and(|key| !self.watches.contains_key(key))
            {
                self.close_command(cx);
            }
        }
        let missing: Vec<crate::model::RemoteAgent> = wanted
            .into_iter()
            .filter(|remote| {
                !self.watches.contains_key(&remote.key)
                    && !self.opening_watches.contains(&remote.key)
            })
            .collect();
        if missing.is_empty() {
            return;
        }
        self.opening_watches
            .extend(missing.iter().map(|remote| remote.key.clone()));
        let shell = self.shell.clone();
        cx.defer_in(window, move |this, _, cx| {
            let mut made = false;
            for remote in missing {
                this.opening_watches.remove(&remote.key);
                let machine = (!remote.here).then(|| remote.machine.clone());
                // Made once that machine can be reached: the page is drawn again then.
                let Ok(Some((asks, follow))) = shell.update(cx, |shell, cx| {
                    (shell.can_reach(machine.as_deref(), cx))
                        .then(|| shell.reach_of(machine.clone()))
                }) else {
                    continue;
                };
                let link = session_link::spawn_requests(
                    follow.connect.clone(),
                    follow.updates.clone(),
                    remote.agent.clone(),
                    follow.ghost.clone(),
                    follow.heard.clone(),
                );
                let watch = Watch {
                    connect: follow.connect.clone(),
                    machine,
                    agent: remote.agent.clone(),
                    title: remote.title.clone(),
                    asks,
                    link,
                    tree: Vec::new(),
                    requests: HashMap::new(),
                    vault_asks: Vec::new(),
                    decisions: HashMap::new(),
                    child: remote.kind == "child",
                    browsers: Vec::new(),
                    caller: remote.caller.clone(),
                    commands: Vec::new(),
                };
                this.watches.insert(remote.key.clone(), watch);
                made = true;
            }
            // None made, nothing to draw again: the shell draws the page once the key is read.
            if made {
                cx.notify();
            }
        });
    }

    /// Brings the cards of running commands up to the rail's list, which is read each second while
    /// one runs: their time, the end of their output, and how a command that ended meanwhile did.
    pub(super) fn sync_command_cards(&self, cx: &mut Context<Self>) {
        let rows = self.commands(cx).read(cx).rows().to_vec();
        let conversation = self.conversation.clone();
        conversation.update(cx, |view, cx| {
            let changes = view.model.update_commands(&rows, crate::shell::now_ms());
            view.changed(&changes, self, cx);
        });
        self.sync_run_blocks(cx);
    }
}

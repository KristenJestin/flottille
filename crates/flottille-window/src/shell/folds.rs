//! What the window keeps of itself: its folds, its size, what it last showed.

use std::time::Duration;

use gpui_design_system::keys_held;
use gpui_kit::{Context, Window};

use super::Shell;
use crate::actions::Command;
use crate::kept::{Folds, Written};
use crate::link::Update;

/// What the daemon keeps of a section `open` or not: nothing while it is as it was at first.
fn said_folded(open: bool, last: Option<bool>) -> Option<bool> {
    (!open || last.is_some()).then_some(open)
}

impl Shell {
    /// The window is closing, or the program is ending: what its composers hold is written to the
    /// daemon at once, and the process waits (a moment at most) until it is.
    pub fn closing(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.closed, true) {
            return;
        }
        let replies: Vec<_> = self.replies.values().cloned().collect();
        let composers: Vec<_> = self
            .forms
            .values()
            .map(|(composer, _)| composer.clone())
            // The dialog's may be another machine's.
            .chain(self.new_session.read(cx).composer().cloned())
            .collect();
        let mut writes: Vec<Command> = Vec::new();
        for reply in replies {
            writes.extend(reply.update(cx, |reply, cx| reply.draft_to_write(cx, true)));
        }
        for composer in composers {
            writes.extend(composer.update(cx, |composer, cx| composer.draft_to_write(cx, true)));
        }
        for write in writes {
            self.perform(write);
        }
        self.kept_asked = None;
        self.sidebar_changed(cx);
        self.actions.flush(std::time::Duration::from_secs(2));
    }

    /// What the sidebar has folded, as its nodes show it now.
    fn folds_now(&self, cx: &Context<Self>) -> Folds {
        // What was last asked of the daemon, which the nodes that are not shown now keep.
        let last = self.kept_asked.as_ref().unwrap_or(&self.kept);
        // No rows yet (a window opening reads what the daemon keeps before its rows): the nodes
        // say nothing, and writing their empty maps would forget every fold for every window.
        if self.read.is_none() {
            return Folds {
                by_machine: self.by_machine,
                ..last.clone()
            };
        }
        let by_machine = self.is_by_machine();
        let (sessions_open, projects_open) = self.sidebar.read(cx).sections_open();
        Folds {
            // A project holds no session any more: these are the folds of a window of before,
            // which are kept for it as they are.
            projects: last.projects.clone(),
            on_machines: last.on_machines.clone(),
            sessions_open: said_folded(sessions_open, last.sessions_open),
            projects_open: said_folded(projects_open, last.projects_open),
            by_machine: self.by_machine,
            starts: self.starts.clone(),
            rails: last.rails.clone(),
            limits: last.limits.clone(),
            sections: last.sections.clone(),
            closed: last.closed,
            page: last.page.clone(),
            asks: last.asks.clone(),
            machines: match by_machine {
                true => self
                    .sections
                    .iter()
                    .map(|(name, node)| (name.clone(), node.read(cx).is_open()))
                    .collect(),
                false => last.machines.clone(),
            },
            ended: self
                .ended
                .as_ref()
                .map(|group| group.read(cx).is_open())
                .or(self.kept.ended),
        }
    }

    /// Closes the list at the left to its faces, or opens it: its edge, or Ctrl B. The daemon keeps
    /// it. A narrow window has no room for it open, and an open dialog or list keeps the keys.
    pub fn toggle_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.slide.read(cx).can_open() || keys_held(cx) {
            return;
        }
        self.list_closed = !self.list_closed;
        let closed = self.list_closed;
        self.slide
            .update(cx, |slide, cx| slide.choose(closed, false, cx));
        self.page_follows(window, cx);
        self.perform_here(Command::WindowSet {
            key: crate::kept::LIST_CLOSED.to_owned(),
            value: match closed {
                true => serde_json::json!(true),
                false => serde_json::Value::Null,
            },
        });
    }

    /// The list as the daemon kept it: closed or open at once, with nothing that moves.
    pub(super) fn list_as_kept(&mut self, closed: bool, window: &Window, cx: &mut Context<Self>) {
        let was = self.slide.read(cx).is_closed();
        self.list_closed = closed;
        self.slide
            .update(cx, |slide, cx| slide.choose(closed, true, cx));
        self.page_follows(window, cx);
        if self.slide.read(cx).is_closed() != was {
            self.sidebar.update(cx, |sidebar, cx| sidebar.jump(cx));
        }
    }

    /// Closes the panel of the closed list that is open.
    pub(super) fn leave_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.close_panels(window, cx));
    }

    /// A node of the sidebar was folded or unfolded, or one is gone: the daemon keeps what is
    /// folded now, and forgets the projects and the leads that no longer exist. What it did not
    /// take is asked again (`kept_written`).
    pub fn sidebar_changed(&mut self, cx: &mut Context<Self>) {
        if !self.kept_read {
            return;
        }
        let now = self.folds_now(cx);
        if now == self.kept || self.kept_asked.as_ref() == Some(&now) {
            return;
        }
        self.perform_here(Command::WindowSet {
            key: "sidebar".into(),
            value: now.to_json(),
        });
        self.kept_asked = Some(now);
    }

    /// The daemon answered a write of the sidebar's state: it is what the daemon keeps once it
    /// took it, and it is asked again, later, when it could not.
    pub(super) fn kept_written(
        &mut self,
        value: serde_json::Value,
        result: Written,
        cx: &mut Context<Self>,
    ) {
        // The sidebar's write carries no bot's rail (each has its key): what was asked is compared
        // with the rails it was asked with, like with like.
        let mut value = Folds::of(&serde_json::json!({"sidebar": value}));
        let asked = self.kept_asked.as_ref().unwrap_or(&self.kept);
        value.rails = asked.rails.clone();
        value.sections = asked.sections.clone();
        value.asks = asked.asks.clone();
        value.limits = asked.limits.clone();
        value.closed = asked.closed;
        match result {
            Written::Kept => {
                self.kept_failures = 0;
                if self.kept_asked.as_ref() == Some(&value) {
                    self.kept_asked = None;
                }
                self.kept = value;
            }
            Written::Retry => {
                if self.kept_asked.as_ref() == Some(&value) {
                    self.kept_asked = None;
                }
                let wait = (crate::kept::DEBOUNCE * 2u32.pow(self.kept_failures.min(6)))
                    .min(Duration::from_secs(30));
                self.kept_failures += 1;
                self.kept_retry = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    this.update(cx, |shell, cx| shell.sidebar_changed(cx)).ok();
                }));
            }
            // Refused for good, or gone: asking again would be answered the same.
            Written::Gone | Written::Refused => {}
        }
    }

    /// A read of a machine that failed alone (an answer past what a link carries) left the rest
    /// of what the window shows of it: a toast says what is missing, once for each.
    pub(super) fn say_not_read(&mut self, update: &Update, cx: &mut Context<Self>) {
        let (machine, snapshot) = match update {
            Update::Snapshot(snapshot, _) => (None, snapshot),
            Update::Machine { machine, update } => match update.as_ref() {
                Update::Snapshot(snapshot, _) => (Some(machine.clone()), snapshot),
                _ => return,
            },
            _ => return,
        };
        for why in &snapshot.not_read {
            if !self.not_read_said.insert((machine.clone(), why.clone())) {
                continue;
            }
            let title = match &machine {
                Some(machine) => format!("Part of {machine} could not be read"),
                None => "Part of this machine could not be read".to_owned(),
            };
            gpui_design_system::toast(
                gpui_design_system::Toast::failure(title).detail(why.clone()),
                cx,
            );
        }
    }
}

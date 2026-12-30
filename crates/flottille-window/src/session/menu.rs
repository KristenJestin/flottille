//! What the "⋯" of a session does: its tools read again, compacted, pinned, detached.

use gpui_design_system::{Toast, toast};
use gpui_kit::Context;

use super::SessionPage;
use crate::actions::Command;
use crate::session_link::TreeAgent;
use flottille_protocol::usage_limits::Room;

/// What the page says above the composer of a session that runs an older list of tools than its
/// role has (`docs/tools.md`, "When the tools change").
pub const OLDER_TOOLS: &str = "This session runs an older list of tools than its role has now: \
    reload them for the new one.";

/// The action that restarts the root's process on its conversation with the tools its role has
/// now: the outdated line's button, the root's menu and `/reload-tools`.
pub const RELOAD_TOOLS: &str = "Reload tools";

/// The name of the composer's own command that reloads the tools.
pub const RELOAD_COMMAND: &str = "reload-tools";

/// What `/reload-tools` says in the composer's list.
pub const RELOAD_COMMAND_LINE: &str =
    "Restart the agent on its conversation with the tools its role has now";

/// What the page says above the composer while a reload waits for the turn to end.
pub const RELOADS_AFTER_TURN: &str = "Reloads after this turn";

/// The toast of a reload asked between turns: the tools come with the next message, which
/// starts the next process.
pub const RELOADED: &str = "Tools reload at its next message";

/// The entry of the rail's menu that detaches the session from the agent that started it.
pub const DETACH: &str = "Keep it for me";

/// The switch of the session's menus that pins it: a pinned session is never closed for
/// inactivity (`agent.pin`).
pub const PIN_ENTRY: &str = "Stays open: never closed for inactivity";

/// What the rail and the row's pin say of a pinned session, and the toast once it is pinned.
pub const PINNED: &str = "Stays open: never closed for inactivity";

/// The toast once a session is unpinned.
pub const UNPINNED: &str = "May close for inactivity again";

/// The entry of the session's menu that compacts its conversation now, or once its turn ends.
pub const COMPACT: &str = "Compact conversation";

/// The toast of a compaction the daemon refused.
pub const NOT_COMPACTED: &str = "The conversation was not compacted";

/// The toast of a reload the daemon refused.
pub const NOT_RELOADED: &str = "The tools were not reloaded";

/// The line of an older list of tools, for the session's root: only while it has not ended.
pub fn older_tools(root: Option<&TreeAgent>) -> Option<&'static str> {
    root.filter(|root| root.tools_outdated && !matches!(root.state.as_str(), "ended" | "failed"))
        .map(|_| OLDER_TOOLS)
}

impl SessionPage {
    /// What the page says of its follow that cannot start again, when it says it (#2143).
    pub fn behind(&self) -> Option<&str> {
        self.behind.as_deref()
    }

    /// Reloads the root's tools: its process restarts on its conversation, once the turn that
    /// runs ended. Nothing happens for a session that ended, nor while one is asked.
    pub fn reload_tools(&mut self, cx: &mut Context<Self>) {
        if !self.endable() || self.reloading {
            return;
        }
        self.reloading = true;
        let session = self.opened.id.clone();
        self.perform(Command::ReloadTools { session }, cx);
        cx.notify();
    }

    /// Compacts the root's conversation: the compactor summarises it and the root goes on in a
    /// new session, now or once the turn that runs ended. Nothing happens for a session that
    /// ended.
    pub fn compact(&mut self, cx: &mut Context<Self>) {
        if !self.endable() {
            return;
        }
        let session = self.opened.id.clone();
        self.perform(Command::Compact { session }, cx);
    }

    /// What the daemon answered to a compaction asked: a toast says when it happens, or why not.
    pub fn compacting(
        &mut self,
        after_turn: bool,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let said = match refused {
            Some(why) => Toast::failure(NOT_COMPACTED).detail(why),
            None if after_turn => Toast::success("Compacts after this turn")
                .detail("The conversation shows a line when its new session is ready."),
            None => Toast::success("Compacting the conversation")
                .detail("The conversation shows a line when its new session is ready."),
        };
        toast(said, cx);
        cx.notify();
    }

    /// What the daemon answered to a reload: asked between turns (a toast), after the turn (the
    /// tree says it above the composer), or refused.
    pub fn tools_reloaded(
        &mut self,
        after_turn: bool,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.reloading = false;
        match refused {
            Some(why) => toast(Toast::failure(NOT_RELOADED).detail(why), cx),
            None if after_turn => {}
            None => toast(
                Toast::success(RELOADED)
                    .detail("The session is given the new tools at its next message."),
                cx,
            ),
        }
        cx.notify();
    }

    /// Whether the root's tools reload once its turn ends, as the daemon says, whoever asked.
    pub fn reloads_after_turn(&self) -> bool {
        self.root()
            .is_some_and(|root| root.tools_reload && root.state == "working")
    }

    /// Whether it says these of who started and who leads the session already.
    pub fn says_by(&self, started_by: &Option<String>, led_by: &Option<String>) -> bool {
        &self.opened.started_by == started_by && &self.opened.led_by == led_by
    }

    /// Who started and who leads the session, as the daemon says now: the header's line folds
    /// away once the user detached it.
    pub fn set_by(
        &mut self,
        started_by: Option<String>,
        led_by: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.says_by(&started_by, &led_by) {
            self.opened.started_by = started_by;
            self.opened.led_by = led_by;
            let by = self.opened.started_by.clone();
            self.rail
                .update(cx, |rail, cx| rail.set_detach(by.as_deref(), cx));
            cx.notify();
        }
    }

    /// "Stays open: never closed for inactivity" in the rail's menu: the same command as the
    /// sidebar row's, on the session's own machine.
    pub fn pin(&mut self, cx: &mut Context<Self>) {
        let Some(pinned) = self.root().map(|root| root.pinned) else {
            return;
        };
        let session = self.opened.id.clone();
        self.perform(
            Command::Pin {
                session,
                pinned: !pinned,
            },
            cx,
        );
    }

    /// The session goes on on `place`, chosen in the rail's menu: the same command as the sidebar
    /// row's.
    pub fn go_on(&mut self, place: &Room, cx: &mut Context<Self>) {
        let session = self.opened.id.clone();
        self.perform(crate::limit_bar::goes_on(session, place), cx);
    }

    /// "Keep it for me" in the rail's menu: the same command as the sidebar row's.
    pub fn detach(&mut self, cx: &mut Context<Self>) {
        let Some(from) = self.opened.started_by.clone() else {
            return;
        };
        let session = self.opened.id.clone();
        self.perform(Command::Detach { session, from }, cx);
    }
}

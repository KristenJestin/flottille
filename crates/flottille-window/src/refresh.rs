//! What an event has the shell read again (#2512): an open window hears every event of a daemon,
//! and each of its lists is read again only when an event says something of it. The table here is
//! the one place that says which, for this machine and for the user's others.
//!
//! A list left as it was when it changed is worse than one read for nothing: an event in doubt,
//! and one this window does not know, reads them all.

use flottille_protocol::Event;

/// Some of the lists the shell shows, each a read of the daemon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lists(u16);

/// `project.list`.
pub const PROJECTS: Lists = Lists(1);
/// `workspace.list`.
pub const WORKSPACES: Lists = Lists(1 << 1);
/// `agent.list`, and which sessions need the user (`agent.trees`).
pub const AGENTS: Lists = Lists(1 << 2);
/// `approval.list`.
pub const APPROVALS: Lists = Lists(1 << 3);
/// `vault.asks`.
pub const VAULT: Lists = Lists(1 << 4);
/// `run.list`.
pub const RUNS: Lists = Lists(1 << 5);
/// `subscription.list`.
pub const SUBSCRIPTIONS: Lists = Lists(1 << 6);
/// `notifications.list`, and whether the desktop shows them (`notifications.status`).
pub const NOTIFICATIONS: Lists = Lists(1 << 7);
/// `bot.list`.
pub const BOTS: Lists = Lists(1 << 8);
/// `routine.list`.
pub const ROUTINES: Lists = Lists(1 << 9);

pub const NONE: Lists = Lists(0);
pub const ALL: Lists = Lists((1 << 10) - 1);

impl Lists {
    pub const fn and(self, other: Lists) -> Lists {
        Lists(self.0 | other.0)
    }

    pub fn add(&mut self, other: Lists) {
        *self = self.and(other);
    }

    /// Whether some of `other` are among them.
    pub fn have(self, other: Lists) -> bool {
        self.0 & other.0 != 0
    }

    pub fn is_empty(self) -> bool {
        self == NONE
    }
}

/// Every event of `docs/events.md`, by the lists it changes.
const TOUCHES: &[(Lists, &[&str])] = &[
    // What a project, a machine or an agent's life changes is in several lists.
    (
        ALL,
        &[
            "agent.created",
            "agent.detached",
            "agent.died",
            "agent.ended",
            "agent.failed",
            "agent.moved",
            "agent.replaced",
            "agent.resumed",
            "bot.created",
            "bot.created_by",
            "bot.gave_back",
            "bot.let_go",
            "bot.removed",
            "bot.took",
            "bot.updated",
            "daemon.started",
            "daemon.stopping",
            "project.added",
            "project.changed",
            "project.folder_kept",
            "project.removed",
            "remote.connected",
            "remote.disconnected",
            "remote.member_removed",
            "remote.member_renamed",
            "workspace.base_changed",
            "workspace.changed",
            "workspace.created",
            "workspace.forge",
            "workspace.ready",
            "workspace.removal_failed",
            "workspace.removed",
            "workspace.resumed",
            "workspace.ticket",
        ],
    ),
    // An agent's own row, and whether it needs the user.
    (
        AGENTS,
        &[
            "agent.account_changed",
            "agent.account_pending",
            "agent.blocked",
            "agent.compacted",
            "agent.compacting",
            "agent.compaction_failed",
            "agent.options_taken",
            "agent.pinned",
            "agent.prompted",
            "agent.released",
            "agent.reported",
            "agent.started",
            "agent.titled",
            "agent.turn_ended",
            "agent.updated",
            "connection.browser",
        ],
    ),
    // A bot's row says its wait as a session's does, and whether another account is offered.
    (
        AGENTS.and(BOTS),
        &["agent.quota", "provider.accounts_changed"],
    ),
    // A run of a routine is an agent.
    (
        AGENTS.and(ROUTINES),
        &[
            "agent.claimed",
            "routine.changed",
            "routine.opened",
            "routine.ran",
        ],
    ),
    // What a session waits for is on its row, which a message that reaches it moves up.
    (
        AGENTS.and(SUBSCRIPTIONS),
        &[
            "delivery.given_back",
            "delivery.sent",
            "delivery.superseded",
            "delivery.withdrawn",
            "session.following_paused",
            "session.following_resumed",
            "subscription.ended",
            "subscription.opened",
        ],
    ),
    (
        AGENTS.and(SUBSCRIPTIONS).and(NOTIFICATIONS),
        &["agent.answered", "agent.asked"],
    ),
    (
        AGENTS.and(SUBSCRIPTIONS).and(NOTIFICATIONS).and(APPROVALS),
        &[
            "approval.cancelled",
            "approval.decided",
            "approval.forwarded",
            "approval.requested",
            "approval.reworded",
            "approval.settled",
        ],
    ),
    (
        AGENTS.and(SUBSCRIPTIONS).and(NOTIFICATIONS).and(VAULT),
        &["vault.ask_answered", "vault.asked"],
    ),
    // A command: the most frequent of all while agents work. No other list the window reads says it.
    (
        RUNS,
        &[
            "run.agent_folders_put_back",
            "run.agent_folders_unchecked",
            "run.dismissed",
            "run.down",
            "run.ended",
            "run.needs",
            "run.ready",
            "run.started",
            "run.step",
        ],
    ),
    // A workspace's preparation shows in its place, step by step.
    (
        WORKSPACES,
        &[
            "workspace.step_done",
            "workspace.step_failed",
            "workspace.step_skipped",
            "workspace.step_started",
        ],
    ),
    // It came, was read or was answered, in any client.
    (NOTIFICATIONS, &["notifications.changed"]),
    (
        BOTS.and(AGENTS).and(NOTIFICATIONS),
        &[
            "bot.talk_settled",
            "bot.talked",
            "bot.task_card",
            "bot.task_dropped",
            "bot.task_proof",
        ],
    ),
    // No list the shell reads says them: a conversation's pieces and tool calls are many, and the
    // session page follows them itself; the settings, the items and the memory are read by their own
    // pages; a bot's state is judged apart (`Seen::face_alone`).
    (
        NONE,
        &[
            "about.changed",
            "agent.cache_expired",
            "agent.compaction_cut",
            "agent.done",
            "agent.gate_mode_changed",
            "agent.handoff_asked",
            "agent.handoff_ended",
            "agent.link_shown",
            "agent.message",
            "agent.mode_changed",
            "agent.options_changed",
            "agent.options_pending",
            "agent.options_refused",
            "agent.options_replaced",
            "agent.path_shown",
            "agent.permission_answered",
            "agent.picture_shown",
            "agent.pilot_told",
            "agent.plan",
            "agent.provider_error",
            "agent.provider_limit",
            "agent.provider_wait",
            "agent.questions_said",
            "agent.reports_said",
            "agent.requests_said",
            "agent.shown_elsewhere",
            "agent.stood_in",
            "agent.stuck",
            "agent.thought",
            "agent.told",
            "agent.tool_call",
            "agent.tool_served",
            "agent.tools_changed",
            "agent.tools_outdated",
            "agent.tools_reload",
            "agent.usage",
            "agent.user_message",
            "agent.went_quiet",
            "appearance.changed",
            "bot.date_set",
            "bot.hidden_changed",
            "bot.reaction",
            "bot.starts_changed",
            "bot.state",
            "bot.tidying",
            "bot_listen.changed",
            "bot_task.changed",
            "compaction.changed",
            "connection.awaiting_review",
            "connection.browser_shown",
            "connection.changed",
            "connection.cut_off",
            "connection.review_done",
            "connection.review_waits",
            "connection.sign_in_failed",
            "connection.signed_in",
            "connection.signed_out",
            "connection.tokens_unsaved",
            "connection.version_moved",
            "delivery.queued",
            "developer.changed",
            "developer.reported",
            "exception.granted",
            "exception.withdrawn",
            "extension.changed",
            // Until its page is there (#2756).
            "follow.back",
            "follow.changed",
            "follow.lost",
            "forge.limit_over",
            "forge.limited",
            "incident.opened",
            "incident.resolved",
            "item.approved",
            "item.changed",
            "item.checks",
            "item.closed",
            "item.commented",
            "item.merged",
            "item.opened",
            "item.reviewed",
            "items.forgotten",
            "judge.changed",
            "key.changed",
            "leave.granted",
            "leave.withdrawn",
            "memory.changed",
            "memory.cut",
            "memory.filed",
            "memory.noted",
            "memory.settings_changed",
            "memory.type_changed",
            "memory.writer_waiting",
            "memory.written",
            "notification.rang",
            "notifications.settings_changed",
            // Until the page of a project's work is there (#2711).
            "project.work_changed",
            "provider.changed",
            "provider.checking",
            "provider.judge_changed",
            "provider.limit_over",
            "provider.limited",
            "provider.limits_read",
            "provider.models_learning",
            "provider.models_read",
            "provider.new_session_changed",
            "provider.new_session_mode_changed",
            "provider.new_session_title_rule_changed",
            "remote.configured",
            "remote.delivery_dropped",
            "remote.hub",
            "remote.machine_changed",
            "remote.member_added",
            "remote.member_role",
            "remote.mode_settled",
            "remote.mode_waiting",
            "remote.sessions",
            "review.changed",
            "review.failed",
            "review.finding_changed",
            "review.progress",
            "review.reported",
            "review.started",
            "review.stopped",
            "rules.changed",
            "service.changed",
            "service.ended",
            "service.needed",
            "service.ready",
            "service.started",
            "sessions.changed",
            "settings.share_refused",
            "settings.shared_changed",
            "signin.changed",
            "tool_results.changed",
            "tunnel.closed",
            "tunnel.opened",
            "update.changed",
            "vault.ask_joined",
            "vault.changed",
            "whatsnew.changed",
            "workspaces_folder.changed",
        ],
    ),
];

/// The lists the event named `name` changes; `None` for a name this window does not know.
pub fn known(name: &str) -> Option<Lists> {
    TOUCHES
        .iter()
        .find(|(_, names)| names.contains(&name))
        .map(|(lists, _)| *lists)
}

/// The lists `event` has read again.
pub fn touched(event: &Event) -> Lists {
    // A browser of a session's agents that opened or closed is the globe on its row; any other
    // change of one is its page's.
    if event.name == "connection.browser" && event.data["listed"] != true {
        return NONE;
    }
    known(&event.name).unwrap_or(ALL)
}

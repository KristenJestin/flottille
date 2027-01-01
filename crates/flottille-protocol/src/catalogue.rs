//! Every method the daemon answers, with its class (`docs/remote.md`, "Roles"). The daemon
//! answers no other: a method left out of it is unknown.

use Class::{Drive, Local, Read};

/// What a method does: `Read` changes nothing (a list, a show, a read, `events.watch`), `Drive`
/// changes something. A device that may only view is allowed `Read` alone, so a method in doubt
/// is `Drive`. `Local` is answered only to a client of the machine itself, never over a link,
/// whatever the caller's role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Read,
    Drive,
    Local,
}

/// The catalogue, by family in the order of `docs/protocol.md`.
pub const METHODS: &[(&str, Class)] = &[
    ("daemon.status", Read),
    ("daemon.stop", Drive),
    ("events.watch", Read),
    ("project.list", Read),
    ("project.show", Read),
    // It looks through any folder the client names, and serves only `project.add`.
    ("project.folders", Drive),
    ("project.detect", Drive),
    ("project.add", Drive),
    // It looks at any folder the client names, and serves only `project.create`.
    ("project.place", Drive),
    ("project.create", Drive),
    ("project.removal", Read),
    ("project.remove", Drive),
    ("project.check", Read),
    ("project.repositories", Read),
    ("project.add_repository", Drive),
    ("project.remove_repository", Drive),
    ("project.settings", Read),
    ("project.programs", Read),
    ("project.set_settings", Drive),
    ("project.set_conventions", Drive),
    ("project.set_message_checks", Drive),
    ("project.commit_checks", Read),
    ("project.set_commit_checks", Drive),
    ("project.ticket", Read),
    ("project.progress", Read),
    ("project.work", Read),
    ("about.show", Read),
    ("about.set", Drive),
    ("about.reset", Drive),
    ("about.share", Drive),
    ("settings.shared", Read),
    ("settings.check", Read),
    ("settings.share", Drive),
    ("settings.use_all", Drive),
    ("rules.show", Read),
    ("rules.set", Drive),
    ("rules.reset", Drive),
    ("rules.append", Drive),
    ("judge.show", Read),
    ("judge.set", Drive),
    ("judge.reset", Drive),
    ("compaction.show", Read),
    ("compaction.set", Drive),
    ("compaction.set_guidance", Drive),
    ("compaction.reset_guidance", Drive),
    ("compaction.noticed", Drive),
    ("developer.show", Read),
    ("developer.set", Drive),
    ("developer.reports", Read),
    ("developer.report_filed", Drive),
    ("developer.report_issues", Read),
    ("developer.reports_export", Drive),
    ("developer.timings", Read),
    ("update.show", Read),
    ("update.set", Drive),
    ("update.check", Drive),
    // They replace the machine's binary and restart its daemon: a runner's alone (`UPDATES`).
    ("update.download", Drive),
    ("update.cancel", Drive),
    ("update.restart", Drive),
    // A hold is of one connection: a window's of the machine itself.
    ("update.hold", Local),
    ("update.release", Local),
    ("whatsnew.show", Read),
    ("whatsnew.seen", Drive),
    ("whatsnew.fetch", Drive),
    ("extension.list", Read),
    ("extension.set", Drive),
    ("extension.act", Drive),
    ("connection.list", Read),
    ("connection.add", Drive),
    ("connection.edit", Drive),
    ("connection.remove", Drive),
    // It starts the connection's server.
    ("connection.review", Drive),
    ("connection.accept", Drive),
    ("connection.login", Drive),
    ("connection.proposed", Read),
    // The user's Share and Bind of a vault entry an agent's request names.
    ("connection.share_entry", Drive),
    ("connection.bind_entry", Drive),
    ("connection.share", Drive),
    // The browsers the agents drive, as the window shows them (#1691).
    ("connection.browsers", Read),
    ("connection.show_browser", Drive),
    // It looks at a browser through its server, which changes nothing.
    ("connection.refresh_browser", Read),
    // The live view of a browser (#1734): its frames are read; the user's input acts in the page.
    ("connection.browser_frame", Read),
    ("connection.browser_input", Drive),
    ("review.start", Drive),
    ("review.stop", Drive),
    ("review.list", Read),
    ("review.finding", Drive),
    ("review.show", Read),
    ("review.set", Drive),
    ("review.reset", Drive),
    ("appearance.show", Read),
    ("appearance.set", Drive),
    ("tool_results.show", Read),
    ("tool_results.set", Drive),
    ("sessions.show", Read),
    ("sessions.set", Drive),
    ("travelled_folder.show", Read),
    ("travelled_folder.set", Drive),
    ("workspaces_folder.show", Read),
    ("workspaces_folder.set", Drive),
    // What the user left in the window is of the machine: a device that follows over a link reads
    // none of it.
    ("draft.get", Local),
    ("draft.set", Local),
    ("draft.clear", Local),
    ("draft.list", Local),
    ("window.get", Local),
    ("window.set", Local),
    // Which projects this machine's window hides: its user's view of this machine alone.
    ("project.hide", Local),
    ("project.unhide", Local),
    ("project.hidden", Local),
    // Which bots this machine's window hides, as for the projects (#2101).
    ("bot.hide", Local),
    ("bot.unhide", Local),
    ("bot.hidden", Local),
    ("vault.list", Read),
    ("vault.set", Drive),
    ("vault.remove", Drive),
    ("vault.merge", Drive),
    ("vault.share", Drive),
    ("vault.from_file", Drive),
    ("vault.asks", Read),
    ("vault.ask_dismiss", Drive),
    ("vault.ask_accept", Drive),
    // The followed addresses (`docs/follows.md`): what is said of one never says the address.
    ("follow.list", Read),
    ("follow.show", Read),
    // It reads any address its caller names, from this machine.
    ("follow.check", Drive),
    ("follow.add", Drive),
    ("follow.change", Drive),
    ("follow.remove", Drive),
    ("follow.read", Drive),
    ("follow.allow", Drive),
    ("follow.stop", Drive),
    ("key.list", Read),
    ("key.set", Drive),
    ("key.remove", Drive),
    ("key.lend", Drive),
    ("key.told", Drive),
    ("remote.machines", Read),
    ("remote.members", Read),
    ("remote.launches", Read),
    ("remote.sessions", Read),
    ("remote.ghost", Read),
    ("remote.change", Drive),
    // It points this machine at a hub, with the code its host printed: the machine's user only.
    ("remote.pair", Local),
    // As `remote.pair`: the declaration of this machine by the device that paired.
    ("remote.declare", Local),
    ("remote.close", Local),
    // Whether remote is on, and its change: the machine's own user, never another machine's
    // device (a link could turn the machine off from afar).
    ("remote.settings", Local),
    ("remote.configure", Local),
    // What the window says of the user, told to the hub for the phones (`docs/remote.md`,
    // "Notifications"): this machine's own clients only.
    ("client.presence", Local),
    // It opens a port on the client's machine for a run's port on this one: a user's act.
    ("tunnel.open", Drive),
    // What a machine's daemon carries is its own: the listeners are here, never over a link.
    ("tunnel.list", Local),
    ("tunnel.close", Local),
    ("skill.list", Read),
    ("skill.show", Read),
    ("skill.add", Drive),
    ("skill.edit", Drive),
    ("skill.remove", Drive),
    ("skill.detect", Read),
    ("skill.import", Drive),
    ("command.list", Read),
    ("command.show", Read),
    ("command.add", Drive),
    ("command.edit", Drive),
    ("command.remove", Drive),
    ("command.detect", Read),
    ("command.import", Drive),
    ("task.list", Read),
    ("task.show", Read),
    ("task.add", Drive),
    ("task.copy", Drive),
    ("task.edit", Drive),
    ("task.remove", Drive),
    ("task.run", Drive),
    ("setup.list", Read),
    ("setup.add", Drive),
    ("setup.edit", Drive),
    ("setup.remove", Drive),
    ("setup.move", Drive),
    ("workspace.create", Drive),
    ("workspace.list", Read),
    // Storing the branch a worktree moved to is the daemon catching up on facts, not a decision
    // of the user: a viewer sees the workspaces.
    ("workspace.show", Read),
    ("workspace.step_output", Read),
    // A read of the forge; storing its state is the daemon catching up on facts, not a decision of
    // the user, and a viewer sees the pull requests. With `watch`, the forge is read again while
    // the connection stays, a viewer's too: accepted (`docs/remote.md`, "Defaults taken, to
    // confirm").
    ("workspace.forge", Read),
    ("workspace.ticket", Read),
    ("workspace.link_ticket", Drive),
    ("workspace.rename_branch", Drive),
    ("workspace.prepare", Drive),
    ("workspace.remove", Drive),
    ("items.list", Read),
    ("items.show", Read),
    ("items.followed", Read),
    // It reads the forges and the tracker now and stores what changed.
    ("items.refresh", Drive),
    ("run.list", Read),
    ("run.output", Read),
    // It serves only `run.start`, whose dialog it fills.
    ("run.check", Drive),
    ("run.start", Drive),
    ("run.stop", Drive),
    ("run.restart", Drive),
    ("run.dismiss", Drive),
    ("service.list", Read),
    ("service.show", Read),
    ("service.add", Drive),
    ("service.edit", Drive),
    ("service.remove", Drive),
    ("service.start", Drive),
    ("service.stop", Drive),
    ("service.output", Read),
    ("agent.start", Drive),
    // `agent.start`'s name before it.
    ("agent.run", Drive),
    ("agent.send", Drive),
    ("agent.upload", Drive),
    ("agent.send_now", Drive),
    ("agent.unqueue", Drive),
    ("agent.answer", Drive),
    ("agent.image", Read),
    ("agent.file", Read),
    ("agent.forget_file", Drive),
    ("agent.cancel", Drive),
    ("agent.stop", Drive),
    ("agent.resume", Drive),
    ("agent.quota_resume", Drive),
    ("agent.quota_try", Drive),
    ("agent.account", Drive),
    ("agent.waiting", Read),
    ("agent.reload_tools", Drive),
    ("agent.compact", Drive),
    ("agent.rename", Drive),
    ("agent.ending", Read),
    ("agent.detach", Drive),
    ("agent.mode", Drive),
    ("agent.pin", Drive),
    ("agent.options", Drive),
    ("agent.list", Read),
    ("agent.show", Read),
    ("agent.read", Read),
    ("agent.messages", Read),
    ("agent.page", Read),
    ("agent.status", Read),
    ("agent.tree", Read),
    ("agent.trees", Read),
    // A bot is always on: there is no `bot.stop` and no `bot.start` (`docs/bots.md`).
    ("bot.create", Drive),
    ("bot.list", Read),
    ("bot.show", Read),
    // Read only: the bot writes its notebook, the user never does.
    ("bot.notebook", Read),
    // Read only: the tasks are the bot's own tracking, which the user sees and never manages.
    ("bot.tasks", Read),
    // Every session it launched, those that ended too.
    ("bot.sessions", Read),
    // Its wakes and its routines' next runs.
    ("bot.coming", Read),
    // What came to it, and what came of it.
    ("bot.past", Read),
    // What it listens to is the bot's to make and change; the user pauses and removes it.
    ("bot.listens", Read),
    ("bot.listen_pause", Drive),
    ("bot.listen_resume", Drive),
    ("bot.listen_remove", Drive),
    ("bot.set", Drive),
    // The models it could be given: proposed, never set.
    ("bot.suggest_models", Read),
    ("bot.starts", Read),
    ("bot.set_starts", Drive),
    ("bot.send", Drive),
    ("bot.remove", Drive),
    ("approval.list", Read),
    ("approval.show", Read),
    ("approval.approve", Drive),
    ("approval.deny", Drive),
    ("subscription.list", Read),
    ("subscription.cancel", Drive),
    // The wakes of a session or of a bot, which the user sets, changes and removes as it does.
    ("wake.add", Drive),
    ("wake.change", Drive),
    ("wake.remove", Drive),
    ("subscription.resume", Drive),
    ("leave.list", Read),
    ("leave.withdraw", Drive),
    ("exception.list", Read),
    ("exception.withdraw", Drive),
    ("inbox.list", Read),
    ("notifications.list", Read),
    ("notifications.read", Drive),
    ("notifications.status", Read),
    ("notifications.settings", Read),
    ("notifications.set_settings", Drive),
    // The window's toast it could not draw, told by the window it was for.
    ("notifications.unshown", Local),
    // The window's own presence, told on the connection it keeps: only a window of this machine.
    ("presence.set", Local),
    ("routine.list", Read),
    ("routine.show", Read),
    ("routine.add", Drive),
    ("routine.edit", Drive),
    ("routine.run", Drive),
    ("routine.pause", Drive),
    ("routine.resume", Drive),
    ("routine.remove", Drive),
    ("routine.open", Drive),
    ("usage.stats", Read),
    ("done.show", Read),
    ("memory.list", Read),
    ("memory.show", Read),
    ("memory.settings", Read),
    ("memory.set", Drive),
    ("memory.notes", Read),
    ("memory.file_now", Drive),
    ("memory.write", Drive),
    ("memory.edit", Drive),
    ("memory.move", Drive),
    ("memory.remove", Drive),
    ("memory.pin", Drive),
    ("memory.types", Read),
    ("memory.type_set", Drive),
    ("memory.type_retire", Drive),
    ("provider.list", Read),
    ("provider.enable", Drive),
    ("provider.disable", Drive),
    ("provider.check", Drive),
    ("provider.set_judge", Drive),
    ("provider.set_new_session", Drive),
    ("provider.set_new_session_mode", Drive),
    ("provider.set_new_session_title_rule", Drive),
    ("provider.judge_noticed", Drive),
    // The user's accounts of a provider's program (#1772): no tool of an agent reaches them.
    ("provider.add_account", Drive),
    ("provider.remove_account", Drive),
    ("provider.set_account", Drive),
    ("provider.rename_account", Drive),
    // A program's own sign-in (#1185): the list is a read, every step of a sign-in the user's.
    ("signin.list", Read),
    ("signin.start", Drive),
    ("signin.code", Drive),
    ("signin.cancel", Drive),
    ("signin.sign_out", Drive),
    // The tests' own, answered only when the daemon runs with their variable.
    ("test.hold", Drive),
    ("test.wait", Drive),
    ("test.deadlock", Drive),
    ("test.lose_events", Drive),
    ("test.panic", Drive),
    ("test.advance", Drive),
    ("test.restart", Drive),
    ("test.travel", Drive),
    ("test.travel_back", Drive),
];

/// The methods that start an agent's process (`docs/remote.md`, "Roles"): a machine whose member
/// is no runner runs no agent, so it refuses them. Each may start one:
/// `agent.quota_resume` when the reset comes, `agent.quota_try` at once,
/// `agent.account` at once at a usage limit.
pub const LAUNCHES: &[&str] = &[
    "agent.start",
    "agent.run",
    "agent.resume",
    "agent.quota_resume",
    "agent.quota_try",
    "agent.account",
    "review.start",
    "routine.run",
];

/// Whether `method` starts an agent's process.
pub fn launches(method: &str) -> bool {
    LAUNCHES.contains(&method)
}

/// The methods that update a machine (`docs/remote.md`, "Roles"): a runner may ask them of another
/// one, a controller (a phone) may not.
pub const UPDATES: &[&str] = &["update.download", "update.cancel", "update.restart"];

/// Whether `method` updates the machine it is asked of.
pub fn updates(method: &str) -> bool {
    UPDATES.contains(&method)
}

/// Why `method`, one of the specs' (removed, #2624) or of the settings of the automatic
/// subscriptions (#2630), is not answered any more: what a machine or a client of a release that had
/// them is told. `None` for any other method.
pub fn gone(method: &str) -> Option<&'static str> {
    match method.split_once('.')?.0 {
        "spec" => Some(
            "Flottille has no specs any more on this machine: those it held stay in its store, \
             unread",
        ),
        "autosubscriptions" => Some(
            "Flottille has no setting for the automatic subscriptions any more on this machine: a \
             session is always subscribed to its own pull request",
        ),
        _ => None,
    }
}

/// The class of `method`; none for a method the daemon does not answer.
pub fn class(method: &str) -> Option<Class> {
    METHODS
        .iter()
        .find(|(name, _)| *name == method)
        .map(|(_, class)| *class)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_method_is_catalogued_once() {
        for (i, (name, _)) in METHODS.iter().enumerate() {
            assert!(
                METHODS[i + 1..].iter().all(|(other, _)| other != name),
                "{name} is catalogued twice"
            );
        }
    }

    #[test]
    fn a_bot_is_read_and_driven_but_never_stopped_nor_started() {
        for method in ["bot.list", "bot.show", "bot.notebook", "bot.tasks"] {
            assert_eq!(class(method), Some(Read), "{method}");
        }
        for method in ["bot.create", "bot.set", "bot.send", "bot.remove"] {
            assert_eq!(class(method), Some(Drive), "{method}");
        }
        assert_eq!(class("bot.stop"), None);
        assert_eq!(class("bot.start"), None);
    }

    #[test]
    fn a_method_that_changes_nothing_is_read_and_any_other_drive() {
        assert_eq!(class("daemon.status"), Some(Read));
        assert_eq!(class("events.watch"), Some(Read));
        assert_eq!(class("agent.list"), Some(Read));
        assert_eq!(class("agent.send"), Some(Drive));
        assert_eq!(class("approval.approve"), Some(Drive));
        assert_eq!(class("daemon.stop"), Some(Drive));
    }

    #[test]
    fn what_a_session_page_writes_is_drive_and_what_it_reads_is_read() {
        // A viewer's device may read a conversation, its tree, its pictures and its requests, and
        // writes none of it: the machine refuses each write by this class (`docs/remote.md`, "Roles").
        for method in [
            "agent.send",
            "agent.upload",
            "agent.forget_file",
            "agent.send_now",
            "agent.answer",
            "agent.cancel",
            "agent.mode",
            "approval.approve",
            "approval.deny",
        ] {
            assert_eq!(class(method), Some(Drive), "{method}");
        }
        for method in [
            "agent.show",
            "agent.tree",
            "agent.image",
            "agent.file",
            "agent.list",
            "approval.list",
            "events.watch",
        ] {
            assert_eq!(class(method), Some(Read), "{method}");
        }
    }

    #[test]
    fn the_drafts_and_the_window_s_state_are_of_the_machine_alone() {
        // What the user left in the window is not read by a device that follows over a link.
        for method in [
            "draft.get",
            "draft.set",
            "draft.clear",
            "draft.list",
            "window.get",
            "window.set",
            "project.hide",
            "project.unhide",
            "project.hidden",
            "bot.hide",
            "bot.unhide",
            "bot.hidden",
        ] {
            assert_eq!(class(method), Some(Local), "{method}");
        }
    }

    #[test]
    fn every_method_that_starts_an_agent_is_a_launch() {
        for method in [
            "agent.start",
            "agent.run",
            "agent.resume",
            "agent.quota_resume",
            "agent.quota_try",
            "agent.account",
            "review.start",
        ] {
            assert!(launches(method), "{method}");
        }
        // A command, a message to a session that runs, a read: no agent starts.
        for method in ["task.run", "agent.send", "agent.list", "review.list"] {
            assert!(!launches(method), "{method}");
        }
        // Each launch is a method of the catalogue, and changes something.
        for method in LAUNCHES {
            assert_eq!(class(method), Some(Drive), "{method}");
        }
    }

    #[test]
    fn a_method_the_daemon_does_not_answer_has_no_class() {
        assert_eq!(class("agent.nope"), None);
        assert_eq!(class("agent"), None);
        assert_eq!(class(""), None);
    }
}

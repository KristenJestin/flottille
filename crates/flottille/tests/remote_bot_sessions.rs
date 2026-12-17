//! The sessions a bot launches on another machine (`docs/bots.md`, "The sessions it launches";
//! `docs/remote.md`, "Machines are one"): `agent_launch` with `machine`, a session led by the bot
//! there, which wakes it through the link as one of its machine does: when it reports, never at a
//! plain end of a turn. A hub served in the test on 127.0.0.1 and two daemons, each with its own
//! temporary HOME and XDG folders and fake agents.

use crate::remote_deliveries::script;
use crate::remote_launch::{
    Machine, a_while, allowing, done, eventually, id_in, launched, pc_and_server, prompted,
    server_user,
};

use crate::common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::json;

/// The bot Ada of `pc`, at home in `app`, in Full, once it answered its first message: its id and
/// its MCP session.
fn bot(pc: &Machine) -> (String, Mcp) {
    let made = pc
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "home": "app", "mode": "full"}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = pc.user.received_requests("session/new").len();
    pc.user
        .call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&pc.user, opened);
    eventually("the bot's answer", || pc.agent(&id)["state"] == "idle");
    (id, Mcp::initialize(&url, &authorization))
}

/// The wakes stored for `agent` on `machine`.
fn wakes(machine: &Machine, agent: &str) -> Vec<String> {
    Store::open_read_only(&machine.user.path("state/flottille/flottille.db"))
        .unwrap()
        .last_deliveries(agent, 64)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == "session-turn-ended")
        .map(|delivery| delivery.body)
        .collect()
}

/// The task `title` the bot adds, which a launch serves: its id (`Task 3 "…" added`).
pub fn task_for(mcp: &Mcp, title: &str) -> u64 {
    let added = mcp.call("bot_task", json!({"action": "add", "title": title}));
    assert!(!added.error, "{}", added.text);
    added.text["Task ".len()..]
        .split_whitespace()
        .next()
        .and_then(|id| id.parse().ok())
        .unwrap_or_else(|| panic!("no task id in {}", added.text))
}

/// The bot of `pc` launches a session on the server, led by it, started with `brief`: the bot's
/// id and the session's id there.
fn launched_by_bot(pc: &Machine, server: &Machine, brief: &str) -> (String, String) {
    let (bot, session, _) = launched_by_bot_with(pc, server, brief);
    (bot, session)
}

/// [`launched_by_bot`], with the bot's MCP session.
fn launched_by_bot_with(pc: &Machine, server: &Machine, brief: &str) -> (String, String, Mcp) {
    pc.wait_for_offer("server", 12);
    let (bot, mcp) = bot(pc);
    let task = task_for(&mcp, "Finish the export");
    let answer = launched(
        &mcp,
        json!({"kind": "led", "machine": "server", "task": task, "title": "Finish the export",
            "brief": brief}),
    );
    let session = id_in(done(&answer));
    prompted(server, brief);
    (bot, session, mcp)
}

#[test]
fn a_bot_launches_on_another_machine_and_its_session_s_report_wakes_it_through_the_link() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [
            {"mcp": {"tool": "report", "arguments": {"text": "The export is finished."}}},
            {"say": "The export is finished, CSV and JSON."}
        ]}]),
    );

    let (bot, session) = launched_by_bot(&pc, &server, "Finish the export.");

    eventually("the report's wake", || !wakes(&pc, &bot).is_empty());
    let woken = wakes(&pc, &bot).remove(0);
    assert!(woken.contains("it reported"), "{woken}");
    assert!(woken.contains(&session), "{woken}");
    // A root of the server's project there, led by the bot.
    let there = server.agent(&session);
    assert!(there["parent"].is_null(), "{there}");
    assert!(there["led_by"].is_string(), "{there}");
    assert_eq!(there["bot"], bot.as_str(), "{there}");
}

/// The session `session` of `server`: its workspace there works on the issue #5 of GitHub
/// `acme/app`, whose pull request #12 on its branch is open, as a round of the items read them.
fn pull_request_there(server: &Machine, session: &str) {
    eventually("its workspace on server", || {
        server.agent(session)["workspace"].is_string()
    });
    let workspace = server.agent(session)["workspace"]
        .as_str()
        .unwrap()
        .to_owned();
    let branch = server
        .user
        .call("workspace.list", json!({"project": "app"}))
        .unwrap()["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["name"] == workspace.as_str())
        .unwrap()["branch"]
        .as_str()
        .unwrap()
        .to_owned();
    let branch = branch.as_str();
    let repo = server.user.path("work/app");
    let bare = server.user.path("remotes/app.git");
    server.user.git(
        &server.user.path(""),
        &["init", "--quiet", "--bare", bare.to_str().unwrap()],
    );
    let remotes = server.user.git_output(&repo, &["remote"]);
    let set = match remotes.lines().any(|remote| remote == "origin") {
        true => "set-url",
        false => "add",
    };
    server
        .user
        .git(&repo, &["remote", set, "origin", bare.to_str().unwrap()]);
    server
        .user
        .git(&repo, &["push", "--quiet", "origin", "--all"]);
    server.user.git(&repo, &["fetch", "--quiet", "origin"]);
    server.user.git(
        &repo,
        &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
    );
    server
        .user
        .call(
            "project.set_settings",
            json!({"name": "app", "repositories": [{"path": ".",
                "forge": {"kind": "github", "repository": "acme/app"}}],
                "tracker": {"kind": "github", "repository": "."}}),
        )
        .unwrap();
    server.user.gh_script(json!({
        "issues": {"acme/app": {"5": {
            "number": 5, "title": "The export is slow", "state": "OPEN", "body": "What it is.",
            "url": "https://github.com/acme/app/issues/5",
            "createdAt": "2026-10-01T10:00:00Z", "updatedAt": "2999-01-01T00:00:00Z",
            "comments": []
        }}},
        "pulls": {"acme/app": {branch: {
            "number": 12, "title": "Export the report", "state": "OPEN", "isDraft": false,
            "headRefName": branch, "baseRefName": "main",
            "headRefOid": "0123456789abcdef0123456789abcdef01234567",
            "url": "https://github.com/acme/app/pull/12", "statusCheckRollup": [],
            "comments": [], "reviews": [], "updatedAt": "2999-02-01T00:00:02Z"
        }}}
    }));
    server
        .user
        .call("items.refresh", json!({"project": "app"}))
        .unwrap();
    server
        .user
        .call(
            "workspace.link_ticket",
            json!({"project": "app", "name": workspace, "ticket": "#5"}),
        )
        .unwrap();
}

#[test]
fn a_session_a_bot_launches_on_another_machine_is_attached_to_its_task_with_its_state() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()).with_fake_gh(), Some(""));
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]}]),
    );

    let (bot, session) = launched_by_bot(&pc, &server, "Finish the export.");

    let listed = pc.user.call("bot.tasks", json!({"bot": bot})).unwrap();
    let task = &listed["open"][0];
    assert_eq!(task["title"], "Finish the export", "{listed}");
    assert_eq!(task["sessions"][0]["id"], session.as_str(), "{listed}");
    // Its state is the one its machine says, as a session of this machine's is.
    eventually("its state from the server", || {
        let listed = pc.user.call("bot.tasks", json!({"bot": bot})).unwrap();
        let state = &listed["open"][0]["sessions"][0]["state"];
        state != "unknown" && state.is_string()
    });
    // Its pull request too, as the ghost of it here says it.
    pull_request_there(&server, &session);
    eventually("its pull request from the server", || {
        let listed = pc.user.call("bot.tasks", json!({"bot": bot})).unwrap();
        listed["open"][0]["sessions"][0]["pull_request"]["key"] == "#12"
    });
}

#[test]
fn a_plain_turn_of_a_bot_s_session_on_another_machine_does_not_wake_it() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]}]),
    );

    let (bot, session) = launched_by_bot(&pc, &server, "Finish the export.");

    eventually("its first turn there", || {
        server.agent(&session)["state"] == "idle"
    });
    a_while();
    assert!(wakes(&pc, &bot).is_empty(), "{:?}", wakes(&pc, &bot));
}

#[test]
fn a_bot_removed_its_session_on_another_machine_is_released_there_as_on_its_own() {
    let (_hub, pc, server) = pc_and_server(
        server_user(allowing()).with_env("FLOTTILLE_TEST_CLOCK", "1"),
        Some(""),
    );
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]}]),
    );
    let (bot, session) = launched_by_bot(&pc, &server, "Finish the export.");
    eventually("its first turn there", || {
        server.agent(&session)["state"] == "idle"
    });
    assert_eq!(server.agent(&session)["bot"], bot.as_str());

    pc.user.call("bot.remove", json!({"bot": bot})).unwrap();

    eventually("the server releases it", || {
        server.agent(&session)["bot"].is_null()
    });
    let there = server.agent(&session);
    assert!(there["led_by"].is_null(), "{there}");
    assert!(there["launched_by"].is_null(), "{there}");
    assert_eq!(there["state"], "idle", "{there}");
    let delivered = |kind: &str| {
        Store::open_read_only(&server.user.path("state/flottille/flottille.db"))
            .unwrap()
            .last_deliveries(&session, 64)
            .unwrap()
            .into_iter()
            .filter(|delivery| delivery.kind == kind)
            .count()
    };
    assert_eq!(delivered("unfollowed"), 0);
    // No reminder: no bot leads it any more.
    server
        .user
        .call("test.advance", json!({"ms": 11 * 60 * 1000}))
        .unwrap();
    a_while();
    assert_eq!(delivered("reminder"), 0);
    // A plain session of the user's: nothing refuses it for a bot.
    let detached = server.user.call("agent.detach", json!({"agent": session}));
    if let Err((_, why)) = detached {
        assert!(!why.contains("bot"), "{why}");
    }
}

#[test]
fn a_bot_of_another_machine_is_named_as_a_bot_in_session_read() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]}]),
    );
    let (ada, session, ada_mcp) = launched_by_bot_with(&pc, &server, "Finish the export.");
    eventually("its first turn there", || {
        server.agent(&session)["state"] == "idle"
    });
    // Bea, a bot of the server, reads the session Ada of pc wrote to.
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Bea", "look": {"colour": "#3b82f6"}, "home": "app", "mode": "full"}),
        )
        .unwrap();
    let bea = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = server.user.received_requests("session/new").len();
    server
        .user
        .call("bot.send", json!({"bot": bea, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&server.user, opened);
    eventually("Bea's answer", || server.agent(&bea)["state"] == "idle");
    let bea_mcp = Mcp::initialize(&url, &authorization);
    // Ada writes to it, from pc, as its pilot.
    done(&ada_mcp.call(
        "session_send",
        json!({"session": session, "text": "Keep the CSV header."}),
    ));

    eventually("Bea reads Ada's message framed as hers", || {
        let read = bea_mcp.call("session_read", json!({"session": session}));
        read.text.contains(&format!(
            "said by the bot Ada (agent {ada} of pc), with session_send"
        ))
    });
}

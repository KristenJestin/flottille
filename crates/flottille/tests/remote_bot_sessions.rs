//! The sessions a bot launches on another machine (`docs/bots.md`, "The sessions it launches";
//! `docs/remote.md`, "Machines are one"): `agent_launch` with `machine`, a session led by the bot
//! there, which wakes it through the link as one of its machine does: when it reports, never at a
//! plain end of a turn. A hub served in the test on 127.0.0.1 and two daemons, each with its own
//! temporary HOME and XDG folders and fake agents.

use crate::remote_asks::offline;
use crate::remote_deliveries::{off, on, prompts_with, script, stored_or_prompted};
use crate::remote_launch::{
    Machine, TestHub, a_while, allowing, done, eventually, id_in, launched, pc_and_server,
    pc_and_server_with, prompted, runner_user, server_user, sign_in, titled,
};
use crate::remote_session_tools::{NIGHT, approve, held, listed_on, user_session};

use crate::common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

/// The bot Ada of `pc`, in Full, once it answered its first message: its id and
/// its MCP session.
fn bot(pc: &Machine) -> (String, Mcp) {
    let made = pc
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full"}),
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
pub(crate) fn wakes(machine: &Machine, agent: &str) -> Vec<String> {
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
pub(crate) fn launched_by_bot(pc: &Machine, server: &Machine, brief: &str) -> (String, String) {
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
        json!({"kind": "led", "base": "as it is", "machine": "server", "task": task, "title": "Finish the export",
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

#[test]
fn a_led_session_s_report_reaches_its_bot_on_another_machine_with_its_text() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let report = format!(
        "The export is finished.\n\n```sh\nexport --csv\n```\n{}\nThe last line.",
        "\nOne more point was checked.".repeat(200)
    );
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [
            {"mcp": {"tool": "report", "arguments": {"text": report}}},
            {"say": "Reported."}
        ]}]),
    );

    let (bot, session, mcp) = launched_by_bot_with(&pc, &server, "Finish the export.");

    eventually("the report's wake", || !wakes(&pc, &bot).is_empty());
    let woken = wakes(&pc, &bot).remove(0);
    assert!(
        woken.contains(&format!("Its report:\n\n{report}")),
        "{woken}"
    );
    let read = mcp.call("session_read", json!({"session": session}));
    assert!(read.text.contains(&report), "{}", read.text);
}

#[test]
fn a_bot_launches_an_agent_of_its_own_on_another_machine_with_a_child_s_tools_there_as_here() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &server,
        json!([
            {"when": "Read the export code and say where the CSV is written.", "times": 1, "do": [
                {"mcp": {"tool": "ask", "arguments": {"question": "Which export?"}}},
                {"say": "Waiting."}]},
            {"when": "The one of the invoices.", "times": 1, "do": [
                {"mcp": {"tool": "report", "arguments": {"text": "In src/invoices.rs."}}},
                {"say": "Done."}]}
        ]),
    );
    pc.wait_for_offer("server", 12);
    let (_bot, mcp) = bot(&pc);

    let answer = launched(
        &mcp,
        json!({"kind": "child", "machine": "server", "title": "Read the export",
            "brief": "Read the export code and say where the CSV is written."}),
    );

    let text = done(&answer);
    assert!(text.contains("on server"), "{text}");
    let child = titled(&server, "Read the export");
    assert_eq!(id_in(text), child["id"].as_str().unwrap(), "{text}");
    prompted(
        &server,
        "Read the export code and say where the CSV is written.",
    );
    // A session's child there, with its tools: its question reaches the bot, which answers it.
    let id = child["id"].as_str().unwrap();
    let store = Store::open_read_only(&server.user.path("state/flottille/flottille.db")).unwrap();
    let tools = store.agent(id).unwrap().unwrap().tools;
    for tool in ["__run", "__fs_write", "__ask", "__report"] {
        assert!(tools.iter().any(|has| has.ends_with(tool)), "{tools:?}");
    }
    prompted(&pc, "Which export?");
    let sent = mcp.call(
        "agent_send",
        json!({"agent_id": id, "message": "The one of the invoices."}),
    );
    assert!(!sent.error, "{}", sent.text);
    prompted(&pc, "In src/invoices.rs.");
}

/// The session `session` of `server`: its workspace there works on the issue #5 of GitHub
/// `acme/app`, whose pull request #12 on its branch is open, as a round of the items read them:
/// that branch.
fn pull_request_there(server: &Machine, session: &str) -> String {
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
    branch.to_owned()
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
    let _ = pull_request_there(&server, &session);
    eventually("its pull request from the server", || {
        let listed = pc.user.call("bot.tasks", json!({"bot": bot})).unwrap();
        listed["open"][0]["sessions"][0]["pull_request"]["key"] == "#12"
    });
}

#[test]
fn a_bot_at_rest_while_its_session_on_another_machine_works_shows_waiting() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [
            {"hold": "release"}, {"say": "Working on it."}]}]),
    );

    let (bot, session) = launched_by_bot(&pc, &server, "Finish the export.");

    // Its session works on the server, the bot rests on the pc: waiting, as its machine says it.
    // What it told is seen, which its face would say first.
    let shown = |pc: &Machine| {
        let read = json!({"session": bot});
        pc.user.call("notifications.read", read).unwrap();
        pc.user.call("bot.show", json!({"bot": bot})).unwrap()["bot"].clone()
    };
    eventually("the bot waiting while its session works there", || {
        let shown = shown(&pc);
        shown["state"] == "at_rest" && shown["expression"] == "waiting"
    });
    std::fs::write(server.user.path("fake").join("release"), "").unwrap();
    eventually("its session at rest there", || {
        server.agent(&session)["state"] == "idle"
    });
    eventually("the bot awake again", || {
        shown(&pc)["expression"] == "awake"
    });
}

#[test]
fn a_bot_whose_session_on_another_machine_rests_while_its_sub_agent_works_shows_waiting() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &server,
        json!([
            {"when": "Finish the export.", "times": 1, "do": [
                {"mcp": {"tool": "agent_launch", "arguments": {"kind": "child",
                    "title": "Tests", "brief": "Run the export tests."}}},
                {"say": "Handed to a helper."}]},
            {"when": "Run the export tests.", "do": [{"hold": "release"},
                {"mcp": {"tool": "report", "arguments": {"text": "Green."}}}, {"say": "Green."}]}
        ]),
    );

    let (bot, session) = launched_by_bot(&pc, &server, "Finish the export.");

    // The session rests on the server, its sub-agent works: its tree works, the bot waits.
    // What it told is seen, which its face would say first.
    let shown = |pc: &Machine| {
        let read = json!({"session": bot});
        pc.user.call("notifications.read", read).unwrap();
        pc.user.call("bot.show", json!({"bot": bot})).unwrap()["bot"].clone()
    };
    eventually(
        "the session at rest there, the bot waiting for its sub-agent",
        || server.agent(&session)["state"] == "idle" && shown(&pc)["expression"] == "waiting",
    );
    assert_eq!(shown(&pc)["state"], "at_rest");
    std::fs::write(server.user.path("fake").join("release"), "").unwrap();
    eventually("the bot awake once its sub-agent is done", || {
        shown(&pc)["expression"] == "awake"
    });
}

#[test]
fn a_bot_whose_session_s_machine_goes_off_shows_its_face_again() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [
            {"hold": "release"}, {"say": "Working on it."}]}]),
    );

    let (bot, _session) = launched_by_bot(&pc, &server, "Finish the export.");
    // What it told is seen, which its face would say first.
    let shown = |pc: &Machine| {
        let read = json!({"session": bot});
        pc.user.call("notifications.read", read).unwrap();
        pc.user.call("bot.show", json!({"bot": bot})).unwrap()["bot"].clone()
    };
    eventually("the bot waiting while its session works there", || {
        shown(&pc)["expression"] == "waiting"
    });

    // The server goes off: what it said of its sessions says nothing any more, the face is said
    // again once its link is cleared, as a `bot.state` every client follows.
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    let waited = std::cell::Cell::new(false);
    pc.user.watch(&["--after", "0"]).until(|event| {
        let its = event["name"] == "bot.state" && event["data"]["bot"] == bot.as_str();
        if its && event["data"]["expression"] == "waiting" {
            waited.set(true);
        }
        its && waited.get() && event["data"]["expression"] == "awake"
    });
    assert_eq!(shown(&pc)["expression"], "awake");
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
            json!({"name": "Bea", "look": {"colour": "#3b82f6"}, "mode": "full"}),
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

#[test]
fn a_session_send_to_the_id_of_its_bot_of_another_machine_is_told_to_report_or_ask() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]}]),
    );
    let opened = server.user.received_requests("session/new").len();
    let (ada, _) = launched_by_bot(&pc, &server, "Finish the export.");
    let (url, authorization) = server_of(&server.user, opened);
    let session = Mcp::initialize(&url, &authorization);

    // Once the server lists the bots of pc.
    eventually("the way to its bot said", || {
        let refused = session.call("session_send", json!({"session": ada, "text": "Done."}));
        assert!(refused.error, "{}", refused.text);
        refused.text.contains("report your result with report")
            && refused.text.contains("ask what you need with ask")
    });
}

#[test]
fn a_bot_of_another_machine_s_message_names_it_by_its_name_alone_as_on_one_machine() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]}]),
    );
    let (ada, session, ada_mcp) = launched_by_bot_with(&pc, &server, "Finish the export.");
    eventually("its first turn there", || {
        server.agent(&session)["state"] == "idle"
    });

    done(&ada_mcp.call(
        "session_send",
        json!({"session": session, "text": "Keep the CSV header."}),
    ));

    let written = || {
        Store::open_read_only(&server.user.path("state/flottille/flottille.db"))
            .unwrap()
            .last_deliveries_of(&session, "session", 8)
            .unwrap()
            .into_iter()
            .map(|delivery| delivery.body)
            .find(|body| body.contains("Keep the CSV header."))
    };
    eventually("Ada's message there", || written().is_some());
    let written = written().unwrap();
    assert!(
        written.starts_with("Ada wrote to this session:"),
        "{written}"
    );
    assert!(!written.contains(&ada), "{written}");
    // The session works for Ada: it is not told who she is.
    assert!(!written.contains("is the user's bot"), "{written}");
    // Its first message there names it so too.
    let first = Store::open_read_only(&server.user.path("state/flottille/flottille.db"))
        .unwrap()
        .last_deliveries_of(&session, "launched", 8)
        .unwrap()
        .remove(0)
        .body;
    assert!(first.starts_with("Ada started this session"), "{first}");
    assert!(!first.contains(&ada), "{first}");
}

#[test]
fn a_session_a_bot_of_another_machine_launched_works_for_the_bot_and_is_not_told_about_the_user() {
    // pc never offers its bots by itself here: only what goes with the launch can name Ada.
    let pc_user = runner_user().with_env("FLOTTILLE_TEST_HOLD_BOTS_OFFER", "1");
    sign_in(&pc_user);
    let (_hub, pc, server) =
        pc_and_server_with("runner", pc_user, server_user(allowing()), Some(""));
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]}]),
    );
    server
        .user
        .call(
            "about.set",
            json!({"name": "Sam", "notes": "Talk to me in French."}),
        )
        .unwrap();
    pc.wait_for_offer("server", 12);
    let (_, mcp) = bot(&pc);
    // Launched right after the bot is made: pc's list of bots reaches the server before the
    // launch, on the same link, whatever its own pace.
    let task = task_for(&mcp, "Finish the export");

    let answer = launched(
        &mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "task": task, "title": "Finish the export",
            "brief": "Finish the export."}),
    );

    let session = id_in(done(&answer));
    prompted(&server, "Finish the export.");
    let told = Store::open_read_only(&server.user.path("state/flottille/flottille.db"))
        .unwrap()
        .agent(&session)
        .unwrap()
        .unwrap()
        .instructions;
    assert!(told.contains("You work for the bot Ada"), "{told}");
    assert!(!told.contains("# About the user"), "{told}");
    assert!(!told.contains("Talk to me in French."), "{told}");
}

#[test]
fn a_bot_s_launch_sent_again_on_the_link_kept_still_comes_after_its_bots() {
    // pc offers no bots by itself; its bot's sends wait while `held` exists, as one sent just as
    // both machines dial again.
    let pc_user = runner_user().with_env("FLOTTILLE_TEST_HOLD_BOTS_OFFER", "1");
    let held = pc_user.path("held-bot-send");
    let pc_user = pc_user.with_env("FLOTTILLE_TEST_HELD_BOT_SEND_FILE", held.to_str().unwrap());
    sign_in(&pc_user);
    let (_hub, pc, server) =
        pc_and_server_with("runner", pc_user, server_user(allowing()), Some(""));
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]}]),
    );
    pc.wait_for_offer("server", 12);
    let (_, mcp) = bot(&pc);
    let task = task_for(&mcp, "Finish the export");
    std::fs::write(&held, "").unwrap();
    let (answered, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let answer = launched(
            &mcp,
            json!({"kind": "led", "base": "as it is", "machine": "server", "task": task,
                "title": "Finish the export", "brief": "Finish the export."}),
        );
        let _ = answered.send(answer);
    });
    eventually("the bot's launch held", || {
        pc.log().contains("holds a bot's send")
    });

    // Both dial again: the link the launch was aimed at is let go for the new one, and what is
    // sent on it is turned away, the list of bots as the launch, which goes again on the link
    // kept.
    let links = |machine: &Machine, other: &str| {
        machine
            .log()
            .matches(&format!("linked to {other} (protocol "))
            .count()
    };
    let before = (links(&pc, "server"), links(&server, "pc"));
    let again = [pc.user.path("dial-again"), server.user.path("dial-again")];
    for file in &again {
        std::fs::write(file, "").unwrap();
    }
    eventually("a link made again", || {
        links(&pc, "server") > before.0 && links(&server, "pc") > before.1
    });
    for file in &again {
        let _ = std::fs::remove_file(file);
    }
    std::fs::remove_file(&held).unwrap();

    let answer = answer
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("the launch was not answered within a minute");
    let session = id_in(done(&answer));
    prompted(&server, "Finish the export.");
    let told = Store::open_read_only(&server.user.path("state/flottille/flottille.db"))
        .unwrap()
        .agent(&session)
        .unwrap()
        .unwrap()
        .instructions;
    assert!(told.contains("You work for the bot Ada"), "{told}");
}

// Tasks that do not move (`docs/bots.md`, "Tasks that do not move"): a session of another machine
// attached to a task moves it as one of this machine does.

const DAY: u64 = 24 * 60 * 60 * 1000;

/// `pc` and `server`, each on the test clock, which [`advance`] moves on both alike.
fn clocked() -> (TestHub, Machine, Machine) {
    let pc_user = runner_user().with_env("FLOTTILLE_TEST_CLOCK", "1");
    sign_in(&pc_user);
    let server = server_user(allowing()).with_env("FLOTTILLE_TEST_CLOCK", "1");
    pc_and_server_with("runner", pc_user, server, Some(""))
}

fn advance(machines: &[&Machine], ms: u64) {
    for machine in machines {
        machine
            .user
            .call("test.advance", json!({"ms": ms}))
            .unwrap();
    }
}

/// The wakes about a task that has not moved stored for the bot on `pc`.
/// A scripted report: a led session's turn that neither reports nor asks is reminded, a turn of
/// its own that would move the task.
fn reported(text: &str) -> Value {
    json!({"mcp": {"tool": "report", "arguments": {"text": text}}})
}

fn stale_wakes(pc: &Machine, bot: &str) -> Vec<String> {
    Store::open_read_only(&pc.user.path("state/flottille/flottille.db"))
        .unwrap()
        .last_deliveries(bot, 64)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == "task-stale")
        .map(|delivery| delivery.body)
        .collect()
}

/// The session `session` of `server` as `pc` last kept its list: its state and its last exchange.
fn listed(pc: &Machine, session: &str) -> Option<(String, u64)> {
    Store::open_read_only(&pc.user.path("state/flottille/flottille.db"))
        .unwrap()
        .machine_sessions()
        .unwrap()
        .into_iter()
        .flat_map(|(_, _, list, _)| list["sessions"].as_array().cloned().unwrap_or_default())
        .find(|listed| listed["id"] == session)
        .map(|listed| {
            (
                listed["state"].as_str().unwrap_or_default().to_owned(),
                listed["exchanged_at"].as_u64().unwrap_or_default(),
            )
        })
}

fn turns_there(server: &Machine, session: &str) -> usize {
    Store::open_read_only(&server.user.path("state/flottille/flottille.db"))
        .unwrap()
        .last_agent_events(session, "agent.turn_ended", 200)
        .unwrap()
        .len()
}

/// The bot of `pc`, its task "Finish the export" in progress, and the session it leads for it on
/// `server`, its first turn ended: the session's id there and the task's id.
fn led_for_a_task(pc: &Machine, server: &Machine, mcp: &Mcp) -> (String, u64) {
    let task = task_for(mcp, "Finish the export");
    let moved = mcp.call(
        "bot_task",
        json!({"action": "update", "task": task, "state": "in_progress"}),
    );
    assert!(!moved.error, "{}", moved.text);
    let answer = launched(
        mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "task": task,
            "title": "Finish the export", "brief": "Finish the export."}),
    );
    let session = id_in(done(&answer));
    prompted(server, "Finish the export.");
    eventually("its first turn there", || {
        turns_there(server, &session) == 1
    });
    eventually("its turn in pc's list", || {
        listed(pc, &session).is_some_and(|(state, _)| state == "idle")
    });
    (session, task)
}

/// Another turn of `session` on `server`, which `pc` hears of in its list.
fn another_turn(pc: &Machine, server: &Machine, session: &str) {
    let before = listed(pc, session).unwrap().1;
    let turns = turns_there(server, session);
    server
        .user
        .call(
            "agent.send",
            json!({"agent": session, "message": "Cover the logout."}),
        )
        .unwrap();
    eventually("its turn there", || {
        turns_there(server, session) == turns + 1
    });
    eventually("its turn in pc's list", || {
        listed(pc, session).is_some_and(|(state, at)| state == "idle" && at > before)
    });
}

#[test]
fn a_turn_of_a_session_on_another_machine_attached_to_a_task_counts_as_movement() {
    let (_hub, pc, server) = clocked();
    script(
        &server,
        json!([
            {"when": "Finish the export.", "do": [reported("On it."), {"say": "On it."}]},
            {"when": "Cover the logout.", "do": [reported("Covered."), {"say": "Covered."}]}
        ]),
    );
    pc.wait_for_offer("server", 12);
    let (bot, mcp) = bot(&pc);
    let (session, _) = led_for_a_task(&pc, &server, &mcp);

    advance(&[&pc, &server], 2 * DAY);
    another_turn(&pc, &server, &session);
    advance(&[&pc, &server], DAY + 60_000);

    assert!(stale_wakes(&pc, &bot).is_empty());
    // Three days after its turn, it has not moved.
    advance(&[&pc, &server], 2 * DAY);
    assert_eq!(stale_wakes(&pc, &bot).len(), 1);
}

#[test]
fn a_session_on_another_machine_that_ended_keeps_its_last_turn_as_the_task_s_movement() {
    let (_hub, pc, server) = clocked();
    script(
        &server,
        json!([
            {"when": "Finish the export.", "do": [reported("On it."), {"say": "On it."}]},
            {"when": "Cover the logout.", "do": [reported("Covered."), {"say": "Covered."}]}
        ]),
    );
    pc.wait_for_offer("server", 12);
    let (bot, mcp) = bot(&pc);
    let (session, _) = led_for_a_task(&pc, &server, &mcp);
    advance(&[&pc, &server], 2 * DAY);
    another_turn(&pc, &server, &session);
    // Its turn seen, then it ends there and leaves the list.
    advance(&[&pc], 60_000);
    server
        .user
        .call("agent.stop", json!({"agent": session}))
        .unwrap();
    eventually("it leaves pc's list", || listed(&pc, &session).is_none());

    advance(&[&pc, &server], DAY + 60_000);
    assert!(stale_wakes(&pc, &bot).is_empty());

    advance(&[&pc, &server], 2 * DAY);
    let woken = stale_wakes(&pc, &bot);
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(
        woken[0].contains("\"Finish the export\" has not moved for 3 days"),
        "{}",
        woken[0]
    );
}

#[test]
fn a_session_running_on_a_machine_that_went_off_counts_from_its_last_turn() {
    let (_hub, pc, server) = clocked();
    script(
        &server,
        json!([
            {"when": "Finish the export.", "do": [reported("On it."), {"say": "On it."}]},
            {"when": "Cover the logout.", "do": [{"hang": true}]}
        ]),
    );
    pc.wait_for_offer("server", 12);
    let (bot, mcp) = bot(&pc);
    let (session, _) = led_for_a_task(&pc, &server, &mcp);
    server
        .user
        .call(
            "agent.send",
            json!({"agent": session, "message": "Cover the logout."}),
        )
        .unwrap();
    eventually("it runs in pc's list", || {
        listed(&pc, &session).is_some_and(|(state, _)| state == "running")
    });

    // Its machine goes off: pc keeps its last list, which says it runs.
    let stopped = server.user.run(&["daemon", "stop"]);
    assert!(stopped.status.success(), "{}", server.log());
    a_while();
    assert_eq!(listed(&pc, &session).unwrap().0, "running");

    advance(&[&pc], 3 * DAY + 60_000);

    // The sweep that runs every few seconds finds it once the link knows the machine off.
    eventually("the wake", || !stale_wakes(&pc, &bot).is_empty());
    assert_eq!(stale_wakes(&pc, &bot).len(), 1);
}

// A stopped task's handoff across machines (#2077; `docs/bots.md`, "Its tasks"): the bot's stop
// reaches the session's machine, which asks it for its handoff by the same code as for a bot of its
// own, and the handoff is kept on the task on the bot's machine.

/// What the session there reports as its handoff.
const HANDOFF: &str = "Done: the CSV. Left: the JSON. Pull request #12 open, CI running.";

/// The bot's task of `pc`, as `bot.tasks` gives it there.
fn the_task(pc: &Machine, bot: &str) -> serde_json::Value {
    pc.user.call("bot.tasks", json!({"bot": bot})).unwrap()["open"][0].clone()
}

#[test]
fn a_session_on_another_machine_its_bot_stops_writes_a_handoff_kept_on_the_task() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &server,
        json!([
            {"when": "Write your handoff", "do": [
                {"mcp": {"tool": "report", "arguments": {"text": HANDOFF}}},
                {"say": "Handed off."}
            ]},
            {"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]}
        ]),
    );
    let (bot, session, mcp) = launched_by_bot_with(&pc, &server, "Finish the export.");
    eventually("its first turn there", || {
        server.agent(&session)["state"] == "idle"
    });

    let stop = mcp.call("agent_stop", json!({"agent_id": session}));

    assert!(done(&stop).contains("handoff"), "{}", stop.text);
    prompted(&server, "Write your handoff");
    eventually("the handoff kept here", || {
        the_task(&pc, &bot)["handoff"]["state"] == "written"
    });
    let task = the_task(&pc, &bot);
    assert_eq!(task["handoff"]["text"], HANDOFF, "{task}");
    assert_eq!(task["handoff"]["session"], session.as_str(), "{task}");
    eventually("the session's end there", || {
        server.agent(&session)["state"] == "ended"
    });
}

const SECRET: &str = "hunter2-hunter2";
const MASKED: &str = "Done: the CSV, signed with [masked].";

/// A session of the server its bot stopped, whose handoff waits for the `.env` of its place, a link
/// to itself, until [`readable`].
struct Waiting {
    _hub: TestHub,
    pc: Machine,
    server: Machine,
    bot: String,
    mcp: Mcp,
    secrets: std::path::PathBuf,
}

impl Waiting {
    fn new() -> Waiting {
        let server = server_user(allowing()).with_env("FLOTTILLE_TEST_AGAIN_MS", "300");
        let (_hub, pc, server) = pc_and_server(server, Some(""));
        script(
            &server,
            json!([
                {"when": "Write your handoff", "do": [
                    {"mcp": {"tool": "report", "arguments": {
                        "text": format!("Done: the CSV, signed with {SECRET}.")}}}
                ]}
            ]),
        );
        let (bot, first, mcp) = launched_by_bot_with(&pc, &server, "Finish the export.");
        eventually("its first turn there", || {
            server.agent(&first)["state"] == "idle"
        });
        let folder = server.agent(&first)["folder"].as_str().unwrap().to_owned();
        let secrets = std::path::Path::new(&folder).join(".env");
        std::os::unix::fs::symlink(".env", &secrets).unwrap();
        done(&mcp.call("agent_stop", json!({"agent_id": first})));
        let waiting = Waiting {
            _hub,
            pc,
            server,
            bot,
            mcp,
            secrets,
        };
        eventually("the handoff said to wait here", || {
            waiting.kept()["text"]
                .to_string()
                .contains("cannot be shown yet")
        });
        waiting
    }

    /// What the task keeps of the handoff.
    fn kept(&self) -> Value {
        the_task(&self.pc, &self.bot)["handoff"].clone()
    }

    /// The next session the bot launches there for the task.
    fn next(&self) -> String {
        let task = the_task(&self.pc, &self.bot)["id"].clone();
        let next = json!({"kind": "led", "base": "as it is", "machine": "server", "task": task,
            "title": "Finish it", "brief": "Take the export up again."});
        id_in(done(&launched(&self.mcp, next)))
    }

    fn attached(&self, session: &str) -> bool {
        let sessions = &the_task(&self.pc, &self.bot)["sessions"];
        sessions.to_string().contains(session)
    }

    fn readable(&self) {
        // In one step: never seen missing.
        let written = self.secrets.with_file_name("written");
        std::fs::write(&written, format!("WHERE={SECRET}\n")).unwrap();
        std::fs::rename(written, &self.secrets).unwrap();
    }

    fn nothing_in_clear(&self) {
        for machine in [&self.pc, &self.server] {
            assert_eq!(stored_or_prompted(machine, SECRET), 0, "shown in clear");
        }
    }
}

#[test]
fn a_handoff_written_in_a_silent_place_there_reaches_the_task_and_its_next_session_masked() {
    let waiting = Waiting::new();
    let next = waiting.next();
    prompted(&waiting.server, "Take the export up again.");
    eventually("the next one on the task", || waiting.attached(&next));

    waiting.readable();

    prompted(&waiting.server, MASKED);
    assert_eq!(waiting.kept()["text"], MASKED);
    waiting.nothing_in_clear();
}

#[test]
fn the_words_of_a_handoff_that_come_during_a_launch_are_given_once_to_its_session() {
    let waiting = Waiting::new();
    // What the server answers of the launch is slow to be recorded here.
    let slow = waiting.pc.user.path("slow-call");
    std::fs::write(&slow, "").unwrap();
    let next = std::thread::scope(|scope| {
        let launching = scope.spawn(|| waiting.next());
        prompted(&waiting.server, "Take the export up again.");
        waiting.readable();
        eventually("the words kept", || waiting.kept()["text"] == MASKED);
        assert_eq!(prompts_with(&waiting.server, MASKED), 0);
        std::fs::remove_file(&slow).unwrap();
        launching.join().unwrap()
    });

    prompted(&waiting.server, MASKED);
    assert!(waiting.attached(&next));
    a_while();
    assert_eq!(prompts_with(&waiting.server, MASKED), 1);
    waiting.nothing_in_clear();
}

#[test]
fn a_handoff_whose_words_a_stop_of_flottille_there_lost_is_said_lost_to_the_bot_s_machine() {
    let waiting = Waiting::new();
    let next = waiting.next();
    prompted(&waiting.server, "Take the export up again.");
    eventually("the next one on the task", || waiting.attached(&next));

    off(&waiting.server);
    on(&waiting.server);

    eventually("the handoff said lost here", || {
        waiting.kept()["state"] == "none"
    });
    let why = waiting.kept()["why"].to_string();
    assert!(why.contains("Flottille stopped before"), "{why}");
    prompted(&waiting.server, "does not come: Flottille stopped before");
    waiting.nothing_in_clear();
}

#[test]
fn a_ci_ending_there_after_its_bot_stopped_the_session_reaches_the_bot_about_its_task() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()).with_fake_gh(), Some(""));
    script(
        &server,
        json!([
            {"when": "Write your handoff", "do": [
                {"mcp": {"tool": "report", "arguments": {"text": HANDOFF}}}
            ]},
            {"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]}
        ]),
    );
    let opened = server.user.received_requests("session/new").len();
    let (bot, session, mcp) = launched_by_bot_with(&pc, &server, "Finish the export.");
    let branch = pull_request_there(&server, &session);
    let pull = |rollup: serde_json::Value, at: &str| {
        json!({"pulls": {"acme/app": {branch.as_str(): {
            "number": 12, "title": "Export the report", "state": "OPEN", "isDraft": false,
            "headRefName": branch, "baseRefName": "main",
            "headRefOid": "0123456789abcdef0123456789abcdef01234567",
            "url": "https://github.com/acme/app/pull/12", "statusCheckRollup": rollup,
            "comments": [], "reviews": [], "updatedAt": at
        }}}})
    };
    let check = |status: &str, conclusion: &str| {
        json!([{"__typename": "CheckRun", "name": "test", "status": status,
            "conclusion": conclusion,
            "detailsUrl": "https://github.com/acme/app/actions/runs/900/job/456"}])
    };
    server
        .user
        .gh_script(pull(check("IN_PROGRESS", ""), "2999-02-01T00:00:03Z"));
    server
        .user
        .call("items.refresh", json!({"project": "app"}))
        .unwrap();
    // The session there waits on its checks, as it was told to.
    let (url, authorization) = server_of(&server.user, opened);
    let there = Mcp::initialize(&url, &authorization);
    let subscribed = there.call(
        "forge",
        json!({"action": "subscribe", "events": ["checks"]}),
    );
    assert!(!subscribed.error, "{}", subscribed.text);
    let task = the_task(&pc, &bot)["id"].as_u64().unwrap();

    done(&mcp.call("agent_stop", json!({"agent_id": session})));
    eventually("the session's end there", || {
        server.agent(&session)["state"] == "ended"
    });
    server
        .user
        .gh_script(pull(check("COMPLETED", "FAILURE"), "2999-02-01T00:00:04Z"));
    server
        .user
        .call("items.refresh", json!({"project": "app"}))
        .unwrap();

    let about = format!("About your task {task} \"Finish the export\"");
    let news = || {
        Store::open_read_only(&pc.user.path("state/flottille/flottille.db"))
            .unwrap()
            .last_deliveries(&bot, 64)
            .unwrap()
            .into_iter()
            .filter(|delivery| delivery.kind == "subscription")
            .map(|delivery| delivery.body)
            .collect::<Vec<_>>()
    };
    eventually("the checks' end here, for the bot", || !news().is_empty());
    let news = news();
    assert!(news[0].contains(&about), "{news:?}");
    assert!(news[0].contains("pull request #12"), "{news:?}");
}

// What a stopped task leaves the bot across machines survives their stops (#2084): what waits for
// the bot's machine is kept on the session's, through a stop of its daemon, and sent once the link
// is back; and the task's subscriptions follow its next session wherever it runs.

/// GitHub's pull request #12 of `acme/app` on `branch`, its checks `rollup`, as of `at`.
fn pull_on(branch: &str, rollup: serde_json::Value, at: &str) -> serde_json::Value {
    json!({"pulls": {"acme/app": {branch: {
        "number": 12, "title": "Export the report", "state": "OPEN", "isDraft": false,
        "headRefName": branch, "baseRefName": "main",
        "headRefOid": "0123456789abcdef0123456789abcdef01234567",
        "url": "https://github.com/acme/app/pull/12", "statusCheckRollup": rollup,
        "comments": [], "reviews": [], "updatedAt": at
    }}}})
}

/// The checks of the pull request: one, `status`, ended with `conclusion`.
fn checks(status: &str, conclusion: &str) -> serde_json::Value {
    json!([{"__typename": "CheckRun", "name": "test", "status": status,
        "conclusion": conclusion,
        "detailsUrl": "https://github.com/acme/app/actions/runs/900/job/456"}])
}

/// The forge of `machine` reads `pull` in its next round of the items, run now.
fn forge_says(machine: &Machine, pull: serde_json::Value) {
    machine.user.gh_script(pull);
    machine
        .user
        .call("items.refresh", json!({"project": "app"}))
        .unwrap();
}

/// What the subscriptions delivered to `agent` on `machine`.
fn subscription_news(machine: &Machine, agent: &str) -> Vec<String> {
    Store::open_read_only(&machine.user.path("state/flottille/flottille.db"))
        .unwrap()
        .last_deliveries(agent, 64)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == "subscription")
        .map(|delivery| delivery.body)
        .collect()
}

/// The session `session` of `server`, whose agent's MCP session is the one opened after `opened`,
/// waits on the checks of its pull request, in progress.
fn waiting_on_checks(server: &Machine, session: &str, opened: usize) -> String {
    let branch = pull_request_there(server, session);
    forge_says(
        server,
        pull_on(&branch, checks("IN_PROGRESS", ""), "2999-02-01T00:00:03Z"),
    );
    let (url, authorization) = server_of(&server.user, opened);
    let there = Mcp::initialize(&url, &authorization);
    let subscribed = there.call(
        "forge",
        json!({"action": "subscribe", "events": ["checks"]}),
    );
    assert!(!subscribed.error, "{}", subscribed.text);
    branch
}

#[test]
fn a_handoff_and_a_ci_ending_waiting_for_the_bot_s_machine_survive_a_stop_of_the_session_s() {
    use crate::remote_deliveries::{off, on};
    let (_hub, pc, server) = pc_and_server(server_user(allowing()).with_fake_gh(), Some(""));
    script(
        &server,
        json!([
            {"when": "Write your handoff", "do": [
                {"hold": "release"},
                {"mcp": {"tool": "report", "arguments": {"text": HANDOFF}}}
            ]},
            {"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]}
        ]),
    );
    let opened = server.user.received_requests("session/new").len();
    let (bot, session, mcp) = launched_by_bot_with(&pc, &server, "Finish the export.");
    let branch = waiting_on_checks(&server, &session, opened);
    let task = the_task(&pc, &bot)["id"].as_u64().unwrap();
    done(&mcp.call("agent_stop", json!({"agent_id": session})));
    prompted(&server, "Write your handoff");
    eventually("the handoff asked, said here", || {
        the_task(&pc, &bot)["handoff"]["state"] == "asked"
    });

    // The bot's machine goes off; the session's daemon stops while the session writes its
    // handoff, which it is let finish, and starts again.
    off(&pc);
    let release = server.user.path("fake/release");
    let releasing = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(2));
        std::fs::write(release, "").unwrap();
    });
    crate::remote_launch::restarted(&server);
    releasing.join().unwrap();
    eventually("the session's end there", || {
        server.agent(&session)["state"] == "ended"
    });
    // Its checks end while the bot's machine is still off.
    forge_says(
        &server,
        pull_on(
            &branch,
            checks("COMPLETED", "FAILURE"),
            "2999-02-01T00:00:04Z",
        ),
    );
    a_while();
    on(&pc);
    pc.wait_for("server");

    eventually("the handoff kept here", || {
        the_task(&pc, &bot)["handoff"]["state"] == "written"
    });
    assert_eq!(the_task(&pc, &bot)["handoff"]["text"], HANDOFF);
    let about = format!("About your task {task} \"Finish the export\"");
    eventually("the checks' end here, for the bot", || {
        !subscription_news(&pc, &bot).is_empty()
    });
    let news = subscription_news(&pc, &bot);
    assert!(news[0].contains(&about), "{news:?}");
    assert!(news[0].contains("pull request #12"), "{news:?}");
}

#[test]
fn a_stopped_task_s_subscriptions_follow_its_next_session_on_another_machine() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()).with_fake_gh(), Some(""));
    script(
        &server,
        json!([
            {"when": "Write your handoff", "do": [
                {"mcp": {"tool": "report", "arguments": {"text": HANDOFF}}}
            ]},
            {"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]}
        ]),
    );
    let opened = server.user.received_requests("session/new").len();
    let (bot, session, mcp) = launched_by_bot_with(&pc, &server, "Finish the export.");
    let branch = waiting_on_checks(&server, &session, opened);
    let task = the_task(&pc, &bot)["id"].as_u64().unwrap();
    done(&mcp.call("agent_stop", json!({"agent_id": session})));
    eventually("the session's end there", || {
        server.agent(&session)["state"] == "ended"
    });
    eventually("the handoff kept here", || {
        the_task(&pc, &bot)["handoff"]["state"] == "written"
    });

    // The bot takes the task up with a new session on its own machine.
    let answer = launched(
        &mcp,
        json!({"kind": "led", "project": "app", "task": task, "title": "Finish the export",
            "brief": "Take the export up."}),
    );
    let next = id_in(done(&answer));
    prompted(&pc, "Take the export up.");
    a_while();
    forge_says(
        &server,
        pull_on(
            &branch,
            checks("COMPLETED", "FAILURE"),
            "2999-02-01T00:00:04Z",
        ),
    );

    eventually("the checks' end, for the new session", || {
        !subscription_news(&pc, &next).is_empty()
    });
    let news = subscription_news(&pc, &next);
    assert!(news[0].contains("pull request #12"), "{news:?}");
    assert!(!news[0].contains("About your task"), "{news:?}");
    assert!(subscription_news(&pc, &bot).is_empty());
}

#[test]
fn a_stopped_task_s_subscriptions_on_the_bot_s_machine_follow_its_next_session_on_another() {
    let pc_user = runner_user().with_fake_gh();
    sign_in(&pc_user);
    let (_hub, pc, server) =
        pc_and_server_with("runner", pc_user, server_user(allowing()), Some(""));
    script(
        &pc,
        json!([
            {"when": "Write your handoff", "do": [
                {"mcp": {"tool": "report", "arguments": {"text": HANDOFF}}}
            ]},
            {"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]}
        ]),
    );
    pc.wait_for_offer("server", 12);
    let (bot, mcp) = bot(&pc);
    let task = task_for(&mcp, "Finish the export");
    // The task's first session runs on the bot's own machine, waiting on its checks.
    let opened = pc.user.received_requests("session/new").len();
    let answer = launched(
        &mcp,
        json!({"kind": "led", "project": "app", "base": "base branch", "new_workspace": "export", "task": task,
            "title": "Finish the export", "brief": "Finish the export."}),
    );
    let session = id_in(done(&answer));
    prompted(&pc, "Finish the export.");
    let branch = waiting_on_checks(&pc, &session, opened);
    done(&mcp.call("agent_stop", json!({"agent_id": session})));
    eventually("the session's end", || {
        pc.agent(&session)["state"] == "ended"
    });
    eventually("the handoff kept", || {
        the_task(&pc, &bot)["handoff"]["state"] == "written"
    });

    // The bot takes the task up with a new session on the server.
    let answer = launched(
        &mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "task": task, "title": "Finish the export",
            "brief": "Take the export up."}),
    );
    let next = id_in(done(&answer));
    prompted(&server, "Take the export up.");
    // The session there waits for what this machine watches for it (#2231).
    eventually("what it waits for in its row", || {
        row(&mcp, &next).contains("waiting for pull request #12")
    });
    forge_says(
        &pc,
        pull_on(
            &branch,
            checks("COMPLETED", "FAILURE"),
            "2999-02-01T00:00:04Z",
        ),
    );

    eventually("the checks' end, for the new session there", || {
        !subscription_news(&server, &next).is_empty()
    });
    let news = subscription_news(&server, &next);
    assert!(news[0].contains("pull request #12"), "{news:?}");
    assert!(!news[0].contains("About your task"), "{news:?}");
    assert!(subscription_news(&pc, &bot).is_empty());
}

/// The bot of `pc`, whose clock the test moves, and its agent on the server, whose question
/// waits; once answered, that agent works on and says nothing: the bot's id, its MCP session and
/// the agent's id there.
fn agent_asking_there() -> (TestHub, Machine, Machine, String, Mcp, String) {
    let (hub, pc, server) = pc_and_server_with(
        "runner",
        runner_user().with_env("FLOTTILLE_TEST_CLOCK", "1"),
        server_user(allowing()),
        Some(""),
    );
    script(
        &server,
        json!([
            {"when": "Read the export code.", "times": 1, "do": [
                {"mcp": {"tool": "ask", "arguments": {"question": "Which export?"}}},
                {"say": "Waiting."}]},
            {"when": "The CSV one.", "times": 1, "do": [{"hold": "release"}]}
        ]),
    );
    script(
        &pc,
        json!([{"when": "FULL", "times": 1, "do": [
            {"say": "A long piece of work."},
            {"usage": {"used": 150_000, "size": 200_000}}]}]),
    );
    pc.wait_for_offer("server", 12);
    let (id, mcp) = bot(&pc);
    let answer = launched(
        &mcp,
        json!({"kind": "child", "machine": "server", "title": "Read the export",
            "brief": "Read the export code."}),
    );
    let agent = id_in(done(&answer));
    prompted(&pc, "Which export?");
    eventually("the bot at rest", || pc.agent(&id)["state"] == "idle");
    (hub, pc, server, id, mcp, agent)
}

const REMINDED: &str = "[flottille:children-status]";

fn prompt_of(machine: &Machine, text: &str) -> String {
    prompted(machine, text);
    machine
        .prompts()
        .into_iter()
        .find(|prompt| prompt.contains(text))
        .unwrap()
}

#[test]
fn a_bot_is_reminded_of_its_agent_of_another_machine_whose_question_waits() {
    let (_hub, pc, _server, _, _mcp, agent) = agent_asking_there();

    advance(&[&pc], 21 * 60 * 1000);

    let told = prompt_of(&pc, REMINDED);
    assert!(told.contains(&agent), "{told}");
    assert!(told.contains("on server: "), "{told}");
    assert!(told.contains("its question to you"), "{told}");
}

#[test]
fn an_agent_of_another_machine_that_was_answered_is_not_said_to_wait() {
    let (_hub, pc, server, id, mcp, agent) = agent_asking_there();
    let sent = mcp.call(
        "agent_send",
        json!({"agent_id": agent, "message": "The CSV one."}),
    );
    assert!(!sent.error, "{}", sent.text);
    prompted(&server, "The CSV one.");
    eventually("the bot at rest", || pc.agent(&id)["state"] == "idle");

    advance(&[&pc], 21 * 60 * 1000);

    let told = prompt_of(&pc, REMINDED);
    assert!(told.contains(&agent), "{told}");
    assert!(!told.contains("its question to you"), "{told}");
}

#[test]
fn an_agent_of_a_machine_that_is_off_wakes_nobody_and_a_compaction_says_it_is_off() {
    let (_hub, pc, server, id, _mcp, agent) = agent_asking_there();
    off(&server);
    offline(&pc, "server");

    for _ in 0..3 {
        advance(&[&pc], 161 * 60 * 1000);
        a_while();
    }
    let reminded = pc.prompts().iter().any(|p| p.contains(REMINDED));
    assert!(!reminded, "{:#?}", pc.prompts());

    pc.user
        .call("bot.send", json!({"bot": id, "message": "FULL"}))
        .unwrap();
    let told = prompt_of(&pc, "Your agents that run");
    assert!(told.contains(&agent), "{told}");
    assert!(told.contains("on server, which is off"), "{told}");
}

#[test]
fn a_compaction_says_the_state_of_a_task_s_session_on_a_machine_that_is_off() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]}]),
    );
    script(
        &pc,
        json!([{"when": "FULL", "times": 1, "do": [
            {"say": "A long piece of work."},
            {"usage": {"used": 150_000, "size": 200_000}}]}]),
    );
    let (bot, session) = launched_by_bot(&pc, &server, "Finish the export.");
    eventually("its session at rest there", || {
        let listed = pc.user.call("bot.tasks", json!({"bot": bot})).unwrap();
        listed["open"][0]["sessions"][0]["state"] == "idle"
    });
    off(&server);
    offline(&pc, "server");

    pc.user
        .call("bot.send", json!({"bot": bot, "message": "FULL"}))
        .unwrap();

    let told = prompt_of(&pc, "Before Flottille compacts your conversation");
    // The prompt is read as JSON, its quotes escaped.
    let line =
        format!("session {session} \\\"Finish the export\\\": idle, on server, which is off");
    assert!(told.contains(&line), "{line}: {told}");
}

// A session that waits for something is not idle, wherever it runs (#2231).

#[test]
fn a_session_on_another_machine_that_follows_a_pull_request_is_not_idle() {
    let pc_user = runner_user().with_env("FLOTTILLE_TEST_CLOCK", "1");
    sign_in(&pc_user);
    let server = server_user(allowing())
        .with_fake_gh()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    let (_hub, pc, server) = pc_and_server_with("runner", pc_user, server, Some(""));
    script(
        &server,
        json!([
            {"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]},
            {"when": "Cover the logout.", "do": [{"say": "I wait for the checks."}]}
        ]),
    );
    let opened = server.user.received_requests("session/new").len();
    let (bot, session, mcp) = launched_by_bot_with(&pc, &server, "Finish the export.");
    eventually("its first turn there", || {
        turns_there(&server, &session) == 1
    });
    waiting_on_checks(&server, &session, opened);
    another_turn(&pc, &server, &session);

    advance(&[&pc, &server], 11 * 60 * 1000);
    a_while();
    advance(&[&pc, &server], 11 * 60 * 1000);
    a_while();

    let reminded = Store::open_read_only(&server.user.path("state/flottille/flottille.db"))
        .unwrap()
        .last_deliveries_of(&session, "reminder", 8)
        .unwrap();
    assert!(reminded.is_empty(), "{reminded:?}");
    assert!(wakes(&pc, &bot).is_empty(), "{:?}", wakes(&pc, &bot));
    eventually("what it waits for in its row here", || {
        row(&mcp, &session).contains("waiting for #12: checks")
    });
}

/// The line of `session` in what the bot's `sessions` lists, empty while it is not listed.
fn row(mcp: &Mcp, session: &str) -> String {
    mcp.call("sessions", json!({}))
        .text
        .lines()
        .find(|line| line.contains(session))
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn a_session_waits_for_its_agent_on_another_machine_while_it_goes_on_and_no_longer() {
    let (_hub, pc, server) = clocked();
    script(
        &pc,
        json!([{"when": "Finish the export.", "times": 1, "do": [
            {"mcp": {"tool": "agent_launch", "arguments": {"kind": "child", "machine": "server",
                "title": "Its tests", "brief": "Run the export tests."}}},
            {"say": "My agent runs the tests."}]}]),
    );
    script(
        &server,
        json!([{"when": "Run the export tests.", "times": 1, "do": [{"hold": "release"}]}]),
    );
    pc.wait_for_offer("server", 12);
    let (_, mcp) = bot(&pc);
    let task = task_for(&mcp, "Finish the export");
    let answer = launched(
        &mcp,
        json!({"kind": "led", "project": "app", "task": task, "title": "Finish the export",
            "brief": "Finish the export."}),
    );
    let session = id_in(done(&answer));
    prompted(&server, "Run the export tests.");
    eventually("the session at rest, its agent at work there", || {
        row(&mcp, &session).contains("waiting for its agents: Its tests")
    });

    // Its agent ends its turns with no report: it sits idle there, and is no wait.
    crate::remote_deliveries::release(&server);

    eventually("the session waits for nothing", || {
        pc.agent(&session)["state"] == "idle" && !row(&mcp, &session).contains("waiting for")
    });
}

#[test]
fn an_agent_on_a_machine_that_left_is_not_waited_for() {
    let (_hub, pc, server) = clocked();
    script(
        &pc,
        json!([{"when": "Finish the export.", "times": 1, "do": [
            {"mcp": {"tool": "agent_launch", "arguments": {"kind": "child", "machine": "server",
                "title": "Its tests", "brief": "Run the export tests."}}},
            {"say": "My agent runs the tests."}]}]),
    );
    script(
        &server,
        json!([{"when": "Run the export tests.", "times": 1, "do": [{"hold": "release"}]}]),
    );
    pc.wait_for_offer("server", 12);
    let (_, mcp) = bot(&pc);
    let task = task_for(&mcp, "Finish the export");
    let answer = launched(
        &mcp,
        json!({"kind": "led", "project": "app", "task": task, "title": "Finish the export",
            "brief": "Finish the export."}),
    );
    let session = id_in(done(&answer));
    prompted(&server, "Run the export tests.");
    eventually("the session waits for its agent there", || {
        row(&mcp, &session).contains("waiting for its agents: Its tests")
    });

    let removed = pc.user.run(&["remote", "remove", "server"]);
    assert!(
        removed.status.success(),
        "{}",
        String::from_utf8_lossy(&removed.stderr)
    );

    eventually("nothing waited for there", || {
        !row(&mcp, &session).contains("waiting for")
    });
}

/// The bot of `pc` and the session it leads there, at rest, whose call the server holds for the
/// user: the bot's id, its MCP session, the session's id and the request's number.
fn held_there(pc: &Machine, server: &Machine) -> (String, Mcp, String, u64) {
    pc.wait_for_offer("server", 12);
    let folder = server.folder();
    server.user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    server.git(&folder, &["add", "."]);
    server.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let night = user_session(server, NIGHT);
    listed_on(pc, &night);
    let (bot, mcp) = bot(pc);
    let task = task_for(&mcp, "Finish the export");
    let opened = pc.user.received_requests("session/new").len();
    let answer = launched(
        &mcp,
        json!({"kind": "led", "project": "app", "task": task, "title": "Finish the export",
            "brief": "Finish the export."}),
    );
    let session = id_in(done(&answer));
    eventually("its first turn", || turns_there(pc, &session) == 1);
    pc.user
        .call("agent.mode", json!({"agent": session, "mode": "ask"}))
        .unwrap();
    let (url, authorization) = server_of(&pc.user, opened);
    let there = Mcp::initialize(&url, &authorization);
    let number = held(&there.call("session_read", json!({"session": night})));
    (bot, mcp, session, number)
}

#[test]
fn a_session_whose_call_is_held_on_another_machine_is_not_idle() {
    let (_hub, pc, server) = clocked();
    let (bot, mcp, session, number) = held_there(&pc, &server);

    advance(&[&pc, &server], 11 * 60 * 1000);
    a_while();
    pc.user
        .call("agent.send", json!({"agent": session, "message": "Go on."}))
        .unwrap();
    eventually("its turn on the user's message", || {
        turns_there(&pc, &session) == 2
    });
    for _ in 0..2 {
        advance(&[&pc, &server], 11 * 60 * 1000);
        a_while();
    }

    let reminded = Store::open_read_only(&pc.user.path("state/flottille/flottille.db"))
        .unwrap()
        .last_deliveries_of(&session, "reminder", 8)
        .unwrap();
    assert!(reminded.is_empty(), "{reminded:?}");
    assert!(wakes(&pc, &bot).is_empty(), "{:?}", wakes(&pc, &bot));
    let waits = format!("waiting for approval #{number} on server");
    assert!(
        row(&mcp, &session).contains(&waits),
        "{}",
        row(&mcp, &session)
    );

    // Answered, it waits for nothing.
    approve(&server, number);

    prompted(&pc, "was approved by the user");
    eventually("the session waits for nothing", || {
        pc.agent(&session)["state"] == "idle" && !row(&mcp, &session).contains("waiting for")
    });
}

#[test]
fn a_call_held_on_a_machine_that_left_is_not_waited_for() {
    let (_hub, pc, server) = clocked();
    let (_, mcp, session, _) = held_there(&pc, &server);
    assert!(row(&mcp, &session).contains("waiting for approval #"));

    let removed = pc.user.run(&["remote", "remove", "server"]);
    assert!(
        removed.status.success(),
        "{}",
        String::from_utf8_lossy(&removed.stderr)
    );

    eventually("nothing waited for there", || {
        !row(&mcp, &session).contains("waiting for")
    });
}

#[test]
fn the_notice_of_a_session_resumed_is_no_wait() {
    let (_hub, pc, server) = clocked();
    let (_, session) = launched_by_bot(&pc, &server, "Finish the export.");
    eventually("its first turn there", || {
        turns_there(&server, &session) == 1
    });
    server
        .user
        .call("agent.stop", json!({"agent": session}))
        .unwrap();

    server.user.resume(&session);

    let queued = Store::open_read_only(&server.user.path("state/flottille/flottille.db"))
        .unwrap()
        .deliveries(&session, "queued")
        .unwrap();
    assert!(
        queued.iter().any(|notice| notice.kind == "resume"),
        "{queued:?}"
    );
    let resumed = server
        .agents()
        .into_iter()
        .find(|agent| agent["id"] == session.as_str())
        .unwrap();
    assert_eq!(resumed["state"], "idle", "{resumed:#}");
    assert!(resumed["launched_from"].is_object(), "{resumed:#}");
    assert_eq!(
        resumed.get("goes_on_until"),
        Some(&Value::Null),
        "{resumed:#}"
    );
}

#[test]
fn a_bot_reads_the_sessions_it_launched_in_a_project_named_otherwise_there() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    // The user has pc's `app` on the server as `ledger`, which is not in the bot's scope.
    let ledger = server.user.path("elsewhere/ledger");
    let whole = pc.folder();
    server.git(
        &server.user.path(""),
        &[
            "clone",
            "--quiet",
            whole.to_str().unwrap(),
            ledger.to_str().unwrap(),
        ],
    );
    server
        .user
        .call("project.add", json!({"folder": ledger, "name": "ledger"}))
        .unwrap();
    let theirs = server
        .user
        .call(
            "agent.run",
            json!({"project": "ledger", "message": "hello"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (_, mcp) = crate::remote_bot_scope::bot(&pc, "full", json!(["app"]));
    eventually("server's agents", || {
        pc.seen("server")["offers"]["agents"]
            .as_array()
            .is_some_and(|agents| agents.iter().any(|agent| agent == "claude"))
    });
    let task = task_for(&mcp, "Finish the export");
    let answer = launched(
        &mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "task": task, "title": "Finish the export",
            "brief": "Finish the export."}),
    );
    let session = id_in(done(&answer));
    prompted(&server, "Finish the export.");
    assert_eq!(server.agent(&session)["project"], "ledger");

    // Listed, as of the project it named too.
    for args in [json!({}), json!({"project": "app"})] {
        eventually("its session listed", || {
            let listed = mcp.call("sessions", args.clone());
            listed.text.contains(&session) && !listed.text.contains(&theirs)
        });
    }
    // Read and written to, with nothing asked.
    let read = mcp.call("session_read", json!({"session": session}));
    assert!(done(&read).contains("Finish the export"), "{}", read.text);
    done(&mcp.call(
        "session_send",
        json!({"session": session, "text": "Keep the old columns."}),
    ));
    prompted(&server, "Keep the old columns.");
    assert!(server.requests().is_empty(), "{:#?}", server.requests());
    // The user's own session of that project stays out of its scope.
    let read = mcp.call("session_read", json!({"session": theirs}));
    assert!(
        read.text.contains("ledger is not in this bot's scope"),
        "{}",
        read.text
    );
}

/// The bot the turns of `agent` on `machine` were recorded for: its id and its name then.
fn bot_of_turns(machine: &Machine, agent: &str) -> Option<(Option<String>, Option<String>)> {
    Store::open_read_only(&machine.user.path("state/flottille/flottille.db"))
        .unwrap()
        .turn_usage()
        .unwrap()
        .into_iter()
        .find(|row| row.agent == agent)
        .map(|row| (row.bot, row.bot_name))
}

/// #2706: machines are one: what a bot's session used on another machine is the bot's there.
#[test]
fn a_session_a_bot_launched_on_another_machine_counts_for_the_bot_there() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));

    let (bot, session) = launched_by_bot(&pc, &server, "Finish the export.");

    eventually("its turn recorded", || {
        bot_of_turns(&server, &session).is_some()
    });
    assert_eq!(
        bot_of_turns(&server, &session),
        Some((Some(bot), Some("Ada".to_owned())))
    );
}

/// #2706: a helper there, launched by the bot's session here: the ghost of that session says whose
/// it is.
#[test]
fn a_helper_on_another_machine_of_a_bot_s_session_counts_for_the_bot() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &pc,
        json!([{"when": "Check it on the server.", "times": 1, "do": [
            {"mcp": {"tool": "agent_launch", "arguments": {"kind": "child", "machine": "server",
                "title": "Check the export", "brief": "Check the export there."}}},
            {"say": "Handed over."}]}]),
    );
    pc.wait_for_offer("server", 12);
    let (bot, mcp) = bot(&pc);
    let task = task_for(&mcp, "Finish the export");
    let answer = launched(
        &mcp,
        json!({"kind": "led", "task": task, "title": "Finish the export",
            "brief": "Finish the export."}),
    );
    done(&answer);
    let session = titled(&pc, "Finish the export")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    prompted(&pc, "Finish the export.");
    // The server knows the session by its ghost, as it shows it.
    eventually("the session's ghost on the server", || {
        let store = server.user.path("state/flottille/flottille.db");
        rusqlite::Connection::open(store)
            .unwrap()
            .query_row(
                "SELECT count(*) FROM ghosts WHERE session = ?1 AND instr(view, ?2) > 0",
                [&session, &bot],
                |row| row.get::<_, u64>(0),
            )
            .is_ok_and(|held| held == 1)
    });

    pc.user
        .call(
            "agent.send",
            json!({"agent": session, "message": "Check it on the server."}),
        )
        .unwrap();

    let helper = titled(&server, "Check the export")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its turn recorded", || {
        bot_of_turns(&server, &helper).is_some()
    });
    assert_eq!(
        bot_of_turns(&server, &helper),
        Some((Some(bot), Some("Ada".to_owned())))
    );
}

// What a task is doing is said whatever machine it, its session or its watch is on (#2678).

#[test]
fn a_session_on_another_machine_says_what_its_task_is_doing() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()).with_fake_gh(), Some(""));
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1,
            "do": [{"hold": "release"}, {"say": "Working on it."}]}]),
    );
    let opened = server.user.received_requests("session/new").len();
    let (bot, session) = launched_by_bot(&pc, &server, "Finish the export.");
    let doing = || the_task(&pc, &bot)["doing"].clone();

    eventually("the session at work there, said here", || {
        doing() == json!({"code": "session", "session": session, "says": "A session works on it"})
    });

    std::fs::write(server.user.path("fake/release"), "").unwrap();
    let branch = pull_request_there(&server, &session);
    // It waits on them there, as it was told to.
    let (url, authorization) = server_of(&server.user, opened);
    let subscribed = Mcp::initialize(&url, &authorization).call(
        "forge",
        json!({"action": "subscribe", "events": ["checks"]}),
    );
    assert!(!subscribed.error, "{}", subscribed.text);
    let mut both = checks("IN_PROGRESS", "");
    let mut ended = checks("COMPLETED", "SUCCESS")[0].clone();
    ended["name"] = "lint".into();
    both.as_array_mut().unwrap().push(ended);
    forge_says(&server, pull_on(&branch, both, "2999-02-01T00:00:03Z"));
    eventually("its checks there, said here", || {
        doing()
            == json!({"code": "checks", "pull": "#12", "ended": 1, "of": 2,
                "says": "Waits for the checks, 1 of 2"})
    });

    // What a machine that is off last said may be over: nothing is sure.
    off(&server);
    offline(&pc, "server");
    eventually("nothing said of a machine that is off", || {
        doing().is_null()
    });
}

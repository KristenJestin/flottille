//! A bot launches in a project of another machine as in one of its own (#2185, `docs/bots.md`,
//! "Its scope"; `docs/remote.md`, "A project of another machine"): the launch goes to the machine
//! that has the project and is made there as one of that machine's own bots makes it, the bot
//! leading the session, or the parent of the agent, through the link. A hub served in the test on
//! 127.0.0.1 and two daemons, each with its own temporary HOME and XDG folders and fake agents.

use crate::common::mcp::Mcp;
use crate::remote_asks::{led_on_server, offline};
use crate::remote_bot_reads::{machines, played, site};
use crate::remote_bot_scope::{bot, no_request, passed};
use crate::remote_bot_sessions::task_for;
use crate::remote_bot_writes::{
    asked, cut_the_next_call, handed, hold_the_next_write, is_held, release, store,
    waiting_no_time, was_cut,
};
use crate::remote_deliveries::{off, on, prompts_with, script};
use crate::remote_launch::{
    Machine, a_while, allowing, done, eventually, folder_of, id_in, pc_and_server,
    pc_and_server_with, prompted, refused, runner_user, server_user, sign_in, titled,
};

use flottille_core::store::LaunchFilter;
use serde_json::{Value, json};

const BRIEF: &str = "Bring the install page up to date.";

/// The launch of the session `The install page` of `site`, for the bot's task `task`, with `more`.
fn led(task: u64, more: Value) -> Value {
    let mut args = json!({"kind": "led", "project": "site", "task": task,
        "title": "The install page", "brief": BRIEF});
    for (key, value) in more.as_object().unwrap() {
        args[key] = value.clone();
    }
    args
}

fn child() -> Value {
    json!({"kind": "child", "project": "site", "title": "Read the README",
        "brief": "Read the README and say what is missing."})
}

/// The bot of `pc` launches that session, which runs on the server: its id there and its task.
fn launched(server: &Machine, mcp: &Mcp) -> (String, u64) {
    let task = task_for(mcp, "Publish the docs");
    let answer = mcp.call("agent_launch", led(task, json!({})));
    let session = id_in(passed(&answer));
    prompted(server, BRIEF);
    (session, task)
}

/// Waits until `pc` sees the server offer Claude, signed in.
fn signed_in_there(pc: &Machine) {
    eventually("server's agents", || {
        pc.seen("server")["offers"]["agents"] == json!(["claude"])
    });
}

/// The open task of the bot `bot` of `pc`.
fn open_task(pc: &Machine, bot: &str) -> Value {
    pc.user.call("bot.tasks", json!({"bot": bot})).unwrap()["open"][0].clone()
}

/// The sessions of `server` titled as the launch's.
fn made(server: &Machine) -> usize {
    server
        .agents()
        .iter()
        .filter(|agent| agent["title"] == "The install page")
        .count()
}

/// The launches `pc` recorded, each its state and its agent.
fn recorded(pc: &Machine) -> Vec<(String, Option<String>)> {
    store(pc)
        .launches("out", None, LaunchFilter::All)
        .unwrap()
        .into_iter()
        .map(|launch| (launch.state, launch.agent))
        .collect()
}

#[test]
fn a_bot_launches_a_session_in_a_project_of_another_machine() {
    let (_hub, pc, server) = machines();
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let task = task_for(&mcp, "Publish the docs");

    let answer = mcp.call("agent_launch", led(task, json!({})));

    let text = passed(&answer);
    assert!(text.contains("of project site, on server"), "{text}");
    let session = id_in(text);
    prompted(&server, BRIEF);
    // In that project's own checkout: nothing of pc went with it.
    let there = server.agent(&session);
    assert_eq!(there["project"], "site", "{there:#}");
    assert_eq!(folder_of(&there), site(&server), "{there:#}");
    assert_eq!(there["gate_mode"], "full", "{there:#}");
    // The user's session, which works for the bot as one of the server's bots' does.
    assert!(there["parent"].is_null(), "{there:#}");
    assert_eq!(there["bot"], ada.as_str(), "{there:#}");
    let told = store(&server).agent(&session).unwrap().unwrap();
    assert!(
        told.instructions.contains("You work for the bot Ada"),
        "{}",
        told.instructions
    );
    // It is the bot's here, as one it launched with `machine`.
    let launches = pc.user.call("remote.launches", json!({})).unwrap()["launches"].clone();
    assert_eq!(launches[0]["agent"], session.as_str(), "{launches:#}");
    assert_eq!(launches[0]["machine"], "server", "{launches:#}");
    assert_eq!(launches[0]["caller"], ada.as_str(), "{launches:#}");
    assert_eq!(launches[0]["state"], "started", "{launches:#}");
    assert!(no_request(&server), "{:#?}", server.requests());
    passed(&mcp.call(
        "session_send",
        json!({"session": session, "text": "Keep the old address."}),
    ));
    prompted(&server, "Keep the old address.");
}

#[test]
fn the_machine_a_launch_names_is_the_one_that_has_the_project() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let task = task_for(&mcp, "Publish the docs");

    let own = pc.this()["name"].as_str().unwrap_or("pc").to_owned();
    let wrong = mcp.call("agent_launch", led(task, json!({"machine": own})));
    let text = refused(&wrong);
    assert!(text.contains("has no project site"), "{text}");
    assert!(text.contains("server"), "{text}");

    passed(&mcp.call("agent_launch", led(task, json!({"machine": "server"}))));
    prompted(&server, BRIEF);
}

#[test]
fn a_bot_starts_a_session_on_a_machine_that_lacks_its_project() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), None);
    signed_in_there(&pc);
    let (ada, mcp) = bot(&pc, "full", json!(["app"]));
    let task = task_for(&mcp, "Publish the docs");

    let answer = mcp.call(
        "agent_launch",
        led(
            task,
            json!({"project": "app", "machine": "server", "base": "as it is"}),
        ),
    );

    let session = id_in(passed(&answer));
    prompted(&server, BRIEF);
    // The project was made there, from pc's.
    let made = server
        .user
        .call("project.show", json!({"name": "app"}))
        .unwrap();
    assert_eq!(made["from_machine"], pc.this()["key"], "{made:#}");
    let there = server.agent(&session);
    assert_eq!(there["project"], "app", "{there:#}");
    // The user's session, led by the bot and serving its task.
    assert!(there["parent"].is_null(), "{there:#}");
    assert_eq!(there["bot"], ada.as_str(), "{there:#}");
    assert!(there["led_by"].is_string(), "{there:#}");
    assert_eq!(
        open_task(&pc, &ada)["sessions"][0]["id"],
        session.as_str(),
        "{there:#}"
    );
    assert!(no_request(&pc), "{:#?}", pc.requests());
    assert!(no_request(&server), "{:#?}", server.requests());
}

#[test]
fn a_launch_in_a_new_workspace_of_a_project_of_another_machine_makes_it_there() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let task = task_for(&mcp, "Publish the docs");

    let answer = mcp.call(
        "agent_launch",
        led(
            task,
            json!({"base": "base branch", "new_workspace": "install", "branch": "docs/install"}),
        ),
    );

    let session = id_in(passed(&answer));
    prompted(&server, BRIEF);
    let there = server.agent(&session);
    assert_eq!(there["workspace"], "install", "{there:#}");
    let listed = server
        .user
        .call("workspace.list", json!({"project": "site"}))
        .unwrap();
    assert_eq!(
        listed["workspaces"][0]["branch"], "docs/install",
        "{listed:#}"
    );
    done(&mcp.call("agent_stop", json!({"agent_id": session})));
    eventually("the session ended there", || {
        server.agent(&session)["state"] == "ended"
    });
    // It is that session's: the bot removes it naming the machine alone.
    done(&mcp.call(
        "workspace",
        json!({"action": "remove", "name": "install", "machine": "server"}),
    ));
    assert_eq!(played(&server, "workspace"), 1, "{}", server.log());
}

#[test]
fn a_bot_s_agent_reads_a_project_of_another_machine() {
    let (_hub, pc, server) = machines();
    script(
        &server,
        json!([{"when": "Read the README and say what is missing.", "do": [
            {"mcp": {"tool": "fs_read", "arguments": {"path": "README.md"}}},
            {"mcp": {"tool": "fs_write", "arguments": {"path": "NEW.md", "content": "new"}}},
            {"mcp": {"tool": "report", "arguments": {"text": "The licence is missing."}}},
            {"say": "Done."}]}]),
    );
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let answer = mcp.call("agent_launch", child());

    let text = passed(&answer);
    assert!(text.contains("It reads and reports"), "{text}");
    let agent = id_in(text);
    prompted(&pc, "The licence is missing.");
    assert_eq!(prompts_with(&pc, "The licence is missing."), 1);
    // Nothing is said of commits: no code of pc went with it.
    assert_eq!(prompts_with(&pc, "could not come back"), 0);
    let there = store(&server).agent(&agent).unwrap().unwrap();
    assert_eq!(there.project, "site");
    // Judged there in the bot's mode, as a session's agent is: in Full, its write is done.
    assert!(there.folder.join("NEW.md").exists());
    eventually("the agent ended with its report", || {
        store(&server)
            .agent(&agent)
            .unwrap()
            .unwrap()
            .state
            .is_final()
    });
    assert!(no_request(&server), "{:#?}", server.requests());
}

#[test]
fn its_report_and_its_question_reach_the_bot() {
    let (_hub, pc, server) = machines();
    script(
        &server,
        json!([
            {"when": BRIEF, "times": 1, "do": [
                {"mcp": {"tool": "ask", "arguments": {"question": "Which archive ships first?"}}},
                {"say": "Waiting."}]},
            {"when": "The tar one.", "times": 1, "do": [
                {"mcp": {"tool": "report", "arguments": {"text": "Done."}}},
                {"say": "The install page is done."}]}
        ]),
    );
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let (session, _) = launched(&server, &mcp);

    prompted(&pc, "Which archive ships first?");
    passed(&mcp.call(
        "session_send",
        json!({"session": session, "text": "The tar one."}),
    ));
    prompted(&pc, "The install page is done.");
    let woken = pc
        .prompts()
        .into_iter()
        .find(|prompt| prompt.contains("The install page is done."))
        .unwrap();
    assert!(woken.contains("[flottille:session-turn-ended]"), "{woken}");
    assert!(woken.contains("it reported"), "{woken}");
    assert!(woken.contains(&session), "{woken}");
}

#[test]
fn the_task_holds_it_and_ends_it() {
    let (_hub, pc, server) = machines();
    script(
        &server,
        json!([
            {"when": BRIEF, "times": 1, "do": [{"say": "Working on it."}]},
            {"when": "Write your handoff", "do": [
                {"mcp": {"tool": "report", "arguments": {"text": "The page is half done."}}},
                {"say": "Written."}]}
        ]),
    );
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let (session, task) = launched(&server, &mcp);

    let held = open_task(&pc, &ada);
    assert_eq!(held["sessions"][0]["id"], session.as_str(), "{held:#}");
    eventually("its first turn there", || {
        server.agent(&session)["state"] == "idle"
    });
    done(&mcp.call("agent_stop", json!({"agent_id": session})));

    eventually("the session ended there", || {
        server.agent(&session)["state"] == "ended"
    });
    eventually("its handoff on the task here", || {
        open_task(&pc, &ada)["handoff"]["text"] == "The page is half done."
    });
    // The next one for the task is given it, though the task is known here alone.
    passed(&mcp.call(
        "agent_launch",
        led(
            task,
            json!({"title": "The page again", "brief": "Take the page up again."}),
        ),
    ));
    prompted(&server, "Take the page up again.");
    assert_eq!(prompts_with(&server, "The page is half done."), 1);
}

#[test]
fn the_machine_is_off() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let task = task_for(&mcp, "Publish the docs");
    off(&server);
    offline(&pc, "server");

    for args in [led(task, json!({})), child()] {
        let answer = mcp.call("agent_launch", args);
        let text = refused(&answer);
        assert!(text.contains("server is offline since"), "{text}");
        assert!(text.contains("the project site runs there"), "{text}");
    }
    assert!(recorded(&pc).is_empty(), "{:?}", recorded(&pc));
}

#[test]
fn a_held_launch_is_a_card_there_and_starts_once_allowed() {
    let (_hub, pc, server) = machines();
    let (ada, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    let task = task_for(&mcp, "Publish the docs");

    let held = mcp.call("agent_launch", led(task, json!({})));

    assert!(done(&held).contains("request #"), "{}", held.text);
    let requests = server.requests();
    assert_eq!(requests.len(), 1, "{requests:#?}");
    assert!(requests[0]["call"]["launch"].is_null(), "{requests:#?}");
    assert_eq!(made(&server), 0);
    // Held across a restart of that machine too.
    off(&server);
    on(&server);
    server.wait_for("pc");
    pc.wait_for("server");
    server
        .user
        .call("approval.approve", json!({"number": requests[0]["number"]}))
        .unwrap();

    prompted(&server, BRIEF);
    prompted(&pc, "Flottille has now done it");
    let session = titled(&server, "The install page")["id"].clone();
    assert_eq!(server.agent(session.as_str().unwrap())["gate_mode"], "ask");
    assert_eq!(open_task(&pc, &ada)["sessions"][0]["id"], session);
    assert_eq!(
        recorded(&pc),
        [("started".to_owned(), session.as_str().map(str::to_owned))]
    );
}

#[test]
fn a_held_launch_the_user_refuses_starts_nothing_and_leaves_no_launch() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    let task = task_for(&mcp, "Publish the docs");
    done(&mcp.call("agent_launch", led(task, json!({}))));
    assert_eq!(recorded(&pc).len(), 1);

    let number = server.requests()[0]["number"].clone();
    server
        .user
        .call("approval.deny", json!({"number": number}))
        .unwrap();

    eventually("the launch forgotten", || recorded(&pc).is_empty());
    assert_eq!(made(&server), 0);
}

#[test]
fn a_launch_whose_answer_is_lost_is_made_once_and_is_the_bot_s() {
    let (_hub, pc, server) = machines();
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let task = task_for(&mcp, "Publish the docs");
    cut_the_next_call(&server, "after");

    let answer = mcp.call("agent_launch", led(task, json!({})));

    assert!(was_cut(&server));
    let session = id_in(passed(&answer));
    a_while();
    assert_eq!(made(&server), 1);
    assert_eq!(
        open_task(&pc, &ada)["sessions"][0]["id"],
        session.as_str(),
        "{:?}",
        recorded(&pc)
    );
}

#[test]
fn a_launch_cut_before_it_arrives_starts_nothing_and_says_so() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let task = task_for(&mcp, "Publish the docs");
    cut_the_next_call(&server, "before");

    let answer = mcp.call("agent_launch", led(task, json!({})));

    let text = refused(&answer);
    assert!(text.contains("it was not done"), "{text}");
    assert_eq!(made(&server), 0);
    assert!(recorded(&pc).is_empty(), "{:?}", recorded(&pc));
}

#[test]
fn a_bot_removed_while_its_launch_runs_leaves_the_session_the_user_s() {
    let (_hub, pc, server) = machines();
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let task = task_for(&mcp, "Publish the docs");
    waiting_no_time(&pc);
    hold_the_next_write(&server);
    cut_the_next_call(&server, "during");
    done(&mcp.call("agent_launch", led(task, json!({}))));
    eventually("the launch under way", || is_held(&server));

    pc.user.call("bot.remove", json!({"bot": ada})).unwrap();
    release(&server);

    let session = titled(&server, "The install page")["id"].clone();
    eventually("the session let go", || {
        server.agent(session.as_str().unwrap())["launched_by"].is_null()
    });
    assert_eq!(asked(&pc), 0);
}

#[test]
fn the_card_of_a_held_launch_goes_with_its_bot() {
    let (_hub, pc, server) = machines();
    let (ada, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    let task = task_for(&mcp, "Publish the docs");
    done(&mcp.call("agent_launch", led(task, json!({}))));
    let number = server.requests()[0]["number"].clone();

    pc.user.call("bot.remove", json!({"bot": ada})).unwrap();

    eventually("the card gone", || no_request(&server));
    let allowed = server
        .user
        .call("approval.approve", json!({"number": number}));
    assert!(allowed.is_err(), "{allowed:?}");
    assert_eq!(made(&server), 0);
}

#[test]
fn a_held_launch_allowed_after_its_bot_is_removed_leads_no_session() {
    // pc tells its bots only with what a bot sends: the server never hears this one is gone.
    let pc_user = runner_user().with_env("FLOTTILLE_TEST_HOLD_BOTS_OFFER", "1");
    sign_in(&pc_user);
    let (_hub, pc, server) =
        pc_and_server_with("runner", pc_user, server_user(allowing()), Some(""));
    let folder = site(&server);
    server.user.git_init(&folder);
    server
        .user
        .call("project.add", json!({"folder": folder, "name": "site"}))
        .unwrap();
    let (ada, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    let task = task_for(&mcp, "Publish the docs");
    done(&mcp.call("agent_launch", led(task, json!({}))));
    let number = server.requests()[0]["number"].clone();
    pc.user.call("bot.remove", json!({"bot": ada})).unwrap();

    server
        .user
        .call("approval.approve", json!({"number": number}))
        .unwrap();

    let session = titled(&server, "The install page")["id"].clone();
    eventually("the session let go", || {
        let there = server.agent(session.as_str().unwrap());
        there["bot"].is_null() && there["led_by"].is_null() && there["launched_by"].is_null()
    });
}

#[test]
fn a_pilot_s_message_its_session_s_machine_stopped_on_is_said_to_the_pilot() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (session, mcp) = led_on_server(&pc, &server, "Finish the export.", "full");
    eventually("its first turn there", || {
        server.agent(&session)["state"] == "idle"
    });
    hold_the_next_write(&server);

    let sent = mcp.call(
        "session_send",
        json!({"session": session, "text": "Keep the CSV header."}),
    );

    assert!(done(&sent).starts_with("Sent to agent"), "{}", sent.text);
    eventually("the message being delivered", || is_held(&server));
    off(&server);
    release(&server);
    on(&server);

    let told = handed(&pc);
    assert!(told.contains("may not have reached it"), "{told}");
    assert!(told.contains(&session), "{told}");
    assert!(told.contains("session_read"), "{told}");
    // Never delivered by a second sending.
    assert_eq!(prompts_with(&server, "Keep the CSV header."), 0);
}

/// The bot of `pc`, in Ask, whose agent on the server asked it a question and waits: its MCP
/// session and the agent's id there. Answered, the agent writes a file.
fn asking_there(pc: &Machine, server: &Machine) -> (Mcp, String) {
    script(
        server,
        json!([
            {"when": "Read the README and say what is missing.", "times": 1, "do": [
                {"mcp": {"tool": "ask", "arguments": {"question": "Which README?"}}},
                {"say": "Waiting."}]},
            {"when": "The one of the site.", "times": 1, "do": [
                {"mcp": {"tool": "fs_write", "arguments": {"path": "NEW.md", "content": "new"}}},
                {"say": "Waiting again."}]}
        ]),
    );
    let (_, mcp) = bot(pc, "ask", json!(["app", "site"]));
    let agent = id_in(passed(&mcp.call("agent_launch", child())));
    prompted(pc, "Which README?");
    eventually("the agent at rest", || {
        store(server).agent(&agent).unwrap().unwrap().state.as_str() == "idle"
    });
    (mcp, agent)
}

/// The server's daemon stopped, `change` made to its store, and started again.
fn restarted(pc: &Machine, server: &Machine, change: &str) {
    off(server);
    rusqlite::Connection::open(server.user.path("state/flottille/flottille.db"))
        .unwrap()
        .execute_batch(change)
        .unwrap();
    on(server);
    server.wait_for("pc");
    pc.wait_for("server");
}

#[test]
fn after_a_restart_there_a_held_call_of_a_bot_s_agent_is_the_user_s() {
    let (_hub, pc, server) = machines();
    script(
        &server,
        json!([
            {"when": "[flottille:resume]", "times": 1, "do": [
                {"hold": "linked"},
                {"mcp": {"tool": "fs_write", "arguments": {"path": "NEW.md", "content": "new"}}},
                {"say": "Waiting."}]},
            {"when": "Read the README and say what is missing.", "times": 1, "do": [
                {"hold": "release"}]}
        ]),
    );
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    let agent = id_in(passed(&mcp.call("agent_launch", child())));
    prompted(&server, "Read the README and say what is missing.");

    // Restarted in its turn, it goes on by itself: no call of its bot's comes before its own.
    // It writes once the machines are linked again: until then, its parent off, the user holds it.
    restarted(&pc, &server, "");
    prompted(&server, "[flottille:resume]");
    std::fs::write(server.user.path("fake/linked"), "").unwrap();

    let held = || store(&server).pending_requests_of(&agent).unwrap();
    eventually("the write held", || !held().is_empty());
    let held = held().remove(0);
    assert_eq!(held.held_by, "user");
    server
        .user
        .call("approval.approve", json!({"number": held.number}))
        .unwrap();
    eventually("the write", || site(&server).join("NEW.md").exists());
    // Its turn over with nothing it waits for, it ends as any agent of a bot's.
    eventually("its end", || {
        let agent = store(&server).agent(&agent).unwrap().unwrap();
        agent.state.is_final()
    });
}

#[test]
fn a_bot_s_agent_marked_before_the_update_there_is_judged_as_any() {
    let (_hub, pc, server) = machines();
    let (mcp, agent) = asking_there(&pc, &server);
    restarted(
        &pc,
        &server,
        &format!(
            "UPDATE agents SET read_only = 1 WHERE id = '{agent}';
             DELETE FROM named_migrations WHERE name = 'bot_agents_unmarked';"
        ),
    );

    passed(&mcp.call(
        "agent_send",
        json!({"agent_id": agent, "message": "The one of the site."}),
    ));

    eventually("the write held", || {
        !store(&server)
            .pending_requests_of(&agent)
            .unwrap()
            .is_empty()
    });
}

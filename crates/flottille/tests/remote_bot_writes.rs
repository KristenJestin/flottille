//! A bot writes in a project of another machine as in one of its own (#2171, `docs/remote.md`, "A
//! project of another machine"): a call whose answer is lost is asked again and never played
//! twice, held or not; a routine and a watch made there are the bot's, which they wake and which
//! ends them. A hub served in the test on 127.0.0.1 and two daemons, each with its own temporary
//! HOME and XDG folders and fake agents, the fake `gh` on the server.

use crate::remote_asks::offline;
use crate::remote_bot_reads::{machines, played, png, site};
use crate::remote_bot_scope::{DOCS, bot, machines_of, machines_with, no_request, passed};
use crate::remote_bot_sessions::task_for;
use crate::remote_deliveries::{off, on, prompts_with, script};
use crate::remote_launch::{
    Machine, a_while, allowing, done, eventually, id_in, pc_and_server_with, prompted, refused,
    runner_user, server_user, sign_in,
};

use std::time::{Duration, Instant};

use crate::common::mcp::Mcp;
use flottille_core::store::Store;
use serde_json::{Value, json};

/// `site` of the server on GitHub, its forge and its tracker declared, with the issue #5; the
/// issue created next is #7.
pub(crate) fn on_github(server: &Machine) {
    server.git(
        &site(server),
        &["remote", "add", "origin", "git@github.com:acme/site.git"],
    );
    server
        .user
        .call(
            "project.set_settings",
            json!({"name": "site",
                "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/site"}}],
                "tracker": {"kind": "github", "repository": "."}}),
        )
        .unwrap();
    server
        .user
        .gh_script(json!({"created_issue": 7, "issues": {"acme/site": {
        "5": {"number": 5, "title": "The docs are out of date", "state": "OPEN",
            "body": "About it", "url": "https://github.com/acme/site/issues/5",
            "createdAt": "2026-10-01T10:00:00Z", "updatedAt": "2999-01-01T00:00:00Z",
            "labels": [], "assignees": [], "comments": []}}}}));
}

/// How many issues the server's `gh` created.
pub(crate) fn created(server: &Machine) -> usize {
    server
        .user
        .gh_received()
        .iter()
        .filter(|call| {
            let args = call["args"].as_array().unwrap();
            args.iter().any(|arg| arg == "issue") && args.iter().any(|arg| arg == "create")
        })
        .count()
}

/// The link of the server is cut at `point` of the next call there: `before` it is played,
/// `during` it, or `after`, before it is answered.
pub(crate) fn cut_the_next_call(server: &Machine, point: &str) {
    std::fs::write(server.user.path("cut-answer"), point).unwrap();
}

pub(crate) fn was_cut(server: &Machine) -> bool {
    !server.user.path("cut-answer").exists()
}

/// The next call that writes on the server waits, once it runs, until [`release`].
pub(crate) fn hold_the_next_write(server: &Machine) {
    std::fs::write(server.user.path("held-play"), "").unwrap();
}

pub(crate) fn is_held(server: &Machine) -> bool {
    server.user.path("held-play.reached").exists()
}

pub(crate) fn release(server: &Machine) {
    std::fs::remove_file(server.user.path("held-play")).unwrap();
}

/// The agents of `pc` wait no time for a machine whose link was cut: what became of their call is
/// a message.
pub(crate) fn waiting_no_time(pc: &Machine) {
    std::fs::write(pc.user.path("short-live-wait"), "").unwrap();
}

/// The calls of `pc`'s agents whose answer was not handed yet.
pub(crate) fn asked(pc: &Machine) -> usize {
    store(pc).asked_calls(None).unwrap().len()
}

pub(crate) fn store(machine: &Machine) -> Store {
    Store::open_read_only(&machine.user.path("state/flottille/flottille.db")).unwrap()
}

/// What the bot of `pc` was handed of a call it no longer waited for, once it was.
pub(crate) fn handed(pc: &Machine) -> String {
    prompted(pc, "[flottille:call-answered]");
    a_while();
    assert_eq!(prompts_with(pc, "[flottille:call-answered]"), 1);
    assert_eq!(asked(pc), 0);
    pc.prompts()
        .into_iter()
        .find(|prompt| prompt.contains("[flottille:call-answered]"))
        .unwrap()
}

fn create() -> Value {
    json!({"action": "create", "in_project": "site", "title": "Publish the docs",
        "body": "They are out of date."})
}

#[test]
fn a_write_whose_answer_is_lost_is_done_once_and_answered() {
    let (_hub, pc, server) = machines();
    on_github(&server);
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    cut_the_next_call(&server, "after");

    let made = mcp.call("tickets", create());

    assert!(was_cut(&server));
    assert!(passed(&made).contains("issues/7"), "{}", made.text);
    assert_eq!(created(&server), 1);
}

#[test]
fn a_held_write_whose_answer_is_lost_is_one_card_and_its_answer_reaches_the_bot() {
    let (_hub, pc, server) = machines();
    on_github(&server);
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    cut_the_next_call(&server, "after");

    let held = mcp.call("tickets", create());

    assert!(was_cut(&server));
    assert!(done(&held).contains("request #"), "{}", held.text);
    let requests = server.requests();
    assert_eq!(requests.len(), 1, "{requests:#?}");
    assert_eq!(created(&server), 0);
    server
        .user
        .call("approval.approve", json!({"number": requests[0]["number"]}))
        .unwrap();
    prompted(&pc, "Flottille has now done it");
    a_while();
    assert_eq!(prompts_with(&pc, "Flottille has now done it"), 1);
    assert_eq!(created(&server), 1);
    assert!(no_request(&server), "{:#?}", server.requests());
}

#[test]
fn a_write_cut_before_it_arrives_is_not_done_and_said_so() {
    let (_hub, pc, server) = machines();
    on_github(&server);
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    cut_the_next_call(&server, "before");

    let made = mcp.call("tickets", create());

    assert!(was_cut(&server));
    let text = refused(&made);
    assert!(text.contains("it was not done"), "{text}");
    assert!(text.contains("Call again if it is still wanted"), "{text}");
    a_while();
    assert_eq!(created(&server), 0);
    assert_eq!(asked(&pc), 0);
    // Wanted still, it is another call.
    passed(&mcp.call("tickets", create()));
    assert_eq!(created(&server), 1);
}

#[test]
fn a_write_cut_while_it_runs_is_answered_when_it_ends() {
    let (_hub, pc, server) = machines();
    on_github(&server);
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    waiting_no_time(&pc);
    hold_the_next_write(&server);
    cut_the_next_call(&server, "during");

    let made = mcp.call("tickets", create());

    let text = done(&made);
    assert!(text.contains("hands you the answer as a message"), "{text}");
    eventually("the call under way", || is_held(&server));
    // Linked again and asked while it still runs: nothing is said yet.
    server.wait_for("pc");
    pc.wait_for("server");
    a_while();
    assert_eq!(prompts_with(&pc, "[flottille:call-answered]"), 0);
    release(&server);
    let answer = handed(&pc);
    assert!(answer.contains("issues/7"), "{answer}");
    assert_eq!(created(&server), 1);
}

#[test]
fn another_agent_s_call_is_not_delayed_by_one_that_was_cut() {
    let (_hub, pc, server, night, _docs) = machines_with(server_user(allowing()).with_fake_gh());
    on_github(&server);
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let (_root, other) = pc.root("full");
    waiting_no_time(&pc);
    hold_the_next_write(&server);
    cut_the_next_call(&server, "during");
    done(&mcp.call("tickets", create()));
    eventually("the call under way", || is_held(&server));
    server.wait_for("pc");
    pc.wait_for("server");

    let began = Instant::now();
    let read = other.call("session_read", json!({"session": night}));

    done(&read);
    assert!(
        began.elapsed() < Duration::from_secs(8),
        "{:?}",
        began.elapsed()
    );
    assert!(server.user.path("held-play").exists());
    release(&server);
    handed(&pc);
}

#[test]
fn this_machine_s_daemon_restarted_while_a_call_waits_its_answer_is_handed() {
    let (_hub, pc, server) = machines();
    on_github(&server);
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    hold_the_next_write(&server);
    mcp.call_given_up("tickets", create(), || is_held(&server));

    off(&pc);
    offline(&server, "pc");
    release(&server);
    eventually("the ticket made", || created(&server) == 1);
    on(&pc);

    let answer = handed(&pc);
    assert!(answer.contains("issues/7"), "{answer}");
    assert_eq!(created(&server), 1);
}

#[test]
fn the_other_s_daemon_restarted_in_the_middle_of_a_call_says_to_check() {
    let (_hub, pc, server) = machines();
    on_github(&server);
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    waiting_no_time(&pc);
    hold_the_next_write(&server);
    cut_the_next_call(&server, "during");
    done(&mcp.call("tickets", create()));
    eventually("the call under way", || is_held(&server));

    off(&server);
    release(&server);
    on(&server);

    let answer = handed(&pc);
    assert!(answer.contains("check before you call again"), "{answer}");
    assert_eq!(created(&server), 0);
}

#[test]
fn a_bot_put_in_ask_meanwhile_has_nothing_done_with_its_old_mode() {
    let (_hub, pc, server) = machines();
    on_github(&server);
    let (id, mcp) = bot(&pc, "full", json!(["app", "site"]));
    waiting_no_time(&pc);
    cut_the_next_call(&server, "before");
    done(&mcp.call("tickets", create()));
    pc.user
        .call("bot.set", json!({"bot": id, "mode": "ask"}))
        .unwrap();

    let answer = handed(&pc);

    assert!(answer.contains("it was not done"), "{answer}");
    assert_eq!(created(&server), 0);
    // Called again, it is held as the bot's calls are now.
    let again = mcp.call("tickets", create());
    assert!(done(&again).contains("request #"), "{}", again.text);
    assert_eq!(created(&server), 0);
}

#[test]
fn a_bot_removed_meanwhile_leaves_no_call_behind() {
    let (_hub, pc, server) = machines();
    on_github(&server);
    let (id, mcp) = bot(&pc, "full", json!(["app", "site"]));
    waiting_no_time(&pc);
    hold_the_next_write(&server);
    cut_the_next_call(&server, "during");
    done(&mcp.call("tickets", create()));
    eventually("the call under way", || is_held(&server));
    assert_eq!(asked(&pc), 1);

    pc.user.call("bot.remove", json!({"bot": id})).unwrap();
    release(&server);

    eventually("the ticket made", || created(&server) == 1);
    a_while();
    assert_eq!(asked(&pc), 0);
    assert_eq!(prompts_with(&pc, "[flottille:call-answered]"), 0);
}

#[test]
fn a_held_call_approved_while_this_machine_is_off_is_answered_once() {
    let (_hub, pc, server) = machines();
    on_github(&server);
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    waiting_no_time(&pc);
    cut_the_next_call(&server, "after");
    done(&mcp.call("tickets", create()));
    off(&pc);
    let requests = server.requests();
    assert_eq!(requests.len(), 1, "{requests:#?}");
    server
        .user
        .call("approval.approve", json!({"number": requests[0]["number"]}))
        .unwrap();
    eventually("the ticket made", || created(&server) == 1);

    on(&pc);

    prompted(&pc, "Flottille has now done it");
    a_while();
    assert_eq!(prompts_with(&pc, "Flottille has now done it"), 1);
    assert_eq!(created(&server), 1);
    assert_eq!(asked(&pc), 0);
}

#[test]
fn a_machine_that_never_comes_back_is_said_once() {
    let pc_user = runner_user().with_env("FLOTTILLE_TEST_CLOCK", "1");
    sign_in(&pc_user);
    let (_hub, pc, server) = pc_and_server_with(
        "runner",
        pc_user,
        server_user(allowing()).with_fake_gh(),
        Some(""),
    );
    let folder = site(&server);
    server.user.git_init(&folder);
    server
        .user
        .call("project.add", json!({"folder": folder, "name": "site"}))
        .unwrap();
    on_github(&server);
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    waiting_no_time(&pc);
    hold_the_next_write(&server);
    cut_the_next_call(&server, "during");
    done(&mcp.call("tickets", create()));
    eventually("the call under way", || is_held(&server));
    off(&server);
    offline(&pc, "server");

    pc.user
        .call("test.advance", json!({"ms": 24 * 60 * 60 * 1000}))
        .unwrap();

    let answer = handed(&pc);
    assert!(answer.contains("it may have been done"), "{answer}");
}

#[test]
fn a_message_by_title_whose_answer_is_lost_is_delivered_once() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    cut_the_next_call(&server, "after");

    let sent = mcp.call(
        "session_send",
        json!({"project": "site", "session": DOCS, "text": "Merge it once green."}),
    );

    assert!(was_cut(&server));
    passed(&sent);
    prompted(&server, "Merge it once green.");
    a_while();
    assert_eq!(prompts_with(&server, "Merge it once green."), 1);
}

#[test]
fn a_routine_a_bot_makes_on_another_machine_is_its_own_and_wakes_it() {
    let (_hub, pc, server) = machines();
    script(
        &server,
        json!([{"when": "List the pages to review", "do": [
            {"mcp": {"tool": "routine_result", "arguments": {"summary": "2 pages to review",
                "items": [{"id": "P-1", "title": "The install page"}]}}}]}]),
    );
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let made = mcp.call(
        "routine",
        json!({"action": "create", "project": "site", "name": "pages", "schedule": "every day 07:00",
            "prompt": "List the pages to review"}),
    );
    passed(&made);
    let shown = server
        .user
        .call("routine.show", json!({"routine": "pages"}))
        .unwrap();
    assert_eq!(shown["routine"]["bot"]["name"], "Ada", "{shown:#}");
    passed(&mcp.call(
        "routine",
        json!({"action": "run", "project": "site", "routine": "pages"}),
    ));

    prompted(&pc, "2 pages to review");
    let woken = pc
        .prompts()
        .into_iter()
        .find(|prompt| prompt.contains("2 pages to review"))
        .unwrap();
    assert!(woken.contains("Your routine"), "{woken}");
}

/// The routine `pages` the bot of pc makes in `site` of the server, whose run asks a question and,
/// answered, gives its result; or asks a leave: the bot, its MCP session and the run's session.
fn run_there(pc: &Machine, server: &Machine, prompt: &str) -> (String, Mcp, String) {
    std::fs::write(site(server).join(".env"), "KEY=1\n").unwrap();
    script(
        server,
        json!([
            {"when": "Check every link", "do": [
                {"hold": "ask"},
                {"mcp": {"tool": "ask", "arguments": {"question": "Skip the archive?"}}},
                {"say": "I asked."}]},
            {"when": "Look for the key", "do": [
                {"hold": "ask"},
                {"mcp": {"tool": "fs_read", "arguments": {"path": ".env"}}},
                {"say": "I asked to read it."}]},
            {"when": "Yes, skip it.", "do": [
                {"mcp": {"tool": "routine_result", "arguments": {"summary": "12 links alive"}}}]},
            {"when": "[flottille:approval]", "do": [
                {"mcp": {"tool": "routine_result", "arguments": {"summary": "The key is there"}}}]}
        ]),
    );
    let (id, mcp) = bot(pc, "full", json!(["app", "site"]));
    passed(&mcp.call(
        "routine",
        json!({"action": "create", "project": "site", "name": "pages",
            "schedule": "every day 07:00", "prompt": prompt}),
    ));
    let run = server
        .user
        .call("routine.run", json!({"routine": "pages"}))
        .unwrap();
    let session = run["run"]["session"].as_str().unwrap().to_owned();
    (id, mcp, session)
}

/// The bound of a bot's message holds across machines: the bot in Auto on pc, its run in Full on the
/// server.
#[test]
fn what_a_bot_writes_to_its_run_on_another_machine_is_done_in_the_bot_s_mode_at_most() {
    let (_hub, pc, server) = machines();
    let next = json!({"mcp": {"tool": "ask", "arguments": {"question": "What is next?"}}});
    let write = |file: &str| json!({"mcp": {"tool": "fs_write", "arguments": {"path": file, "content": "A=1\n"}}});
    script(
        &server,
        json!([
            {"when": "Keep the settings in order", "do": [next]},
            {"when": "Write the first file.", "do": [write(".env.first"), next]},
            {"when": "(fs_write)", "do": [write(".env.second"), next]}
        ]),
    );
    let (id, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let held = mcp.call(
        "routine",
        json!({"action": "create", "project": "site", "name": "pages", "mode": "auto",
            "schedule": "every day 07:00", "prompt": "Keep the settings in order"}),
    );
    assert!(done(&held).contains("request #"), "{}", held.text);
    let allow = || {
        let number = server.requests()[0]["number"].clone();
        server
            .user
            .call("approval.approve", json!({"number": number}))
            .unwrap();
    };
    allow();
    eventually("the routine", || {
        server
            .user
            .call("routine.show", json!({"routine": "pages"}))
            .is_ok()
    });
    let run = server
        .user
        .call("routine.run", json!({"routine": "pages"}))
        .unwrap();
    let session = run["run"]["session"].as_str().unwrap().to_owned();
    prompted(&pc, "What is next?");
    server
        .user
        .call("agent.mode", json!({"agent": session, "mode": "full"}))
        .unwrap();
    pc.user
        .call("bot.set", json!({"bot": id, "mode": "auto"}))
        .unwrap();
    let wrote = |file: &str| site(&server).join(file).exists();

    // With no judge, Auto asks the user for the message: they allow it, not what the run does of it.
    let sent = mcp.call(
        "session_send",
        json!({"session": session, "text": "Write the first file."}),
    );
    assert!(sent.text.contains("request #"), "{}", sent.text);
    // A session it leads is written to on its own machine's leave.
    let number = pc.requests()[0]["number"].clone();
    pc.user
        .call("approval.approve", json!({"number": number}))
        .unwrap();
    // The server may ask for the message too, which is no more a leave for what the run does.
    eventually("the card", || {
        let requests = server.requests();
        for its in requests
            .iter()
            .filter(|request| request["agent"] != session.as_str())
        {
            let _ = server
                .user
                .call("approval.approve", json!({"number": its["number"]}));
        }
        requests
            .iter()
            .any(|request| request["agent"] == session.as_str())
    });
    assert!(!wrote(".env.first"), "Full would have let it through");
    allow();
    eventually("its own mode again", || wrote(".env.second"));
    assert!(wrote(".env.first"));
}

/// A bot's machine that did not say it leads runs, one of before: the run is the user's, as it was
/// before, and nothing it asks is lost.
#[test]
fn a_run_of_a_bot_on_a_machine_of_before_is_the_user_s_and_its_result_wakes_the_bot() {
    // What pc says it takes is refused on the server, as if it never said it.
    let server = server_user(allowing())
        .with_fake_gh()
        .with_env("FLOTTILLE_TEST_UNKNOWN_MESSAGES", "takes");
    let (_hub, pc, server, _, _) = machines_with(server);
    let (id, _mcp, session) = run_there(&pc, &server, "Check every link");
    assert!(server.agent(&session)["led_by"].is_null());

    it_asks(&server);

    let asked = || {
        Store::open_read_only(&server.user.path("state/flottille/flottille.db"))
            .unwrap()
            .last_agent_events(&session, "agent.asked", 1)
            .unwrap()
    };
    eventually("its question", || !asked().is_empty());
    let asked = asked().remove(0);
    assert_eq!(asked.data["to"], "user", "{}", asked.data);
    assert!(asked.data["routine"].is_null(), "{}", asked.data);
    server
        .user
        .call(
            "agent.answer",
            json!({"agent": session, "question": asked.seq,
                "answers": [{"text": "Yes, skip it."}]}),
        )
        .unwrap();
    prompted(&pc, "12 links alive");
    assert_eq!(told(&pc, &id, "routine-ran").len(), 1);
    assert_eq!(prompts_with(&pc, "run-led"), 0);
    assert!(told(&pc, &id, "run-led").is_empty());
}

/// Lets the run of the server ask.
fn it_asks(server: &Machine) {
    std::fs::write(server.user.path("fake/ask"), "").unwrap();
}

fn outcome(server: &Machine) -> Value {
    server
        .user
        .call("routine.show", json!({"routine": "pages"}))
        .unwrap()["runs"][0]["outcome"]
        .clone()
}

/// The bodies of the deliveries of `kind` stored for `agent` on `machine`.
fn told(machine: &Machine, agent: &str, kind: &str) -> Vec<String> {
    Store::open_read_only(&machine.user.path("state/flottille/flottille.db"))
        .unwrap()
        .last_deliveries(agent, 64)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == kind)
        .map(|delivery| delivery.body)
        .collect()
}

#[test]
fn a_run_on_another_machine_asks_its_bot_which_answers_it_and_is_woken_once_at_its_end() {
    let (_hub, pc, server) = machines();
    let (id, mcp, session) = run_there(&pc, &server, "Check every link");
    assert_eq!(server.agent(&session)["bot"], id.as_str());

    it_asks(&server);

    prompted(&pc, "Skip the archive?");
    // What the bot asks the user of it names its routine, as on one machine.
    passed(&mcp.call(
        "ask",
        json!({"question": "Skip the archive of the site?", "run": session}),
    ));
    let asked = Store::open_read_only(&pc.user.path("state/flottille/flottille.db"))
        .unwrap()
        .last_agent_events(&id, "agent.asked", 1)
        .unwrap();
    assert_eq!(asked[0].data["routine"]["name"], "pages");
    passed(&mcp.call(
        "session_send",
        json!({"session": session, "text": "Yes, skip it."}),
    ));
    eventually("the run's result", || outcome(&server) == "something");
    prompted(&pc, "12 links alive");
    a_while();
    assert_eq!(told(&pc, &id, "routine-ran").len(), 1);
    let woken = told(&pc, &id, "session-turn-ended");
    assert_eq!(woken.len(), 1, "{woken:?}");
}

#[test]
fn a_leave_of_a_run_on_another_machine_names_its_routine_and_tells_its_bot_without_waking_it() {
    let (_hub, pc, server) = machines();
    let (id, _mcp, session) = run_there(&pc, &server, "Look for the key");

    it_asks(&server);

    eventually("the leave asked", || !server.requests().is_empty());
    let request = server.requests().remove(0);
    assert_eq!(request["agent"], session.as_str(), "{request}");
    assert_eq!(request["routine"]["name"], "pages", "{request}");
    // The bot's machine knows the run as its own: its page lists what it asks.
    eventually("the run known on pc", || {
        let launched = pc.user.call("remote.launches", json!({})).unwrap();
        launched["launches"]
            .as_array()
            .unwrap()
            .iter()
            .any(|launch| launch["agent"] == session.as_str() && launch["caller"] == id.as_str())
    });
    eventually("the bot told", || {
        told(&pc, &id, "session-request-answered")
            .iter()
            .any(|told| told.contains("waits for the user"))
    });
    assert!(told(&pc, &id, "session-turn-ended").is_empty());
    server
        .user
        .call("approval.approve", json!({"number": request["number"]}))
        .unwrap();
    prompted(&pc, "The key is there");
}

#[test]
fn a_run_asks_the_user_while_its_bot_s_machine_is_off_and_the_bot_is_told_once_it_is_back() {
    let (_hub, pc, server) = machines();
    let (id, _mcp, session) = run_there(&pc, &server, "Check every link");
    off(&pc);
    offline(&server, "pc");

    it_asks(&server);

    let store = || {
        Store::open_read_only(&server.user.path("state/flottille/flottille.db"))
            .unwrap()
            .last_agent_events(&session, "agent.asked", 1)
            .unwrap()
    };
    eventually("its question", || !store().is_empty());
    let asked = store().remove(0);
    assert_eq!(asked.data["to"], "user", "{}", asked.data);
    assert_eq!(asked.data["routine"]["name"], "pages", "{}", asked.data);
    server
        .user
        .call(
            "agent.answer",
            json!({"agent": session, "question": asked.seq,
                "answers": [{"text": "Yes, skip it."}]}),
        )
        .unwrap();
    eventually("the run's result", || outcome(&server) == "something");
    on(&pc);
    eventually("its result once back", || {
        told(&pc, &id, "routine-ran").len() == 1
    });
}

#[test]
fn a_leave_asked_while_the_bot_s_machine_is_off_waits_for_the_user_naming_its_routine() {
    let (_hub, pc, server) = machines();
    let (_id, _mcp, _session) = run_there(&pc, &server, "Look for the key");
    off(&pc);
    offline(&server, "pc");

    it_asks(&server);

    eventually("the leave asked", || !server.requests().is_empty());
    let request = server.requests().remove(0);
    assert_eq!(request["routine"]["name"], "pages", "{request}");
    server
        .user
        .call("approval.approve", json!({"number": request["number"]}))
        .unwrap();
    eventually("the run's result", || outcome(&server) == "something");

    // What pc said it takes is known while it is off: the next run is led by its bot too.
    let next = server
        .user
        .call("routine.run", json!({"routine": "pages"}))
        .unwrap();
    let session = next["run"]["session"].as_str().unwrap();
    assert!(server.agent(session)["led_by"].is_string());
}

#[test]
fn a_bot_removed_releases_its_run_on_another_machine_which_stays_the_user_s() {
    let (_hub, pc, server) = machines();
    let (id, _mcp, session) = run_there(&pc, &server, "Look for the key");
    it_asks(&server);
    eventually("the leave asked", || !server.requests().is_empty());

    pc.user.call("bot.remove", json!({"bot": id})).unwrap();

    eventually("the run released", || {
        server.agent(&session)["led_by"].is_null()
    });
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn a_long_result_of_a_held_call_is_read_whole_with_run_status() {
    let (_hub, pc, server) = machines();
    for machine in [&pc, &server] {
        machine
            .user
            .call("tool_results.set", json!({"limit": 4000}))
            .unwrap();
    }
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    let prompt = format!(
        "List the pages to review. {}The middle word is quince. {}",
        "Read each page with care. ".repeat(120),
        "Read each page with care. ".repeat(120)
    );

    let held = mcp.call(
        "routine",
        json!({"action": "create", "project": "site", "name": "pages", "schedule": "every day 07:00",
            "prompt": prompt}),
    );
    assert!(done(&held).contains("request #"), "{}", held.text);
    let number = server.requests()[0]["number"].clone();
    server
        .user
        .call("approval.approve", json!({"number": number}))
        .unwrap();
    prompted(&pc, "read them with run_status");
    let answer = pc
        .prompts()
        .into_iter()
        .find(|prompt| prompt.contains("read them with run_status"))
        .unwrap();
    assert!(!answer.contains("quince"), "{answer}");
    let at = answer.find("res_").unwrap();
    let result: String = answer[at..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    off(&server);

    let mut whole = String::new();
    for start in 1..60 {
        let page = mcp.call(
            "run_status",
            json!({"run": result, "start": start, "tail": 1}),
        );
        if page.error {
            break;
        }
        whole.push_str(&page.text);
    }
    assert!(whole.contains("quince"), "{whole}");
}

/// The open task of the bot `bot` of `pc`.
fn open_task(pc: &Machine, bot: &str) -> Value {
    pc.user.call("bot.tasks", json!({"bot": bot})).unwrap()["open"][0].clone()
}

fn watches_on(machine: &Machine) -> usize {
    store(machine)
        .subscriptions()
        .unwrap()
        .into_iter()
        .filter(|watch| watch.source == "tickets")
        .count()
}

#[test]
fn a_watch_on_another_machine_is_listed_by_its_task_and_ends_with_it() {
    let (_hub, pc, server) = machines();
    on_github(&server);
    server
        .user
        .call("items.refresh", json!({"project": "site"}))
        .unwrap();
    let (id, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let watch = |task: Option<u64>| {
        mcp.call(
            "tickets",
            json!({"action": "subscribe", "in_project": "site", "ticket": "#5", "task": task,
                "events": ["commented"]}),
        )
    };
    assert!(
        refused(&watch(None)).contains("a watch of yours belongs to a task"),
        "a watch of no task"
    );
    let task = task_for(&mcp, "Bring the docs up to date");

    passed(&watch(Some(task)));

    eventually("the watch on the task", || {
        open_task(&pc, &id)["watches"][0]["named"]
            .as_str()
            .is_some_and(|named| named.contains("#5"))
    });
    assert_eq!(watches_on(&server), 1);
    passed(&mcp.call(
        "bot_task",
        json!({"action": "update", "task": task, "state": "dropped",
            "reason": "The docs are archived."}),
    ));
    eventually("the watch ended there", || watches_on(&server) == 0);
    let history = pc.user.call("bot.tasks", json!({"bot": id})).unwrap()["history"][0].clone();
    assert_eq!(history["watches"], json!([]), "{history:#}");
}

#[test]
fn a_watch_on_another_machine_says_what_its_task_is_doing() {
    let (_hub, pc, server) = machines();
    on_github(&server);
    // The issue #5 there is `whose`: a round of its items reads it.
    let assigned = |whose: Value, at: &str| {
        server.user.gh_script(json!({"issues": {"acme/site": {
            "5": {"number": 5, "title": "The docs are out of date", "state": "OPEN",
                "body": "About it", "url": "https://github.com/acme/site/issues/5",
                "createdAt": "2026-10-01T10:00:00Z", "updatedAt": at,
                "labels": [], "assignees": whose, "comments": []}}}}));
        server
            .user
            .call("items.refresh", json!({"project": "site"}))
            .unwrap();
    };
    assigned(json!([]), "2999-01-01T00:00:00Z");
    let (id, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let task = task_for(&mcp, "Bring the docs up to date");
    passed(&mcp.call(
        "tickets",
        json!({"action": "subscribe", "in_project": "site", "ticket": "#5", "task": task,
            "events": ["commented"]}),
    ));
    eventually("the watch on the task", || {
        !open_task(&pc, &id)["watches"][0].is_null()
    });
    assert!(open_task(&pc, &id)["doing"].is_null());

    assigned(json!([{"login": "noor"}]), "2999-01-01T00:01:00Z");
    eventually("whom it waits for there, said here", || {
        open_task(&pc, &id)["doing"]["code"] == "someone"
    });
    let doing = open_task(&pc, &id)["doing"].clone();
    assert_eq!(doing["by"], json!(["noor"]), "{doing}");
    assert_eq!(doing["why"], "ticket #5", "{doing}");

    assigned(json!([]), "2999-01-01T00:02:00Z");
    eventually("it waits for nobody there, said here", || {
        open_task(&pc, &id)["doing"].is_null()
    });
}

#[test]
fn a_bot_removed_leaves_its_routine_on_another_machine_unowned_and_its_watch_ended() {
    let (_hub, pc, server) = machines();
    on_github(&server);
    server
        .user
        .call("items.refresh", json!({"project": "site"}))
        .unwrap();
    let (id, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let task = task_for(&mcp, "Bring the docs up to date");
    passed(&mcp.call(
        "routine",
        json!({"action": "create", "project": "site", "name": "pages",
            "schedule": "every day 07:00", "prompt": "List the pages to review"}),
    ));
    passed(&mcp.call(
        "tickets",
        json!({"action": "subscribe", "in_project": "site", "ticket": "#5", "task": task,
            "events": ["commented"]}),
    ));
    assert_eq!(watches_on(&server), 1);

    pc.user.call("bot.remove", json!({"bot": id})).unwrap();

    eventually("its watch ended there", || watches_on(&server) == 0);
    let routine = || {
        server
            .user
            .call("routine.show", json!({"routine": "pages"}))
            .unwrap()["routine"]
            .clone()
    };
    eventually("its routine the user's", || routine()["bot"].is_null());
    assert_eq!(routine()["paused"], false, "{:#}", routine());
}

#[test]
fn a_bot_of_several_projects_removes_the_workspace_of_its_session_by_its_machine() {
    let (_hub, pc, server) = machines();
    pc.wait_for_offer("server", 12);
    let (id, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let task = task_for(&mcp, "Finish the export");
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "led", "base": "as it is", "machine": "server", "project": "app", "task": task,
            "title": "Finish the export", "brief": "Finish the export."}),
    );
    let session = id_in(done(&launched));
    prompted(&server, "Finish the export.");
    let workspace = server.agent(&session)["workspace"]
        .as_str()
        .unwrap()
        .to_owned();
    // The server's `app` is another project: it runs the session in one of its own for pc's.
    let there = server.agent(&session)["project"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(there, "app");
    let scoped = |scope: Value| {
        eventually("the scope taken", || {
            pc.user
                .call("bot.set", json!({"bot": id, "scope": scope}))
                .is_ok()
        });
    };
    scoped(json!(["app", "site", there]));
    done(&mcp.call("agent_stop", json!({"agent_id": session})));
    eventually("the session ended", || {
        server.agent(&session)["state"] == "ended"
    });
    // Whatever that project is called there, the workspace is that session's.
    scoped(json!(["app", "site"]));

    let removed = mcp.call(
        "workspace",
        json!({"action": "remove", "name": workspace, "machine": "server"}),
    );

    // It holds work that is on no remote: the user's card there, never a project to name.
    let text = done(&removed);
    if text.contains("request #") {
        let requests = server.requests();
        assert_eq!(requests.len(), 1, "{requests:#?}");
        assert_eq!(requests[0]["tool"], "workspace");
        assert_eq!(requests[0]["call"]["name"], workspace.as_str());
    }
    assert_eq!(played(&server, "workspace"), 1, "{}", server.log());
}

#[test]
fn an_approval_whose_call_was_cut_comes_whole_once_its_caller_s_folder_answers() {
    use base64::Engine as _;
    let pc = runner_user();
    let bots = pc.path("data/flottille/bots");
    let pc = pc
        .with_env("FLOTTILLE_TEST_HUNG_FOLDER", bots.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PINS_MS", "2000")
        .with_env("FLOTTILLE_TEST_AGAIN_MS", "300");
    sign_in(&pc);
    let (_hub, pc, server, _, _) = machines_of(pc, server_user(allowing()).with_fake_gh());
    let picture = png(24);
    let outside = server.user.path("Pictures/login.png");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    std::fs::write(&outside, &picture).unwrap();
    pc.user
        .fake_script(json!({"images": true, "turns": [{"when": "", "do": [{"say": "Seen."}]}]}));
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    waiting_no_time(&pc);
    // What became of the call is answered only once its caller's folder is silent.
    let look = server.user.path("held-state");
    std::fs::write(&look, "").unwrap();
    cut_the_next_call(&server, "after");
    done(&mcp.call(
        "fs_read",
        json!({"project": "site", "path": outside.to_str().unwrap()}),
    ));
    eventually("the call asked about", || {
        server.user.path("held-state.reached").exists()
    });
    let hangs = bots.join(".hangs");
    let made = std::process::Command::new("mkfifo").arg(&hangs).status();
    assert!(made.unwrap().success());
    std::fs::remove_file(&look).unwrap();

    // Its call's own answer cannot be shown yet: what it is held for there is awaited all the same.
    prompted(&pc, "its answer cannot be shown yet");
    let number = server.requests()[0]["number"].clone();
    server
        .user
        .call("approval.approve", json!({"number": number}))
        .unwrap();
    prompted(&pc, "Words came for you from another machine");
    assert_eq!(prompts_with(&pc, "Flottille has now done it"), 0);
    let mut open = std::fs::OpenOptions::new();
    drop(open.read(true).write(true).open(&hangs).unwrap());
    std::fs::remove_file(&hangs).unwrap();

    prompted(&pc, "Flottille has now done it");
    prompted(
        &pc,
        &base64::engine::general_purpose::STANDARD.encode(&picture),
    );
    prompted(&pc, "Waiting for the user's approval");
    eventually("the call's answer handed", || asked(&pc) == 0);
    a_while();
    assert_eq!(prompts_with(&pc, "Flottille has now done it"), 1);
}

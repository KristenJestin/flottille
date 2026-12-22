//! A bot writes in a project of another machine as in one of its own (#2171, `docs/remote.md`, "A
//! project of another machine"): a call whose answer is lost is asked again and never played
//! twice, held or not; a routine and a watch made there are the bot's, which they wake and which
//! ends them. A hub served in the test on 127.0.0.1 and two daemons, each with its own temporary
//! HOME and XDG folders and fake agents, the fake `gh` on the server.

use crate::remote_asks::offline;
use crate::remote_bot_reads::{machines, site};
use crate::remote_bot_scope::{DOCS, bot, no_request, passed};
use crate::remote_bot_sessions::task_for;
use crate::remote_deliveries::{off, on, prompts_with, script};
use crate::remote_launch::{Machine, a_while, done, eventually, prompted, refused};

use flottille_core::store::Store;
use serde_json::{Value, json};

/// `site` of the server on GitHub, its forge and its tracker declared, with the issue #5; the
/// issue created next is #7.
fn on_github(server: &Machine) {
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
fn created(server: &Machine) -> usize {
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

/// The link of the server is cut once the next call is played there, before it is answered.
fn cut_the_next_answer(server: &Machine) {
    std::fs::write(server.user.path("cut-answer"), "").unwrap();
}

fn was_cut(server: &Machine) -> bool {
    !server.user.path("cut-answer").exists()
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
    cut_the_next_answer(&server);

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
    cut_the_next_answer(&server);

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
fn an_answer_lost_with_a_restart_is_handed_to_the_bot_once_the_machine_is_back() {
    let (_hub, pc, server) = machines();
    on_github(&server);
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    // The bot waits no time for the machine to be back: it is told at once.
    std::fs::write(pc.user.path("short-live-wait"), "").unwrap();
    cut_the_next_answer(&server);

    let made = mcp.call("tickets", create());

    let text = done(&made);
    assert!(text.contains("handed to you as a message"), "{text}");
    off(&server);
    offline(&pc, "server");
    on(&server);
    prompted(&pc, "Its answer:");
    a_while();
    assert_eq!(prompts_with(&pc, "Its answer:"), 1);
    let answer = pc
        .prompts()
        .into_iter()
        .find(|prompt| prompt.contains("Its answer:"))
        .unwrap();
    assert!(answer.contains("issues/7"), "{answer}");
    assert_eq!(created(&server), 1);
}

#[test]
fn a_message_by_title_whose_answer_is_lost_is_delivered_once() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    cut_the_next_answer(&server);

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
    Store::open_read_only(&machine.user.path("state/flottille/flottille.db"))
        .unwrap()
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

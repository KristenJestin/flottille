//! What Flottille tells an agent reaches it (#2358; `docs/agents.md`, "A death"; `docs/tools.md`,
//! "Following a session"): what a cut turn held is given again, whatever its kind, and a report is
//! told when it is made. A pilot and a bot alike. Against the real daemon with the fake ACP agent,
//! throwaway projects and temporary XDG folders; `remote_told_again.rs` is the same across
//! machines.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

const WAKE: &str = "session-turn-ended";
/// How what a cut turn held is given again, of a wake.
const AGAIN: &str = "<cut_message kind=\"session-turn-ended\">";

/// The two kinds of leader of a session.
const LEADERS: [&str; 2] = ["pilot", "bot"];

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// A pause long enough for a wake that was going to come to have come.
fn settle() {
    std::thread::sleep(Duration::from_millis(800));
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

fn count(user: &User, agent: &str, event: &str) -> usize {
    store(user)
        .last_agent_events(agent, event, 200)
        .unwrap()
        .len()
}

/// The wakes stored for `leader`, oldest first.
fn wakes(user: &User, leader: &str) -> Vec<String> {
    let mut wakes: Vec<String> = store(user)
        .last_deliveries(leader, 64)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == WAKE)
        .map(|delivery| delivery.body)
        .collect();
    wakes.reverse();
    wakes
}

/// The texts of the prompts the fake agents received, in order.
fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .map(|p| {
            p["params"]["prompt"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

/// The prompts that take up a cut turn, once there are `many`.
fn taken_up(user: &User, many: usize) -> Vec<String> {
    let cut = || -> Vec<String> {
        prompts(user)
            .into_iter()
            .filter(|prompt| prompt.contains("your last turn was cut"))
            .collect()
    };
    eventually("the cut turn taken up", || cut().len() == many);
    cut()
}

fn reports(text: &str) -> Value {
    json!({"mcp": {"tool": "report", "arguments": {"text": text}}})
}

/// A call that stands for the work a turn does.
fn work() -> Value {
    json!({"mcp": {"tool": "fs_list", "arguments": {}}})
}

fn release(user: &User, name: &str) {
    std::fs::write(user.path("fake").join(name), "").unwrap();
}

/// A user whose agents play `turns`, and their leader, a `pilot` or a `bot`, in Full, once it
/// answered its first message: its id and its MCP session.
fn leader(which: &str, turns: Value) -> (User, String, Mcp) {
    let user = User::with_fake_agent();
    // An agent's process reads the script it starts with.
    user.fake_script(json!({"turns": turns}));
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let id = match which {
        "bot" => {
            let made = user
                .call(
                    "bot.create",
                    json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full"}),
                )
                .unwrap();
            let id = made["bot"]["id"].as_str().unwrap().to_owned();
            user.call("bot.send", json!({"bot": id, "message": "hello"}))
                .unwrap();
            id
        }
        _ => {
            let started = user
                .call(
                    "agent.run",
                    json!({"project": "app", "message": "hello", "gate_mode": "full"}),
                )
                .unwrap();
            started["agent"]["id"].as_str().unwrap().to_owned()
        }
    };
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);
    // A bot that did not `tell` is reminded in a turn of its own.
    let turns = if which == "bot" { 2 } else { 1 };
    eventually("its first turns", || {
        count(&user, &id, "agent.turn_ended") == turns
    });
    (user, id, mcp)
}

/// The session "Login" the leader leads, briefed `Fix the login.`: its id.
fn led(user: &User, mcp: &Mcp) -> String {
    let mut arguments = json!({"kind": "led", "title": "Login", "brief": "Fix the login."});
    let task = mcp.call("bot_task", json!({"action": "add", "title": "Login"}));
    if let Some(number) = task.text.strip_prefix("Task ") {
        let number = number.split_whitespace().next().unwrap();
        arguments["task"] = number.parse::<u64>().unwrap().into();
        arguments["project"] = "app".into();
    }
    let answer = mcp.call("agent_launch", arguments);
    assert!(!answer.error, "{}", answer.text);
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == "Login")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The daemon killed and started again, as a crash and the next command do.
fn restart(user: &User) {
    let daemon = user.status()["pid"].as_u64().unwrap();
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(daemon as i32, libc::SIGKILL) };
    eventually("the daemon's death", || {
        !std::path::Path::new(&format!("/proc/{daemon}")).exists()
    });
    user.status();
}

#[test]
fn a_report_given_to_a_process_that_dies_is_given_again() {
    for which in LEADERS {
        let (user, leader, mcp) = leader(
            which,
            json!([
                {"when": "your last turn was cut", "do": [{"say": "Read."}]},
                {"when": "it reported", "times": 1, "do": [{"die": 3}]},
                {"when": "Fix the login.", "do": [reports("Login fixed."), {"say": "Pushed."}]}
            ]),
        );

        led(&user, &mcp);

        let resumed = taken_up(&user, 1).remove(0);
        assert!(resumed.contains("is given again"), "{which}: {resumed}");
        assert!(resumed.contains(AGAIN), "{which}: {resumed}");
        assert!(
            resumed.contains("Its report:\n\nLogin fixed."),
            "{which}: {resumed}"
        );
        eventually("its turn", || {
            user.call("agent.show", json!({"agent": leader})).unwrap()["agent"]["state"] == "idle"
        });
        assert_eq!(count(&user, &leader, "agent.died"), 1);
    }
}

#[test]
fn what_a_daemon_restart_cut_is_given_again() {
    for which in LEADERS {
        let (user, _, mcp) = leader(
            which,
            json!([
                {"when": "your last turn was cut", "times": 1, "do": [{"hold": "never"}]},
                {"when": "your last turn was cut", "do": [{"say": "Read."}]},
                {"when": "it reported", "times": 1, "do": [{"hold": "never"}]},
                {"when": "Fix the login.", "do": [reports("Login fixed."), {"say": "Pushed."}]}
            ]),
        );
        let session = led(&user, &mcp);
        eventually("the report in a prompt", || {
            prompts(&user).iter().any(|p| p.contains("it reported"))
        });
        eventually("the session at rest", || {
            count(&user, &session, "agent.turn_ended") == 1
        });

        restart(&user);

        let resumed = taken_up(&user, 1).remove(0);
        assert!(
            resumed.contains("Flottille restarted while you worked"),
            "{which}: {resumed}"
        );
        assert!(resumed.contains(AGAIN), "{which}: {resumed}");
        assert_eq!(
            resumed.matches("Login fixed.").count(),
            1,
            "{which}: {resumed}"
        );

        // Cut again before it was read: what the first turn held is given a last time, once.
        restart(&user);

        let resumed = taken_up(&user, 2).remove(1);
        assert_eq!(
            resumed.matches("Login fixed.").count(),
            1,
            "{which}: {resumed}"
        );
        assert_eq!(
            resumed.matches("your last turn was cut").count(),
            1,
            "{which}: {resumed}"
        );
    }
}

#[test]
fn a_report_made_in_the_middle_of_a_turn_reaches_its_leader_at_once() {
    for which in LEADERS {
        let (user, leader, mcp) = leader(which, middle_of_a_turn());
        let session = led(&user, &mcp);

        eventually("the report told", || wakes(&user, &leader).len() == 1);
        let told = wakes(&user, &leader).remove(0);
        assert!(told.contains("it reported"), "{which}: {told}");
        assert!(
            told.contains("Its report:\n\nLogin fixed."),
            "{which}: {told}"
        );
        eventually("the leader woken", || {
            prompts(&user).iter().any(|p| p.contains("Login fixed."))
        });
        assert_eq!(count(&user, &session, "agent.turn_ended"), 0, "{which}");

        // A second report of the same turn is told too.
        release(&user, "second");
        eventually("the second report told", || {
            wakes(&user, &leader).len() == 2
        });
        let told = wakes(&user, &leader).remove(1);
        assert!(
            told.contains("Its report:\n\nLogout covered."),
            "{which}: {told}"
        );
        assert!(!told.contains("Login fixed."), "{which}: {told}");
        assert_eq!(count(&user, &session, "agent.turn_ended"), 0, "{which}");
    }
}

/// A session that reports twice in the middle of its turn.
fn middle_of_a_turn() -> Value {
    json!([{"when": "Fix the login.", "do": [
        reports("Login fixed."), {"hold": "second"},
        reports("Logout covered."), {"hold": "end"},
        {"say": "All of it is pushed."}]}])
}

#[test]
fn the_end_of_that_turn_does_not_say_it_again() {
    for which in LEADERS {
        let (user, leader, mcp) = leader(which, middle_of_a_turn());
        let session = led(&user, &mcp);
        release(&user, "second");
        eventually("the reports told", || wakes(&user, &leader).len() == 2);

        release(&user, "end");

        eventually("the end told", || wakes(&user, &leader).len() == 3);
        settle();
        let told = wakes(&user, &leader);
        assert_eq!(told.len(), 3, "{which}: {told:?}");
        let end = &told[2];
        assert!(end.contains("ended a turn"), "{which}: {end}");
        assert!(end.contains("All of it is pushed."), "{which}: {end}");
        for said in ["it reported", "Login fixed.", "Logout covered."] {
            assert!(!end.contains(said), "{which}: {said}: {end}");
        }
        assert_eq!(count(&user, &session, "agent.turn_ended"), 1);
    }
}

/// A leader at work, `Hold on.`, that makes a call once `leader` is released, and the session it
/// leads, which reported meanwhile: the leader's calls go on with `then`.
fn at_work(then: Value) -> (User, String) {
    let mut steps = vec![json!({"hold": "leader"}), work()];
    steps.extend(then.as_array().cloned().unwrap());
    let (user, leader, mcp) = leader(
        "pilot",
        json!([
            {"when": "your last turn was cut", "do": [{"say": "Read."}]},
            {"when": "Hold on.", "do": steps},
            {"when": "Fix the login.", "do": [
                {"hold": "report"}, reports("Login fixed."), {"hold": "end"}]}
        ]),
    );
    led(&user, &mcp);
    user.call(
        "agent.send",
        json!({"agent": leader, "message": "Hold on."}),
    )
    .unwrap();
    eventually("the leader at work", || {
        prompts(&user).iter().any(|p| p.contains("Hold on."))
    });
    release(&user, "report");
    eventually("the report told", || wakes(&user, &leader).len() == 1);
    release(&user, "leader");
    (user, leader)
}

#[test]
fn a_leader_at_work_gets_a_report_between_two_steps() {
    let (user, leader) = at_work(json!([{"hold": "leader-ends"}]));

    eventually("the report on the call's result", || {
        user.received().iter().any(|record| {
            let body = record["mcp"]["body"].to_string();
            body.contains("<flottille-note") && body.contains("Login fixed.")
        })
    });
    // The turn that got it goes on: its first turn is the only one that ended.
    assert_eq!(count(&user, &leader, "agent.turn_ended"), 1);
}

#[test]
fn a_report_a_call_brought_to_a_process_that_dies_is_given_again() {
    let (user, _) = at_work(json!([{"die": 3}]));

    let resumed = taken_up(&user, 1).remove(0);
    assert!(resumed.contains(AGAIN), "{resumed}");
    assert!(resumed.contains("Its report:\n\nLogin fixed."), "{resumed}");
    // It had made a call after the user's message: that one was read.
    assert!(resumed.contains("- user: \"Hold on.\""), "{resumed}");
}

#[test]
fn a_delivery_already_acted_on_is_quoted_not_repeated() {
    for which in LEADERS {
        let (user, _, mcp) = leader(
            which,
            json!([
                {"when": "your last turn was cut", "do": [{"say": "Read."}]},
                {"when": "it reported", "times": 1, "do": [{"say": "Merging it."}, work(), {"die": 3}]},
                {"when": "Fix the login.", "do": [reports("Login fixed."), {"say": "Pushed."}]}
            ]),
        );

        led(&user, &mcp);

        let resumed = taken_up(&user, 1).remove(0);
        assert!(!resumed.contains(AGAIN), "{which}: {resumed}");
        assert!(!resumed.contains("is given again"), "{which}: {resumed}");
        let (_, quoted) = resumed
            .split_once("You were told this already")
            .unwrap_or_else(|| panic!("{which}: {resumed}"));
        assert!(
            quoted.contains("- session-turn-ended: \"Session \"Login\""),
            "{which}: {resumed}"
        );
        assert!(quoted.contains("Login fixed."), "{which}: {resumed}");
    }
}

//! What Flottille tells an agent reaches it (#2358; `docs/agents.md`, "A death"; `docs/tools.md`,
//! "Following a session"): what a cut turn held is given again, whatever its kind, and a report
//! waits a minute at most for the end of its turn. A pilot and a bot alike. Against the real daemon with the fake ACP agent,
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
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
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

/// A little more than a minute passes, and the sweep looks.
fn a_minute(user: &User) {
    user.call("test.advance", json!({"ms": 61_000})).unwrap();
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
fn a_report_that_ends_its_turn_wakes_its_leader_once() {
    for which in LEADERS {
        let (user, leader, mcp) = leader(
            which,
            json!([{"when": "Fix the login.", "do": [
                reports("Login fixed."), {"say": "All of it is pushed."}]}]),
        );

        led(&user, &mcp);

        eventually("the leader woken", || !wakes(&user, &leader).is_empty());
        a_minute(&user);
        settle();
        let told = wakes(&user, &leader);
        assert_eq!(told.len(), 1, "{which}: {told:?}");
        for said in [
            "ended a turn: it reported.",
            "Its report:\n\nLogin fixed.",
            "All of it is pushed.",
        ] {
            assert!(told[0].contains(said), "{which}: {said}: {told:?}");
        }
    }
}

/// A session that reports, then twice at once in the middle of its turn.
fn middle_of_a_turn() -> Value {
    json!([{"when": "Fix the login.", "do": [
        reports("Login fixed."), {"hold": "second"},
        reports("Logout covered."), reports("Tests written."), {"hold": "end"},
        {"say": "All of it is pushed."}]}])
}

/// Waits until the session made `many` reports.
fn reported(user: &User, session: &str, many: usize) {
    eventually("its reports", || {
        count(user, session, "agent.reported") == many
    });
}

#[test]
fn a_report_made_in_the_middle_of_a_turn_reaches_its_leader_within_the_minute() {
    for which in LEADERS {
        let (user, leader, mcp) = leader(which, middle_of_a_turn());
        let session = led(&user, &mcp);
        reported(&user, &session, 1);
        user.call("test.advance", json!({"ms": 30_000})).unwrap();
        settle();
        assert!(wakes(&user, &leader).is_empty(), "{which}: too soon");

        a_minute(&user);

        let told = wakes(&user, &leader);
        assert_eq!(told.len(), 1, "{which}: {told:?}");
        assert!(
            told[0].contains("goes on with its turn: it reported."),
            "{which}: {told:?}"
        );
        assert!(
            told[0].contains("Its report:\n\nLogin fixed."),
            "{which}: {told:?}"
        );
        eventually("the leader woken", || {
            prompts(&user).iter().any(|p| p.contains("Login fixed."))
        });

        // Two more within a minute: one wake says both.
        release(&user, "second");
        reported(&user, &session, 3);
        a_minute(&user);
        let told = wakes(&user, &leader);
        assert_eq!(told.len(), 2, "{which}: {told:?}");
        for said in ["Logout covered.", "Tests written."] {
            assert!(told[1].contains(said), "{which}: {said}: {told:?}");
        }
        assert!(!told[1].contains("Login fixed."), "{which}: {told:?}");
        assert_eq!(count(&user, &session, "agent.turn_ended"), 0, "{which}");
    }
}

#[test]
fn the_end_of_that_turn_does_not_say_it_again() {
    for which in LEADERS {
        let (user, leader, mcp) = leader(which, middle_of_a_turn());
        let session = led(&user, &mcp);
        release(&user, "second");
        reported(&user, &session, 3);
        a_minute(&user);
        assert_eq!(wakes(&user, &leader).len(), 1, "{which}");

        release(&user, "end");

        eventually("the end told", || wakes(&user, &leader).len() == 2);
        a_minute(&user);
        settle();
        let told = wakes(&user, &leader);
        assert_eq!(told.len(), 2, "{which}: {told:?}");
        let end = &told[1];
        assert!(end.contains("ended a turn"), "{which}: {end}");
        assert!(end.contains("All of it is pushed."), "{which}: {end}");
        for said in ["it reported", "Login fixed.", "Logout covered."] {
            assert!(!end.contains(said), "{which}: {said}: {end}");
        }
    }
}

#[test]
fn a_report_never_cuts_its_leader_s_turn() {
    for which in LEADERS {
        let (user, leader, mcp) = leader(
            which,
            json!([
                {"when": "Hold on.", "do": [{"hold": "leader"}, {"say": "Done."}]},
                {"when": "Fix the login.", "do": [reports("Login fixed."), {"hold": "end"}]}
            ]),
        );
        let session = led(&user, &mcp);
        reported(&user, &session, 1);
        let method = match which {
            "bot" => ("bot.send", "bot"),
            _ => ("agent.send", "agent"),
        };
        user.call(
            method.0,
            json!({method.1: leader.clone(), "message": "Hold on."}),
        )
        .unwrap();
        eventually("the leader at work", || {
            prompts(&user).iter().any(|p| p.contains("Hold on."))
        });
        let ended = count(&user, &leader, "agent.turn_ended");

        a_minute(&user);
        // Past the time a note has to be taken, twice.
        a_minute(&user);
        settle();

        assert_eq!(wakes(&user, &leader).len(), 1, "{which}");
        assert_eq!(
            count(&user, &leader, "agent.turn_ended"),
            ended,
            "{which}: its turn was cut"
        );
        release(&user, "leader");
        eventually("the report read once its turn ended", || {
            prompts(&user).iter().any(|p| p.contains("Login fixed."))
        });
        let ends = store(&user)
            .last_agent_events(&leader, "agent.turn_ended", 200)
            .unwrap();
        assert!(
            ends.iter().all(|end| end.data["stop_reason"] == "end_turn"),
            "{which}: {ends:?}"
        );
    }
}

#[test]
fn a_report_untold_when_the_daemon_stops_is_told_once_after() {
    for (which, goes_on) in [
        ("pilot", true),
        ("bot", true),
        ("pilot", false),
        ("bot", false),
    ] {
        let (user, leader, mcp) = leader(
            which,
            json!([
                {"when": "your last turn was cut", "do": [
                    {"hold": "end"}, {"say": "All of it is pushed."}]},
                {"when": "Fix the login.", "do": [reports("Login fixed."), {"hold": "never"}]}
            ]),
        );
        let session = led(&user, &mcp);
        reported(&user, &session, 1);

        restart(&user);

        taken_up(&user, 1);
        settle();
        assert!(wakes(&user, &leader).is_empty(), "{which}: too soon");
        if goes_on {
            a_minute(&user);
            assert_eq!(wakes(&user, &leader).len(), 1, "{which}");
        }
        release(&user, "end");
        eventually("the end told", || {
            wakes(&user, &leader).len() == 1 + usize::from(goes_on)
        });
        a_minute(&user);
        settle();
        let told = wakes(&user, &leader);
        assert_eq!(told.len(), 1 + usize::from(goes_on), "{which}: {told:?}");
        assert!(told[0].contains("Its report:\n\nLogin fixed."), "{told:?}");
        assert_eq!(
            told.join("\n").matches("Login fixed.").count(),
            1,
            "{which}: {told:?}"
        );
    }
}

/// What a call of the turn brought is given again as what its prompt held: a child's report, which
/// its parent at work reads on its next result.
#[test]
fn a_note_a_call_brought_to_a_process_that_dies_is_given_again() {
    let (user, leader, mcp) = leader(
        "pilot",
        json!([
            {"when": "your last turn was cut", "do": [{"say": "Read."}]},
            {"when": "Hold on.", "do": [{"hold": "leader"}, work(), {"die": 3}]},
            {"when": "Write the tests.", "do": [{"hold": "report"}, reports("Tests written.")]}
        ]),
    );
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "worker", "brief": "Write the tests."}),
    );
    assert!(!answer.error, "{}", answer.text);
    user.call(
        "agent.send",
        json!({"agent": leader, "message": "Hold on."}),
    )
    .unwrap();
    eventually("the leader at work", || {
        prompts(&user).iter().any(|p| p.contains("Hold on."))
    });
    release(&user, "report");
    eventually("the child's report stored", || {
        store(&user)
            .last_deliveries(&leader, 64)
            .unwrap()
            .iter()
            .any(|delivery| delivery.kind == "child-report")
    });
    release(&user, "leader");

    let resumed = taken_up(&user, 1).remove(0);
    let (_, again) = resumed
        .split_once("<cut_message kind=\"child-report\">")
        .unwrap_or_else(|| panic!("{resumed}"));
    assert!(again.contains("Tests written."), "{resumed}");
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

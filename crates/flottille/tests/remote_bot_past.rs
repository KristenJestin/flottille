//! What came to a bot of another machine (#2762, `docs/bots.md`, "What came to it"): read from here
//! as on its own, by the request that reads its tasks there; and what a third party said on another
//! machine is of the same source there as here. A hub served in the test on 127.0.0.1 and two
//! daemons, each with its own temporary HOME and XDG folders and fake agents, the fake `gh` on the
//! server.

use crate::common::{User, read_line_patiently};
use crate::remote::{NoKeyring, signed};
use crate::remote_bot_reads::machines;
use crate::remote_bot_scope::{bot, machines_of, passed};
use crate::remote_bot_sessions::task_for;
use crate::remote_bot_writes::on_github;
use crate::remote_deliveries::prompts_with;
use crate::remote_launch::{Machine, allowing, eventually, runner_user, server_user, sign_in};

use std::io::Write;
use std::os::unix::net::UnixStream;

use flottille_link::DeviceKey;
use serde_json::{Value, json};

/// What `machine`'s daemon answers its user's request to the machine `to`.
pub(crate) fn asked_of(machine: &Machine, to: &str, method: &str, params: Value) -> Value {
    machine.user.status();
    let folder = machine.user.path("state/flottille/remote");
    let key = DeviceKey::load(&NoKeyring, &folder).unwrap().unwrap();
    let socket = machine.user.path("runtime/flottille/daemon.sock");
    let mut stream = UnixStream::connect(socket).unwrap();
    writeln!(stream, "{}", signed(&key, "1", to, method, params)).unwrap();
    let answer: Value = serde_json::from_str(&read_line_patiently(stream)).unwrap();
    assert!(answer["error"].is_null(), "{answer:#}");
    answer["result"].clone()
}

fn past(machine: &Machine, bot: &str) -> Vec<Value> {
    let answer = machine.user.call("bot.past", json!({"bot": bot})).unwrap();
    answer["past"].as_array().unwrap().clone()
}

/// Ada, bot of `pc`, follows the ticket #5 of `site`, which the server alone has, and someone
/// comments on it: her id, once she read it.
fn told_from_the_server(pc: &Machine, server: &Machine) -> String {
    on_github(server);
    let refresh = |user: &User| {
        user.call("items.refresh", json!({"project": "site"}))
            .unwrap()
    };
    refresh(&server.user);
    let (ada, mcp) = bot(pc, "full", json!(["app", "site"]));
    let task = task_for(&mcp, "Bring the docs up to date");
    passed(&mcp.call(
        "tickets",
        json!({"action": "subscribe", "in_project": "site", "ticket": "#5", "task": task,
            "events": ["commented"]}),
    ));
    server.user.gh_script(json!({"issues": {"acme/site": {
        "5": {"number": 5, "title": "The docs are out of date", "state": "OPEN",
            "body": "About it", "url": "https://github.com/acme/site/issues/5",
            "createdAt": "2026-10-01T10:00:00Z", "updatedAt": "2999-01-01T00:00:01Z",
            "labels": [], "assignees": [],
            "comments": [{"author": {"login": "maya"}, "body": "The install page too"}]}}}}));
    refresh(&server.user);
    eventually("what came, read", || {
        past(pc, &ada)
            .first()
            .is_some_and(|told| !told["turn"]["ended_at"].is_null())
    });
    ada
}

#[test]
fn what_came_to_a_bot_of_another_machine_is_read_from_here() {
    let (_hub, pc, server) = machines();
    let ada = told_from_the_server(&pc, &server);

    // Its own machine says it, and the server asks it as it asks its tasks.
    let here = past(&pc, &ada);
    assert_eq!(here.len(), 1, "{here:#?}");
    let there = asked_of(&server, "pc", "bot.past", json!({"bot": ada}));
    assert_eq!(there["past"], json!(here));

    // What the server read is of the same source as what this machine would have.
    let thing = &here[0]["things"][0];
    assert_eq!(
        thing["source"],
        json!({"kind": "ticket", "project": "site", "name": ".", "what": "5"}),
        "{thing:#}"
    );
    assert_eq!(thing["line"], "A comment by maya: The install page too");
    assert_eq!(thing["told_to"], json!([{"agent": ada, "name": "Ada"}]));
    // The server keeps no past of its own for a bot it does not hold.
    let own = server.user.call("bot.past", json!({})).unwrap();
    assert_eq!(own["past"], json!([]));
}

/// A machine of before knows no source with a delivery: what it is told still comes, once.
#[test]
fn a_machine_of_before_is_told_without_the_source() {
    let before = runner_user().with_env("FLOTTILLE_TEST_UNKNOWN_MESSAGES", "deliver.came");
    sign_in(&before);
    let (_hub, pc, server, _, _) = machines_of(before, server_user(allowing()).with_fake_gh());

    let ada = told_from_the_server(&pc, &server);

    let told = past(&pc, &ada);
    assert_eq!(told.len(), 1, "{told:#?}");
    assert_eq!(told[0]["kind"], "subscription", "{told:#?}");
    assert!(told[0]["things"][0]["source"].is_null(), "{told:#?}");
    assert_eq!(prompts_with(&pc, "The install page too"), 1);
}

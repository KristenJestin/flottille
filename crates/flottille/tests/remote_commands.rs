//! An extension's command typed as a message (`/review`) for a session of a machine that is off
//! (`docs/remote.md`, "What the user writes to a machine that is off"): run there once it is back,
//! once, its daemon killed meanwhile included. A hub served in the test and two daemons, each with
//! its own temporary HOME and XDG folders, fake agents and throwaway repositories. The same on one
//! machine is in `review.rs`.

use crate::common;
use crate::remote::{
    Held, Machine, TestHub, eventually, holding, killed_at, pc_and_server_on, signed,
};

use common::User;
use serde_json::{Value, json};

/// The review's agents hang in their turn; every other prompt is answered `ok`.
fn agent_user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "of the change of workspace", "do": [{"hang": true}]}
    ]}));
    user
}

/// A session of `server` in a workspace with a change to review: its id.
fn changed_session(server: &User) -> String {
    let folder = server.path("work/app");
    server.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    server.git(&folder, &["add", "."]);
    server.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let call = |method: &str, params: Value| server.call(method, params).unwrap();
    call("project.add", json!({"folder": folder, "name": "app"}));
    call("extension.set", json!({"name": "review", "enabled": true}));
    let workspace = call("workspace.create", json!({"project": "app", "name": "w"}));
    eventually("the workspace", || {
        call("workspace.show", json!({"project": "app", "name": "w"}))["state"] == "ready"
    });
    let place = std::path::PathBuf::from(workspace["folder"].as_str().unwrap());
    std::fs::write(place.join("login.rs"), "pub fn login() {}\n").unwrap();
    server.git(&place, &["add", "."]);
    server.git(&place, &["commit", "--quiet", "-m", "login"]);
    let run = json!({"project": "app", "workspace": "w", "message": "build the login"});
    let session = call("agent.run", run)["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the session's first turn", || {
        call("agent.show", json!({"agent": session}))["agent"]["state"] == "idle"
    });
    session
}

/// `/review` typed on pc for a session of the server's, out of its reach, and the server stopped as
/// it starts that review, once its link is back.
fn starting(before: impl Fn(&Machine, &str)) -> (TestHub, Machine, Machine, String) {
    let (mut hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), holding(agent_user()));
    let session = changed_session(&server.user);
    before(&server, &session);
    hub.stop();
    pc.wait_for("server", "offline");
    let kept = pc.raw(&signed(
        &pc.device(),
        "1",
        "server",
        "agent.send",
        json!({"agent": session, "message": "/review", "delivery": "user-0123456789abcdef"}),
    ));
    assert!(kept["result"]["waits"].is_string(), "{kept}");
    Held::Review.hold(&server);
    hub.start_again();
    Held::Review.reached(&server);
    (hub, pc, server, session)
}

/// What a query of one number answers in the store of `machine`.
fn count(machine: &Machine, query: &str) -> u64 {
    let store = rusqlite::Connection::open(machine.user.path("state/flottille/flottille.db"));
    let store = store.unwrap();
    store
        .busy_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    store.query_row(query, [], |row| row.get(0)).unwrap()
}

/// The review asked for runs, alone, and pc keeps nothing more to send.
fn started_once(pc: &Machine, server: &Machine, session: &str) {
    let running = || {
        let listed = server.user.call("review.list", json!({"session": session}));
        let listed = listed.unwrap()["reviews"].as_array().unwrap().clone();
        listed.iter().filter(|r| r["state"] == "running").count()
    };
    eventually("the review runs", || running() == 1);
    eventually("pc sent what it kept", || {
        count(pc, "SELECT count(*) FROM outbox") == 0
    });
    eventually("the command is over", || {
        count(
            server,
            "SELECT count(*) FROM deliveries WHERE state = 'begun'",
        ) == 0
    });
    assert_eq!(running(), 1);
    let launched = "SELECT count(*) FROM agents WHERE parent IS NOT NULL";
    assert_eq!(count(server, launched), 1);
}

#[test]
fn a_review_asked_of_a_machine_that_restarts_as_it_starts_is_started_once_or_said_not_done() {
    let (mut hub, pc, server, session) = starting(|_, _| {});
    killed_at(Held::Review, &mut hub, &pc, &server);

    hub.start_again();

    started_once(&pc, &server, &session);
}

#[test]
fn an_older_review_said_to_have_failed_as_one_is_asked_is_not_the_one_asked() {
    // A review whose lead is gone: it is said to have failed as the next one starts.
    let (mut hub, pc, server, session) = starting(|server, session| {
        let store = rusqlite::Connection::open(server.user.path("state/flottille/flottille.db"));
        let written = store.unwrap().execute(
            "INSERT INTO ext_review_reviews (project, session, workspace, pilot, round, state, \
             passes, files, diffs, before, started_at) \
             VALUES ('app', ?1, 'w', 'gone', 1, 'running', '[]', '[]', '[]', '[]', 1)",
            [session],
        );
        assert_eq!(written.unwrap(), 1);
    });
    assert_eq!(
        count(
            &server,
            "SELECT count(*) FROM events WHERE name = 'review.failed'"
        ),
        1
    );
    killed_at(Held::Review, &mut hub, &pc, &server);

    hub.start_again();

    started_once(&pc, &server, &session);
}

#[test]
fn a_review_that_comes_again_while_it_starts_is_started_once() {
    let (mut hub, pc, server, session) = starting(|_, _| {});

    // The link is cut and back: pc, which had no answer, sends it again.
    hub.stop();
    pc.wait_for("server", "offline");
    hub.start_again();
    eventually("it came again", || {
        server.log().contains("from another machine is taken later")
    });
    Held::Review.release(&server);
    // Sent again at once on a new link, not in half a minute.
    hub.stop();
    pc.wait_for("server", "offline");
    hub.start_again();

    started_once(&pc, &server, &session);
}

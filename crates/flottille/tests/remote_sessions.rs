//! The light copy of each machine's list, and the close kept for a machine that is off (#1150,
//! `docs/remote.md`, "One list of every machine"): a runner tells the machines it links to the
//! sessions it holds (title, project, state, last exchange, never the conversation), each keeps
//! it in its store, and a close the user asks of a session of a machine that is off is stored
//! before it is sent, then sent once when that machine links again. A hub served in the test on
//! 127.0.0.1 and two daemons, each with its own temporary HOME and XDG folders and fake agents; a
//! machine "off" is its daemon stopped, then started again on the same folders; throwaway
//! repositories.

use crate::common;
use crate::remote::{Machine, NoKeyring, eventually, pc_and_server_on, signed};

use common::User;
use flottille_link::{DeviceKey, Request};
use serde_json::{Value, json};
use std::time::{Duration, SystemTime};

fn add_app(user: &User) {
    add_app_at(user, None);
}

/// The project `app` over a throwaway repository, whose remote `origin` is `remote` when given.
fn add_app_at(user: &User, remote: Option<&str>) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    if let Some(remote) = remote {
        user.git(&folder, &["remote", "add", "origin", remote]);
    }
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

/// A session the user starts in `app` on `machine`, its first turn ended: its id.
fn session(machine: &Machine, message: &str) -> String {
    let started = machine
        .user
        .call("agent.run", json!({"project": "app", "message": message}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || state(machine, &id) == "idle");
    id
}

fn state(machine: &Machine, agent: &str) -> String {
    machine
        .user
        .call("agent.show", json!({"agent": agent}))
        .map(|shown| {
            shown["agent"]["state"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .unwrap_or_default()
}

/// The sessions `machine` keeps of the machine `name`, as `remote.sessions` lists them.
fn kept_of(machine: &Machine, name: &str) -> Vec<Value> {
    let lists = machine.user.call("remote.sessions", json!({})).unwrap();
    lists["machines"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|list| list["name"] == name)
        .and_then(|list| list["sessions"].as_array().cloned())
        .unwrap_or_default()
}

fn kept_ids(machine: &Machine, name: &str) -> Vec<String> {
    kept_of(machine, name)
        .iter()
        .filter_map(|session| session["id"].as_str().map(str::to_owned))
        .collect()
}

fn off(machine: &Machine) {
    let stopped = machine.user.run(&["daemon", "stop"]);
    assert!(stopped.status.success(), "{}", machine.log());
}

fn on(machine: &Machine) {
    machine.user.status();
}

/// A hub, `pc` its first member and `server` a runner, linked, each with the project `app`.
fn pc_and_server() -> (crate::remote::TestHub, Machine, Machine) {
    let (hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    add_app(&pc.user);
    add_app(&server.user);
    (hub, pc, server)
}

/// The close of `agent` on `machine` as this machine's client signs it.
fn close_of(pc: &Machine, machine: &str, agent: &str) -> Value {
    let line = signed(
        &pc.device(),
        "close-1",
        machine,
        "agent.stop",
        json!({"agent": agent}),
    );
    serde_json::from_str(&line).unwrap()
}

/// #1893, Machines are one: a routine's run on server is the routine's on pc too: pc's list says
/// so of its row, and says what server's routines hold, as server's own window reads them.
#[test]
fn a_routine_s_run_on_another_machine_is_said_so_with_what_its_routines_hold() {
    let (_hub, pc, server) = pc_and_server();
    server.user.fake_script(json!({"turns": [
        {"when": "Look through the whole backlog", "do": [{"hold": "release"}]},
    ]}));
    server
        .user
        .call(
            "routine.add",
            json!({"name": "Backlog", "project": "app", "mode": "auto",
                "prompt": "Look through the whole backlog", "schedule": "weekdays 08:30"}),
        )
        .unwrap();
    server
        .user
        .call("routine.run", json!({"routine": "Backlog"}))
        .unwrap();
    let run = || {
        server
            .user
            .call("routine.show", json!({"routine": "Backlog"}))
            .unwrap()["runs"][0]
            .clone()
    };
    eventually("the run's session", || run()["session"].is_string());
    let session = run()["session"].as_str().unwrap().to_owned();

    eventually("pc says server's run is its routine's", || {
        kept_of(&pc, "server")
            .iter()
            .any(|row| row["id"] == session.as_str() && row["routine"] == true)
    });
    eventually("pc says what server's routines hold", || {
        let lists = pc.user.call("remote.sessions", json!({})).unwrap();
        lists["machines"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|list| list["name"] == "server")
            .is_some_and(|list| {
                list["routines"] == json!([{"name": "app", "running": 1, "results": 0}])
            })
    });
    // Server's own list says it of its own row too.
    let own = server.user.call("remote.sessions", json!({})).unwrap();
    assert_eq!(
        own["this_routines"],
        json!([{"name": "app", "running": 1, "results": 0}]),
        "{own}"
    );
    std::fs::write(server.user.path("fake/release"), "").unwrap();
}

#[test]
fn a_runner_s_sessions_are_kept_by_the_other_machine_without_their_conversation() {
    let (_hub, pc, server) = pc_and_server();
    let agent = session(&server, "Ship the server part");

    eventually("pc keeps server's session", || {
        kept_ids(&pc, "server").contains(&agent)
    });
    let kept = kept_of(&pc, "server");
    let row = kept.iter().find(|row| row["id"] == agent.as_str()).unwrap();
    assert_eq!(row["project"], "app");
    assert_eq!(row["title"], "Ship the server part");
    assert!(row["exchanged_at"].as_u64().is_some(), "{row}");
    assert!(row["state"].is_string(), "{row}");
    // Light: what the row says, never the conversation. What its ghost holds of its line, once
    // it has one, is what a row says of its place, model and subject (#1452) and whom it waits on
    // (#1578), the last run it followed that ended (#1494), what its tree follows, how many
    // browsers its session has open (#1691), whether the user keeps it open (#1957), its wait at a
    // usage limit (#2571) and where it may run (#2573).
    if !row["line"].is_null() {
        let mut said: Vec<&str> = row["line"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        said.sort_unstable();
        assert_eq!(
            said,
            [
                "blocked",
                "bot",
                "browsers",
                "id",
                "pinned",
                "places",
                "quota",
                "run",
                "runs_on",
                "subject",
                "workspace"
            ],
            "{row}"
        );
    }
    let mut keys: Vec<&str> = row
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .filter(|key| !["line", "subscriptions", "sub_agents"].contains(key))
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "created_at",
            "exchanged_at",
            "id",
            "pilot",
            "pilot_elsewhere",
            "project",
            "routine",
            "state",
            "title"
        ],
        "{row}"
    );
    // This machine's own list is said too, for a client that reads the others'.
    let mine = session(&pc, "Fix the pc part");
    eventually("pc says its own list", || {
        pc.user.call("remote.sessions", json!({})).unwrap()["this"]
            .as_array()
            .is_some_and(|own| own.iter().any(|row| row["id"] == mine.as_str()))
    });
}

#[test]
fn another_machine_never_lists_a_session_its_own_window_hides() {
    let (_hub, pc, server) = pc_and_server();
    let gone = session(&server, "Left in a project without a file");
    eventually("pc keeps server's session", || {
        kept_ids(&pc, "server").contains(&gone)
    });

    // The project's file deleted, whatever removed it: the server's own window shows no project
    // `app`, nor its sessions.
    std::fs::remove_file(server.user.project_file("app")).unwrap();
    server.user.call("project.list", json!({})).unwrap();

    eventually("pc no longer lists it", || {
        !kept_ids(&pc, "server").contains(&gone)
    });
    let own = server.user.call("remote.sessions", json!({})).unwrap();
    assert!(
        own["this"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["id"] != gone.as_str()),
        "{own}"
    );
    // A session of a project the machine knows is still told.
    server
        .user
        .call(
            "project.add",
            json!({"folder": server.user.path("work/app"), "name": "app"}),
        )
        .unwrap();
    let again = session(&server, "Back in a project with a file");
    eventually("pc lists the session of a known project", || {
        kept_ids(&pc, "server").contains(&again)
    });
}

#[test]
fn another_machine_lists_a_session_of_a_project_whose_file_cannot_be_read_as_a_whole() {
    let (_hub, pc, server) = pc_and_server();
    let agent = session(&server, "Kept while the folder is unreadable");
    eventually("pc keeps server's session", || {
        kept_ids(&pc, "server").contains(&agent)
    });

    // The folder of the projects' files is no folder: none can be listed, so none is hidden.
    let folder = server.user.project_file("app").parent().unwrap().to_owned();
    let saved = server.user.path("projects-saved");
    std::fs::rename(&folder, &saved).unwrap();
    std::fs::write(&folder, "not a folder").unwrap();
    let again = server.user.call("remote.sessions", json!({})).unwrap();

    assert!(
        again["this"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == agent.as_str()),
        "{again}"
    );
    std::fs::remove_file(&folder).unwrap();
    std::fs::rename(&saved, &folder).unwrap();
}

#[test]
fn a_session_of_a_project_whose_file_has_a_typo_is_told_again_once_it_is_fixed() {
    let (_hub, pc, server) = pc_and_server();
    let agent = session(&server, "Kept through a typo");
    let file = server.user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();

    // As on its own window, which shows no project `app` while its file cannot be used.
    std::fs::write(&file, "this is = = not toml\n").unwrap();
    eventually("pc no longer lists it", || {
        server.user.call("project.list", json!({})).unwrap();
        !kept_ids(&pc, "server").contains(&agent)
    });

    std::fs::write(&file, text).unwrap();
    eventually("pc lists it again", || {
        server.user.call("project.list", json!({})).unwrap();
        kept_ids(&pc, "server").contains(&agent)
    });
}

#[test]
fn the_copy_of_a_machine_that_is_off_stays_across_a_restart() {
    let (_hub, pc, server) = pc_and_server();
    let agent = session(&server, "Ship the server part");
    eventually("pc keeps server's session", || {
        kept_ids(&pc, "server").contains(&agent)
    });

    off(&server);
    pc.wait_for("server", "offline");
    off(&pc);
    on(&pc);

    assert!(kept_ids(&pc, "server").contains(&agent), "{}", pc.log());
}

#[test]
fn closing_a_session_of_a_machine_that_is_off_is_sent_when_it_comes_back() {
    let (_hub, pc, server) = pc_and_server();
    let agent = session(&server, "Ship the server part");
    eventually("pc keeps server's session", || {
        kept_ids(&pc, "server").contains(&agent)
    });
    off(&server);
    pc.wait_for("server", "offline");

    let request = close_of(&pc, "server", &agent);
    pc.user
        .call("remote.close", json!({"request": request}))
        .unwrap();
    // Kept once, however often it is asked.
    pc.user
        .call("remote.close", json!({"request": request}))
        .unwrap();

    // It leaves this machine's copy at once.
    assert!(!kept_ids(&pc, "server").contains(&agent));
    on(&server);
    pc.wait_for("server", "online");
    eventually("the session ended on server", || {
        state(&server, &agent) == "ended"
    });
    assert!(
        server.log().contains("agent.stop asked by pc"),
        "{}",
        server.log()
    );
    // Its list, told again, holds it no more.
    std::thread::sleep(std::time::Duration::from_secs(2));
    assert!(!kept_ids(&pc, "server").contains(&agent));
}

#[test]
fn a_close_for_another_machine_or_of_another_method_is_refused() {
    let (_hub, pc, server) = pc_and_server();
    let agent = session(&server, "Ship the server part");

    let for_pc = close_of(&pc, "pc", &agent);
    let refused = pc
        .user
        .call("remote.close", json!({"request": for_pc}))
        .unwrap_err();
    assert!(refused.1.contains("another machine"), "{refused:?}");

    let line = signed(
        &pc.device(),
        "send-1",
        "server",
        "agent.send",
        json!({"agent": agent, "message": "hi"}),
    );
    let send: Value = serde_json::from_str(&line).unwrap();
    let refused = pc
        .user
        .call("remote.close", json!({"request": send}))
        .unwrap_err();
    assert!(refused.1.contains("agent.stop"), "{refused:?}");
    assert_eq!(state(&server, &agent), "idle");
}

/// The close of `agent` on `machine`, signed by `key` `ago` before now, as a client writes it.
fn close_signed(key: &DeviceKey, machine: &str, agent: &str, ago: Duration) -> Value {
    let at = SystemTime::now() - ago;
    let request = Request::sign(
        key,
        "close-1",
        machine,
        "agent.stop",
        &json!({"agent": agent}),
        at,
    )
    .unwrap();
    serde_json::to_value(request).unwrap()
}

/// The words of the inbox's entries that say a message was dropped.
fn dropped_words(machine: &Machine) -> Vec<String> {
    machine.user.call("inbox.list", json!({})).unwrap()["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["kind"] == "dropped")
        .filter_map(|entry| entry["text"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn a_close_replayed_after_a_resume_stops_nothing() {
    let (_hub, pc, server) = pc_and_server();
    let agent = session(&server, "Ship the server part");
    eventually("pc keeps server's session", || {
        kept_ids(&pc, "server").contains(&agent)
    });
    off(&server);
    pc.wait_for("server", "offline");
    let request = close_of(&pc, "server", &agent);
    pc.user
        .call("remote.close", json!({"request": request}))
        .unwrap();
    on(&server);
    pc.wait_for("server", "online");
    eventually("the session ended on server", || {
        state(&server, &agent) == "ended"
    });

    // The user resumes it on server; then the same signed close comes again (the outbox after a
    // lost answer, or a member that saw it signed).
    server
        .user
        .call("agent.resume", json!({"agent": agent}))
        .unwrap();
    assert_eq!(state(&server, &agent), "idle");
    pc.user
        .call("remote.close", json!({"request": request}))
        .unwrap();

    // It is answered (the session is back in pc's list, no close waits any more) and did nothing.
    eventually("the replayed close is answered", || {
        kept_ids(&pc, "server").contains(&agent)
    });
    assert_eq!(state(&server, &agent), "idle", "{}", server.log());
    assert_eq!(
        server.log().matches("agent.stop asked by pc").count(),
        1,
        "{}",
        server.log()
    );
}

#[test]
fn a_close_a_list_that_is_behind_refuses_is_kept_and_sent_again_later() {
    let (_hub, pc, server) = pc_and_server();
    let agent = session(&server, "Ship the server part");
    eventually("pc keeps server's session", || {
        kept_ids(&pc, "server").contains(&agent)
    });
    // Signed by a device server's member list does not hold (yet): it may be a list that is
    // behind, so the refusal is for now.
    let stranger = DeviceKey::load_or_make(&NoKeyring, &pc.user.path("stranger")).unwrap();
    let request = close_signed(&stranger, "server", &agent, Duration::ZERO);
    pc.user
        .call("remote.close", json!({"request": request}))
        .unwrap();

    eventually("server answers it for later", || {
        server
            .log()
            .contains("a close from another machine is taken later")
    });
    assert!(
        server.log().contains("not signed by a member"),
        "{}",
        server.log()
    );
    std::thread::sleep(Duration::from_secs(1));
    assert!(dropped_words(&pc).is_empty(), "{:?}", dropped_words(&pc));
    // Still waiting to be sent: the session stays out of pc's list, and open on server.
    assert!(!kept_ids(&pc, "server").contains(&agent));
    assert_eq!(state(&server, &agent), "idle");
}

#[test]
fn a_close_refused_for_good_is_dropped_and_names_the_session() {
    let (_hub, pc, server) = pc_and_server();
    let agent = session(&server, "Ship the server part");
    eventually("pc keeps server's session", || {
        kept_ids(&pc, "server").contains(&agent)
    });
    // Signed 31 days ago: older than a close counts for, however often it is sent.
    let old = close_signed(
        &pc.device(),
        "server",
        &agent,
        Duration::from_secs(31 * 24 * 3600),
    );
    pc.user
        .call("remote.close", json!({"request": old}))
        .unwrap();

    eventually("the drop is said in the inbox", || {
        !dropped_words(&pc).is_empty()
    });
    let words = dropped_words(&pc).join(" ");
    assert!(words.contains("close"), "{words}");
    assert!(words.contains("Ship the server part"), "{words}");
    assert!(!words.contains("agent  of"), "{words}");
    assert_eq!(state(&server, &agent), "idle");
    // The session is in pc's list again.
    assert!(kept_ids(&pc, "server").contains(&agent));
}

#[test]
fn a_second_close_of_a_session_replaces_the_one_waiting() {
    let (_hub, pc, server) = pc_and_server();
    let agent = session(&server, "Ship the server part");
    eventually("pc keeps server's session", || {
        kept_ids(&pc, "server").contains(&agent)
    });
    off(&server);
    pc.wait_for("server", "offline");
    // The first is too old to be served, the second is the user's close now: the latest is the
    // one kept.
    let old = close_signed(
        &pc.device(),
        "server",
        &agent,
        Duration::from_secs(31 * 24 * 3600),
    );
    let fresh = close_signed(&pc.device(), "server", &agent, Duration::ZERO);
    for request in [&old, &fresh] {
        pc.user
            .call("remote.close", json!({"request": request}))
            .unwrap();
    }

    on(&server);
    pc.wait_for("server", "online");
    eventually("the session ended on server", || {
        state(&server, &agent) == "ended"
    });
    assert!(dropped_words(&pc).is_empty(), "{:?}", dropped_words(&pc));
}

/// What `machine` keeps of the projects of the machine `name`, as `remote.sessions` lists them.
fn projects_of(machine: &Machine, name: &str) -> Vec<Value> {
    let lists = machine.user.call("remote.sessions", json!({})).unwrap();
    lists["machines"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|list| list["name"] == name)
        .and_then(|list| list["projects"].as_array().cloned())
        .unwrap_or_default()
}

#[test]
fn a_runner_lists_its_projects_by_their_remotes_and_the_copy_stays_across_a_restart() {
    // Written as the server's user wrote them: the scheme, the user, the `.git` and the case of
    // the host are not what tells repositories apart, and a credential never travels.
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    add_app(&pc.user);
    add_app_at(
        &server.user,
        Some("https://user:secret@GIT.example/acme/app.git"),
    );

    eventually("pc keeps server's projects", || {
        projects_of(&pc, "server")
            .iter()
            .any(|p| p["name"] == "app" && p["remotes"] == json!(["git.example/acme/app"]))
    });
    // No credential travels, and a project with no remote says none.
    let lists = pc.user.call("remote.sessions", json!({})).unwrap();
    assert!(!lists.to_string().contains("secret"), "{lists}");
    assert_eq!(
        lists["projects"],
        json!([{"name": "app", "remotes": []}]),
        "this machine's own list, its project having no remote"
    );

    // The copy of a machine that is off keeps them, as it keeps its sessions.
    off(&server);
    pc.wait_for("server", "offline");
    assert!(
        projects_of(&pc, "server")
            .iter()
            .any(|p| p["remotes"] == json!(["git.example/acme/app"]))
    );
    on(&server);
}

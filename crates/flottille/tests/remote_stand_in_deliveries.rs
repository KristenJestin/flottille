//! What the daemon of another machine delivers later to a caller's full stand-in there reaches
//! the caller on its own machine, as it would on one machine (#1605, `docs/remote.md`, "Machines
//! are one"): a long run's end and readiness, a service its run needs that stops, its
//! subscription, its vault ask's answer. Kept while the caller's machine is off. A hub served in
//! the test on 127.0.0.1 and two daemons, each with its own temporary HOME and XDG folders and
//! fake agents; the caller's call forged as its daemon sends it.

use crate::common;
use crate::remote_launch::{Machine, TestHub, eventually, sent_with, server_user};
use crate::remote_session_tools::{forged_tool_call, night_lead_of};

use common::User;
use serde_json::{Value, json};

/// The project file's tasks on the server: one that ends with a failure after its call, one
/// that is ready once it says so, one served that needs the service `db`.
fn tasks() -> String {
    format!(
        "[tasks.ends]\nline = \"./ends.sh\"\n\
         [tasks.web]\nline = \"./booting.sh\"\nserve = true\nready = {{ line = \"ready in\" }}\n\
         [tasks.api]\nline = \"{} --wait 0 --listen 0\"\nserve = true\nneeds = [\"db\"]\n",
        common::fake_server().display()
    )
}

const SCRIPTS: [(&str, &str); 2] = [
    (
        "ends.sh",
        "#!/bin/sh\necho start\nsleep 2\necho tail-of-the-export\nexit 3\n",
    ),
    (
        "booting.sh",
        "#!/bin/sh\necho booting\nsleep 1\necho 'ready in 12 ms'\nexec sleep 300\n",
    ),
];

/// pc and the server linked, the server's `app` with [`tasks`], its scripts and the service `db`;
/// pc's root has called `tool` with `arguments` on the server, its tree in Full, and pc is off:
/// the hub, both machines, the root's id and what the server answered.
fn called_from_pc(
    user: User,
    tool: &str,
    arguments: Value,
) -> (TestHub, Machine, Machine, String, Value) {
    let (hub, pc, server, night) = night_lead_of("runner", user);
    server.register(&tasks());
    let folder = server.folder();
    for (name, script) in SCRIPTS {
        use std::os::unix::fs::PermissionsExt;
        let path = folder.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let db = server.user.path("home/tools/db");
    std::fs::create_dir_all(&db).unwrap();
    std::fs::write(
        server.user.path("config/flottille/services.toml"),
        format!(
            "[services.db]\nfolder = \"{}\"\nline = \"{} --wait 0 --listen 0\"\n\
             ready = {{ line = \"listening on\" }}\n",
            db.display(),
            common::fake_server().display()
        ),
    )
    .unwrap();
    // pc's project sees an entry of its vault: its agents have the vault's tool.
    pc.user
        .call(
            "vault.set",
            json!({"name": "export-token", "secret": "exp0rt-t0ken-of-pc", "project": "app"}),
        )
        .unwrap();
    let (root, _mcp) = pc.root("full");
    let caller = pc.agent(&root);
    let key = pc.stand_in();

    let answers = sent_with(
        &key,
        &server,
        vec![forged_tool_call(
            &root, &night, &root, "full", tool, arguments, &caller,
        )],
    );

    let answer = answers[0].clone().unwrap();
    assert_eq!(answer["outcome"], "ok", "{answer:#}");
    (hub, pc, server, root, answer)
}

/// The run an answer of `run` names, on its line `run <id>: …`.
fn run_in(answer: &Value) -> String {
    let text = answer["text"].as_str().unwrap();
    text.lines()
        .find_map(|line| line.strip_prefix("run "))
        .and_then(|rest| rest.split(':').next())
        .unwrap_or_else(|| panic!("no run in {text}"))
        .to_owned()
}

/// How many messages the server keeps for another machine that hold `text`.
fn kept_with(server: &Machine, text: &str) -> usize {
    let store =
        rusqlite::Connection::open(server.user.path("state/flottille/flottille.db")).unwrap();
    let mut rows = store.prepare("SELECT message FROM outbox").unwrap();
    rows.query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .filter(|message| message.as_ref().is_ok_and(|m| m.contains(text)))
        .count()
}

/// A delivery of `kind`, as a kept message holds it.
fn kind(kind: &str) -> String {
    format!("\"kind\":\"{kind}\"")
}

/// pc is on again: what the server kept for it while it was off is sent, and taken.
fn back_on(pc: &Machine) {
    pc.user.status();
}

/// Waits until a fake agent of `machine` was sent a prompt holding every one of `parts`: the
/// prompt.
fn prompted_with(machine: &Machine, parts: &[&str]) -> String {
    let find = || {
        machine
            .prompts()
            .into_iter()
            .find(|prompt| parts.iter().all(|part| prompt.contains(part)))
    };
    eventually(&format!("a prompt with {parts:?}"), || find().is_some());
    find().unwrap()
}

#[test]
fn a_long_run_of_a_stand_in_tells_its_caller_when_it_ends() {
    let (_hub, pc, server, _root, answer) = called_from_pc(
        server_user(None),
        "run",
        json!({"task": "ends", "timeout": 1}),
    );
    let run = run_in(&answer);

    // Kept for pc, off, as any message for a machine that is off.
    eventually("the end kept for pc", || {
        kept_with(&server, &kind("command-ended")) == 1
    });
    back_on(&pc);

    let prompt = prompted_with(&pc, &["[flottille:command-ended]", &run]);
    assert!(prompt.contains("exited with code 3"), "{prompt}");
    assert!(prompt.contains("tail-of-the-export"), "{prompt}");
    eventually("sent", || kept_with(&server, &kind("command-ended")) == 0);
}

#[test]
fn a_long_run_of_a_stand_in_tells_its_caller_when_it_is_ready() {
    let (_hub, pc, server, _root, answer) = called_from_pc(
        server_user(None),
        "run",
        json!({"task": "web", "notify": "ready"}),
    );
    let run = run_in(&answer);
    eventually("the readiness kept for pc", || {
        kept_with(&server, &kind("command-ready")) == 1
    });

    back_on(&pc);

    prompted_with(
        &pc,
        &[
            "[flottille:command-ready]",
            &format!("run {run}: web is ready"),
        ],
    );
}

#[test]
fn a_service_stopped_under_a_stand_in_s_run_is_told_its_caller() {
    let (_hub, pc, server, _root, answer) =
        called_from_pc(server_user(None), "run", json!({"task": "api"}));
    let run = run_in(&answer);

    server
        .user
        .call("service.stop", json!({"name": "db", "force": true}))
        .unwrap();
    eventually("the stop kept for pc", || {
        kept_with(&server, &kind("service-stopped")) == 1
    });
    back_on(&pc);

    let prompt = prompted_with(
        &pc,
        &[
            "[flottille:service-stopped]",
            "db, which api needs, was stopped by the user",
        ],
    );
    assert!(prompt.contains(&run), "{prompt}");
}

#[test]
fn a_stand_in_s_subscription_wakes_its_caller() {
    let (_hub, pc, server, _root, _answer) = called_from_pc(
        server_user(None).with_env("FLOTTILLE_TEST_CLOCK", "1"),
        "wake",
        json!({"minutes": 20, "why": "the export of the night should be done"}),
    );

    server
        .user
        .call("test.advance", json!({"ms": 21 * 60_000}))
        .unwrap();
    eventually("the wake kept for pc", || {
        kept_with(&server, &kind("subscription")) == 1
    });
    back_on(&pc);

    prompted_with(
        &pc,
        &[
            "[flottille:subscription]",
            "the export of the night should be done",
        ],
    );
}

#[test]
fn a_vault_answer_to_a_stand_in_reaches_its_caller() {
    let (_hub, pc, server, _root, _answer) = called_from_pc(
        server_user(None),
        "vault",
        json!({"action": "ask", "name": "staging-login", "why": "to sign in to staging",
            "url": "https://staging.example.com/login"}),
    );
    let secret = "st4ging-s3cret-typed-by-the-user";

    server
        .user
        .call(
            "vault.set",
            json!({"name": "staging-login", "secret": secret,
                "url": "https://staging.example.com/login", "project": "app"}),
        )
        .unwrap();
    eventually("the answer kept for pc", || {
        kept_with(&server, &kind("vault")) == 1
    });
    back_on(&pc);

    let prompt = prompted_with(
        &pc,
        &[
            "[flottille:vault]",
            "the user set the vault entry `staging-login`",
        ],
    );
    assert!(!prompt.contains(secret), "{prompt}");
}

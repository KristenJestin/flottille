//! What is kept of the brief of an agent started in a new workspace is masked again once that
//! workspace is ready, with the secrets its setup wrote (#2496, `docs/tools.md`, "The gate"): a
//! launch on one machine and one from another, held for the user or allowed by the judge.

use crate::common;
use crate::remote_deliveries::{off, on, prompts_with, script};
use crate::remote_launch::{
    Machine, allowing, done, eventually, launched, pc_and_server, prompted, server_user,
};

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::User;
use common::mcp::Mcp;
use serde_json::{Value, json};

/// A secret only the new workspace holds, once its setup ran.
const SECRET: &str = "export-only-h5t2j9c4w7";

/// The setup that writes it: a script of the repository, which names neither it nor its file.
const SETUP: &str = "[[setup]]\nrun = \"./prepare.sh\"\n";

/// The script of `SETUP` in `repository`, committed: it copies the secret from outside the project
/// of `user`.
fn with_script(repository: &Path, user: &User, commit: impl Fn(&[&str])) {
    let kept = user.path("export.env");
    std::fs::write(&kept, format!("EXPORT_KEY={SECRET}\n")).unwrap();
    let script = repository.join("prepare.sh");
    std::fs::write(
        &script,
        format!("#!/bin/sh\ncp '{}' .env\n", kept.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    commit(&["add", ".gitignore", "prepare.sh"]);
    commit(&["commit", "--quiet", "-m", "prepare"]);
}

/// The machine of `user`, with the project `app`.
fn alone(user: User) -> Machine {
    let machine = Machine::of(user);
    let repository = machine.folder();
    machine.user.git_init(&repository);
    std::fs::write(repository.join(".gitignore"), ".env\n").unwrap();
    with_script(&repository, &machine.user, |args| {
        machine.user.git(&repository, args);
    });
    machine.register(SETUP);
    machine
}

/// Asks an agent with the secret in its brief: a session in a new workspace of the machine of
/// `mcp`, or a child on the machine `on`, in the one made for it there.
fn asks(mcp: &Mcp, on: Option<&str>) {
    let mut call = json!({"title": "Write the tests",
        "brief": format!("Sign the export tests with {SECRET}.")});
    match on {
        Some(machine) => {
            call["kind"] = "child".into();
            call["machine"] = machine.into();
        }
        None => {
            call["kind"] = "led".into();
            call["new_workspace"] = "export".into();
            call["base"] = "base branch".into();
        }
    }
    done(&launched(mcp, call));
}

/// Each column of the store of `machine` that holds the secret, as `table.column`.
fn kept(machine: &Machine) -> Vec<String> {
    let store =
        rusqlite::Connection::open(machine.user.path("state/flottille/flottille.db")).unwrap();
    let names = |query: &str| -> Vec<String> {
        let mut statement = store.prepare(query).unwrap();
        let rows = statement.query_map([], |row| row.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    let mut found = Vec::new();
    for table in names(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' \
         AND sql NOT LIKE 'CREATE VIRTUAL%'",
    ) {
        for column in names(&format!("SELECT name FROM pragma_table_info('{table}')")) {
            let holds: bool = store
                .query_row(
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM \"{table}\" \
                         WHERE instr(CAST(\"{column}\" AS TEXT), ?1) > 0)"
                    ),
                    [SECRET],
                    |row| row.get(0),
                )
                .unwrap();
            if holds {
                found.push(format!("{table}.{column}"));
            }
        }
    }
    found
}

/// The one request of `machine`'s user, held with its brief whole, which no event nor
/// notification holds.
fn held(machine: &Machine) -> Value {
    let requests = machine.requests();
    assert_eq!(requests.len(), 1, "{requests:#?}");
    let number = json!({"number": requests[0]["number"]});
    let shown = machine.user.call("approval.show", number.clone()).unwrap();
    assert!(shown.to_string().contains("Sign the export"), "{shown}");
    let kept = kept(machine);
    assert!(
        !kept
            .iter()
            .any(|at| at.starts_with("events.") || at.starts_with("notifications.")),
        "{kept:?}"
    );
    number
}

/// The agent of `machine` was given its brief masked, and nothing keeps the secret.
fn masked(machine: &Machine) {
    prompted(machine, "Sign the export tests with [masked].");
    assert_eq!(prompts_with(machine, SECRET), 0, "{:#?}", machine.prompts());
    assert_eq!(kept(machine), Vec::<String>::new());
}

#[test]
fn a_launch_held_on_one_machine_keeps_no_secret_of_its_workspace() {
    let pc = alone(server_user(None));
    let (_root, mcp) = pc.root("ask");
    asks(&mcp, None);
    let number = held(&pc);
    // What the Allow plays is what the agent asked, to the letter.
    let before = kept(&pc);
    assert!(
        before.contains(&"approval_requests.arguments".to_owned()),
        "{before:?}"
    );

    pc.user.call("approval.approve", number.clone()).unwrap();

    masked(&pc);
    let shown = pc.user.call("approval.show", number).unwrap().to_string();
    assert!(
        shown.contains("Sign the export tests with [masked]."),
        "{shown}"
    );
}

#[test]
fn a_launch_held_from_another_machine_keeps_no_secret_of_its_workspace() {
    let (_hub, pc, server) = pc_and_server(server_user(None), Some(SETUP));
    let folder = pc.folder();
    with_script(&folder, &server.user, |args| pc.user.git(&folder, args));
    pc.wait_for_offer("server", 12);
    let (_root, mcp) = pc.root("ask");
    asks(&mcp, Some("server"));
    let number = held(&server);

    server.user.call("approval.approve", number).unwrap();

    masked(&server);
}

#[test]
fn a_launch_the_judge_allowed_keeps_no_secret_of_its_workspace() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(SETUP));
    let folder = pc.folder();
    with_script(&folder, &server.user, |args| pc.user.git(&folder, args));
    pc.wait_for_offer("server", 12);
    let (_root, mcp) = pc.root("auto");
    asks(&mcp, Some("server"));
    masked(&server);
    assert!(server.requests().is_empty(), "{:#?}", server.requests());

    // On one machine, by the same code.
    let alone = alone(server_user(allowing()));
    let (_root, mcp) = alone.root("auto");
    asks(&mcp, None);
    masked(&alone);
    assert!(alone.requests().is_empty(), "{:#?}", alone.requests());
}

#[test]
fn a_brief_given_again_after_a_compaction_is_the_masked_one() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(SETUP));
    let folder = pc.folder();
    with_script(&folder, &server.user, |args| pc.user.git(&folder, args));
    script(
        &server,
        json!([{"when": "Sign the export tests with", "times": 1, "do": [{"compaction": true}]}]),
    );
    pc.wait_for_offer("server", 12);
    let (_root, mcp) = pc.root("auto");
    asks(&mcp, Some("server"));

    eventually("the brief again", || {
        prompts_with(&server, "Your brief, again") == 1
    });

    masked(&server);
}

#[test]
fn a_daemon_stopped_before_the_first_message_masks_the_brief_at_its_next_start() {
    let user = server_user(None);
    let hold = user.path("held-brief");
    let user = user.with_env("FLOTTILLE_TEST_HELD_BRIEF_FILE", hold.to_str().unwrap());
    let pc = alone(user);
    std::fs::write(&hold, "").unwrap();
    let (_root, mcp) = pc.root("ask");
    asks(&mcp, None);
    let number = held(&pc);
    pc.user.call("approval.approve", number).unwrap();
    // The workspace is ready, and nothing was given nor masked yet.
    eventually("the workspace ready", || {
        hold.with_extension("reached").exists()
    });
    off(&pc);
    assert_eq!(prompts_with(&pc, "Sign the export tests"), 0);
    assert!(!kept(&pc).is_empty());

    std::fs::remove_file(&hold).unwrap();
    on(&pc);

    masked(&pc);
}

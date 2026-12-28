//! The frame of the extensions (`docs/extensions.md`): the switch in `extensions.toml` and in a
//! project's file, `extension.list` and `extension.set`, the extensions' tables; and what the
//! specs, removed (#2624), and the settings of the automatic subscriptions (#2630) left on a machine
//! that had them. Temporary XDG folders and throwaway projects.

use crate::common;

use std::os::unix::fs::DirBuilderExt;
use std::time::Duration;

use common::User;
use common::mcp::Mcp;
use serde_json::{Value, json};

/// A project `name` over a throwaway repository.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    user.write_project_file(
        name,
        &format!(
            "folder = \"{}\"\n\n[[repositories]]\npath = \".\"\n",
            folder.display()
        ),
    );
}

fn extensions_file(user: &User) -> std::path::PathBuf {
    user.path("config/flottille/extensions.toml")
}

fn write_extensions(user: &User, text: &str) {
    std::fs::create_dir_all(user.path("config/flottille")).unwrap();
    std::fs::write(extensions_file(user), text).unwrap();
}

fn listed(user: &User) -> Value {
    user.call("extension.list", json!({})).unwrap()
}

/// What `extension.list` says of Review.
fn review(user: &User) -> Value {
    listed(user)["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|extension| extension["name"] == "review")
        .unwrap()
        .clone()
}

fn setting(extension: &Value, key: &str) -> Value {
    extension["settings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|setting| setting["key"] == key)
        .unwrap_or_else(|| panic!("no setting {key}: {extension}"))
        .clone()
}

fn in_project(extension: &Value, project: &str) -> Value {
    extension["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["project"] == project)
        .unwrap()
        .clone()
}

fn turn(user: &User, enabled: bool, project: Option<&str>) {
    user.call(
        "extension.set",
        json!({"name": "review", "enabled": enabled, "project": project}),
    )
    .unwrap();
}

fn database(user: &User) -> std::path::PathBuf {
    user.path("state/flottille/flottille.db")
}

/// The store before any daemon ran, its folder made as the daemon makes it.
fn new_store(user: &User) -> flottille_core::store::Store {
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(user.path("state/flottille"))
        .unwrap();
    flottille_core::store::Store::open(&database(user)).unwrap()
}

/// The store, opened beside the daemon.
fn store(user: &User) -> rusqlite::Connection {
    let connection = rusqlite::Connection::open(database(user)).unwrap();
    connection.busy_timeout(Duration::from_secs(10)).unwrap();
    connection
}

// ── The frame ───────────────────────────────────────────────────────────────────────────────────

#[test]
fn an_extension_is_off_until_the_user_turns_it_on() {
    let user = User::new();
    project(&user, "app");

    let off = review(&user);
    assert_eq!(off["enabled"], false);
    assert_eq!(off["on_by_default"], false);
    assert_eq!(off["title"], "Review");
    assert_eq!(off["scope"], "project");
    assert!(off["sentence"].as_str().unwrap().len() > 20);
    assert_eq!(in_project(&off, "app")["enabled"], false);
    assert!(!extensions_file(&user).exists());

    let watch = user.watch(&["--after", "0"]);
    let output = user.run(&["extension", "on", "review"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "Review is on.\n");
    let seen = watch.until(|event| event["name"] == "extension.changed");
    assert_eq!(
        seen.last().unwrap()["data"],
        json!({"name": "review", "project": null})
    );
    let text = std::fs::read_to_string(extensions_file(&user)).unwrap();
    assert!(text.contains("[review]\nenabled = true"), "{text}");
    assert_eq!(review(&user)["enabled"], true);
}

#[test]
fn a_declaration_says_its_row_its_switch_and_its_usage_line() {
    let user = User::new();
    // Every part says what a row and a page need, and a switch never reads like its state.
    for extension in listed(&user)["extensions"].as_array().unwrap() {
        for key in ["switch", "usage"] {
            assert!(
                !extension[key].as_str().unwrap().is_empty(),
                "{} has no {key}",
                extension["name"]
            );
        }
        for key in ["icon", "line"] {
            assert!(
                !extension["place"][key].as_str().unwrap().is_empty(),
                "{} has no {key}",
                extension["name"]
            );
        }
        let switch = extension["switch"].as_str().unwrap();
        assert!(
            !["On", "Enabled", "Use"].contains(&switch),
            "{switch} says a state"
        );
    }
}

#[test]
fn an_extension_on_globally_is_on_in_every_project() {
    let user = User::new();
    project(&user, "app");
    project(&user, "web");
    turn(&user, true, None);

    let review = review(&user);
    for name in ["app", "web"] {
        let entry = in_project(&review, name);
        assert_eq!(entry["enabled"], true, "{name}");
        assert_eq!(
            entry["switch"],
            Value::Null,
            "{name}: nothing written in its file"
        );
    }
    assert!(
        !std::fs::read_to_string(user.project_file("app"))
            .unwrap()
            .contains("extensions")
    );
}

#[test]
fn a_project_turns_an_extension_off_and_keeps_its_switch_when_it_comes_back() {
    let user = User::new();
    project(&user, "app");
    project(&user, "web");
    turn(&user, true, None);
    let output = user.run(&["extension", "off", "review", "--project", "app"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(
        file.contains("[extensions.review]\nenabled = false"),
        "{file}"
    );

    let off_there = review(&user);
    assert_eq!(in_project(&off_there, "app")["enabled"], false);
    assert_eq!(in_project(&off_there, "app")["switch"], false);
    assert_eq!(in_project(&off_there, "web")["enabled"], true);

    // Off globally is off everywhere; the project's switch stays where it is.
    turn(&user, false, None);
    let off = review(&user);
    assert_eq!(in_project(&off, "web")["enabled"], false);
    assert_eq!(in_project(&off, "app")["switch"], false);
    turn(&user, true, None);

    let back = review(&user);
    assert_eq!(in_project(&back, "app")["enabled"], false);
    assert_eq!(in_project(&back, "web")["enabled"], true);
}

#[test]
fn an_unknown_key_in_extensions_toml_is_refused_naming_it() {
    let user = User::new();
    project(&user, "app");
    write_extensions(&user, "[review]\nenabled = true\npases = [\"bugs\"]\n");

    let unread = review(&user);
    let error = unread["error"].as_str().unwrap();
    assert!(
        error.starts_with("extensions.toml: review.pases: unknown key"),
        "{error}"
    );
    assert_eq!(unread["enabled"], false);
    // Nothing is written over a file the daemon cannot read.
    let (code, _) = user
        .call("extension.set", json!({"name": "review", "enabled": false}))
        .unwrap_err();
    assert_eq!(code, "invalid-config");

    write_extensions(&user, "[review]\nenabled = \"yes\"\n");
    let unread = review(&user);
    let error = unread["error"].as_str().unwrap();
    assert!(
        error.starts_with("extensions.toml: review.enabled: "),
        "{error}"
    );

    let (code, message) = user
        .call(
            "extension.set",
            json!({"name": "review", "project": "app", "settings": {"passes": "bugs"}}),
        )
        .unwrap_err();
    assert_eq!(code, "refused");
    assert!(
        message.starts_with("extensions.review.passes: "),
        "{message}"
    );
    let (_, message) = user
        .call(
            "extension.set",
            json!({"name": "review", "settings": {"colour": "blue"}}),
        )
        .unwrap_err();
    assert!(
        message.starts_with("review.colour: unknown key"),
        "{message}"
    );
}

#[test]
fn an_array_of_tables_in_extensions_toml_is_refused() {
    let user = User::new();
    write_extensions(
        &user,
        "[review]\nenabled = true\n\n[[review.passes]]\nvalue = \"bugs\"\n",
    );

    let unread = review(&user);

    let error = unread["error"].as_str().unwrap();
    assert!(
        error.starts_with("extensions.toml: review.passes: "),
        "{error}"
    );
    assert_eq!(unread["enabled"], false);
}

#[test]
fn a_null_inside_a_setting_s_value_is_refused_by_extension_set() {
    let user = User::new();
    project(&user, "app");
    turn(&user, true, None);
    let before = std::fs::read_to_string(extensions_file(&user)).unwrap();
    let project_before = std::fs::read_to_string(user.project_file("app")).unwrap();

    for project in [None, Some("app")] {
        let (code, message) = user
            .call(
                "extension.set",
                json!({"name": "review", "project": project,
                    "settings": {"passes": ["bugs", null]}}),
            )
            .unwrap_err();
        assert_eq!(code, "refused");
        assert!(message.contains("passes: "), "{message}");
    }

    assert_eq!(
        std::fs::read_to_string(extensions_file(&user)).unwrap(),
        before
    );
    assert_eq!(
        std::fs::read_to_string(user.project_file("app")).unwrap(),
        project_before
    );
}

#[test]
fn extension_set_is_not_reachable_from_an_agent_tool() {
    let user = User::with_fake_agent();
    project(&user, "app");
    turn(&user, true, None);
    user.call(
        "agent.run",
        json!({"project": "app", "message": "lead the work"}),
    )
    .unwrap();
    let (url, authorization) = common::mcp::server_of(&user, 0);
    let lead = Mcp::initialize(&url, &authorization);

    // The root has the `review` tool Review gives, none that switches it.
    let names = lead.names();
    assert!(names.iter().any(|name| name == "report"), "{names:?}");
    assert!(
        !names.iter().any(|name| name.contains("extension")),
        "{names:?}"
    );
    for tool in ["extension_set", "extension.set"] {
        let answer = lead.call(tool, json!({"name": "review", "enabled": false}));
        assert!(answer.error, "{tool}: {}", answer.text);
    }
    let pilot = Mcp::pilot(&user);
    let names = pilot.names();
    assert!(
        !names.iter().any(|name| name.contains("extension")),
        "{names:?}"
    );
    assert_eq!(review(&user)["enabled"], true);
}

#[test]
fn a_daemon_refuses_to_start_on_a_newer_extension_schema() {
    let user = User::new();
    // The tables of Review as a later Flottille leaves them: more migrations than this one has.
    // No daemon runs: the one under test is about to refuse this store.
    new_store(&user)
        .migrate_extension("review", &["SELECT 1;"; 99])
        .unwrap();

    let output = user.run(&["daemon"]);

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("tables of review are at schema 99, made by a newer Flottille"),
        "unexpected refusal: {stderr}"
    );
}

#[test]
fn an_unknown_extension_in_a_project_file_is_reported_in_extension_list() {
    let user = User::new();
    project(&user, "app");
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        format!("{text}\n[extensions.notes]\nenabled = true\n"),
    )
    .unwrap();

    assert_eq!(
        listed(&user)["errors"],
        json!([
            "projects/app.toml: extensions.notes: unknown extension: the extensions are review, \
             connections"
        ])
    );
    assert_eq!(in_project(&review(&user), "app")["error"], Value::Null);
}

// ── What the specs left (#2624) ─────────────────────────────────────────────────────────────────

/// The tables of the specs, as the last release that had them left them, with one spec in them.
const SPECS: [&str; 2] = [
    "CREATE TABLE ext_specs_specs (
        id INTEGER PRIMARY KEY AUTOINCREMENT, project TEXT NOT NULL, title TEXT NOT NULL,
        mode TEXT NOT NULL, status TEXT NOT NULL, language TEXT NOT NULL, content TEXT NOT NULL,
        last_c INTEGER NOT NULL, last_d INTEGER NOT NULL, created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL, writer TEXT
     ) STRICT;
     CREATE TABLE ext_specs_tickets (
        project TEXT NOT NULL, ticket TEXT NOT NULL,
        spec INTEGER NOT NULL REFERENCES ext_specs_specs (id), PRIMARY KEY (project, ticket)
     ) STRICT;",
    "INSERT INTO ext_specs_specs (project, title, mode, status, language, content, last_c, last_d,
        created_at, updated_at)
     VALUES ('app', 'Magic link', 'internal', 'ready', 'en', '{}', 1, 0, 1, 1);
     INSERT INTO ext_specs_tickets VALUES ('app', 'ABC-1', 1);",
];

/// The specs the store holds, by their title and their ticket.
fn specs_kept(user: &User) -> Vec<(String, String)> {
    store(user)
        .prepare(
            "SELECT title, ticket FROM ext_specs_specs s JOIN ext_specs_tickets t ON t.spec = s.id",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn a_store_with_specs_opens_and_keeps_them() {
    let user = User::new();
    new_store(&user).migrate_extension("specs", &SPECS).unwrap();
    project(&user, "app");

    assert_eq!(review(&user)["enabled"], false, "the daemon answers");
    turn(&user, true, None);
    assert!(user.run(&["daemon", "stop"]).status.success());

    let kept = [("Magic link".to_owned(), "ABC-1".to_owned())];
    assert_eq!(specs_kept(&user), kept);
    // And at the start after it.
    assert_eq!(review(&user)["enabled"], true);
    assert_eq!(specs_kept(&user), kept);
}

#[test]
fn a_settings_file_and_a_project_file_that_name_the_specs_are_read_without_an_error() {
    let user = User::new();
    let of_specs = "[specs]\nenabled = true\nmode = \"ticket\"\nlanguage = \"fr-FR\"\n";
    write_extensions(
        &user,
        &format!(
            "{of_specs}\n[review]\nenabled = true\npasses = [\"spec\", \"bugs\", \"security\"]\n\
             spec_model = {{provider = \"claude\"}}\n"
        ),
    );
    project(&user, "app");
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    let of_project = "[extensions.specs]\nenabled = false\nmode = \"internal\"\n\n\
                      [extensions.review]\npasses = [\"spec\", \"standards\"]\n\
                      spec_model = {provider = \"claude\"}\n";
    std::fs::write(&file, format!("{text}\n{of_project}")).unwrap();

    let listed = listed(&user);
    assert_eq!(listed["errors"], json!([]), "{listed}");
    let names: Vec<&Value> = listed["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|extension| &extension["name"])
        .collect();
    assert_eq!(names, ["review", "connections"]);
    let of_review = review(&user);
    assert_eq!(of_review["error"], Value::Null);
    assert_eq!(of_review["enabled"], true);
    assert_eq!(
        setting(&of_review, "passes")["value"],
        json!(["bugs", "security"])
    );
    let there = in_project(&of_review, "app");
    assert_eq!(there["error"], Value::Null);
    assert_eq!(there["settings"], json!({"passes": ["standards"]}));

    // A setting changed since writes the file again, and leaves theirs in it.
    turn(&user, false, None);
    let text = std::fs::read_to_string(extensions_file(&user)).unwrap();
    assert!(text.contains(of_specs.trim_end()), "{text}");
    assert_eq!(review(&user)["enabled"], false);
}

#[test]
fn a_session_a_spec_started_goes_on_and_ends_as_any_session() {
    let user = User::with_fake_agent();
    new_store(&user).migrate_extension("specs", &SPECS).unwrap();
    project(&user, "app");
    let id = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let show = || user.call("agent.show", json!({"agent": id})).unwrap();
    let eventually = |what: &str, check: &dyn Fn() -> bool| {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !check() {
            assert!(std::time::Instant::now() < deadline, "never: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    eventually("its first turn", &|| show()["agent"]["state"] == "idle");
    // The daemon is updated while the session that writes the spec runs.
    assert!(user.run(&["daemon", "stop"]).status.success());
    let kept = store(&user);
    kept.execute("UPDATE ext_specs_specs SET writer = ?1", [&id])
        .unwrap();
    kept.execute("UPDATE turn_usage SET purpose = 'spec'", [])
        .unwrap();
    drop(kept);

    user.call("agent.send", json!({"agent": id, "message": "go on"}))
        .unwrap();
    eventually("its second turn", &|| {
        let stats = json!({"by": "purpose"});
        let stats = user.call("usage.stats", stats).unwrap();
        let purposes = stats["groups"].as_array().unwrap();
        // What its turns were for while it wrote the spec is a session's work now.
        purposes.len() == 1 && purposes[0]["key"] == "session" && show()["agent"]["state"] == "idle"
    });
    user.call("agent.stop", json!({"agent": id})).unwrap();

    eventually("its end", &|| {
        show()["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["name"] == "agent.ended")
    });
}

// ── What the settings of the automatic subscriptions left (#2630) ───────────────────────────────

#[test]
fn files_that_name_the_automatic_subscriptions_are_read_without_an_error_and_keep_them() {
    let user = User::new();
    // Whatever they hold: values of a release that had them, and some none took.
    let global = "[autosubscriptions]\nenabled = false\ncreated_pull = []\nticket = \"any\"\n";
    write_extensions(&user, &format!("{global}\n[review]\nenabled = true\n"));
    project(&user, "app");
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    let of_project =
        "[extensions.autosubscriptions]\nenabled = false\nbranch_pull = [\"review\"]\n";
    std::fs::write(&file, format!("{text}\n{of_project}")).unwrap();

    let all = listed(&user);
    assert_eq!(all["errors"], json!([]), "{all}");
    let names: Vec<&Value> = all["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|extension| &extension["name"])
        .collect();
    assert_eq!(names, ["review", "connections"]);
    let of_review = review(&user);
    assert_eq!(of_review["error"], Value::Null);
    assert_eq!(of_review["enabled"], true);
    assert_eq!(in_project(&of_review, "app")["error"], Value::Null);

    // Another setting still changes beside them, and leaves them in both files.
    turn(&user, false, None);
    turn(&user, false, Some("app"));
    let text = std::fs::read_to_string(extensions_file(&user)).unwrap();
    assert!(text.contains(global.trim_end()), "{text}");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains(of_project.trim_end()), "{text}");
    let off = review(&user);
    assert_eq!(off["enabled"], false);
    assert_eq!(in_project(&off, "app")["switch"], false);
}

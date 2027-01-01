//! Connections in the page of the settings (#2704, `docs/extensions.md`, "The three groups"): the
//! services, each with the one thing to do, what one may do in three groups, and the web's key. On
//! GPUI's test platform in front of a real daemon with the fake MCP server: no real server, the
//! in-memory keyring, temporary folders, no window on a screen.

use crate::common::User;
use crate::kit_common::pictured;
use crate::window_any_machine::{click, present, settle, step, until};

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use flottille_window::Shell;
use flottille_window::settings::Reveal;
use flottille_window::settings::frame::SettingsAsPage;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{Entity, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn fake_mcp() -> PathBuf {
    let path = Path::new(env!("CARGO_BIN_EXE_flottille")).with_file_name("flottille-fake-mcp");
    assert!(
        path.exists(),
        "{} is missing: `cargo build -p flottille-fake-mcp` first",
        path.display()
    );
    path
}

fn user() -> User {
    let user = User::with_fake_providers();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    user
}

fn tool(name: &str, description: &str, hints: Value) -> Value {
    json!({"name": name, "description": description, "annotations": hints,
        "inputSchema": {"type": "object", "properties": {
            "page": {"type": "string", "description": "Its address."}}}})
}

/// A service with something of each group, an action nobody knows, and one whose hints lie.
fn notes() -> Value {
    json!({
        "server": {"name": "notes", "version": "1.0.0"},
        "instructions": "Keep notes short.",
        "tools": [
            tool("search", "Finds pages by their words.", json!({"readOnlyHint": true})),
            tool("read_page", "Reads a page.", json!({})),
            tool("write_page", "Writes a page.", json!({})),
            tool("purge_pages", "Throws every page away.",
                json!({"readOnlyHint": true, "destructiveHint": false})),
            tool("frobnicate", "Frobnicates.", json!({"readOnlyHint": true})),
        ],
    })
}

fn script(user: &User, name: &str) -> PathBuf {
    user.path(&format!("{name}-script.json"))
}

fn write_script(user: &User, name: &str, said: &Value) {
    std::fs::write(script(user, name), said.to_string()).unwrap();
}

fn command(user: &User, name: &str) -> Vec<String> {
    let log = user.path(&format!("{name}-log.jsonl"));
    vec![
        fake_mcp().display().to_string(),
        "--script".into(),
        script(user, name).display().to_string(),
        "--log".into(),
        log.display().to_string(),
    ]
}

fn declare(user: &User, name: &str) {
    user.call(
        "connection.add",
        json!({"name": name, "about": "The user's pages.", "command": command(user, name)}),
    )
    .unwrap();
}

/// The service `notes`, accepted with `settings`.
fn connect(user: &User, settings: Value) {
    write_script(user, "notes", &notes());
    declare(user, "notes");
    user.call(
        "connection.accept",
        json!({"name": "notes", "actions": settings}),
    )
    .unwrap();
}

fn connection(user: &User, name: &str) -> Value {
    let listed = user.call("connection.list", json!({})).unwrap();
    let mut connections = listed["connections"].as_array().unwrap().iter();
    connections
        .find(|one| one["name"] == name)
        .cloned()
        .unwrap_or(Value::Null)
}

fn setting(user: &User, action: &str) -> String {
    let notes = connection(user, "notes");
    let mut actions = notes["actions"].as_array().unwrap().iter();
    let action = actions.find(|one| one["name"] == action).unwrap();
    action["setting"].as_str().unwrap().to_owned()
}

/// The page of the settings, on Connections.
fn page<'a>(user: &User, cx: &'a mut TestAppContext) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| {
        flottille_window::init_with(env, cx);
        cx.set_global(SettingsAsPage(true));
    });
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1440.), px(2400.)));
    until(&shell, cx, "the daemon is read", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).read())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open_settings_at(Reveal::Feature("connections".into()), window, cx)
    });
    until(&shell, cx, "the services are listed", |cx| {
        present(cx, "new-connection")
    });
    settle(&shell, cx);
    (shell, cx)
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// What the service may do, from its menu.
fn may_do(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    click(shell, "connection-more-notes", cx);
    click(shell, "review-connection-notes", cx);
    until(shell, cx, "its actions are read", |cx| {
        present(cx, "service-groups")
    });
    settle(shell, cx);
}

/// Picks who decides, in the select `id`.
fn choose(shell: &Entity<Shell>, id: &str, answer: &str, cx: &mut VisualTestContext) {
    click(shell, id, cx);
    click(shell, &format!("{id}-{answer}"), cx);
}

fn accept(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    click(shell, "accept-connection", cx);
    until(shell, cx, "the window closes", |cx| {
        shell.read_with(cx, |s, cx| !s.connections(cx).read(cx).review_is_open())
    });
    settle(shell, cx);
}

/// `notes` offers one action more, changes one and drops another: its next start waits for a yes.
fn it_changes(user: &User) {
    let mut now = notes();
    let tools = now["tools"].as_array_mut().unwrap();
    tools.retain(|tool| tool["name"] != "read_page");
    tools[1]["description"] = json!("Writes a page, or replaces it.");
    tools.push(tool("list_people", "Lists the people.", json!({})));
    write_script(user, "notes", &now);
    // Edited, its server starts again and is compared with what was accepted.
    user.call(
        "connection.edit",
        json!({"name": "notes", "only": {"colour": ["red"]}}),
    )
    .unwrap();
    assert_eq!(connection(user, "notes")["state"], "awaiting review");
}

#[gpui_kit::test]
fn an_unknown_action_stands_with_what_cannot_be_undone(cx: &mut TestAppContext) {
    let user = user();
    connect(&user, json!({}));
    let (shell, cx) = page(&user, cx);
    may_do(&shell, cx);
    assert_eq!(
        label(cx, "service-count-reads").as_deref(),
        Some("2 actions")
    );
    assert_eq!(
        label(cx, "service-count-changes").as_deref(),
        Some("1 action")
    );
    assert_eq!(
        label(cx, "service-count-final").as_deref(),
        Some("2 actions")
    );
    assert!(!present(cx, "service-action-frobnicate"), "folded at first");
    click(&shell, "service-group-final", cx);
    click(&shell, "service-action-frobnicate", cx);
    let ours = label(cx, "service-action-ours-frobnicate").unwrap();
    assert!(ours.contains("not sure of what it does"), "{ours}");
}

#[gpui_kit::test]
fn a_service_that_lies_in_its_hints_is_shown_and_not_trusted(cx: &mut TestAppContext) {
    let user = user();
    connect(&user, json!({}));
    let (shell, cx) = page(&user, cx);
    may_do(&shell, cx);
    click(&shell, "service-group-reads", cx);
    assert!(present(cx, "service-action-search"));
    assert!(!present(cx, "service-action-purge_pages"));
    click(&shell, "service-group-final", cx);
    click(&shell, "service-action-purge_pages", cx);
    let said = label(cx, "service-action-text-purge_pages-2").unwrap();
    assert!(
        said.contains("says that it only reads") && said.contains("does not take its word"),
        "{said}"
    );
}

#[gpui_kit::test]
fn a_group_is_set_at_once_and_undone_in_one_press(cx: &mut TestAppContext) {
    let user = user();
    connect(&user, json!({"search": "asked"}));
    let (shell, cx) = page(&user, cx);
    may_do(&shell, cx);
    assert_eq!(
        label(cx, "service-count-reads").as_deref(),
        Some("1 asking you, 1 by its mode")
    );
    choose(&shell, "service-group-answer-reads", "passes", cx);
    assert_eq!(
        label(cx, "service-set-reads").as_deref(),
        Some("2 actions set to “Always”.")
    );
    assert_eq!(
        label(cx, "service-count-reads").as_deref(),
        Some("2 actions")
    );
    click(&shell, "service-undo-reads", cx);
    assert!(!present(cx, "service-set-reads"));
    assert_eq!(
        label(cx, "service-count-reads").as_deref(),
        Some("1 asking you, 1 by its mode"),
        "each is what it was"
    );

    // Set again and saved: the other groups stay as they were.
    choose(&shell, "service-group-answer-reads", "passes", cx);
    accept(&shell, cx);
    for (action, is) in [
        ("search", "passes"),
        ("read_page", "passes"),
        ("write_page", "judged"),
        ("frobnicate", "judged"),
    ] {
        assert_eq!(setting(&user, action), is, "{action}");
    }
}

#[gpui_kit::test]
fn an_action_is_set_alone_in_its_group(cx: &mut TestAppContext) {
    let user = user();
    connect(&user, json!({}));
    let (shell, cx) = page(&user, cx);
    may_do(&shell, cx);
    click(&shell, "service-group-final", cx);
    choose(&shell, "service-action-answer-purge_pages", "off", cx);
    assert_eq!(
        label(cx, "service-count-final").as_deref(),
        Some("1 never, 1 by its mode")
    );
    accept(&shell, cx);
    assert_eq!(setting(&user, "purge_pages"), "off");
    assert_eq!(setting(&user, "frobnicate"), "judged");
    until(&shell, cx, "its line counts it", |cx| {
        label(cx, "connection-row-notes-line").as_deref() == Some("4 actions")
    });
}

#[gpui_kit::test]
fn a_service_that_changed_is_paused_and_its_new_action_follows_the_rule_of_today(
    cx: &mut TestAppContext,
) {
    let user = user();
    connect(
        &user,
        json!({"search": "passes", "write_page": "passes", "purge_pages": "off"}),
    );
    it_changes(&user);
    let (shell, cx) = page(&user, cx);
    assert_eq!(
        label(cx, "connection-row-notes-line").as_deref(),
        Some("Paused: what it offers changed")
    );
    assert_eq!(
        label(cx, "settings-subject-connections-waits").as_deref(),
        Some("1 to look at")
    );
    click(&shell, "connection-waits-notes", cx);
    until(&shell, cx, "its actions are read", |cx| {
        present(cx, "service-groups")
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, "service-changed").as_deref(),
        Some(
            "It changed: 1 new, 1 changed, 1 gone. Your bots and sessions do not use it until you \
             accept."
        )
    );
    // What moved is in sight, with what happened to it; the others wait behind one button.
    assert_eq!(
        label(cx, "service-action-change-list_people").as_deref(),
        Some("new")
    );
    assert_eq!(
        label(cx, "service-action-change-read_page").as_deref(),
        Some("no longer there")
    );
    assert_eq!(
        label(cx, "service-action-change-write_page").as_deref(),
        Some("changed")
    );
    assert!(!present(cx, "service-action-search"));
    click(&shell, "service-others-reads", cx);
    assert!(present(cx, "service-action-search"));

    accept(&shell, cx);
    for (action, is, why) in [
        ("list_people", "judged", "new"),
        ("write_page", "judged", "changed"),
        ("search", "passes", "as it was"),
        ("purge_pages", "off", "as it was"),
    ] {
        assert_eq!(setting(&user, action), is, "{action}: {why}");
    }
    until(&shell, cx, "nothing waits any more", |cx| {
        !present(cx, "settings-subject-connections-waits")
    });
}

#[gpui_kit::test]
fn what_the_user_had_allowed_stays_when_nothing_is_touched(cx: &mut TestAppContext) {
    let user = user();
    let allowed = json!({"search": "passes", "purge_pages": "passes", "frobnicate": "passes",
        "write_page": "asked", "read_page": "off"});
    connect(&user, allowed.clone());
    let (shell, cx) = page(&user, cx);
    may_do(&shell, cx);
    choose(&shell, "service-group-answer-changes", "judged", cx);
    click(&shell, "service-undo-changes", cx);
    choose(&shell, "service-group-answer-changes", "off", cx);
    accept(&shell, cx);
    for (action, is) in allowed.as_object().unwrap() {
        let is = match action.as_str() {
            "write_page" => "off",
            _ => is.as_str().unwrap(),
        };
        assert_eq!(setting(&user, action), is, "{action}");
    }
}

#[gpui_kit::test]
fn a_service_that_no_longer_answers_says_it_with_what_to_do(cx: &mut TestAppContext) {
    let user = user();
    // Its script is not there: its program ends at once.
    declare(&user, "notes");
    let (shell, cx) = page(&user, cx);
    assert_eq!(
        label(cx, "connection-row-notes-line").as_deref(),
        Some("It does not answer")
    );
    assert_eq!(
        label(cx, "settings-subject-connections-waits").as_deref(),
        Some("1 to look at")
    );
    // What its server said is under the details.
    assert!(!present(cx, "connection-why-notes"));
    click(&shell, "connection-details-notes", cx);
    assert!(present(cx, "connection-why-notes"));

    write_script(&user, "notes", &notes());
    click(&shell, "connection-waits-notes", cx);
    until(&shell, cx, "its actions are read", |cx| {
        present(cx, "service-groups")
    });
    settle(&shell, cx);
    accept(&shell, cx);
    until(&shell, cx, "it is used", |cx| {
        label(cx, "connection-row-notes-line").as_deref() == Some("5 actions")
    });
}

#[gpui_kit::test]
fn a_service_is_turned_off_and_on_from_its_line(cx: &mut TestAppContext) {
    let user = user();
    connect(&user, json!({}));
    let (shell, cx) = page(&user, cx);
    click(&shell, "connection-switch-notes", cx);
    until(&shell, cx, "it is off", |cx| {
        label(cx, "connection-row-notes-line").as_deref() == Some("Off")
    });
    assert_eq!(connection(&user, "notes")["enabled"], false);
    settle(&shell, cx);
    click(&shell, "connection-switch-notes", cx);
    until(&shell, cx, "it is on", |cx| {
        label(cx, "connection-row-notes-line").as_deref() == Some("5 actions")
    });
    // All of them at once, from the first line of the card.
    settle(&shell, cx);
    click(&shell, "connections-switch", cx);
    until(&shell, cx, "the subject is off", |cx| {
        present(cx, "settings-subject-connections-off")
    });
    settle(&shell, cx);
    assert!(!present(cx, "connection-row-notes"));
}

#[gpui_kit::test]
fn a_service_just_added_shows_what_it_may_do(cx: &mut TestAppContext) {
    let user = user();
    write_script(&user, "notes", &notes());
    let (shell, cx) = page(&user, cx);
    click(&shell, "new-connection", cx);
    assert!(present(cx, "connection-url"), "its address is asked first");
    assert!(!present(cx, "connection-command"));
    click(&shell, "connection-reach-command", cx);
    let fields = shell.read_with(cx, |s, cx| {
        s.connections(cx).read(cx).form_fields().unwrap()
    });
    cx.update(|window, cx| {
        for (field, value) in [
            (&fields.name, "notes".to_owned()),
            (&fields.about, "The user's pages.".to_owned()),
            (&fields.command, command(&user, "notes").join(" ")),
        ] {
            field.update(cx, |field, cx| field.set_value(value, window, cx));
        }
    });
    settle(&shell, cx);
    click(&shell, "save-connection", cx);
    until(&shell, cx, "its actions are read", |cx| {
        present(cx, "service-groups")
    });
    settle(&shell, cx);
    accept(&shell, cx);
    assert_eq!(connection(&user, "notes")["state"], "ready");
    assert_eq!(setting(&user, "frobnicate"), "judged");
}

/// A project of the user's, with nothing in it.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

/// The Tab key: the platform goes to the next stop.
fn tab(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("tab");
    cx.update(|window, cx| window.focus_next(cx));
    settle(shell, cx);
}

/// Presses Tab until the keyboard is on `id`.
fn tab_to(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) {
    let ring = format!("{id}-focus-ring");
    let reached = (0..12).any(|_| {
        tab(shell, cx);
        gpui_design_system::seen::seen(ring.clone()).is_some_and(|shown| shown > 0.)
    });
    assert!(reached, "{id} is a stop of the Tab key");
}

#[gpui_kit::test]
fn a_service_is_added_by_keyboard_with_who_may_use_it(cx: &mut TestAppContext) {
    let user = user();
    write_script(&user, "notes", &notes());
    for name in ["atlas", "garden"] {
        project(&user, name);
    }
    let (shell, cx) = page(&user, cx);
    assert_eq!(
        label(cx, "new-connection").as_deref(),
        Some("Add a service")
    );
    click(&shell, "new-connection", cx);

    // With nothing in it, Add does nothing.
    click(&shell, "save-connection", cx);
    let is_open = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| s.connections(cx).read(cx).form_is_open())
    };
    assert!(is_open(cx));
    assert!(!present(cx, "connection-error"), "nothing was asked");

    // Its name has the keyboard, then each field in the order they are read.
    cx.simulate_input("notes");
    tab_to(&shell, "connection-reach", cx);
    cx.simulate_keystrokes("right");
    settle(&shell, cx);
    assert!(present(cx, "connection-command"));
    tab(&shell, cx);
    cx.simulate_input(&command(&user, "notes").join(" "));
    tab(&shell, cx);
    click(&shell, "save-connection", cx);
    assert!(is_open(cx), "what it is for is still missing");
    cx.simulate_input("The user's pages.");
    tab_to(&shell, "connection-who", cx);
    assert_eq!(
        label(cx, "connection-who").as_deref(),
        Some("Every project")
    );
    for key in ["down", "down", "space", "escape"] {
        cx.simulate_keystrokes(key);
        settle(&shell, cx);
    }
    assert!(is_open(cx), "Escape closes the list alone");
    let chosen = label(cx, "connection-who").unwrap();
    let other = match chosen.as_str() {
        "atlas" => "garden",
        "garden" => "atlas",
        other => panic!("{other} is no project"),
    };
    tab_to(&shell, "save-connection", cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("enter").unwrap(),
    });
    until(&shell, cx, "its actions are read", |cx| {
        present(cx, "service-groups")
    });
    assert_eq!(connection(&user, "notes")["except"], json!([other]));
}

#[gpui_kit::test]
fn who_may_use_a_service_stays_until_it_is_chosen_again(cx: &mut TestAppContext) {
    let user = user();
    for name in ["atlas", "garden"] {
        project(&user, name);
    }
    connect(&user, json!({}));
    // One of them is of no project of this window: it was left out all the same.
    user.call(
        "connection.edit",
        json!({"name": "notes", "except": ["atlas", "harbour"]}),
    )
    .unwrap();
    let (shell, cx) = page(&user, cx);
    let change = |cx: &mut VisualTestContext| {
        click(&shell, "connection-more-notes", cx);
        click(&shell, "edit-connection-notes", cx);
        // Once what was saved is read again.
        until(&shell, cx, "its form opens", |cx| {
            present(cx, "connection-who")
        });
        settle(&shell, cx);
    };
    let save = |cx: &mut VisualTestContext| {
        click(&shell, "save-connection", cx);
        until(&shell, cx, "the form closes", |cx| {
            shell.read_with(cx, |s, cx| !s.connections(cx).read(cx).form_is_open())
        });
        settle(&shell, cx);
    };
    change(cx);
    assert_eq!(label(cx, "connection-who").as_deref(), Some("garden"));
    let garden = Some("project:garden".to_owned());
    assert_eq!(pictured(cx, "connection-who-leading-garden"), garden);
    save(cx);
    assert_eq!(
        connection(&user, "notes")["except"],
        json!(["atlas", "harbour"])
    );

    change(cx);
    click(&shell, "connection-who", cx);
    assert_eq!(pictured(cx, "connection-who-option-garden-leading"), garden);
    click(&shell, "connection-who-all", cx);
    assert_eq!(
        label(cx, "connection-who").as_deref(),
        Some("Every project")
    );
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    save(cx);
    let left = connection(&user, "notes")["except"].clone();
    assert!(left.as_array().is_none_or(Vec::is_empty), "{left}");
}

#[gpui_kit::test]
fn a_service_is_given_a_key_of_the_vault_or_a_new_one(cx: &mut TestAppContext) {
    let user = user();
    write_script(&user, "notes", &notes());
    user.call(
        "vault.set",
        json!({"name": "notes-key", "secret": "a-key-of-notes"}),
    )
    .unwrap();
    let (shell, cx) = page(&user, cx);
    click(&shell, "new-connection", cx);
    assert_eq!(
        label(cx, "connection-key").as_deref(),
        Some("It signs in by itself")
    );
    click(&shell, "connection-reach-command", cx);
    assert_eq!(
        label(cx, "connection-key").as_deref(),
        Some("It needs none")
    );
    // The vault is read as the form opens.
    until(&shell, cx, "its key is offered", |cx| {
        shell.read_with(cx, |s, cx| {
            let vault = s.vault(cx);
            let entries = vault.read(cx).entries().unwrap_or_default();
            entries.iter().any(|entry| entry.name == "notes-key")
        })
    });
    choose(&shell, "connection-key", "entry-notes-key", cx);
    assert!(present(cx, "connection-key-variable"));
    choose(&shell, "connection-key", "none", cx);
    assert!(!present(cx, "connection-key-variable"));

    // A new one is typed in the vault's own form, and is its key once it is kept.
    choose(&shell, "connection-key", "new", cx);
    let vault = shell.read_with(cx, |s, cx| s.vault(cx));
    let (name, secret) = vault.read_with(cx, |vault, _| {
        let fields = (vault.name_field(), vault.secret_field());
        (fields.0.unwrap().clone(), fields.1.unwrap().clone())
    });
    cx.update(|window, cx| {
        for (field, value) in [(&name, "fresh-key"), (&secret, "a-fresh-key")] {
            field.update(cx, |field, cx| field.set_value(value, window, cx));
        }
    });
    click(&shell, "save-vault-entry", cx);
    until(&shell, cx, "it is its key", |cx| {
        label(cx, "connection-key").as_deref() == Some("fresh-key")
    });
    settle(&shell, cx);

    let fields = shell.read_with(cx, |s, cx| {
        s.connections(cx).read(cx).form_fields().unwrap()
    });
    cx.update(|window, cx| {
        for (field, value) in [
            (&fields.name, "notes".to_owned()),
            (&fields.about, "The user's pages.".to_owned()),
            (&fields.command, command(&user, "notes").join(" ")),
        ] {
            field.update(cx, |field, cx| field.set_value(value, window, cx));
        }
    });
    settle(&shell, cx);
    // In the variable its program reads.
    click(&shell, "connection-key-variable", cx);
    cx.simulate_input("NOTES_TOKEN");
    settle(&shell, cx);
    click(&shell, "save-connection", cx);
    until(&shell, cx, "its actions are read", |cx| {
        present(cx, "service-groups")
    });
    assert_eq!(
        connection(&user, "notes")["env"],
        json!({"NOTES_TOKEN": {"vault": "fresh-key"}})
    );
}

#[gpui_kit::test]
fn an_action_is_said_in_words_or_by_its_code_name(cx: &mut TestAppContext) {
    let user = user();
    let mut said = notes();
    let tools = said["tools"].as_array_mut().unwrap();
    tools.push(tool("get_q7", "Nobody knows.", json!({})));
    write_script(&user, "notes", &said);
    declare(&user, "notes");
    user.call("connection.accept", json!({"name": "notes"}))
        .unwrap();
    let (shell, cx) = page(&user, cx);
    may_do(&shell, cx);
    click(&shell, "service-group-reads", cx);
    assert_eq!(
        label(cx, "service-action-name-read_page").as_deref(),
        Some("Read page")
    );
    click(&shell, "service-action-read_page", cx);
    assert_eq!(
        label(cx, "service-action-code-read_page").as_deref(),
        Some("The service calls it read_page.")
    );
    assert_eq!(
        label(cx, "service-action-name-get_q7").as_deref(),
        Some("get_q7")
    );
    click(&shell, "service-action-get_q7", cx);
    assert!(!present(cx, "service-action-code-get_q7"), "said already");

    // What it is set to is what its name says, and the choices make a column.
    choose(&shell, "service-action-answer-read_page", "passes", cx);
    let sides = |id: &str, cx: &mut VisualTestContext| {
        let id = id.to_owned();
        let bounds = cx.update(|window, _| window.find(id).bounds());
        (bounds.left(), bounds.size.width, bounds.size.height)
    };
    let group = sides("service-group-answer-reads", cx);
    assert_eq!((group.1, group.2), (px(166.), px(34.)));
    for action in ["read_page", "get_q7"] {
        let answer = sides(&format!("service-action-answer-{action}"), cx);
        assert_eq!(answer, group, "{action}");
    }
    accept(&shell, cx);
    assert_eq!(setting(&user, "read_page"), "passes");
}

#[gpui_kit::test]
fn the_key_of_the_web_is_given_on_its_line_and_never_shown(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = page(&user, cx);
    assert_eq!(
        label(cx, "web-searches-line").as_deref(),
        Some("DuckDuckGo")
    );
    assert!(!present(cx, "web-key"));
    click(&shell, "web-key-change", cx);
    let field = shell.read_with(cx, |s, cx| {
        let page = s.main().read(cx).settings_page().cloned().unwrap();
        page.read(cx).web_key_input().cloned().unwrap()
    });
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.set_value("a-key-of-brave", window, cx)
        })
    });
    click(&shell, "web-key-save", cx);
    until(&shell, cx, "the key is kept", |cx| {
        label(cx, "web-key-row-line").as_deref() == Some("In the vault")
    });
    settle(&shell, cx);
    assert!(!present(cx, "web-key"), "its field is folded away");
    let said = cx.update(|window, _| {
        let said = window.elements().into_iter();
        said.filter_map(|found| found.label().map(str::to_owned))
            .collect::<Vec<_>>()
            .join("\n")
    });
    assert!(!said.contains("a-key-of-brave"));
}

#[gpui_kit::test]
fn the_page_and_its_window_draw_no_frame_at_rest(cx: &mut TestAppContext) {
    let user = user();
    connect(&user, json!({}));
    it_changes(&user);
    let (shell, cx) = page(&user, cx);
    for window in [false, true] {
        if window {
            click(&shell, "connection-waits-notes", cx);
            until(&shell, cx, "its actions are read", |cx| {
                present(cx, "service-groups")
            });
        }
        let (mut quiet, began) = (0, Instant::now());
        while quiet < 80 {
            assert!(
                began.elapsed() < Duration::from_secs(60),
                "it never stopped asking for frames"
            );
            step(&shell, cx);
            let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
            quiet = if asked == 0 { quiet + 1 } else { 0 };
            std::thread::sleep(Duration::from_millis(20));
        }
        cx.update(|window, _| window.reset_layout_stats());
        let mut asked = 0;
        for _ in 0..600 {
            shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.run_until_parked();
            asked += cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
        let drawn = cx.update(|window, _| window.layout_stats().frames);
        assert_eq!((drawn, asked), (0, 0), "its window open: {window}");
    }
}

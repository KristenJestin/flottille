//! Connections in the page of the settings (#2704, `docs/extensions.md`, "The three groups"): the
//! services, each with the one thing to do, what one may do in three groups, and the web's key. On
//! GPUI's test platform in front of a real daemon with the fake MCP server: no real server, the
//! in-memory keyring, temporary folders, no window on a screen.

use crate::common::User;
use crate::window_any_machine::{click, present, settle, step, until};

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use flottille_window::Shell;
use flottille_window::settings::Reveal;
use flottille_window::settings::frame::SettingsAsPage;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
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
    // What moved is in sight, with what happened to it; the others wait behind one button.
    assert_eq!(
        label(cx, "service-action-change-list_people").as_deref(),
        Some("New")
    );
    assert_eq!(
        label(cx, "service-action-change-read_page").as_deref(),
        Some("No longer there")
    );
    assert_eq!(
        label(cx, "service-action-change-write_page").as_deref(),
        Some("Changed")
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

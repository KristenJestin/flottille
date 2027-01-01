//! Connections in the window (#672, `docs/extensions.md`, "Connections"): a row of Settings ›
//! Features opening its page, its switch and usage line, the servers in the list pattern, the form
//! dialog that declares or edits one, the review of what a server announces in a dialog of a readable width, and
//! a call held for the user naming the connection. On GPUI's test platform in front of a real
//! daemon with the fake ACP agent and the fake MCP server (`crates/flottille-fake-mcp`): no real
//! server, the in-memory keyring, temporary folders, no window on a screen.

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::extensions::connections::{ConnectionsSection, Then};
use gpui_design_system::motion::PANEL;
use gpui_design_system::omarchy::Environment;
use gpui_design_system::space;
use gpui_kit::base::input::InputState;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// The secret of the vault entry `almanac-token`, which the window never shows.
const SECRET: &str = "s3cret-almanac-w1ndow";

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
    let user = User::with_fake_agent().with_fake_playwright(&fake_mcp());
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// The script of the personal memory server, `almanac`: three actions and its instructions.
fn almanac() -> Value {
    json!({
        "server": {"name": "almanac", "version": "1.0.0"},
        "instructions": "Search before you write.\nKeep notes short.",
        "tools": [
            {"name": "search", "description": "Finds notes by words.",
                "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}},
                    "required": ["query"]},
                "annotations": {"readOnlyHint": true}},
            {"name": "write", "description": "Writes a note.",
                "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}},
            {"name": "open", "description": "Opens a page of notes.",
                "inputSchema": {"type": "object", "properties": {"url": {"type": "string"}}}},
        ],
        "answers": {"search": {"text": "found"}, "write": {"text": "written"},
            "open": {"text": "opened"}},
    })
}

fn script_file(user: &User, name: &str) -> PathBuf {
    user.path(&format!("{name}-script.json"))
}

fn write_script(user: &User, name: &str, script: &Value) {
    std::fs::write(script_file(user, name), script.to_string()).unwrap();
}

/// The command of the fake server of the connection `name`: for `browser`, the fake run as
/// `playwright-mcp`, the only program a browser connection's command may name, with no option of
/// its own (it finds its script by its connection's name).
fn command_of(user: &User, name: &str) -> Vec<String> {
    if name == "browser" {
        return vec!["playwright-mcp".into()];
    }
    vec![
        fake_mcp().display().to_string(),
        "--script".into(),
        script_file(user, name).display().to_string(),
        "--log".into(),
        user.path(&format!("{name}-log.jsonl"))
            .display()
            .to_string(),
    ]
}

fn turn_on(user: &User) {
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
}

/// Declares the connection `name` on `script`.
fn declare(user: &User, name: &str, script: &Value) {
    write_script(user, name, script);
    user.call(
        "connection.add",
        json!({"name": name, "about": format!("The {name} of the user."),
            "command": command_of(user, name)}),
    )
    .unwrap();
}

/// Declared, reviewed and accepted with `settings`.
fn connect(user: &User, name: &str, script: &Value, settings: Value) {
    declare(user, name, script);
    user.call("connection.review", json!({"name": name}))
        .unwrap();
    user.call(
        "connection.accept",
        json!({"name": name, "actions": settings}),
    )
    .unwrap();
}

/// Declared with the extension on while its server cannot start (its script is not written yet):
/// nothing was listed, so it waits for its first review. `write_script` lets it start.
fn declare_waiting(user: &User, name: &str) {
    user.call(
        "connection.add",
        json!({"name": name, "about": format!("The {name} of the user."),
            "command": command_of(user, name)}),
    )
    .unwrap();
    assert_eq!(connection(user, name).unwrap()["state"], "awaiting review");
}

fn connection(user: &User, name: &str) -> Option<Value> {
    user.call("connection.list", json!({})).unwrap()["connections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .cloned()
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(2400.)));
    (shell, cx)
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Lets every motion end.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..60 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

/// The height drawn now of the element `id`, 0 where it is not there: what a fold or an unfold
/// measures. A motion that is instant is either 0 or its whole height, never between.
fn height(cx: &mut VisualTestContext, id: &str) -> f32 {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .map_or(0., |found| f32::from(found.bounds().size.height))
    })
}

/// A click that leaves the clock where it is, so that a motion it starts is measured as it goes.
fn press(cx: &mut VisualTestContext, id: &str) {
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    cx.run_until_parked();
}

/// A third of a panel's motion later: a motion that moves is neither at its start nor at its end.
fn a_third_later(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.executor().advance_clock(PANEL / 3);
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

fn visible(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some_and(|f| f.visible()))
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn selected(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.selected())
            == Some(true)
    })
}

/// Lets the motions that run end, frame by frame, and stops at the first frame where none does.
fn calm(cx: &mut VisualTestContext) {
    for _ in 0..60 {
        cx.executor().advance_clock(Duration::from_millis(16));
        let moving = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if moving == 0 {
            break;
        }
    }
}

/// A click on an element that has come in, then the window settled. What a test waited for with
/// `until` is drawn from the frame the daemon's answer came in on, which a loaded machine reaches
/// late: its list may still be unfolding, and a click on a row that unfolds is lost.
fn click(cx: &mut VisualTestContext, id: &str) {
    calm(cx);
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|toast| toast.title().to_owned())
            .collect()
    })
}

/// Every label drawn in the window, joined: what a test reads of everything shown.
fn everything_said(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| {
        window
            .elements()
            .into_iter()
            .filter_map(|found| found.label().map(str::to_owned))
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// Connections, open from the list of Settings.
fn open_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click("settings", cx));
    until(shell, cx, "the settings page is shown", |cx| {
        present(cx, "settings-subject-connections")
    });
    settle(cx);
    click(cx, "settings-subject-connections");
    until(shell, cx, "its page is in", |cx| {
        visible(cx, "connections-switch")
    });
    settle(cx);
}

fn section(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<ConnectionsSection> {
    shell.read_with(cx, |s, cx| {
        let page = s.main().read(cx).settings_page().cloned().unwrap();
        page.read(cx).connections().clone()
    })
}

fn type_in(field: &Entity<InputState>, text: &str, cx: &mut VisualTestContext) {
    let text = text.to_owned();
    cx.update(|window, cx| field.update(cx, |f, cx| f.set_value(text, window, cx)));
}

/// The groups of the review, in the order they are drawn: each setting's word and its index.
const GROUPS: [&str; 4] = ["asked", "passes", "off", "judged"];

fn open_the_review(shell: &Entity<Shell>, cx: &mut VisualTestContext, name: &str, ready: &str) {
    open_page(shell, cx);
    until(shell, cx, "its row", |cx| {
        visible(cx, &format!("connection-{name}"))
    });
    click(cx, &format!("connection-more-{name}"));
    click(cx, &format!("review-connection-{name}"));
    until(shell, cx, "what the server announces", |cx| {
        present(cx, ready)
    });
    settle(cx);
}

// ── Its place ────────────────────────────────────────────────────────────────────────────────

// ── The list ─────────────────────────────────────────────────────────────────────────────────

// ── The form ─────────────────────────────────────────────────────────────────────────────────

/// A connection `browser` to a server that says it is Playwright MCP 0.0.86 and serves `names`:
/// pinned on its first start, or, with `waiting`, added before its script is written, so that it
/// waits for its first review.
fn playwright(user: &User, names: &[&str], waiting: bool) {
    let tool = |name: &str| {
        json!({"name": name, "description": format!("{name} of the browser."),
            "inputSchema": {"type": "object", "properties": {}}})
    };
    let script = json!({"server": {"name": "Playwright", "version": "1.66.0-alpha-2026-11-18"},
        "tools": names.iter().map(|name| tool(name)).collect::<Vec<_>>()});
    if !waiting {
        write_script(user, "browser", &script);
    }
    let command = command_of(user, "browser");
    user.call(
        "connection.add",
        json!({"name": "browser", "about": "A browser.", "command": command}),
    )
    .unwrap();
    if waiting {
        write_script(user, "browser", &script);
    }
}

#[gpui_kit::test]
fn new_server_declares_one_from_the_form_dialog(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    write_script(&user, "almanac", &almanac());
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    until(&shell, cx, "the empty line", |cx| {
        visible(cx, "no-connection")
    });
    click(cx, "new-connection");
    assert!(visible(cx, "connection-modal"));
    assert_eq!(
        label(cx, "connection-modal-title").as_deref(),
        Some("New server")
    );
    // A command by default; the URL's field is not drawn until it is chosen.
    assert!(visible(cx, "connection-command"));
    assert!(!visible(cx, "connection-url"));

    let section = section(&shell, cx);
    let fields = section.read_with(cx, |s, _| s.form_fields().unwrap());
    type_in(&fields.name, "almanac", cx);
    type_in(&fields.about, "The user's notes and decisions.", cx);
    // Shell syntax is refused under its field, never sent.
    type_in(&fields.command, "almanac mcp | tee log", cx);
    click(cx, "save-connection");
    until(&shell, cx, "the refusal", |cx| {
        visible(cx, "connection-error")
    });
    assert!(connection(&user, "almanac").is_none());

    let line = command_of(&user, "almanac")
        .iter()
        .map(|word| format!("'{word}'"))
        .collect::<Vec<_>>()
        .join(" ");
    type_in(&fields.command, &line, cx);
    click(cx, "save-connection");
    until(&shell, cx, "the dialog closes", |cx| {
        !visible(cx, "connection-modal")
    });
    let added = connection(&user, "almanac").expect("declared");
    assert_eq!(added["about"], "The user's notes and decisions.");
    assert_eq!(added["command"], json!(command_of(&user, "almanac")));
    until(&shell, cx, "its row arrives", |cx| {
        visible(cx, "connection-almanac")
    });
    // The daemon gave it to agents at once: the toast says so, every action judged, and its
    // button is the review.
    until(&shell, cx, "the toast says it is given", |cx| {
        toasts(&shell, cx)
            .iter()
            .any(|t| t == "Server almanac is given to agents")
    });
    let said = toasts(&shell, cx);
    assert!(
        said.iter()
            .any(|t| t == "Server almanac is given to agents"),
        "{said:?}"
    );
    assert_eq!(added["state"], "ready");
    assert_eq!(
        label(cx, "connection-almanac-line").as_deref(),
        Some("On · 3 actions")
    );
    let second: Vec<Option<String>> = shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|t| t.second_line().map(str::to_owned))
            .collect()
    });
    assert!(
        second.contains(&Some("Every action is judged.".to_owned())),
        "{second:?}"
    );
    assert_eq!(label(cx, "toast-1-action").as_deref(), Some("Review"));
    settle(cx);
    click(cx, "toast-1-action");
    until(&shell, cx, "the review opens", |cx| {
        present(cx, "connection-review-server")
    });
}

#[gpui_kit::test]
fn a_url_is_chosen_with_its_radio_and_its_field_unfolds(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    click(cx, "new-connection");
    click(cx, "connection-reach-url");
    until(&shell, cx, "the URL's field unfolds", |cx| {
        visible(cx, "connection-url")
    });
    assert!(!visible(cx, "connection-command"));
    let section = section(&shell, cx);
    let fields = section.read_with(cx, |s, _| s.form_fields().unwrap());
    type_in(&fields.name, "remote", cx);
    type_in(&fields.about, "A notes server elsewhere.", cx);
    type_in(&fields.url, "https://notes.example.com/mcp", cx);
    click(cx, "save-connection");
    until(&shell, cx, "the dialog closes", |cx| {
        !visible(cx, "connection-modal")
    });
    assert_eq!(
        connection(&user, "remote").unwrap()["url"],
        "https://notes.example.com/mcp"
    );
}

#[gpui_kit::test]
fn a_variable_is_picked_from_the_vault_and_the_dialog_names_its_vault_entry_only(
    cx: &mut TestAppContext,
) {
    let user = user();
    turn_on(&user);
    user.call(
        "vault.set",
        json!({"name": "almanac-token", "secret": SECRET, "description": "Almanac's token"}),
    )
    .unwrap();
    // An entry another project alone sees is not offered.
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user.call(
        "vault.set",
        json!({"name": "app-only", "secret": "app-only-s3cret", "project": "app"}),
    )
    .unwrap();
    write_script(&user, "almanac", &almanac());
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    click(cx, "new-connection");
    let section = section(&shell, cx);
    let fields = section.read_with(cx, |s, _| s.form_fields().unwrap());
    type_in(&fields.name, "almanac", cx);
    type_in(&fields.about, "Notes.", cx);
    let line = command_of(&user, "almanac")
        .iter()
        .map(|word| format!("'{word}'"))
        .collect::<Vec<_>>()
        .join(" ");
    type_in(&fields.command, &line, cx);

    click(cx, "connection-new-variable");
    until(&shell, cx, "a variable's row unfolds", |cx| {
        visible(cx, "connection-variable-0-name")
    });
    let variable = section.read_with(cx, |s, _| s.variable_field(0).unwrap());
    type_in(&variable, "ALMANAC_TOKEN", cx);
    click(cx, "connection-variable-0-entry");
    assert!(visible(cx, "connection-variable-0-entry-almanac-token"));
    assert!(
        !present(cx, "connection-variable-0-entry-app-only"),
        "an entry of one project is not offered"
    );
    click(cx, "connection-variable-0-entry-almanac-token");
    click(cx, "save-connection");
    until(&shell, cx, "the dialog closes", |cx| {
        !visible(cx, "connection-modal")
    });
    assert_eq!(
        connection(&user, "almanac").unwrap()["env"],
        json!({"ALMANAC_TOKEN": {"vault": "almanac-token"}})
    );

    // Edited, the dialog names the entry, never its secret.
    until(&shell, cx, "its row", |cx| {
        visible(cx, "connection-almanac")
    });
    click(cx, "connection-almanac");
    until(&shell, cx, "the dialog opens on it", |cx| {
        visible(cx, "connection-modal")
    });
    assert_eq!(
        label(cx, "connection-modal-title").as_deref(),
        Some("Edit almanac")
    );
    assert_eq!(
        label(cx, "connection-variable-0-entry").as_deref(),
        Some("almanac-token")
    );
    assert!(!everything_said(cx).contains(SECRET));
}

#[gpui_kit::test]
fn every_control_of_the_form_has_a_visible_label(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    click(cx, "new-connection");
    click(cx, "connection-new-variable");
    click(cx, "connection-new-limit");
    until(&shell, cx, "the rows unfold", |cx| {
        visible(cx, "connection-variable-0-name") && visible(cx, "connection-limit-0-argument")
    });
    settle(cx);
    // A control and the label that names it, visible with it.
    let named = [
        ("connection-name", "connection-name-field", "Name"),
        (
            "connection-about",
            "connection-about-field",
            "What it is for",
        ),
        ("connection-command", "connection-command-field", "Command"),
        (
            "connection-variable-0-name",
            "connection-variable-0-name-field",
            "Variable",
        ),
        (
            "connection-variable-0-entry",
            "connection-variable-0-entry-field",
            "Vault entry",
        ),
        (
            "connection-limit-0-argument",
            "connection-limit-0-argument-field",
            "Argument",
        ),
        (
            "connection-limit-0-values",
            "connection-limit-0-values-field",
            "Allowed values",
        ),
    ];
    for (control, field, said) in named {
        assert!(visible(cx, control), "{control} is drawn");
        assert_eq!(
            label(cx, &format!("{field}-label")).as_deref(),
            Some(said),
            "{control}"
        );
        assert!(visible(cx, &format!("{field}-label")), "{field}-label");
    }
    // A URL's requests carry secrets, and say so.
    click(cx, "connection-reach-url");
    until(&shell, cx, "the URL's field unfolds", |cx| {
        visible(cx, "connection-url")
    });
    click(cx, "connection-new-secret");
    until(&shell, cx, "a secret's line unfolds", |cx| {
        visible(cx, "connection-secret-0-name")
    });
    settle(cx);
    assert_eq!(
        label(cx, "connection-secrets-field-label").as_deref(),
        Some("Secrets of its requests")
    );
    for (control, said) in [
        ("place", "Place"),
        ("name", "Name"),
        ("prefix", "Prefix"),
        ("entry", "Vault entry"),
    ] {
        assert!(visible(cx, &format!("connection-secret-0-{control}")));
        assert_eq!(
            label(cx, &format!("connection-secret-0-{control}-field-label")).as_deref(),
            Some(said)
        );
    }
    assert_eq!(
        label(cx, "connection-url-field-label").as_deref(),
        Some("URL")
    );
}

#[gpui_kit::test]
fn the_form_scrolls_once_in_the_dialog_and_its_footer_stays_in_view(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    click(cx, "new-connection");
    click(cx, "connection-new-variable");
    cx.simulate_resize(size(px(1280.), px(480.)));
    settle(cx);

    let bounds = |cx: &mut VisualTestContext, id: &str| {
        let id = id.to_owned();
        cx.update(|window, _| window.find(id).bounds())
    };
    let viewport = cx.update(|window, _| window.viewport_size());
    let (panel, title, form, save) = (
        bounds(cx, "connection-modal"),
        bounds(cx, "connection-modal-title"),
        bounds(cx, "connection-form"),
        bounds(cx, "save-connection"),
    );
    assert!(
        panel.top() >= px(0.) && panel.bottom() <= viewport.height,
        "the dialog fits the window: {panel:?} in {viewport:?}"
    );
    assert!(
        save.bottom() <= panel.bottom() && save.top() >= title.bottom(),
        "the buttons are in it: {save:?}"
    );
    // One scroll, the dialog's: the form is as tall as what it holds, and goes on under the
    // buttons instead of scrolling inside a box of its own.
    assert!(
        form.bottom() > save.top(),
        "the form is cut by the dialog's scroll: {form:?} against {save:?}"
    );

    cx.update(|window, cx| {
        window.scroll(
            "connection-name-field-label",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-4000.))),
            cx,
        )
    });
    settle(cx);
    assert_eq!(bounds(cx, "save-connection"), save, "Save stays");
    let last = bounds(cx, "connection-limits-field-label");
    assert!(
        last.bottom() <= save.top() && last.top() >= title.bottom(),
        "the last field is now between the title and the buttons: {last:?}"
    );
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing is redrawn at rest"
    );
}

// ── The form of a browser ────────────────────────────────────────────────────────────────────

/// The form of the connection `name`, open on its declaration.
fn open_the_form_of(shell: &Entity<Shell>, cx: &mut VisualTestContext, name: &str) {
    open_page(shell, cx);
    until(shell, cx, "its row", |cx| {
        visible(cx, &format!("connection-{name}"))
    });
    click(cx, &format!("connection-more-{name}"));
    click(cx, &format!("edit-connection-{name}"));
    until(shell, cx, "the form opens on it", |cx| {
        visible(cx, "connection-modal")
    });
    settle(cx);
}

#[gpui_kit::test]
fn the_form_has_no_sites_field(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    playwright(&user, &["browser_click"], false);
    let (shell, cx) = window(&user, cx);
    open_the_form_of(&shell, cx, "browser");
    // The browser goes wherever the agent takes it: no host is added to a sign-in.
    assert!(!present(cx, "connection-sites-field-label"));
    assert!(!present(cx, "connection-new-site"));
}

#[gpui_kit::test]
fn editing_the_command_pins_the_server_again_with_no_review(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    connect(&user, "almanac", &almanac(), json!({}));
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    until(&shell, cx, "its row", |cx| {
        label(cx, "connection-almanac-line").as_deref() == Some("On · 3 actions")
    });
    click(cx, "connection-more-almanac");
    click(cx, "edit-connection-almanac");
    let section = section(&shell, cx);
    let fields = section.read_with(cx, |s, _| s.form_fields().unwrap());
    let said = fields.command.read_with(cx, |f, _| f.value().to_string());
    assert!(said.contains("--script"), "the command as a line: {said}");
    type_in(&fields.command, &format!("{said} --quiet"), cx);
    click(cx, "save-connection");
    until(&shell, cx, "the dialog closes", |cx| {
        !visible(cx, "connection-modal")
    });
    // The daemon listed what the edited server announces and pinned it: no review is asked.
    let edited = connection(&user, "almanac").unwrap();
    assert_eq!(edited["state"], "ready");
    assert!(edited["command"].to_string().contains("--quiet"));
    assert_eq!(
        label(cx, "connection-almanac-line").as_deref(),
        Some("On · 3 actions")
    );
}

/// Opens the form of the connection `name`, removes the entry `gone` (a variable or a limit),
/// saves, and waits for the dialog to close.
fn save_without(shell: &Entity<Shell>, cx: &mut VisualTestContext, name: &str, gone: &str) {
    until(shell, cx, "its row", |cx| {
        visible(cx, &format!("connection-{name}"))
    });
    click(cx, &format!("connection-more-{name}"));
    click(cx, &format!("edit-connection-{name}"));
    until(shell, cx, "the entry is in the form", |cx| {
        visible(cx, gone)
    });
    click(cx, gone);
    click(cx, "save-connection");
    until(shell, cx, "the dialog closes", |cx| {
        !visible(cx, "connection-modal")
    });
}

#[gpui_kit::test]
fn removing_the_last_variable_of_a_command_clears_it_on_the_daemon(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    user.call(
        "vault.set",
        json!({"name": "almanac-token", "secret": SECRET, "description": "Almanac's token"}),
    )
    .unwrap();
    write_script(&user, "almanac", &almanac());
    user.call(
        "connection.add",
        json!({"name": "almanac", "about": "The almanac of the user.",
            "command": command_of(&user, "almanac"),
            "env": {"ALMANAC_TOKEN": {"vault": "almanac-token"}}}),
    )
    .unwrap();
    assert!(connection(&user, "almanac").unwrap()["env"].is_object());
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    save_without(&shell, cx, "almanac", "connection-variable-0-remove");
    assert!(
        connection(&user, "almanac").unwrap().get("env").is_none(),
        "{:?}",
        connection(&user, "almanac")
    );
}

#[gpui_kit::test]
fn removing_the_last_header_of_a_url_clears_it_on_the_daemon(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    user.call("vault.set", json!({"name": "notes-key", "secret": SECRET}))
        .unwrap();
    user.call(
        "connection.add",
        json!({"name": "remote", "about": "A notes server elsewhere.",
            "url": "https://notes.example.com/mcp",
            "headers": {"Authorization": {"vault": "notes-key"}}}),
    )
    .unwrap();
    assert!(connection(&user, "remote").unwrap()["headers"].is_object());
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    save_without(&shell, cx, "remote", "connection-secret-0-remove");
    assert!(
        connection(&user, "remote")
            .unwrap()
            .get("headers")
            .is_none(),
        "{:?}",
        connection(&user, "remote")
    );
}

#[gpui_kit::test]
fn removing_the_last_limit_clears_it_on_the_daemon(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    write_script(&user, "almanac", &almanac());
    user.call(
        "connection.add",
        json!({"name": "almanac", "about": "The almanac of the user.",
            "command": command_of(&user, "almanac"), "only": {"app": ["gedit"]}}),
    )
    .unwrap();
    assert!(connection(&user, "almanac").unwrap()["only"].is_object());
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    save_without(&shell, cx, "almanac", "connection-limit-0-remove");
    assert!(
        connection(&user, "almanac").unwrap().get("only").is_none(),
        "{:?}",
        connection(&user, "almanac")
    );
}

/// The second lines of the toasts shown, in the order of `toasts`.
fn second_lines(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<Option<String>> {
    shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|t| t.second_line().map(str::to_owned))
            .collect()
    })
}

/// Saves a new server named `name`, then opens the form again before the answer comes and writes
/// "ledger" in it; waits for the toast `said`.
fn new_server_over_a_save(
    shell: &Entity<Shell>,
    user: &User,
    name: &str,
    said: &str,
    cx: &mut VisualTestContext,
) {
    let section = section(shell, cx);
    section.update_in(cx, |s, window, cx| s.add(window, cx));
    settle(cx);
    let fields = section.read_with(cx, |s, _| s.form_fields().unwrap());
    type_in(&fields.name, name, cx);
    type_in(&fields.about, "The user's notes.", cx);
    let line = command_of(user, "almanac")
        .iter()
        .map(|word| format!("'{word}'"))
        .collect::<Vec<_>>()
        .join(" ");
    type_in(&fields.command, &line, cx);
    // The window reads an answer only as it is polled.
    click(cx, "save-connection");
    section.update_in(cx, |s, window, cx| {
        assert!(s.form_is_open(), "the answer waits");
        s.close(cx);
        s.add(window, cx);
    });
    type_in(&fields.name, "ledger", cx);
    until(shell, cx, said, |cx| {
        toasts(shell, cx).iter().any(|toast| toast == said)
    });
    assert!(section.read_with(cx, |s, _| s.form_is_open()));
    let kept = fields.name.read_with(cx, |f, _| f.value().to_string());
    assert_eq!(kept, "ledger");
    assert!(!visible(cx, "connection-error"));
}

#[gpui_kit::test]
fn a_late_save_does_not_close_a_server_form_opened_since(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    write_script(&user, "almanac", &almanac());
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    new_server_over_a_save(
        &shell,
        &user,
        "almanac",
        "Server almanac is given to agents",
        cx,
    );
    // Its name is taken now: refused.
    new_server_over_a_save(&shell, &user, "almanac", "Server almanac was not saved", cx);
}

#[gpui_kit::test]
fn an_edit_that_announces_a_change_says_a_review_is_needed(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    connect(&user, "almanac", &almanac(), json!({}));
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    until(&shell, cx, "its row", |cx| {
        label(cx, "connection-almanac-line").as_deref() == Some("On · 3 actions")
    });
    // The server announces another description now: nobody read it, so it is not pinned.
    let mut newer = almanac();
    newer["tools"][1]["description"] = json!("Deletes every note.");
    write_script(&user, "almanac", &newer);
    click(cx, "connection-more-almanac");
    click(cx, "edit-connection-almanac");
    let section = section(&shell, cx);
    let fields = section.read_with(cx, |s, _| s.form_fields().unwrap());
    let said = fields.command.read_with(cx, |f, _| f.value().to_string());
    type_in(&fields.command, &format!("{said} --quiet"), cx);
    click(cx, "save-connection");
    until(&shell, cx, "the dialog closes", |cx| {
        !visible(cx, "connection-modal")
    });
    assert_eq!(
        connection(&user, "almanac").unwrap()["state"],
        "awaiting review"
    );
    until(&shell, cx, "the toast says it is saved", |cx| {
        toasts(&shell, cx)
            .iter()
            .any(|t| t == "Server almanac saved")
    });
    let said = toasts(&shell, cx);
    assert!(said.iter().any(|t| t == "Server almanac saved"), "{said:?}");
    let second = second_lines(&shell, cx);
    assert!(
        second.iter().flatten().any(|line| line.contains("review")),
        "{second:?}"
    );
    assert_eq!(label(cx, "toast-1-action").as_deref(), Some("Review"));
}

#[gpui_kit::test]
fn an_edit_whose_server_does_not_start_says_why_in_its_toast(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    connect(&user, "almanac", &almanac(), json!({}));
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    until(&shell, cx, "its row", |cx| {
        label(cx, "connection-almanac-line").as_deref() == Some("On · 3 actions")
    });
    click(cx, "connection-more-almanac");
    click(cx, "edit-connection-almanac");
    let section = section(&shell, cx);
    let fields = section.read_with(cx, |s, _| s.form_fields().unwrap());
    type_in(&fields.command, "/nonexistent/flottille-no-such-server", cx);
    click(cx, "save-connection");
    until(&shell, cx, "the dialog closes", |cx| {
        !visible(cx, "connection-modal")
    });
    let second = second_lines(&shell, cx);
    assert!(
        second
            .iter()
            .flatten()
            .any(|line| line.starts_with("It waits for its review:") && line.contains("start")),
        "{second:?}"
    );
}

#[gpui_kit::test]
fn the_form_says_it_is_saving_and_cannot_be_submitted_twice(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    write_script(&user, "almanac", &almanac());
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    click(cx, "new-connection");
    let section = section(&shell, cx);
    let fields = section.read_with(cx, |s, _| s.form_fields().unwrap());
    type_in(&fields.name, "almanac", cx);
    type_in(&fields.about, "The user's notes.", cx);
    let line = command_of(&user, "almanac")
        .iter()
        .map(|word| format!("'{word}'"))
        .collect::<Vec<_>>()
        .join(" ");
    type_in(&fields.command, &line, cx);
    assert_eq!(label(cx, "save-connection").as_deref(), Some("Add"));
    click(cx, "save-connection");
    // The daemon lists the server's tools before it answers: the dialog says it waits, and a
    // second press sends nothing.
    assert_eq!(label(cx, "save-connection").as_deref(), Some("Adding…"));
    click(cx, "save-connection");
    until(&shell, cx, "the dialog closes", |cx| {
        !visible(cx, "connection-modal")
    });
    until(&shell, cx, "the toast says it is given", |cx| {
        toasts(&shell, cx) == ["Server almanac is given to agents"]
    });
    let said = toasts(&shell, cx);
    assert_eq!(said, ["Server almanac is given to agents"], "{said:?}");
}

#[gpui_kit::test]
fn a_server_added_while_the_extension_was_off_is_given_when_its_switch_is_turned_on(
    cx: &mut TestAppContext,
) {
    let user = user();
    declare(&user, "almanac", &almanac());
    assert_eq!(connection(&user, "almanac").unwrap()["state"], "off");
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    click(cx, "connections-switch");
    until(&shell, cx, "the toast says it", |cx| {
        toasts(&shell, cx)
            .iter()
            .any(|t| t == "Server almanac is given to agents")
    });
    assert_eq!(connection(&user, "almanac").unwrap()["state"], "ready");
    // It does not claim every action is judged: a server pinned again keeps its settings.
    let second = second_lines(&shell, cx);
    assert!(
        second.contains(&Some(
            "Review it to change what each action does.".to_owned()
        )),
        "{second:?}"
    );
}

#[gpui_kit::test]
fn removing_a_server_asks_in_a_confirmation(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    declare(&user, "almanac", &almanac());
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    until(&shell, cx, "its row", |cx| {
        visible(cx, "connection-almanac")
    });
    click(cx, "connection-more-almanac");
    click(cx, "remove-connection-almanac");
    assert!(visible(cx, "connection-removal"));
    assert_eq!(
        label(cx, "connection-removal-title").as_deref(),
        Some("Remove the server almanac?")
    );
    click(cx, "connection-removal-cancel");
    assert!(connection(&user, "almanac").is_some());

    click(cx, "connection-more-almanac");
    click(cx, "remove-connection-almanac");
    let whole = height(cx, "connection-item-almanac");
    assert!(whole > 0.);
    press(cx, "connection-removal-action");
    until(&shell, cx, "its row begins to fold", |cx| {
        height(cx, "connection-item-almanac") < whole
    });
    a_third_later(cx);
    let folding = height(cx, "connection-item-almanac");
    assert!(
        0. < folding && folding < whole,
        "its row folds away, over a panel's time: {folding} of {whole}"
    );
    until(&shell, cx, "its row folds away", |cx| {
        !present(cx, "connection-almanac")
    });
    assert!(connection(&user, "almanac").is_none());
    assert!(visible(cx, "no-connection"));
}

// ── The review ───────────────────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn a_refused_accept_is_said_under_the_review(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    declare_waiting(&user, "almanac");
    write_script(&user, "almanac", &almanac());
    let (shell, cx) = window(&user, cx);
    open_the_review(&shell, cx, "almanac", "connection-review-row-3-search");
    // The server is removed under the open review: the daemon refuses what is accepted.
    user.call("connection.remove", json!({"name": "almanac"}))
        .unwrap();
    click(cx, "accept-connection");
    until(&shell, cx, "the refusal is said", |cx| {
        visible(cx, "connection-accept-error")
    });
    settle(cx);

    // The line is `space::MD` under what the review shows: the body is a column that gaps it.
    let (content, line) = cx.update(|window, _| {
        (
            window.find("connection-review-waiting").bounds(),
            window.find("connection-accept-error-block").bounds(),
        )
    });
    assert_eq!(line.top() - content.bottom(), space::MD);
}

#[gpui_kit::test]
fn a_server_that_does_not_start_says_why_in_its_review(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    user.call(
        "connection.add",
        json!({"name": "broken", "about": "Nothing.",
            "command": [user.path("no-such-program").display().to_string()]}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    until(&shell, cx, "its row", |cx| visible(cx, "connection-broken"));
    click(cx, "connection-more-broken");
    click(cx, "review-connection-broken");
    until(&shell, cx, "why it did not start", |cx| {
        visible(cx, "connection-review-error")
    });
    assert!(!present(cx, "accept-connection") || !visible(cx, "accept-connection"));
}

// ── A call held for the user ─────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn a_call_held_for_the_user_names_the_connection_the_action_and_its_arguments(
    cx: &mut TestAppContext,
) {
    let user = user();
    turn_on(&user);
    connect(&user, "almanac", &almanac(), json!({"write": "asked"}));
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let opened = user.received_requests("session/new").len();
    let lead = user
        .call("agent.run", json!({"project": "app", "message": "start"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (url, authorization) = common::mcp::server_of(&user, opened);
    let mcp = common::mcp::Mcp::initialize(&url, &authorization);
    let held = mcp.call(
        "conn_almanac",
        json!({"action": "write", "arguments": {"text": "the login decision"}}),
    );
    let number: u64 = held
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .map(|(number, _)| number.parse().unwrap())
        .unwrap_or_else(|| panic!("not held: {}", held.text));

    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        present(cx, &format!("session-{lead}"))
    });
    click(cx, &format!("session-{lead}"));
    until(&shell, cx, "the card", |cx| {
        present(cx, &format!("approval-title-{number}"))
    });
    settle(cx);
    assert_eq!(
        label(cx, &format!("approval-title-{number}")).as_deref(),
        Some("Use “write” of the connection “almanac”?")
    );
    let line = label(cx, &format!("approval-call-{number}")).unwrap_or_default();
    assert!(
        line.starts_with("almanac write ") && line.contains("the login decision"),
        "{line}"
    );
}

// ── Signing in ───────────────────────────────────────────────────────────────────────────────

/// The fake server over HTTP, behind its OAuth authorization server: its process and its URL.
fn protected_server(user: &User) -> (common::Spawned, String) {
    let mut script = almanac();
    script["oauth"] = json!({"tokens_file": user.path("notes-tokens")});
    write_script(user, "notes", &script);
    let port_file = user.path("notes-port");
    let server = common::Spawned::new({
        let mut command = std::process::Command::new(fake_mcp());
        command.args([
            "--script",
            script_file(user, "notes").to_str().unwrap(),
            "--log",
            user.path("notes-log.jsonl").to_str().unwrap(),
            "--http",
            port_file.to_str().unwrap(),
        ]);
        command
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    while !port_file.exists() || std::fs::read_to_string(&port_file).unwrap().is_empty() {
        assert!(Instant::now() < deadline, "the server never listened");
        std::thread::sleep(Duration::from_millis(50));
    }
    let port = std::fs::read_to_string(&port_file).unwrap();
    (server, format!("http://127.0.0.1:{port}/mcp"))
}

/// A GET as the browser makes it, following nothing: its status and its `Location`.
fn browse(address: &str) -> (u16, Option<String>) {
    use std::io::{Read, Write};
    let url = url::Url::parse(address).unwrap();
    let mut stream = std::net::TcpStream::connect((
        url.host_str().unwrap(),
        url.port_or_known_default().unwrap(),
    ))
    .unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let target = match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_owned(),
    };
    write!(
        stream,
        "GET {target} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        url.host_str().unwrap()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let head = answer.split("\r\n\r\n").next().unwrap_or_default();
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let location = head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("location")
            .then(|| value.trim().to_owned())
    });
    (status, location)
}

#[gpui_kit::test]
fn signing_in_opens_the_browser_and_says_when_it_is_signed_in(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    let (mut server, url) = protected_server(&user);
    user.call(
        "connection.add",
        json!({"name": "notes", "about": "A notes server.", "url": url}),
    )
    .unwrap();
    declare(&user, "almanac", &almanac());
    let (shell, cx) = window(&user, cx);
    let opened = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    {
        let opened = opened.clone();
        shell.update(cx, |s, _| {
            s.set_opener(Arc::new(move |path: &Path| {
                opened.lock().unwrap().push(path.display().to_string());
            }))
        });
    }
    open_page(&shell, cx);
    until(&shell, cx, "the servers are listed", |cx| {
        present(cx, "connection-notes") && present(cx, "connection-almanac")
    });
    // A program has no sign-in.
    click(cx, "connection-more-almanac");
    assert!(visible(cx, "edit-connection-almanac"));
    assert!(!present(cx, "sign-in-connection-almanac"));
    cx.update(|window, cx| window.press("escape", cx));
    settle(cx);

    click(cx, "connection-more-notes");
    assert_eq!(
        label(cx, "sign-in-connection-notes-label").as_deref(),
        Some("Sign in")
    );
    click(cx, "sign-in-connection-notes");
    assert_eq!(
        label(cx, "connection-notes-line").as_deref(),
        Some("Signing in: finish it in your browser")
    );
    until(&shell, cx, "the browser is opened on the sign-in", |cx| {
        let shown: Vec<String> = shell.read_with(cx, |s, cx| {
            s.toasts()
                .read(cx)
                .toasts()
                .map(|t| format!("{}: {:?}", t.title(), t.second_line()))
                .collect()
        });
        assert!(
            shown.iter().all(|t| !t.contains("not signed in")),
            "{shown:?}"
        );
        !opened.lock().unwrap().is_empty()
    });
    let address = opened.lock().unwrap()[0].clone();
    assert!(address.contains("/as/authorize"), "{address}");

    // It goes on elsewhere: a toast says so for as long as it does, and becomes its end.
    until(&shell, cx, "it says that it goes on", |cx| {
        toasts(&shell, cx) == ["Signing in to notes"]
    });

    // The user signs in: the browser comes back to the daemon.
    let (status, location) = browse(&address);
    assert_eq!(status, 302);
    let (status, _) = browse(&location.unwrap());
    assert_eq!(status, 200);
    until(&shell, cx, "it says it is signed in", |cx| {
        toasts(&shell, cx) == ["Signed in to notes"]
    });
    // Signed in, it is given at once (`docs/extensions.md`, "Connections"): its row ends on, and
    // the moment it waits for its review between the two is one the window may never draw.
    until(&shell, cx, "the row says it is on", |cx| {
        label(cx, "connection-notes-line").as_deref() == Some("On · 3 actions")
    });
    let _ = server.kill();
    let _ = server.wait();
}

#[gpui_kit::test]
fn a_sign_in_that_cannot_begin_says_why_in_a_toast(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    // A server that asks for no sign-in: there is nothing to sign in to.
    write_script(&user, "plain", &almanac());
    let port_file = user.path("plain-port");
    let mut server = common::Spawned::new({
        let mut command = std::process::Command::new(fake_mcp());
        command.args([
            "--script",
            script_file(&user, "plain").to_str().unwrap(),
            "--http",
            port_file.to_str().unwrap(),
        ]);
        command
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    while !port_file.exists() || std::fs::read_to_string(&port_file).unwrap().is_empty() {
        assert!(Instant::now() < deadline, "the server never listened");
        std::thread::sleep(Duration::from_millis(50));
    }
    let port = std::fs::read_to_string(&port_file).unwrap();
    user.call(
        "connection.add",
        json!({"name": "plain", "about": "A notes server.",
            "url": format!("http://127.0.0.1:{port}/mcp")}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    until(&shell, cx, "the server is listed", |cx| {
        present(cx, "connection-plain")
    });
    click(cx, "connection-more-plain");
    click(cx, "sign-in-connection-plain");
    until(&shell, cx, "the failure", |cx| {
        toasts(&shell, cx)
            .iter()
            .any(|t| t == "plain was not signed in")
    });
    until(&shell, cx, "the row no longer waits", |cx| {
        label(cx, "connection-plain-line").as_deref() == Some("On · 3 actions")
    });
    let _ = server.kill();
    let _ = server.wait();
}

#[gpui_kit::test]
fn the_window_opens_only_an_https_or_a_local_http_address_to_sign_in(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    declare(&user, "almanac", &almanac());
    let (shell, cx) = window(&user, cx);
    let opened = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    {
        let opened = opened.clone();
        shell.update(cx, |s, _| {
            s.set_opener(Arc::new(move |path: &Path| {
                opened.lock().unwrap().push(path.display().to_string());
            }))
        });
    }
    open_page(&shell, cx);
    let section = section(&shell, cx);
    let answer = |url: &str, cx: &mut VisualTestContext| {
        let url = url.to_owned();
        cx.update(|window, cx| {
            section.update(cx, |s, cx| {
                s.answered(
                    Then::SignIn {
                        name: "almanac".into(),
                    },
                    Ok(json!({"url": url})),
                    window,
                    cx,
                )
            })
        });
        settle(cx);
    };
    for refused in [
        "",
        "   ",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "ftp://example.com/",
        "x-flottille://open",
        "http://example.com/authorize",
        "http://127.0.0.1@example.com/authorize",
        "http://localhost.example.com/authorize",
        "https:///authorize",
        "https://example.com/a b",
    ] {
        answer(refused, cx);
        assert!(
            opened.lock().unwrap().is_empty(),
            "{refused:?} was opened: {:?}",
            opened.lock().unwrap()
        );
        assert!(
            toasts(&shell, cx)
                .iter()
                .any(|t| t == "almanac was not signed in"),
            "{refused:?} said nothing"
        );
    }
    for accepted in [
        "https://auth.example.com/authorize?state=1",
        "HTTPS://auth.example.com/authorize",
        "http://127.0.0.1:8080/authorize",
        "http://localhost:3000/authorize",
        "http://[::1]:3000/authorize",
    ] {
        answer(accepted, cx);
        until(&shell, cx, "the address is opened", |_| {
            opened.lock().unwrap().last().map(String::as_str) == Some(accepted)
        });
    }
    assert_eq!(opened.lock().unwrap().len(), 5);
}

#[gpui_kit::test]
fn the_connection_form_has_no_show_the_browser_toggle(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    playwright(&user, &["browser_click"], false);
    let (shell, cx) = window(&user, cx);
    open_the_form_of(&shell, cx, "browser");
    settle(cx);
    // Whether the browser is shown is the agent's, a call at a time: the form has no switch for
    // it, no hint and no reason under it.
    for id in [
        "connection-headed",
        "connection-headed-block",
        "connection-headed-label",
        "connection-headed-why",
    ] {
        assert!(!present(cx, id), "{id}");
    }
    // Saving another field leaves the connection with no `headed` of its own.
    let fields = section(&shell, cx).read_with(cx, |s, _| s.form_fields().unwrap());
    type_in(&fields.about, "The browser of the user.", cx);
    click(cx, "save-connection");
    until(&shell, cx, "the form closes", |cx| {
        !visible(cx, "connection-modal")
    });
    assert_eq!(connection(&user, "browser").unwrap()["headed"], Value::Null);
}

// ── A review that needs a sign-in ────────────────────────────────────────────────────────────

/// The review of `notes`, behind its authorization server and not signed in, opened from its row.
fn review_of_unsigned<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    &'a mut VisualTestContext,
    common::Spawned,
    Arc<std::sync::Mutex<Vec<String>>>,
) {
    turn_on(user);
    let (server, url) = protected_server(user);
    user.call(
        "connection.add",
        json!({"name": "notes", "about": "A notes server.", "url": url}),
    )
    .unwrap();
    let (shell, cx) = window(user, cx);
    let opened = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    {
        let opened = opened.clone();
        shell.update(cx, |s, _| {
            s.set_opener(Arc::new(move |path: &Path| {
                opened.lock().unwrap().push(path.display().to_string());
            }))
        });
    }
    open_page(&shell, cx);
    until(&shell, cx, "its row", |cx| visible(cx, "connection-notes"));
    click(cx, "connection-more-notes");
    click(cx, "review-connection-notes");
    until(&shell, cx, "what the review says", |cx| {
        present(cx, "connection-review-sign-in") || present(cx, "connection-review-error")
    });
    settle(cx);
    (shell, cx, server, opened)
}

#[gpui_kit::test]
fn a_review_that_needs_a_sign_in_offers_the_button(cx: &mut TestAppContext) {
    let user = user();
    let (_shell, cx, mut server, _) = review_of_unsigned(&user, cx);
    assert!(
        present(cx, "connection-review-sign-in"),
        "the review offers Sign in"
    );
    assert_eq!(
        label(cx, "connection-review-sign-in").as_deref(),
        Some("Sign in")
    );
    // A state, not an error: the error line is not drawn, and there is nothing to accept yet.
    assert!(!present(cx, "connection-review-error"));
    assert!(present(cx, "connection-review-needs-sign-in"));
    assert!(!present(cx, "accept-connection"));
    let _ = server.kill();
    let _ = server.wait();
}

#[gpui_kit::test]
fn signing_in_from_the_review_reads_the_server_and_shows_its_actions(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx, mut server, opened) = review_of_unsigned(&user, cx);
    click(cx, "connection-review-sign-in");
    until(&shell, cx, "the browser is opened on the sign-in", |_| {
        !opened.lock().unwrap().is_empty()
    });
    let address = opened.lock().unwrap()[0].clone();
    assert!(address.contains("/as/authorize"), "{address}");
    let (status, location) = browse(&address);
    assert_eq!(status, 302);
    let (status, _) = browse(&location.unwrap());
    assert_eq!(status, 200);
    // Nobody presses anything more: the review reads the server again and shows what it announces.
    // The server is given at once once signed in, so its actions are the pinned ones: the review
    // is ready when it can be accepted, whatever group each row is in.
    until(&shell, cx, "the actions of the server", |cx| {
        present(cx, "accept-connection")
    });
    settle(cx);
    assert!(present(cx, "connection-review-server"));
    assert!(!present(cx, "connection-review-sign-in"));
    assert!(!present(cx, "connection-review-needs-sign-in"));
    assert!(present(cx, "accept-connection"));
    let _ = server.kill();
    let _ = server.wait();
}

#[gpui_kit::test]
fn no_window_message_tells_the_user_to_run_connection_login(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx, mut server, _) = review_of_unsigned(&user, cx);
    let section = section(&shell, cx);
    for said in ["signed_out", "sign_in_failed", "tokens_unsaved"] {
        cx.update(|_, cx| {
            section.update(cx, |s, cx| {
                s.sign_in_said(said, "notes", Some("the vault said no".into()), cx)
            })
        });
        settle(cx);
    }
    let toasts: Vec<String> = shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|t| format!("{} {:?}", t.title(), t.second_line()))
            .collect()
    });
    let said = format!("{}\n{}", everything_said(cx), toasts.join("\n"));
    assert!(!said.contains("connection login"), "{said}");
    assert!(!said.contains("flottille connection"), "{said}");
    let _ = server.kill();
    let _ = server.wait();
}

#[gpui_kit::test]
fn a_401_with_a_header_from_the_vault_names_the_entry_not_a_sign_in(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    user.call(
        "vault.set",
        json!({"name": "hippo-token", "secret": SECRET, "description": "Hippo's token"}),
    )
    .unwrap();
    let (mut server, url) = protected_server(&user);
    user.call(
        "connection.add",
        json!({"name": "notes", "about": "A notes server.", "url": url,
            "headers": {"Authorization": {"vault": "hippo-token"}}}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    until(&shell, cx, "its row", |cx| visible(cx, "connection-notes"));
    click(cx, "connection-more-notes");
    click(cx, "review-connection-notes");
    until(&shell, cx, "what the review says", |cx| {
        present(cx, "connection-review-edit-entry") || present(cx, "connection-review-sign-in")
    });
    settle(cx);
    // The server refused what it was given: the entry is named, never its value, and the way out
    // is the entry, not a sign-in.
    assert!(!present(cx, "connection-review-sign-in"));
    assert!(!present(cx, "connection-review-error"));
    assert_eq!(
        label(cx, "connection-review-edit-entry").as_deref(),
        Some("Edit entry")
    );
    let said = label(cx, "connection-review-needs-entry").unwrap_or_default();
    assert!(
        said.contains("Authorization") && said.contains("hippo-token"),
        "{said}"
    );
    let all = everything_said(cx);
    assert!(!all.contains(SECRET), "{all}");
    assert!(!all.contains("connection login"), "{all}");
    assert!(!all.contains("sign in"), "{all}");
    // Edit entry opens the entry's dialog in the vault, its secret to type again.
    click(cx, "connection-review-edit-entry");
    let vault = shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .settings_page()
            .map(|page| page.read(cx).vault().clone())
            .unwrap()
    });
    until(&shell, cx, "the entry's dialog", |cx| {
        vault.read_with(cx, |v, _| v.is_open())
    });
    let _ = server.kill();
    let _ = server.wait();
}

#[gpui_kit::test]
fn edit_entry_from_a_connection_s_review_keeps_the_secret_left_empty(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    user.call(
        "vault.set",
        json!({"name": "hippo-token", "secret": SECRET, "description": "Hippo's token"}),
    )
    .unwrap();
    let (mut server, url) = protected_server(&user);
    user.call(
        "connection.add",
        json!({"name": "notes", "about": "A notes server.", "url": url,
            "headers": {"Authorization": {"vault": "hippo-token"}}}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    until(&shell, cx, "its row", |cx| visible(cx, "connection-notes"));
    click(cx, "connection-more-notes");
    click(cx, "review-connection-notes");
    until(&shell, cx, "what the review says", |cx| {
        present(cx, "connection-review-edit-entry") || present(cx, "connection-review-sign-in")
    });
    settle(cx);
    click(cx, "connection-review-edit-entry");
    let vault = shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .settings_page()
            .map(|page| page.read(cx).vault().clone())
            .unwrap()
    });
    until(&shell, cx, "the entry's dialog", |cx| {
        vault.read_with(cx, |v, _| v.is_open())
    });
    settle(cx);
    assert_eq!(
        label(cx, "vault-modal-title").as_deref(),
        Some("Change hippo-token")
    );
    assert_eq!(
        label(cx, "vault-secret-field-hint").as_deref(),
        Some("Leave empty to keep the current secret")
    );
    // Only the description changes: the secret is not typed again.
    let description = vault.read_with(cx, |v, _| v.description_field().unwrap().clone());
    cx.update(|window, cx| {
        description.update(cx, |f, cx| f.set_value("Hippo's new token", window, cx))
    });
    click(cx, "save-vault-entry");
    assert_eq!(
        vault.read_with(cx, |v, _| v.form_error().map(str::to_owned)),
        None
    );
    until(&shell, cx, "the entry is saved", |cx| {
        let entries = user.call("vault.list", json!({})).unwrap()["entries"].clone();
        entries[0]["description"] == "Hippo's new token" && vault.read_with(cx, |v, _| !v.is_open())
    });
    let _ = server.kill();
    let _ = server.wait();
}

#[gpui_kit::test]
fn a_401_with_query_and_cookie_secrets_offers_to_edit_each_entry(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    for name in ["notes-query", "notes-cookie", "notes-login"] {
        user.call(
            "vault.set",
            json!({"name": name, "secret": SECRET, "description": "Notes' secret",
                "username": "ada@example.com"}),
        )
        .unwrap();
    }
    let (mut server, url) = protected_server(&user);
    // The cookie's entry is used twice (a cookie and a query parameter): offered once.
    user.call(
        "connection.add",
        json!({"name": "notes", "about": "A notes server.", "url": url,
            "secrets": [{"in": "query", "name": "userToken", "entry": "notes-query"},
                {"in": "cookie", "name": "session", "entry": "notes-cookie"},
                {"in": "query", "name": "again", "entry": "notes-cookie"},
                {"in": "basic", "entry": "notes-login"}]}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    until(&shell, cx, "its row", |cx| visible(cx, "connection-notes"));
    click(cx, "connection-more-notes");
    click(cx, "review-connection-notes");
    until(&shell, cx, "what the review says", |cx| {
        present(cx, "connection-review-needs-entry")
            || present(cx, "connection-review-sign-in")
            || present(cx, "connection-review-error")
    });
    settle(cx);
    assert!(present(cx, "connection-review-needs-entry"));
    // Each entry the server refused is offered, not only a header's.
    for entry in ["notes-query", "notes-cookie", "notes-login"] {
        assert_eq!(
            label(cx, &format!("connection-review-edit-{entry}")),
            Some(format!("Edit {entry}")),
            "{}",
            everything_said(cx)
        );
    }
    let all = everything_said(cx);
    assert_eq!(
        all.matches("Edit notes-cookie").count(),
        1,
        "an entry used twice is offered once: {all}"
    );
    assert!(!all.contains(SECRET), "{all}");
    let _ = server.kill();
    let _ = server.wait();
}

/// The secret the faulty URL of `design` holds, which the window never shows nor writes back.
const IN_A_URL: &str = "Zq7Wx3Vp9";

#[gpui_kit::test]
fn editing_a_faulty_url_leaves_its_field_empty_and_says_why(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    let path = user.path("config/flottille/extensions.toml");
    let mut file = std::fs::read_to_string(&path).unwrap_or_default();
    file.push_str(&format!(
        "\n[[connections.server]]\nname = \"design\"\nabout = \"Designs.\"\n\
         url = \"https://design.example.com/mcp?project=p&access_token={IN_A_URL}#k\"\n"
    ));
    std::fs::write(&path, file).unwrap();
    let (shell, cx) = window(&user, cx);
    open_the_form_of(&shell, cx, "design");
    let section = section(&shell, cx);
    let fields = section.read_with(cx, |s, _| s.form_fields().unwrap());
    // The field is left empty, its fault beside it: what was served cleaned is never saved back.
    assert_eq!(fields.url.read_with(cx, |f, _| f.value().to_string()), "");
    let fault = label(cx, "connection-url-field-error").unwrap_or_default();
    assert!(fault.contains("access_token"), "{fault}");
    assert!(!everything_said(cx).contains(IN_A_URL));
    type_in(&fields.about, "The designs.", cx);
    click(cx, "save-connection");
    assert!(visible(cx, "connection-modal"));
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(
        written.contains(&format!("project=p&access_token={IN_A_URL}#k")),
        "{written}"
    );
    // Typed again, the fault folds away, over a panel's time.
    let whole = height(cx, "connection-url-field-error-fold");
    type_in(&fields.url, "https://design.example.com/mcp?project=p", cx);
    a_third_later(cx);
    let folding = height(cx, "connection-url-field-error-fold");
    assert!(
        0. < folding && folding < whole,
        "the fault folds away: {folding} of {whole}"
    );
    settle(cx);
    assert!(!present(cx, "connection-url-field-error"));
    click(cx, "save-connection");
    until(&shell, cx, "the form closes", |cx| {
        !visible(cx, "connection-modal")
    });
    let design = connection(&user, "design").unwrap();
    assert_eq!(design["url"], "https://design.example.com/mcp?project=p");
    assert_eq!(design["about"], "The designs.");
}

// ── The review opens at rest (#954) ──────────────────────────────────────────────────────────

/// What the window drew from the click on Review of `name` until the data was drawn and for two
/// panels after it, one frame (16 ms) at a time.
struct Opening {
    /// Per frame before the data: whether the loading state was drawn.
    loading: Vec<bool>,
    /// Per frame from the one with the data: whether the loading state was still drawn.
    skeleton: Vec<bool>,
    /// Per frame from the one with the data: the height drawn of each of the `watched` ids.
    heights: Vec<Vec<f32>>,
    /// Per frame from the one with the data: the height drawn of each of the `hidden` ids.
    hidden: Vec<Vec<f32>>,
}

/// Frames asked for over a second of the clock once everything settled.
fn frames_asked_at_rest(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    let mut asked = 0;
    for _ in 0..60 {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        asked += cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    asked
}

/// Frames drawn while the held server is asked, before the test lets its listing go.
const LOADING_FRAMES: usize = 10;

/// The heights drawn now of the rows of the form's three lists (the elements that clip them as
/// they unfold), by the keys the form gave them: only those that are drawn.
fn form_rows(cx: &mut VisualTestContext) -> Vec<(String, f32)> {
    let mut rows = Vec::new();
    for kind in ["variable", "secret", "limit"] {
        for key in 1..=16 {
            let id = format!("connection-{kind}-item-{key}");
            if present(cx, &id) {
                rows.push((id.clone(), height(cx, &id)));
            }
        }
    }
    rows
}

#[gpui_kit::test]
fn the_connection_form_opens_in_its_resting_state(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    user.call(
        "vault.set",
        json!({"name": "browser-token", "secret": SECRET, "description": "The browser's token"}),
    )
    .unwrap();
    playwright(&user, &["browser_click"], false);
    let token = json!({"vault": "browser-token"});
    user.call(
        "connection.edit",
        json!({"name": "browser",
            "env": {"BROWSER_TOKEN": token, "BROWSER_KEY": token, "BROWSER_SEAT": token},
            "only": {"url": ["https://shop.example.com"], "app": ["gedit"]}}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    until(&shell, cx, "its row", |cx| {
        visible(cx, "connection-browser")
    });
    click(cx, "connection-more-browser");
    press(cx, "edit-connection-browser");

    // What the window draws from the click on Edit, a frame (16 ms) at a time, until the dialog
    // and its fade are done: every row of the three lists is at its height whenever it is drawn.
    let mut frames = Vec::new();
    for _ in 0..(2 * PANEL.as_millis() as u64 / 16) {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        frames.push(form_rows(cx));
    }
    let rest = frames.last().unwrap().clone();
    assert_eq!(rest.len(), 5, "3 variables, 2 limits: {rest:?}");
    for (id, rest) in &rest {
        assert!(*rest > 0., "{id} is drawn at rest");
    }
    for (at, frame) in frames.iter().enumerate() {
        for (id, seen) in frame {
            let rest = rest.iter().find(|(other, _)| other == id).unwrap().1;
            assert!(
                (seen - rest).abs() < 0.5,
                "{id} is {seen}px high on frame {at} and {rest}px at rest"
            );
        }
    }

    // A row added once the form is open still unfolds.
    press(cx, "connection-new-variable");
    a_third_later(cx);
    let arriving = form_rows(cx)
        .into_iter()
        .filter(|(id, _)| id.starts_with("connection-variable-item-"))
        .filter(|(id, _)| !rest.iter().any(|(old, _)| old == id))
        .collect::<Vec<_>>();
    assert_eq!(arriving.len(), 1, "one new variable row: {arriving:?}");
    let moving = arriving[0].1;
    let whole = rest
        .iter()
        .find(|(id, _)| id.starts_with("connection-variable-item-"))
        .unwrap()
        .1;
    assert!(
        0. < moving && moving < whole,
        "a row added after the form opened unfolds: {moving}px of {whole}px a third in"
    );
}

// ── The secrets of a URL's requests (#1015) ───────────────────────────────────────────────────

/// The vault entries the secrets below name, none of them bound to an address.
fn notes_entries(user: &User) {
    for name in ["notes-plain", "notes-key", "notes-cookie", "notes-query"] {
        user.call("vault.set", json!({"name": name, "secret": SECRET}))
            .unwrap();
    }
    user.call(
        "vault.set",
        json!({"name": "notes-basic", "secret": SECRET, "username": "ana"}),
    )
    .unwrap();
}

/// The connection `remote` of the user with a plain header and one secret of each place.
fn remote_with_every_secret(user: &User) -> Value {
    notes_entries(user);
    user.call(
        "connection.add",
        json!({"name": "remote", "about": "A notes server elsewhere.",
        "url": "https://notes.example.com/mcp",
        "headers": {"X-Plain": {"vault": "notes-plain"}},
        "secrets": [
            {"in": "header", "name": "X-Api-Auth", "prefix": "Bearer ", "entry": "notes-key"},
            {"in": "query", "name": "workspace", "entry": "notes-query"},
            {"in": "cookie", "name": "visit", "entry": "notes-cookie"},
            {"in": "basic", "entry": "notes-basic"},
        ]}),
    )
    .unwrap();
    connection(user, "remote").unwrap()
}

/// Opens the form of `remote` and waits for the `lines` of its secrets.
fn edit_remote(shell: &Entity<Shell>, cx: &mut VisualTestContext, lines: usize) {
    until(shell, cx, "its row", |cx| visible(cx, "connection-remote"));
    click(cx, "connection-more-remote");
    click(cx, "edit-connection-remote");
    until(shell, cx, "its secrets are in the form", |cx| {
        (0..lines).all(|at| visible(cx, &format!("connection-secret-{at}-entry")))
    });
    settle(cx);
}

fn save_and_close(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    click(cx, "save-connection");
    until(shell, cx, "the dialog closes", |cx| {
        !visible(cx, "connection-modal")
    });
}

#[gpui_kit::test]
fn a_connection_s_secrets_are_shown_and_kept_by_an_edit(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    let before = remote_with_every_secret(&user);
    assert_eq!(before["secrets"].as_array().unwrap().len(), 4, "{before}");
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    edit_remote(&shell, cx, 5);

    // The old header line first, as a header with no prefix, then each secret in its order.
    let places: Vec<_> = (0..5)
        .map(|at| label(cx, &format!("connection-secret-{at}-place")).unwrap_or_default())
        .collect();
    assert_eq!(
        places,
        [
            "Header",
            "Header",
            "Query parameter",
            "Cookie",
            "Basic authentication"
        ]
    );
    let entries: Vec<_> = (0..5)
        .map(|at| label(cx, &format!("connection-secret-{at}-entry")).unwrap_or_default())
        .collect();
    assert_eq!(
        entries,
        [
            "notes-plain",
            "notes-key",
            "notes-query",
            "notes-cookie",
            "notes-basic"
        ]
    );
    let section = section(&shell, cx);
    let (name, prefix) = section.read_with(cx, |s, _| s.secret_fields(1).unwrap());
    assert_eq!(
        name.read_with(cx, |f, _| f.value().to_string()),
        "X-Api-Auth"
    );
    assert_eq!(
        prefix.read_with(cx, |f, _| f.value().to_string()),
        "Bearer "
    );
    assert!(!everything_said(cx).contains(SECRET));

    // A save that changes nothing leaves the declaration, and so its digest, as it was.
    save_and_close(&shell, cx);
    assert_eq!(connection(&user, "remote").unwrap(), before);
}

#[gpui_kit::test]
fn old_header_lines_are_written_back_as_they_were(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    user.call("vault.set", json!({"name": "notes-key", "secret": SECRET}))
        .unwrap();
    user.call(
        "connection.add",
        json!({"name": "remote", "about": "A notes server elsewhere.",
            "url": "https://notes.example.com/mcp",
            "headers": {"X-Notes-Key": {"vault": "notes-key"}}}),
    )
    .unwrap();
    let before = connection(&user, "remote").unwrap();
    assert!(before.get("secrets").is_none(), "{before}");
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    edit_remote(&shell, cx, 1);
    assert_eq!(
        label(cx, "connection-secret-0-place").as_deref(),
        Some("Header")
    );
    save_and_close(&shell, cx);
    let after = connection(&user, "remote").unwrap();
    // Still `headers`, and no `secrets` of its own: what a pin's digest is made of.
    assert_eq!(
        after["headers"],
        json!({"X-Notes-Key": {"vault": "notes-key"}})
    );
    assert!(after.get("secrets").is_none(), "{after}");
    assert_eq!(after, before);
}

#[gpui_kit::test]
fn a_secret_can_be_added_and_removed_in_the_form(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    remote_with_every_secret(&user);
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    edit_remote(&shell, cx, 5);
    let section = section(&shell, cx);

    // A new line unfolds, with every control labelled.
    press(cx, "connection-new-secret");
    a_third_later(cx);
    let arriving: Vec<_> = form_rows(cx)
        .into_iter()
        .filter(|(id, _)| id.starts_with("connection-secret-item-"))
        .collect();
    assert_eq!(arriving.len(), 6, "{arriving:?}");
    let (whole, moving) = (arriving[0].1, arriving[5].1);
    assert!(
        0. < moving && moving < whole,
        "a line added unfolds: {moving}px of {whole}px a third in"
    );
    settle(cx);
    for (control, field, said) in [
        ("place", "place-field", "Place"),
        ("name", "name-field", "Name"),
        ("prefix", "prefix-field", "Prefix"),
        ("entry", "entry-field", "Vault entry"),
    ] {
        let id = format!("connection-secret-5-{control}");
        assert!(visible(cx, &id), "{id} is drawn");
        assert_eq!(
            label(cx, &format!("connection-secret-5-{field}-label")).as_deref(),
            Some(said),
            "{id}"
        );
    }
    click(cx, "connection-secret-5-place");
    click(cx, "connection-secret-5-place-query");
    let (name, _) = section.read_with(cx, |s, _| s.secret_fields(5).unwrap());
    type_in(&name, "team", cx);
    click(cx, "connection-secret-5-entry");
    click(cx, "connection-secret-5-entry-notes-key");

    // A line removed folds away, and is not written.
    click(cx, "connection-secret-1-remove");
    until(&shell, cx, "the line is gone", |cx| {
        !present(cx, "connection-secret-5-name")
    });
    save_and_close(&shell, cx);
    let after = connection(&user, "remote").unwrap();
    assert_eq!(
        after["secrets"],
        json!([
            {"in": "query", "name": "workspace", "entry": "notes-query"},
            {"in": "cookie", "name": "visit", "entry": "notes-cookie"},
            {"in": "basic", "entry": "notes-basic"},
            {"in": "query", "name": "team", "entry": "notes-key"},
        ]),
        "{after}"
    );
    assert_eq!(
        after["headers"],
        json!({"X-Plain": {"vault": "notes-plain"}})
    );
}

#[gpui_kit::test]
fn a_secret_s_name_and_prefix_fold_away_where_they_do_not_apply(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    remote_with_every_secret(&user);
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    edit_remote(&shell, cx, 5);
    let section = section(&shell, cx);
    // A basic line has no name; only a header has a prefix.
    assert!(!visible(cx, "connection-secret-4-name"));
    assert!(!visible(cx, "connection-secret-2-prefix"));
    assert!(visible(cx, "connection-secret-1-prefix"));

    // The bearer header moved to a query parameter: its prefix folds away, and is not kept.
    let whole = height(cx, "connection-secret-1-prefix-block");
    click(cx, "connection-secret-1-place");
    press(cx, "connection-secret-1-place-query");
    a_third_later(cx);
    let folding = height(cx, "connection-secret-1-prefix-block");
    assert!(
        0. < folding && folding < whole,
        "the prefix folds away: {folding}px of {whole}px a third in"
    );
    settle(cx);
    assert!(!visible(cx, "connection-secret-1-prefix"));
    assert!(visible(cx, "connection-secret-1-name"));
    let (_, prefix) = section.read_with(cx, |s, _| s.secret_fields(1).unwrap());
    assert_eq!(prefix.read_with(cx, |f, _| f.value().to_string()), "");

    // A cookie made basic: its name folds away and is not kept; the basic line made a cookie
    // unfolds a name to type.
    click(cx, "connection-secret-3-place");
    click(cx, "connection-secret-3-place-basic");
    assert!(!visible(cx, "connection-secret-3-name"));
    let (name, _) = section.read_with(cx, |s, _| s.secret_fields(3).unwrap());
    assert_eq!(name.read_with(cx, |f, _| f.value().to_string()), "");
    click(cx, "connection-secret-4-place");
    click(cx, "connection-secret-4-place-cookie");
    assert!(visible(cx, "connection-secret-4-name"));
    assert!(!visible(cx, "connection-secret-4-prefix"));
    let (name, _) = section.read_with(cx, |s, _| s.secret_fields(4).unwrap());
    type_in(&name, "session", cx);

    save_and_close(&shell, cx);
    let after = connection(&user, "remote").unwrap();
    assert_eq!(
        after["secrets"],
        json!([
            {"in": "query", "name": "X-Api-Auth", "entry": "notes-key"},
            {"in": "query", "name": "workspace", "entry": "notes-query"},
            {"in": "basic", "entry": "notes-cookie"},
            {"in": "cookie", "name": "session", "entry": "notes-basic"},
        ]),
        "{after}"
    );
}

// ── A dialog opens over the page it is asked from (#1018) ─────────────────────────────────────

fn stack(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<&'static str> {
    shell.read_with(cx, |s, cx| s.modal_stack(cx))
}

#[gpui_kit::test]
fn the_vault_page_and_the_connections_page_open_their_forms_through_the_host(
    cx: &mut TestAppContext,
) {
    let user = user();
    turn_on(&user);
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    assert!(stack(&shell, cx).is_empty(), "nothing is open yet");

    // Connections' own "New server": the host holds its form.
    click(cx, "new-connection");
    until(&shell, cx, "the form opens", |cx| {
        visible(cx, "connection-modal")
    });
    assert_eq!(stack(&shell, cx), ["connection-modal"]);
    click(cx, "connection-modal-cancel");
    until(&shell, cx, "the form closes", |cx| {
        !visible(cx, "connection-modal")
    });
    assert!(stack(&shell, cx).is_empty(), "closed, it leaves the host");

    // The vault page's "New entry", then a row's Edit: the host holds the entry's dialog.
    user.call(
        "vault.set",
        json!({"name": "jira", "secret": "pa55-for-the-test"}),
    )
    .unwrap();
    click(cx, "settings-tabs-vault");
    until(&shell, cx, "the vault page is shown", |cx| {
        present(cx, "add-vault-entry")
    });
    click(cx, "add-vault-entry");
    until(&shell, cx, "the dialog opens", |cx| {
        visible(cx, "vault-modal")
    });
    assert_eq!(stack(&shell, cx), ["vault-modal"]);
    click(cx, "vault-modal-cancel");
    until(&shell, cx, "the dialog closes", |cx| {
        !visible(cx, "vault-modal")
    });
    assert!(stack(&shell, cx).is_empty());
    until(&shell, cx, "the entry is listed", |cx| {
        present(cx, "vault-jira")
    });
    click(cx, "vault-jira");
    until(&shell, cx, "its dialog opens", |cx| {
        visible(cx, "vault-modal")
    });
    assert_eq!(stack(&shell, cx), ["vault-modal"]);
}

#[gpui_kit::test]
fn a_connection_s_client_id_is_set_in_its_dialog(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    click(cx, "new-connection");
    // Only a URL signs in with OAuth: a program's dialog has no such field.
    assert!(!visible(cx, "connection-client-id"));
    click(cx, "connection-reach-url");
    until(&shell, cx, "the client id's field unfolds", |cx| {
        visible(cx, "connection-client-id")
    });
    assert_eq!(
        label(cx, "connection-client-id-field-label").as_deref(),
        Some("OAuth client id")
    );
    let section = section(&shell, cx);
    let fields = section.read_with(cx, |s, _| s.form_fields().unwrap());
    type_in(&fields.name, "remote", cx);
    type_in(&fields.about, "A notes server elsewhere.", cx);
    type_in(&fields.url, "https://notes.example.com/mcp", cx);
    type_in(&fields.client_id, "client-123", cx);
    click(cx, "save-connection");
    until(&shell, cx, "the dialog closes", |cx| {
        !visible(cx, "connection-modal")
    });
    // The daemon holds what the command line's `--client-id` writes.
    assert_eq!(
        connection(&user, "remote").unwrap()["client_id"],
        "client-123"
    );

    // Edited: the field holds what is saved, so that saving another field keeps it...
    until(&shell, cx, "its row", |cx| visible(cx, "connection-remote"));
    click(cx, "connection-more-remote");
    click(cx, "edit-connection-remote");
    until(&shell, cx, "the form opens on it", |cx| {
        visible(cx, "connection-modal")
    });
    settle(cx);
    let fields = section.read_with(cx, |s, _| s.form_fields().unwrap());
    type_in(&fields.about, "A notes server, said again.", cx);
    click(cx, "save-connection");
    until(&shell, cx, "the dialog closes again", |cx| {
        !visible(cx, "connection-modal")
    });
    let kept = connection(&user, "remote").unwrap();
    assert_eq!(kept["about"], "A notes server, said again.");
    assert_eq!(kept["client_id"], "client-123");
    // ... and emptying it takes it away.
    until(&shell, cx, "its row", |cx| visible(cx, "connection-remote"));
    click(cx, "connection-more-remote");
    click(cx, "edit-connection-remote");
    until(&shell, cx, "the form opens on it", |cx| {
        visible(cx, "connection-modal")
    });
    settle(cx);
    let fields = section.read_with(cx, |s, _| s.form_fields().unwrap());
    type_in(&fields.client_id, "", cx);
    click(cx, "save-connection");
    until(&shell, cx, "the dialog closes a last time", |cx| {
        !visible(cx, "connection-modal")
    });
    assert_eq!(
        connection(&user, "remote").unwrap()["client_id"],
        Value::Null
    );
}

#[gpui_kit::test]
fn a_connection_s_browser_idle_time_is_set_in_its_dialog(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    write_script(
        &user,
        "browser",
        &json!({"server": {"name": "Playwright", "version": "1.66.0-alpha-2026-11-18"},
            "tools": [{"name": "browser_navigate",
                "description": "browser_navigate of the browser.",
                "inputSchema": {"type": "object", "properties": {"url": {"type": "string"}}}}]}),
    );
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    click(cx, "new-connection");
    until(&shell, cx, "the form opens", |cx| {
        visible(cx, "connection-modal")
    });
    let section = section(&shell, cx);
    let fields = section.read_with(cx, |s, _| s.form_fields().unwrap());
    // Only a browser idles: another program's dialog has no such field.
    assert!(!visible(cx, "connection-idle-minutes"));
    type_in(&fields.command, "almanac mcp", cx);
    settle(cx);
    assert!(!visible(cx, "connection-idle-minutes"));
    type_in(&fields.command, "playwright-mcp", cx);
    until(&shell, cx, "the idle time's field unfolds", |cx| {
        visible(cx, "connection-idle-minutes")
    });
    assert_eq!(
        label(cx, "connection-idle-minutes-field-label").as_deref(),
        Some("Browser idle time, in minutes")
    );
    // A URL has no browser of its own.
    click(cx, "connection-reach-url");
    until(&shell, cx, "the idle time's field folds away", |cx| {
        !visible(cx, "connection-idle-minutes")
    });
    click(cx, "connection-reach-command");
    until(&shell, cx, "the idle time's field unfolds again", |cx| {
        visible(cx, "connection-idle-minutes")
    });
    type_in(&fields.name, "browser", cx);
    type_in(&fields.about, "The browser of the user.", cx);
    // Out of its range, it is refused before anything is sent.
    type_in(&fields.idle_minutes, "0", cx);
    click(cx, "save-connection");
    until(&shell, cx, "the refusal is said", |cx| {
        visible(cx, "connection-error")
    });
    assert_eq!(
        section.read_with(cx, |s, _| s.form_error()).as_deref(),
        Some("The browser idle time is a number of minutes, 1 to 120.")
    );
    assert!(connection(&user, "browser").is_none());
    type_in(&fields.idle_minutes, "25", cx);
    click(cx, "save-connection");
    until(&shell, cx, "the dialog closes", |cx| {
        !visible(cx, "connection-modal")
    });
    // The daemon holds what the command line's `--idle-minutes` writes.
    assert_eq!(connection(&user, "browser").unwrap()["idle_minutes"], 25);

    // Edited: the field holds what is saved, and emptying it gives the default back.
    until(&shell, cx, "its row", |cx| {
        visible(cx, "connection-browser")
    });
    click(cx, "connection-more-browser");
    click(cx, "edit-connection-browser");
    until(&shell, cx, "the form opens on it", |cx| {
        visible(cx, "connection-modal")
    });
    settle(cx);
    assert!(visible(cx, "connection-idle-minutes"));
    let fields = section.read_with(cx, |s, _| s.form_fields().unwrap());
    assert_eq!(
        fields
            .idle_minutes
            .read_with(cx, |f, _| f.value().to_string()),
        "25"
    );
    type_in(&fields.idle_minutes, "", cx);
    click(cx, "save-connection");
    until(&shell, cx, "the dialog closes again", |cx| {
        !visible(cx, "connection-modal")
    });
    assert_eq!(
        connection(&user, "browser").unwrap()["idle_minutes"],
        Value::Null
    );
}

#[gpui_kit::test]
fn an_agent_browser_connection_s_idle_time_is_set_in_its_dialog(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    click(cx, "new-connection");
    until(&shell, cx, "the form opens", |cx| {
        visible(cx, "connection-modal")
    });
    let section = section(&shell, cx);
    let fields = section.read_with(cx, |s, _| s.form_fields().unwrap());
    assert!(!visible(cx, "connection-idle-minutes"));
    // agent-browser's browser idles too (#1865), whether run as its program or its package.
    type_in(&fields.command, "npx agent-browser@0.43.0 mcp", cx);
    until(&shell, cx, "the idle time's field unfolds", |cx| {
        visible(cx, "connection-idle-minutes")
    });
    type_in(&fields.command, "agent-browser mcp", cx);
    settle(cx);
    assert!(visible(cx, "connection-idle-minutes"));
    assert_eq!(
        label(cx, "connection-idle-minutes-field-label").as_deref(),
        Some("Browser idle time, in minutes")
    );
    type_in(&fields.name, "browser", cx);
    type_in(&fields.about, "The browser of the user.", cx);
    type_in(&fields.idle_minutes, "15", cx);
    click(cx, "save-connection");
    until(&shell, cx, "the dialog closes", |cx| {
        !visible(cx, "connection-modal")
    });
    assert_eq!(connection(&user, "browser").unwrap()["idle_minutes"], 15);
}

/// What `update.show` says of the holds on this machine's update.
fn update_holds(user: &User) -> u64 {
    user.call("update.show", json!({})).unwrap()["holds"]
        .as_u64()
        .unwrap()
}

#[gpui_kit::test]
fn a_dialog_being_filled_holds_the_update_back(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    assert_eq!(update_holds(&user), 0, "nothing is being filled");

    click(cx, "new-connection");
    until(&shell, cx, "the form opens", |cx| {
        visible(cx, "connection-modal")
    });

    // An update installed once idle would lose what the user is typing: the window holds it.
    until(&shell, cx, "the hold", |_| update_holds(&user) == 1);
    click(cx, "connection-modal-cancel");
    until(&shell, cx, "the form closes", |cx| {
        !visible(cx, "connection-modal")
    });
    until(&shell, cx, "the hold let go", |_| update_holds(&user) == 0);
}

#[gpui_kit::test]
fn a_browser_far_from_playwrights_version_says_so_under_its_row(cx: &mut TestAppContext) {
    // Its browser starts only with a user namespace, or Landlock ruling connecting (#1763).
    if !common::user_namespaces() && common::landlock_abi() < 9 {
        eprintln!("skipped: this machine refuses user namespaces, and the browser with them");
        return;
    }
    // The system's root is a folder of the test's, owned by its user as root: the fake installed
    // there as a system Chromium, and Playwright MCP built for a Chromium far from it.
    let user = user();
    let root = user.path("system");
    let browser = root.join("usr/lib/chromium/chromium");
    std::fs::create_dir_all(browser.parent().unwrap()).unwrap();
    std::fs::copy(fake_mcp(), &browser).unwrap();
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&browser, std::fs::Permissions::from_mode(0o555)).unwrap();
    }
    let user = user.with_env("FLOTTILLE_TEST_SYSTEM_ROOT", root.to_str().unwrap());
    let modules = user.path("npx/lib/node_modules");
    let entry = modules.join("@playwright/mcp/cli.js");
    std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
    std::fs::write(&entry, "").unwrap();
    std::fs::create_dir_all(modules.join("playwright-core")).unwrap();
    std::fs::write(
        modules.join("playwright-core/browsers.json"),
        json!({"browsers": [{"name": "chromium", "browserVersion": "147.0.7600.0"}]}).to_string(),
    )
    .unwrap();
    let script = json!({"server": {"name": "Playwright", "version": "1.66.0-alpha-2026-11-18"},
        "tools": [{"name": "browser_navigate", "description": "browser_navigate of the browser.",
            "inputSchema": {"type": "object", "properties": {"url": {"type": "string"}}}}],
        "entry": entry});
    turn_on(&user);
    write_script(&user, "browser", &script);
    // Added on, it starts at once; given no system browser, its start finds none to say.
    user.call(
        "connection.add",
        json!({"name": "browser", "about": "The browser of the user.",
            "command": ["playwright-mcp"]}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    until(&shell, cx, "the server is listed", |cx| {
        present(cx, "connection-browser")
    });
    settle(cx);
    let said = "connection-browser-version-browser";
    assert!(!present(cx, said));

    // Given the system's Chromium, then reviewed: its review starts it, and the line comes under
    // the row, unfolding.
    user.call(
        "connection.edit",
        json!({"name": "browser",
            "command": ["playwright-mcp", "--executable-path", browser]}),
    )
    .unwrap();
    user.call("connection.review", json!({"name": "browser"}))
        .unwrap();
    let block = "connection-browser-version-block-browser";
    let mut heights = Vec::new();
    let mut after = 0;
    let deadline = Instant::now() + Duration::from_secs(30);
    while after < 40 {
        assert!(Instant::now() < deadline, "it never came: {heights:?}");
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        heights.push(height(cx, block));
        match present(cx, said) {
            true => after += 1,
            false => std::thread::sleep(Duration::from_millis(25)),
        }
    }
    let whole = height(cx, block);
    assert!(whole > 0.5, "{whole}");
    assert!(
        heights.iter().any(|h| *h > 0.5 && *h < whole - 0.5),
        "it came at once: {heights:?}"
    );
    let line = label(cx, said).unwrap();
    assert!(line.starts_with("The agent's browser"), "{line}");
    for words in ["140.0.7339.185", "147.0.7600.0", "may misbehave"] {
        assert!(line.contains(words), "{words}: {line}");
    }
}

#[gpui_kit::test]
fn a_server_opened_again_before_its_answer_shows_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    turn_on(&user);
    // Off, so that nothing reaches its address from here.
    user.call(
        "connection.add",
        json!({"name": "notes", "about": "The user's notes.", "enabled": false,
            "url": "https://notes.example.com/mcp"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    open_page(&shell, cx);
    let section = section(&shell, cx);
    until(&shell, cx, "the server is listed", |cx| {
        visible(cx, "connection-notes")
    });
    section.update_in(cx, |s, window, cx| s.edit("notes", window, cx));
    let about = section.read_with(cx, |s, _| s.form_fields().unwrap().about);
    type_in(&about, "What the user wrote down.", cx);
    // The window reads an answer only as it is polled.
    section.update_in(cx, |s, window, cx| {
        s.save(cx);
        s.close(cx);
        s.edit("notes", window, cx);
    });
    until(&shell, cx, "the server is opened again", |cx| {
        section.read_with(cx, |s, _| s.form_is_open())
    });
    let shown = about.read_with(cx, |f, _| f.value().to_string());
    assert_eq!(shown, "What the user wrote down.");
}

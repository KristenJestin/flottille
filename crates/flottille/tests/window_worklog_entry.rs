//! The tracker's key (#638, #1808, `docs/vault.md`, "Feature keys"): the Tracker dialog of the
//! project's Settings has Account and a masked Key with its state, and "Lend it to agents too",
//! which makes a vault entry of it; Settings, Vault shows the key read-only in its folded "Feature
//! keys"; the upgrade says once what it moved; a `log_time` refused for want of the key says so
//! in the conversation, with a button to the Tracker. On
//! GPUI's test platform in front of a real daemon, with the fake ACP agent, the in-memory keyring,
//! throwaway repositories and temporary XDG folders. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_core::store::{Store, now_ms};
use flottille_window::Shell;
use flottille_window::conversation::{Block, TIME_LOGGING_KIND};
use flottille_window::link::Connect;
use flottille_window::project_settings::{Dialog, LEND_NOTE, ProjectSettingsPage, Reveal};
use flottille_window::session::SessionPage;
use flottille_window::shell::Selection;
use flottille_window::tree::session_id;
use flottille_window::vault::VaultSection;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

const SECRET: &str = "w0rklog-t0ken-never-shown";
const ACCOUNT: &str = "dev@example.test";

fn user() -> User {
    let user = User::with_fake_agent().with_fake_acli();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// A throwaway repository, added as the project `name`.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.git(
        &folder,
        &[
            "remote",
            "add",
            "origin",
            &format!("git@github.com:acme/{name}.git"),
        ],
    );
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

/// The project `app`, its tracker Jira.
fn jira(user: &User) {
    project(user, "app");
    let tracker = json!({"kind": "jira", "site": "example.atlassian.net", "projects": ["ABC"]});
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}],
            "tracker": tracker}),
    )
    .unwrap();
}

/// The tracker's key of `app`, set as its dialog sets it.
fn key(user: &User) {
    user.call(
        "key.set",
        json!({"feature": "tracker:app", "account": ACCOUNT, "secret": SECRET}),
    )
    .unwrap();
}

fn keys(user: &User) -> serde_json::Value {
    user.call("key.list", json!({})).unwrap()["keys"].clone()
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
    let connect: Connect = Arc::new(user.connector());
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

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..90 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn has(id: impl Into<gpui_kit::ElementId>, cx: &mut VisualTestContext) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some_and(|found| found.visible()))
}

fn label(id: impl Into<gpui_kit::ElementId>, cx: &mut VisualTestContext) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// `app`'s Settings, Tracker, its dialog open.
fn tracker_dialog(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Entity<ProjectSettingsPage> {
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    let page = |cx: &mut VisualTestContext| -> Option<Entity<ProjectSettingsPage>> {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
    };
    until(shell, cx, "the settings are read", |cx| {
        page(cx).is_some_and(|page| page.read_with(cx, |page, cx| page.has_read(cx)))
    });
    let page = page(cx).unwrap();
    page.update(cx, |page, cx| page.reveal(Reveal::Tracker, cx));
    settle(cx);
    cx.update(|window, cx| window.click("tracker-row", cx));
    until(shell, cx, "the key's field is drawn", |cx| {
        has("tracker-key-field-label", cx)
    });
    settle(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.dialog().cloned()),
        Some(Dialog::Tracker)
    );
    page
}

fn type_in(
    field: Entity<gpui_kit::base::input::InputState>,
    text: &str,
    cx: &mut VisualTestContext,
) {
    let text = text.to_owned();
    cx.update(|window, cx| field.update(cx, |f, cx| f.set_value(text, window, cx)));
}

/// The height of `id` some way into its motion, then at rest.
fn partway_then_whole(id: &str, cx: &mut VisualTestContext) -> (f32, f32) {
    let height = |cx: &mut VisualTestContext| {
        let id = id.to_owned();
        cx.update(|window, _| f32::from(window.find(id).bounds().size.height))
    };
    cx.executor().advance_clock(Duration::from_millis(48));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let partway = height(cx);
    settle(cx);
    (partway, height(cx))
}

#[gpui_kit::test]
fn the_tracker_s_token_is_set_in_the_tracker_s_settings(cx: &mut TestAppContext) {
    let user = user();
    jira(&user);
    let (shell, cx) = window(&user, cx);
    let page = tracker_dialog(&shell, cx);

    // Visible labels; the key's state said under them: none yet.
    assert_eq!(
        label("tracker-account-field-label", cx).as_deref(),
        Some("Account")
    );
    assert_eq!(label("tracker-key-field-label", cx).as_deref(), Some("Key"));
    assert!(
        has("tracker-key-missing", cx),
        "the state says it is missing"
    );
    let field = page
        .read_with(cx, |page, _| page.key_input().cloned())
        .unwrap();
    assert!(
        field.read_with(cx, |f, _| f.presentation().is_masked()),
        "the key's field is masked"
    );
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves at rest"
    );

    let account = page
        .read_with(cx, |page, _| page.account_field().cloned())
        .unwrap();
    type_in(account, ACCOUNT, cx);
    type_in(field.clone(), SECRET, cx);
    cx.update(|window, cx| window.click("save-settings-modal", cx));
    until(&shell, cx, "the key is set", |_| {
        keys(&user)[0]["state"] == "set"
    });
    assert_eq!(keys(&user)[0]["account"], ACCOUNT);
    // Sent, the key is in the field no more; the vault holds no entry for it.
    assert_eq!(field.read_with(cx, |f, _| f.value().to_string()), "");
    assert_eq!(
        user.call("vault.list", json!({})).unwrap()["entries"],
        json!([])
    );
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(!file.contains(SECRET), "{file}");

    // Opened again, it says the key is set, and the state moved there.
    until(&shell, cx, "the dialog closed", |cx| {
        page.read_with(cx, |page, cx| page.has_read(cx) && page.dialog().is_none())
    });
    until(&shell, cx, "the key is listed", |cx| {
        page.read_with(cx, |page, _| page.tracker_key_state() == "set")
    });
    settle(cx);
    cx.update(|window, cx| window.click("tracker-row", cx));
    until(&shell, cx, "the dialog is open", |cx| {
        has("tracker-key-field-label", cx)
    });
    settle(cx);
    assert!(has("tracker-key-set", cx), "the state says it is set");
    assert!(!has("tracker-key-missing", cx));
    assert_eq!(
        label("tracker-key-field-hint", cx).as_deref(),
        Some("Leave empty to keep the current key. Kept by your keyring, never shown again.")
    );
}

/// The connection `name` declared on the fake MCP server, never reviewed: a use to lend to.
fn connection(user: &User, name: &str) {
    let fake =
        std::path::Path::new(env!("CARGO_BIN_EXE_flottille")).with_file_name("flottille-fake-mcp");
    assert!(fake.exists(), "`cargo build -p flottille-fake-mcp` first");
    let script = user.path(&format!("{name}-script.json"));
    std::fs::write(
        &script,
        json!({"server": {"name": name, "version": "1.0.0"}, "tools": []}).to_string(),
    )
    .unwrap();
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    user.call(
        "connection.add",
        json!({"name": name, "about": format!("The {name} of the tests."),
            "command": [fake, "--script", script]}),
    )
    .unwrap();
}

#[gpui_kit::test]
fn lend_it_to_agents_too_makes_a_vault_entry_with_the_use_picked(cx: &mut TestAppContext) {
    let user = user();
    jira(&user);
    key(&user);
    connection(&user, "jira_api");
    let (shell, cx) = window(&user, cx);
    let page = tracker_dialog(&shell, cx);
    until(&shell, cx, "the key's state is read", |cx| {
        has("tracker-key-set", cx)
    });

    assert_eq!(
        label("tracker-lend", cx).as_deref(),
        Some("Lend it to agents too")
    );
    assert!(!has("tracker-lend-name-field", cx), "folded at first");
    cx.update(|window, cx| window.click("tracker-lend", cx));
    let (partway, whole) = partway_then_whole("tracker-lend-block", cx);
    assert!(partway < whole, "it unfolds: {partway} then {whole}");
    assert_eq!(label("tracker-lend-note", cx).as_deref(), Some(LEND_NOTE));
    until(&shell, cx, "the connection is offered", |cx| {
        has("tracker-lend-use", cx)
    });
    let name = page
        .read_with(cx, |page, _| page.lend_name_field().cloned())
        .unwrap();
    type_in(name, "jira-api", cx);
    cx.update(|window, cx| window.click("save-settings-modal", cx));
    until(&shell, cx, "the entry is made", |_| {
        !user.call("vault.list", json!({})).unwrap()["entries"]
            .as_array()
            .unwrap()
            .is_empty()
    });
    let entry = user.call("vault.list", json!({})).unwrap()["entries"][0].clone();
    assert_eq!(entry["name"], "jira-api");
    assert_eq!(entry["uses"], json!(["connection:jira_api"]), "{entry}");
    assert_eq!(entry["username"], ACCOUNT);
    assert_eq!(
        keys(&user)[0]["state"],
        "set",
        "the key stays the tracker's"
    );
}

#[gpui_kit::test]
fn the_tracker_s_dialog_says_a_key_jira_refused(cx: &mut TestAppContext) {
    let user = user();
    jira(&user);
    key(&user);
    // Jira answered 401 to it the last time it was used.
    user.run(&["daemon", "stop"]);
    let mut kept = Store::open(&user.path("state/flottille/flottille.db")).unwrap();
    let mut refused = kept.feature_keys().unwrap().remove(0);
    refused.refused = true;
    kept.put_feature_key(&refused).unwrap();
    drop(kept);
    assert_eq!(keys(&user)[0]["state"], "refused");

    let (shell, cx) = window(&user, cx);
    tracker_dialog(&shell, cx);
    until(&shell, cx, "the key's state is read", |cx| {
        has("tracker-key-refused", cx)
    });
    assert_eq!(
        label("tracker-key-refused", cx).as_deref(),
        Some("Key: Refused by Jira")
    );
    assert!(!has("tracker-key-set", cx));
}

/// Opens Settings on its Vault tab, once the daemon listed the entries and the keys.
fn open_vault(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<VaultSection> {
    cx.update(|window, cx| window.click("settings", cx));
    until(shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click("settings-tabs-vault", cx));
    let section = shell
        .read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .settings_page()
                .map(|page| page.read(cx).vault().clone())
        })
        .unwrap();
    until(shell, cx, "the entries and keys are read", |cx| {
        section.read_with(cx, |s, _| s.entries().is_some() && s.keys().is_some())
    });
    settle(cx);
    section
}

#[gpui_kit::test]
fn the_vault_s_list_holds_no_feature_key_its_section_lists_it_read_only_with_its_link(
    cx: &mut TestAppContext,
) {
    let user = user();
    jira(&user);
    key(&user);
    let (shell, cx) = window(&user, cx);
    let section = open_vault(&shell, cx);

    // No entry in the vault's list; the key is in "Feature keys", folded.
    assert!(!has("vault-item-tracker:app", cx));
    assert!(has("vault-keys", cx), "the section is there");
    assert_eq!(label("vault-keys", cx).as_deref(), Some("Feature keys"));
    assert_eq!(label("vault-keys-summary", cx).as_deref(), Some("1 key"));
    assert!(!section.read_with(cx, |s, _| s.keys_open()));
    assert!(!has("vault-key-tracker:app", cx), "folded");

    // Unfolded, its chevron turns and its row comes, with the feature, the state and the account.
    cx.update(|window, cx| window.click("vault-keys", cx));
    cx.executor().advance_clock(Duration::from_millis(48));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert!(
        cx.update(|window, cx| window.simulate_next_frame(cx)) > 0,
        "it unfolds without moving"
    );
    settle(cx);
    assert!(section.read_with(cx, |s, _| s.keys_open()));
    assert_eq!(
        label("vault-key-tracker:app", cx).as_deref(),
        Some("The tracker of the project app")
    );
    assert_eq!(
        label("vault-key-tracker:app-line", cx).as_deref(),
        Some(format!("Set · {ACCOUNT}").as_str())
    );
    // Nothing there shows, edits or removes it: one link, to its setting.
    assert!(!has("vault-key-tracker:app-actions", cx));
    for id in [
        "vault-keys-sentence",
        "vault-key-tracker:app",
        "vault-key-tracker:app-line",
    ] {
        assert!(
            label(id, cx).is_some_and(|said| !said.contains(SECRET)),
            "{id}"
        );
    }
    cx.update(|window, cx| window.click("vault-key-open-tracker:app", cx));
    // The project's settings are drawn once the daemon answered for them: under load, later.
    until(&shell, cx, "the project's settings are open", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().is_some()
        })
    });
    settle(cx);
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::ProjectSettings("app".into()))
    );
    let settings = shell
        .read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
        .unwrap();
    assert_eq!(
        settings.read_with(cx, |page, _| page.revealed().cloned()),
        Some(Reveal::Tracker)
    );
}

#[gpui_kit::test]
fn the_tracker_s_link_followed_before_the_project_is_read_reveals_its_section_once_it_is(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the window has read the daemon", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).project_page().is_none())
    });
    // The window has not read the project yet when its tracker's link is followed: the vault's
    // "Open its setting", a click answered before the daemon's last read reached the window.
    shell.update_in(cx, |s, window, cx| {
        s.open_project_settings_at("app", Reveal::Tracker, window, cx)
    });
    jira(&user);
    until(&shell, cx, "the project's settings are open", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().is_some()
        })
    });
    settle(cx);
    let settings = shell
        .read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
        .unwrap();
    assert_eq!(
        settings.read_with(cx, |page, _| page.revealed().cloned()),
        Some(Reveal::Tracker)
    );
}

#[gpui_kit::test]
fn a_link_left_for_another_page_before_the_project_is_read_reveals_nothing_later(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the window has read the daemon", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).project_page().is_none())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open_project_settings_at("app", Reveal::Tracker, window, cx);
        // The user went elsewhere before the project was read.
        s.open(Selection::Settings, window, cx);
    });
    jira(&user);
    // Its settings opened later, from anywhere, start at their top.
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    until(&shell, cx, "the project's settings are open", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().is_some()
        })
    });
    let settings = shell
        .read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
        .unwrap();
    assert_eq!(
        settings.read_with(cx, |page, _| page.revealed().cloned()),
        None
    );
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

#[gpui_kit::test]
fn the_upgrade_is_said_once_in_the_window(cx: &mut TestAppContext) {
    let user = user();
    jira(&user);
    // The vault as a version before #1808 left it: an entry of the worklog's alone.
    user.run(&["daemon", "stop"]);
    let mut kept = Store::open(&user.path("state/flottille/flottille.db")).unwrap();
    kept.put_vault_entry(&flottille_core::vault::Entry {
        name: "jira-time".into(),
        description: None,
        urls: Vec::new(),
        username: Some(ACCOUNT.into()),
        project: Some("app".into()),
        updated_at: now_ms(),
        bound: vec!["worklog:app".into()],
        shared_from: None,
        group: None,
    })
    .unwrap();
    drop(kept);
    std::fs::write(
        user.path("config/flottille/keyring.toml"),
        format!("backend = \"memory\"\n[kept]\njira-time = \"{SECRET}\"\n"),
    )
    .unwrap();
    assert_eq!(keys(&user)[0]["moved_from"], "jira-time");

    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the toast says it", |cx| {
        toasts(&shell, cx).contains(&"Moved to its feature's settings".to_owned())
    });
    // Told to the daemon, it is never said again.
    until(&shell, cx, "the daemon is told", |_| {
        keys(&user)[0]["moved_from"].is_null()
    });
}

/// A session of `app`, whose Jira tracker names no entry, told to log time: its turn calls
/// `tickets log_time`, which is refused at once.
fn refused_log_time(user: &User) -> String {
    user.fake_script(json!({"turns": [
        {"when": "log my time", "do": [
            {"mcp": {"tool": "tickets", "arguments":
                {"action": "log_time", "ticket": "ABC-1", "duration": "1h"}}},
            {"say": "It was refused."}]}
    ]}));
    jira(user);
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "log my time"}),
        )
        .unwrap();
    answer["agent"]["id"].as_str().unwrap().to_owned()
}

fn session_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .expect("a session's page is open")
}

fn setup_row(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Option<usize> {
    page.read_with(cx, |page, cx| {
        page.conversation().read(cx).blocks().iter().position(
            |block| matches!(block, Block::Notice { kind, .. } if kind == TIME_LOGGING_KIND),
        )
    })
}

#[gpui_kit::test]
fn a_log_time_refused_for_want_of_a_token_offers_set_up_time_logging(cx: &mut TestAppContext) {
    let user = user();
    let id = refused_log_time(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        has(session_id(&id), cx)
    });
    settle(cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "the line of the refusal", |cx| {
        let page = session_page(&shell, cx);
        setup_row(&page, cx).is_some_and(|at| has(format!("row-{at}-time-logging-setup"), cx))
    });
    let page = session_page(&shell, cx);
    let at = setup_row(&page, cx).unwrap();
    // It unfolds into the conversation: it moves before it rests.
    assert!(
        cx.update(|window, cx| window.simulate_next_frame(cx)) > 0,
        "the line enters without moving"
    );
    settle(cx);

    // The line says what happened, the button where to go.
    assert!(
        label(format!("row-{at}-notice"), cx).is_some_and(|said| said.contains("Settings")),
        "the line names the window"
    );
    assert_eq!(
        label(format!("row-{at}-time-logging-setup"), cx).as_deref(),
        Some("Set up Jira API access")
    );
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves at rest"
    );
    cx.update(|window, cx| window.click(format!("row-{at}-time-logging-setup"), cx));
    settle(cx);
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::ProjectSettings("app".into()))
    );
    let settings = shell
        .read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
        .unwrap();
    assert_eq!(
        settings.read_with(cx, |page, _| page.revealed().cloned()),
        Some(Reveal::Tracker)
    );
}

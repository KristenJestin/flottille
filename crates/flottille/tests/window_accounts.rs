//! Several Claude accounts in the window (#1772, `docs/agents.md`, "Accounts"): Settings, Agents
//! lists them with their sign-in state and the command that signs one in, adds one in a dialog,
//! removes one after a confirmation, and chooses the one new sessions start on; a session's page
//! says the account it keeps, and the Usage tab splits by account. On GPUI's test platform in
//! front of a real daemon whose agents are the fake ACP agent, in temporary folders: every
//! account's folder is a temporary one. No window opens on a screen.

use crate::common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use flottille_window::session::SessionPage;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    // The first account, signed in: its sign-in file is there, never opened.
    std::fs::create_dir_all(user.path("home/.claude")).unwrap();
    std::fs::write(user.path("home/.claude/.credentials.json"), "{}").unwrap();
    user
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
    let deadline = Instant::now() + Duration::from_secs(30);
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

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn click(cx: &mut VisualTestContext, id: &str) {
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

/// `text` typed in the field of the box `id`.
fn type_in(cx: &mut VisualTestContext, id: &str, text: &str) {
    click(cx, id);
    cx.simulate_input(text);
    settle(cx);
}

/// Settings open on Agents, its accounts listed.
fn on_accounts<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx);
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the accounts are listed", |cx| {
        present(cx, "accounts-title") && present(cx, "account-Default")
    });
    settle(cx);
    (shell, cx)
}

/// Claude's accounts, as the daemon lists them.
fn accounts(user: &User) -> Value {
    let listed = user.call("provider.list", json!({})).unwrap();
    listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|provider| provider["name"] == "claude")
        .unwrap()["accounts"]
        .clone()
}

/// The account `name` added through the daemon, in a folder of its own, signed in or not.
fn added(user: &User, name: &str, signed_in: bool) -> PathBuf {
    let folder = user.path(&format!("claude-{name}"));
    std::fs::create_dir_all(&folder).unwrap();
    if signed_in {
        std::fs::write(folder.join(".credentials.json"), "{}").unwrap();
    }
    user.call(
        "provider.add_account",
        json!({"provider": "claude", "name": name, "folder": folder}),
    )
    .unwrap();
    folder
}

#[gpui_kit::test]
fn an_account_added_with_its_folder_is_listed_with_its_sign_in_state(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = on_accounts(&user, cx);

    // The first account, signed in: no command to type.
    assert_eq!(
        label(cx, "account-Default-line").as_deref(),
        Some("Signed in")
    );
    assert!(!present(cx, "account-sign-in-Default"));

    // A new account, in its dialog.
    click(cx, "account-new");
    until(&shell, cx, "the dialog is open", |cx| {
        present(cx, "account-name")
    });
    let folder = user.path("claude-work");
    std::fs::create_dir_all(&folder).unwrap();
    type_in(cx, "account-name", "Work");
    type_in(cx, "account-folder", folder.to_str().unwrap());
    click(cx, "account-add");

    until(&shell, cx, "the account is listed", |cx| {
        present(cx, "account-Work")
    });
    settle(cx);
    assert!(!present(cx, "account-name"), "the dialog closed");
    assert_eq!(accounts(&user)[1]["name"], "Work");
    // Not signed in: the row says so, and the command that signs it in, in a terminal, unfolds.
    assert_eq!(
        label(cx, "account-Work-line").as_deref(),
        Some("Not signed in: run this in a terminal, then /login")
    );
    let command = label(cx, "account-sign-in-Work").unwrap();
    assert_eq!(
        command,
        format!("CLAUDE_CONFIG_DIR={} claude", folder.display())
    );

    // Signed in in a terminal: Check again reads it, and the command folds away.
    std::fs::write(folder.join(".credentials.json"), "{}").unwrap();
    click(cx, "providers-check");
    until(&shell, cx, "the account is signed in", |cx| {
        label(cx, "account-Work-line").as_deref() == Some("Signed in")
    });
    settle(cx);
    assert!(!present(cx, "account-sign-in-Work"));

    // A name taken is said under the fields, and the dialog stays.
    click(cx, "account-new");
    until(&shell, cx, "the dialog is open", |cx| {
        present(cx, "account-name")
    });
    type_in(cx, "account-name", "Work");
    type_in(cx, "account-folder", folder.to_str().unwrap());
    click(cx, "account-add");
    until(&shell, cx, "the refusal", |cx| present(cx, "account-error"));
    let section = shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned());
    let section = section
        .unwrap()
        .read_with(cx, |page, _| page.accounts().clone());
    let refused = section.read_with(cx, |section, _| section.form_error().map(str::to_owned));
    assert!(
        refused
            .as_deref()
            .is_some_and(|why| why.contains("there is an account named Work already")),
        "{refused:?}"
    );
    assert!(present(cx, "account-name"), "the dialog stays");
}

#[gpui_kit::test]
fn the_active_account_chosen_by_the_user_is_the_one_new_sessions_start_on(cx: &mut TestAppContext) {
    let user = user();
    // With one account there is nothing to choose.
    let (shell, cx) = on_accounts(&user, cx);
    assert!(!present(cx, "account-active"));

    added(&user, "Work", true);
    click(cx, "providers-check");
    until(&shell, cx, "the choice unfolds", |cx| {
        present(cx, "account-active")
    });
    settle(cx);
    assert_eq!(
        label(cx, "account-active-field-label").as_deref(),
        Some("New sessions start on")
    );

    click(cx, "account-active");
    click(cx, "account-active-Work");

    until(&shell, cx, "the daemon keeps the choice", |_| {
        accounts(&user)[1]["active"] == true
    });
    assert_eq!(accounts(&user)[0]["active"], false);
}

#[gpui_kit::test]
fn an_account_is_removed_after_a_confirmation_and_its_row_folds_away(cx: &mut TestAppContext) {
    let user = user();
    added(&user, "Work", true);
    let (shell, cx) = on_accounts(&user, cx);
    until(&shell, cx, "the account is listed", |cx| {
        present(cx, "account-Work")
    });
    // The first account stays: it has no menu.
    assert!(!present(cx, "account-more-Default"));

    click(cx, "account-more-Work");
    click(cx, "remove-account-Work");
    until(&shell, cx, "the confirmation", |cx| {
        present(cx, "account-removal-action")
    });
    click(cx, "account-removal-action");

    until(&shell, cx, "the row folds away", |cx| {
        !present(cx, "account-Work")
    });
    assert_eq!(accounts(&user).as_array().unwrap().len(), 1);
}

/// The project `app` over a throwaway repository, and a session there, its first turn ended.
fn session(user: &User) -> String {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    id
}

#[gpui_kit::test]
fn a_running_session_s_page_says_the_account_it_keeps(cx: &mut TestAppContext) {
    let user = user();
    added(&user, "Work", true);
    user.call(
        "provider.set_account",
        json!({"provider": "claude", "name": "Work"}),
    )
    .unwrap();
    let id = session(&user);
    // The active account changes: the session keeps its own.
    user.call(
        "provider.set_account",
        json!({"provider": "claude", "name": "Default"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    let row = format!("rail-runs-on-{id}");

    until(&shell, cx, "the page says the account", |cx| {
        label(cx, &row).is_some_and(|said| said.ends_with(" · Work"))
    });
    let page: Entity<SessionPage> = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    assert!(page.read_with(cx, |page, _| !page.tree().is_empty()));
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

/// A turn of `input` tokens on `account`, an hour ago, as the daemon records one.
fn turn(user: &User, account: Option<&str>, input: u64) {
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    let at = now() - 3_600_000;
    store
        .execute(
            "INSERT INTO turn_usage (agent, session, project, provider, role, model, started_at, \
             ended_at, stop_reason, input, output, cache_read, cache_write, account) \
             VALUES ('a1', 'a1', 'app', 'claude', 'lead', 'fable', ?1, ?2, 'end_turn', ?3, 0, 0, \
             NULL, ?4)",
            rusqlite::params![at, at + 1000, input, account],
        )
        .unwrap();
}

#[gpui_kit::test]
fn the_usage_page_splits_by_account(cx: &mut TestAppContext) {
    let user = user();
    // The store is made by the daemon first.
    user.status();
    turn(&user, Some("Default"), 100);
    turn(&user, Some("Work"), 300);
    turn(&user, None, 50);
    let (shell, cx) = window(&user, cx);
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        present(cx, "settings-tabs-usage")
    });
    cx.update(|window, cx| window.click("settings-tabs-usage", cx));

    until(&shell, cx, "the split by account", |cx| {
        present(cx, "usage-account-Work") && present(cx, "usage-account-Default")
    });
    settle(cx);
    assert_eq!(
        label(cx, "usage-account-Work-value").as_deref(),
        Some("300")
    );
    assert_eq!(
        label(cx, "usage-account-Default-value").as_deref(),
        Some("100")
    );
    // A turn of before the account was recorded is said so.
    assert!(present(cx, "usage-account-unknown"));
}

#[gpui_kit::test]
fn an_api_key_where_flottille_runs_is_said_to_override_every_account(cx: &mut TestAppContext) {
    let user = user().with_env("ANTHROPIC_API_KEY", "not-a-real-key");
    let (_shell, cx) = on_accounts(&user, cx);

    let said = label(cx, "accounts-api-key").unwrap();
    assert_eq!(
        said,
        flottille_window::accounts::api_key_line("ANTHROPIC_API_KEY")
    );
    assert!(!said.contains("not-a-real-key"), "{said}");
}

#[gpui_kit::test]
fn no_api_key_line_without_one(cx: &mut TestAppContext) {
    let user = user();
    let (_shell, cx) = on_accounts(&user, cx);

    assert!(!present(cx, "accounts-api-key"));
}

/// The titles of the toasts shown.
fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        let toasts = s.toasts().read(cx).toasts();
        toasts.map(|toast| toast.title().to_owned()).collect()
    })
}

#[gpui_kit::test]
fn a_late_answer_does_not_close_an_account_form_opened_since(cx: &mut TestAppContext) {
    let user = user();
    let folder = user.path("claude-work");
    std::fs::create_dir_all(&folder).unwrap();
    let (shell, cx) = on_accounts(&user, cx);
    let section = shell.read_with(cx, |s, cx| {
        let page = s.main().read(cx).settings_page().unwrap().read(cx);
        page.accounts().clone()
    });
    let held = |cx: &mut VisualTestContext| {
        section.read_with(cx, |s, cx| {
            let name = s.name_field().unwrap().read(cx).value().to_string();
            (s.is_open(), name, s.form_error().map(str::to_owned))
        })
    };
    let kept = (true, "Home".to_owned(), None);
    // One added, then one refused: its name is taken.
    for said in ["Account Work added", "The account Work was not added"] {
        section.update_in(cx, |s, window, cx| s.add(window, cx));
        type_in(cx, "account-name", "Work");
        type_in(cx, "account-folder", folder.to_str().unwrap());
        // The window reads an answer only as it is polled.
        section.update_in(cx, |s, window, cx| {
            s.save(cx);
            assert!(s.is_open(), "the answer waits");
            s.close(cx);
            s.add(window, cx);
        });
        type_in(cx, "account-name", "Home");
        until(&shell, cx, said, |cx| {
            toasts(&shell, cx).iter().any(|toast| toast == said)
        });
        assert_eq!(held(cx), kept, "{said}");
    }
    // A choice in the list closes no form either.
    until(&shell, cx, "the account is listed", |cx| {
        present(cx, "account-Work")
    });
    section.update(cx, |s, cx| s.choose("Work", cx));
    until(&shell, cx, "the choice is said", |cx| {
        toasts(&shell, cx).contains(&"New sessions start on Work".to_owned())
    });
    assert_eq!(held(cx), kept);
    // The bots that name no account follow the active one: said when there is one.
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
    )
    .unwrap();
    until(&shell, cx, "Work is the active one", |cx| {
        section.read_with(cx, |s, _| {
            let listed = s.accounts().unwrap_or_default();
            listed.iter().any(|one| one.name == "Work" && one.active)
        })
    });
    section.update(cx, |s, cx| s.choose("Default", cx));
    until(&shell, cx, "the bots that follow are said", |cx| {
        shell.read_with(cx, |s, cx| {
            let toasts = s.toasts().read(cx);
            let mut lines = toasts.toasts().filter_map(|toast| toast.second_line());
            lines.any(|line| line.contains("bots on the active one follow"))
        })
    });
}

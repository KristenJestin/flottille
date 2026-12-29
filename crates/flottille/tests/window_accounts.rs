//! The accounts of each program in the window (#1772, #2652, `docs/agents.md`, "Accounts"): Settings,
//! Agents lists them by program with their sign-in state, the command that signs one in and how much
//! of each limit is used, adds one in a dialog, removes one after a confirmation, and marks the one
//! new sessions start on; a session's page says the account it keeps, and the Usage tab splits by
//! account. On GPUI's test platform in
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
        present(cx, "accounts-title") && present(cx, "account-claude-Default")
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
        label(cx, "account-claude-Default-line").as_deref(),
        Some("Signed in")
    );
    assert!(!present(cx, "account-sign-in-claude-Default"));

    // A new account, in its dialog.
    click(cx, "account-new-claude");
    until(&shell, cx, "the dialog is open", |cx| {
        present(cx, "account-name")
    });
    let folder = user.path("claude-work");
    std::fs::create_dir_all(&folder).unwrap();
    type_in(cx, "account-name", "Work");
    type_in(cx, "account-folder", folder.to_str().unwrap());
    click(cx, "account-add");

    until(&shell, cx, "the account is listed", |cx| {
        present(cx, "account-claude-Work")
    });
    settle(cx);
    assert!(!present(cx, "account-name"), "the dialog closed");
    assert_eq!(accounts(&user)[1]["name"], "Work");
    // Not signed in: the row says so, and the command that signs it in, in a terminal, unfolds.
    assert_eq!(
        label(cx, "account-claude-Work-line").as_deref(),
        Some("Not signed in: run this in a terminal, then /login")
    );
    let command = label(cx, "account-sign-in-claude-Work").unwrap();
    assert_eq!(
        command,
        format!("CLAUDE_CONFIG_DIR={} claude", folder.display())
    );

    // Signed in in a terminal: Check again reads it, and the command folds away.
    std::fs::write(folder.join(".credentials.json"), "{}").unwrap();
    click(cx, "providers-check");
    until(&shell, cx, "the account is signed in", |cx| {
        label(cx, "account-claude-Work-line").as_deref() == Some("Signed in")
    });
    settle(cx);
    assert!(!present(cx, "account-sign-in-claude-Work"));

    // A name taken is said under the fields, and the dialog stays.
    click(cx, "account-new-claude");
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
fn the_default_account_is_marked_and_the_others_offer_to_be_it(cx: &mut TestAppContext) {
    let user = user();
    // With one account there is nothing to choose, and no mark.
    let (shell, cx) = on_accounts(&user, cx);
    let mark = |name: &str| format!("account-claude-{name}-tag-1");
    assert!(!present(cx, &mark("Default")));
    assert!(!present(cx, "account-default-claude-Default"));

    added(&user, "Work", true);
    click(cx, "providers-check");
    until(&shell, cx, "the choice unfolds", |cx| {
        present(cx, "account-default-claude-Work")
    });
    settle(cx);
    // The first one is not called by the word of the mark.
    assert_eq!(
        label(cx, "account-claude-Default").as_deref(),
        Some("First account")
    );
    assert_eq!(label(cx, &mark("Default")).as_deref(), Some("Default"));
    assert!(!present(cx, &mark("Work")));
    assert!(!present(cx, "account-default-claude-Default"));

    click(cx, "account-default-claude-Work");

    until(&shell, cx, "the daemon keeps the choice", |_| {
        accounts(&user)[1]["active"] == true
    });
    assert_eq!(accounts(&user)[0]["active"], false);
    until(&shell, cx, "the mark moves", |cx| {
        present(cx, &mark("Work")) && !present(cx, &mark("Default"))
    });
    settle(cx);
    assert!(present(cx, "account-default-claude-Default"));
    assert!(!present(cx, "account-default-claude-Work"));
}

/// The first Codex account signed in: its file is there, never opened.
fn codex_signed_in(user: &User) {
    std::fs::create_dir_all(user.path("home/.codex")).unwrap();
    std::fs::write(user.path("home/.codex/auth.json"), "first").unwrap();
}

#[gpui_kit::test]
fn each_program_has_its_own_list_and_adds_an_account_by_its_own_command(cx: &mut TestAppContext) {
    let user = user();
    user.write_providers("[codex]\nenabled = true\n");
    codex_signed_in(&user);
    added(&user, "Work", true);
    let (shell, cx) = on_accounts(&user, cx);
    assert_eq!(
        label(cx, "accounts-claude-title").as_deref(),
        Some("Claude")
    );
    assert_eq!(label(cx, "accounts-codex-title").as_deref(), Some("Codex"));
    assert!(present(cx, "account-claude-Work"));
    assert!(!present(cx, "account-codex-Work"));
    // OpenCode, which is off, has no list.
    assert!(!present(cx, "accounts-opencode-title"));

    click(cx, "account-new-codex");
    until(&shell, cx, "the dialog is open", |cx| {
        present(cx, "account-name")
    });
    assert!(!present(cx, "account-new-sign-in"), "no folder yet");
    let folder = user.path("codex-work");
    type_in(cx, "account-name", "Work");
    type_in(cx, "account-folder", folder.to_str().unwrap());
    let command = format!("CODEX_HOME={} codex login", folder.display());
    assert_eq!(
        label(cx, "account-new-sign-in").as_deref(),
        Some(command.as_str())
    );
    click(cx, "account-new-sign-in-copy");
    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some(command.as_str()));
    click(cx, "account-add");

    until(&shell, cx, "the account is listed", |cx| {
        present(cx, "account-codex-Work")
    });
    settle(cx);
    assert_eq!(
        label(cx, "account-codex-Work-line").as_deref(),
        Some("Not signed in: run this in a terminal")
    );
    assert_eq!(
        label(cx, "account-sign-in-codex-Work").as_deref(),
        Some(command.as_str())
    );
    // Its program refuses to sign in to a folder that is not there.
    assert!(folder.is_dir(), "its folder is made");
    // Neither took the other's.
    assert_eq!(accounts(&user).as_array().unwrap().len(), 2);
    assert!(!present(cx, "account-sign-in-claude-Work"));
    click(cx, "account-default-codex-Work");
    until(&shell, cx, "Codex's alone moves", |cx| {
        present(cx, "account-codex-Work-tag-1")
    });
    settle(cx);
    assert!(present(cx, "account-claude-Default-tag-1"));
    assert_eq!(accounts(&user)[0]["active"], true);
}

#[gpui_kit::test]
fn a_program_turned_off_takes_its_accounts_away(cx: &mut TestAppContext) {
    let user = user();
    user.write_providers("[codex]\nenabled = true\n");
    let (shell, cx) = on_accounts(&user, cx);
    assert!(present(cx, "accounts-codex-title"));

    for (name, title) in [
        ("codex", "accounts-codex-title"),
        ("claude", "accounts-claude-title"),
    ] {
        user.call("provider.disable", json!({"name": name}))
            .unwrap();
        until(&shell, cx, "its list folds away", |cx| !present(cx, title));
    }

    settle(cx);
    assert!(present(cx, "accounts-title"));
    assert!(present(cx, "accounts-empty"), "it says why it is empty");
}

/// A user whose Codex alone is on, in front of the fake `codex`, with the account `Work` beside the
/// first one, and the project `app`.
fn codex_user() -> User {
    let user = User::with_fake_codex();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user.write_providers("[claude]\nenabled = false\n[codex]\nenabled = true\n");
    codex_signed_in(&user);
    let work = user.path("codex-work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("auth.json"), "Work").unwrap();
    user.call(
        "provider.add_account",
        json!({"provider": "codex", "name": "Work", "folder": work}),
    )
    .unwrap();
    user
}

fn activate(user: &User, provider: &str, name: &str) {
    user.call(
        "provider.set_account",
        json!({"provider": provider, "name": name}),
    )
    .unwrap();
}

/// What the fake `codex` says of the limits of its accounts: the first one is at the end of its 5
/// hours, with room in its week, and refuses a turn; Work has the week alone.
fn codex_limits(user: &User) {
    let resets = now() / 1000 + 3600;
    let window = |used: u64, minutes: u64| json!({"usedPercent": used, "windowDurationMins": minutes, "resetsAt": resets});
    user.codex_script(json!({"accounts": {
        "first": {
            "limits": {"limitId": "codex", "primary": window(100, 300), "secondary": window(31, 10_080)},
            "turns": [{"when": "ship the export", "do": [], "error": {
                "message": "You've hit your usage limit.", "codexErrorInfo": "usageLimitExceeded"}}],
        },
        "Work": {"limits": {"limitId": "codex", "primary": window(22, 10_080), "secondary": null}},
    }}));
}

#[gpui_kit::test]
fn an_account_has_a_bar_for_each_limit_it_has_and_no_other(cx: &mut TestAppContext) {
    let user = codex_user();
    codex_limits(&user);
    session(&user);
    activate(&user, "codex", "Work");
    session_in(&user, "app");
    let (shell, cx) = window(&user, cx);
    cx.update(|window, cx| window.click("settings", cx));
    let bar = |name: &str, at: usize| format!("account-limit-codex-{name}-{at}");
    until(&shell, cx, "the limits of both", |cx| {
        present(cx, &bar("Default", 0)) && present(cx, &bar("Work", 0))
    });
    settle(cx);

    let says = |cx: &mut VisualTestContext, id: String, start: &str| {
        let said = label(cx, &id).unwrap();
        assert!(said.starts_with(start), "{said}");
    };
    says(cx, bar("Default", 0), "5-hour limit: 100% used, resets ");
    says(cx, bar("Default", 1), "Weekly limit: 31% used, resets ");
    says(cx, bar("Work", 0), "Weekly limit: 22% used, resets ");
    assert!(!present(cx, &bar("Work", 1)), "the week alone");
    // Said once: not on the program's row too.
    assert!(!present(cx, "provider-limits-codex"));
}

#[gpui_kit::test]
fn a_codex_session_s_page_says_its_account_and_goes_on_on_the_other(cx: &mut TestAppContext) {
    let user = codex_user();
    codex_limits(&user);
    let id = session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    let row = format!("rail-runs-on-{id}");
    until(&shell, cx, "the page says the account", |cx| {
        label(cx, &row).is_some_and(|said| said.ends_with(" · First account"))
    });

    user.call(
        "agent.send",
        json!({"agent": id, "message": "ship the export"}),
    )
    .unwrap();
    until(&shell, cx, "its bar", |cx| present(cx, "limit-more"));
    settle(cx);
    click(cx, "limit-more");
    // Those of its program, by their names.
    until(&shell, cx, "the entry", |cx| {
        present(cx, "limit-continue-codex-Work")
    });
    click(cx, "limit-continue-codex-Work");

    until(&shell, cx, "it goes on there", |cx| {
        label(cx, &row).is_some_and(|said| said.ends_with(" · Work"))
    });
}

#[gpui_kit::test]
fn an_account_is_removed_after_a_confirmation_and_its_row_folds_away(cx: &mut TestAppContext) {
    let user = user();
    added(&user, "Work", true);
    let (shell, cx) = on_accounts(&user, cx);
    until(&shell, cx, "the account is listed", |cx| {
        present(cx, "account-claude-Work")
    });
    // The first account stays: it has no menu.
    assert!(!present(cx, "account-more-claude-Default"));

    click(cx, "account-more-claude-Work");
    click(cx, "remove-account-claude-Work");
    until(&shell, cx, "the confirmation", |cx| {
        present(cx, "account-removal-action")
    });
    click(cx, "account-removal-action");

    until(&shell, cx, "the row folds away", |cx| {
        !present(cx, "account-claude-Work")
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
    session_in(user, "app")
}

/// A session of `project`, its first turn ended.
fn session_in(user: &User, project: &str) -> String {
    let answer = user
        .call("agent.run", json!({"project": project, "message": "hello"}))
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
    // The first one is named as in Settings, never by the word of the mark.
    assert_eq!(
        label(cx, "usage-account-Default").as_deref(),
        Some("First account")
    );
    // A turn of before the account was recorded is said so.
    assert!(present(cx, "usage-account-unknown"));
}

#[gpui_kit::test]
fn an_api_key_where_flottille_runs_is_said_to_override_every_account(cx: &mut TestAppContext) {
    let user = user().with_env("ANTHROPIC_API_KEY", "not-a-real-key");
    let (_shell, cx) = on_accounts(&user, cx);

    let said = label(cx, "accounts-api-key-claude").unwrap();
    assert_eq!(
        said,
        flottille_window::accounts::api_key_line("ANTHROPIC_API_KEY", "Claude")
    );
    assert!(!said.contains("not-a-real-key"), "{said}");
}

#[gpui_kit::test]
fn a_key_that_goes_before_the_accounts_is_said_under_its_own_program(cx: &mut TestAppContext) {
    let user = user().with_env("CODEX_ACCESS_TOKEN", "not-a-real-key");
    user.write_providers("[codex]\nenabled = true\n");
    let (_shell, cx) = on_accounts(&user, cx);

    assert_eq!(
        label(cx, "accounts-api-key-codex"),
        Some(flottille_window::accounts::api_key_line(
            "CODEX_ACCESS_TOKEN",
            "Codex"
        ))
    );
    assert!(!present(cx, "accounts-api-key-claude"));
}

/// #2653: OpenCode's list, its command and its key come from the daemon.
#[gpui_kit::test]
fn opencode_has_its_list_as_the_others_and_a_key_goes_over_none_of_its_accounts(
    cx: &mut TestAppContext,
) {
    let user = user().with_env("OPENAI_API_KEY", "not-a-real-key");
    user.write_providers("[opencode]\nenabled = true\n");
    let (shell, cx) = on_accounts(&user, cx);
    assert_eq!(
        label(cx, "accounts-opencode-title").as_deref(),
        Some("OpenCode")
    );
    assert_eq!(
        label(cx, "accounts-api-key-opencode").as_deref(),
        Some(
            "OPENAI_API_KEY is set where Flottille runs: each OpenCode account uses it for what it \
             is not signed in to."
        )
    );
    assert_eq!(
        label(cx, "account-sign-in-opencode-Default").as_deref(),
        Some("opencode auth login")
    );

    click(cx, "account-new-opencode");
    until(&shell, cx, "the dialog is open", |cx| {
        present(cx, "account-name")
    });
    let folder = user.path("opencode-work");
    type_in(cx, "account-name", "Work");
    type_in(cx, "account-folder", folder.to_str().unwrap());
    let command = format!("XDG_DATA_HOME={} opencode auth login", folder.display());
    assert_eq!(
        label(cx, "account-new-sign-in").as_deref(),
        Some(command.as_str())
    );
    click(cx, "account-add");
    until(&shell, cx, "the account is listed", |cx| {
        present(cx, "account-opencode-Work")
    });
    settle(cx);
    assert!(present(cx, "account-default-opencode-Work"));
}

#[gpui_kit::test]
fn no_api_key_line_without_one(cx: &mut TestAppContext) {
    let user = user();
    let (_shell, cx) = on_accounts(&user, cx);

    assert!(!present(cx, "accounts-api-key-claude"));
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
        section.update_in(cx, |s, window, cx| s.add("claude", window, cx));
        type_in(cx, "account-name", "Work");
        type_in(cx, "account-folder", folder.to_str().unwrap());
        // The window reads an answer only as it is polled.
        section.update_in(cx, |s, window, cx| {
            s.save(cx);
            assert!(s.is_open(), "the answer waits");
            s.close(cx);
            s.add("claude", window, cx);
        });
        type_in(cx, "account-name", "Home");
        until(&shell, cx, said, |cx| {
            toasts(&shell, cx).iter().any(|toast| toast == said)
        });
        assert_eq!(held(cx), kept, "{said}");
    }
    // A choice in the list closes no form either.
    until(&shell, cx, "the account is listed", |cx| {
        present(cx, "account-claude-Work")
    });
    section.update(cx, |s, cx| s.choose("claude", "Work", cx));
    until(&shell, cx, "the choice is said", |cx| {
        toasts(&shell, cx).contains(&"New Claude sessions start on Work".to_owned())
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
            let accounts = &s.programs().unwrap_or_default()[0].accounts;
            accounts.iter().any(|one| one.name == "Work" && one.active)
        })
    });
    section.update(cx, |s, cx| s.choose("claude", "Default", cx));
    until(&shell, cx, "the bots that follow are said", |cx| {
        shell.read_with(cx, |s, cx| {
            let toasts = s.toasts().read(cx);
            let mut lines = toasts.toasts().filter_map(|toast| toast.second_line());
            lines.any(|line| line.contains("bots on the default one follow"))
        })
    });
}

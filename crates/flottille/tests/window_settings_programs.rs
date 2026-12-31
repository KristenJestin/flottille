//! Programs, in the page of the settings (#2703, `docs/reference/gpui.md`, "A subject of the
//! settings"): what the bots think with, each program with its accounts and what is left of them,
//! and where the code and the tickets are. Every state of a program is said in plain words, with the
//! one thing to do. On GPUI's test platform in front of a real daemon in temporary folders, its
//! programs the fake ones. No window opens on a screen.

use crate::common::User;
use crate::window_any_machine::{click, present, settle, until};

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flottille_window::Shell;
use flottille_window::link::Connect;
use flottille_window::providers::Providers;
use flottille_window::settings::frame::SettingsAsPage;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// A user whose three programs are the fake agent, Claude signed in.
fn user() -> User {
    signed_in(User::with_fake_providers())
}

fn signed_in(user: User) -> User {
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    std::fs::create_dir_all(user.path("home/.claude")).unwrap();
    std::fs::write(user.path("home/.claude/.credentials.json"), "{}").unwrap();
    user
}

/// The settings, on Programs.
fn on_programs<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| {
        flottille_window::init_with(env, cx);
        cx.set_global(SettingsAsPage(true));
    });
    let connect: Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1440.), px(2400.)));
    until(&shell, cx, "the daemon is read", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).read())
    });
    click(&shell, "settings", cx);
    until(&shell, cx, "Programs is a subject", |cx| {
        present(cx, "settings-subject-programs")
    });
    click(&shell, "settings-subject-programs", cx);
    until(&shell, cx, "the programs are listed", |cx| {
        present(cx, "provider-row-claude") && present(cx, "sign-in-row-gh")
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

fn says(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, words: &str) {
    until(shell, cx, &format!("{id} says {words:?}"), |cx| {
        label(cx, id).as_deref() == Some(words)
    });
}

/// `text` typed in the field of the box `id`, over what it holds.
fn type_over(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, text: &str) {
    click(shell, id, cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(text);
    settle(shell, cx);
}

/// A program as the daemon lists it, ready and signed in, but for what `with` says.
fn listed(name: &str, title: &str, with: Value) -> Value {
    let mut entry = json!({
        "name": name, "title": title, "enabled": true, "ready": true, "why": null,
        "why_kind": null, "warnings": [], "warning_kinds": [], "checking": false, "check": null,
        "program": {"name": name, "path": format!("/usr/bin/{name}"), "version": "9.8.7"},
        "login": {"present": true, "api_key": null}, "override": null, "limits": null,
        "accounts": [{"name": "Default", "folder": format!("/srv/{name}"), "signed_in": true,
                      "active": true}],
        "sign_in": {"variable": "PLACE", "command": format!("{name} login"), "then": "",
                    "key_overrides": true},
    });
    for (key, value) in with.as_object().unwrap() {
        entry[key] = value.clone();
    }
    entry
}

/// The page shows `programs`, as if the daemon had listed them.
fn show(shell: &Entity<Shell>, cx: &mut VisualTestContext, programs: Vec<Value>) {
    let providers = Providers::of(Ok(&json!({"providers": programs})));
    let page = shell.read_with(cx, |s, cx| {
        s.main().read(cx).settings_page().unwrap().clone()
    });
    page.update(cx, |page, cx| page.set_providers(&providers, cx));
    // Not through the shell, whose next read would say what the daemon has.
    for _ in 0..60 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
    }
}

const THREE: [(&str, &str); 3] = [
    ("claude", "Claude"),
    ("opencode", "OpenCode"),
    ("codex", "Codex"),
];

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    since.as_millis() as u64
}

/// The account `name` of Claude added through the daemon, signed in or not.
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

fn accounts(user: &User) -> Value {
    let listed = user.call("provider.list", json!({})).unwrap();
    let mut providers = listed["providers"].as_array().unwrap().iter();
    providers.find(|one| one["name"] == "claude").unwrap()["accounts"].clone()
}

// ── 1. Each state, on each program ─────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn each_state_of_each_program_is_said_with_the_one_thing_to_do(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = on_programs(&user, cx);
    let out = |used: bool| {
        let mut account = json!({"name": "Default", "folder": "/srv/one", "signed_in": false,
                                 "active": true});
        if used {
            account["limits_at"] = json!(1);
        }
        json!({"login": {"present": false, "api_key": null}, "accounts": [account]})
    };
    let stopped = |kind: &str| json!({"ready": false, "why": "is not ready: words of its own", "why_kind": kind});
    let program =
        |name: &str, path: Value| json!({"program": {"name": name, "path": path, "version": null}});

    for (name, title) in THREE {
        let id = |part: &str| format!("{part}-{name}");
        // Ready: its version, and nothing to do.
        show(&shell, cx, vec![listed(name, title, json!({}))]);
        assert_eq!(
            label(cx, &id("provider-state")).as_deref(),
            Some("Version 9.8.7"),
            "{name} is ready"
        );
        for button in ["provider-set-up", "sign-in", "provider-check"] {
            assert!(!present(cx, &id(button)), "{name} is ready: {button}");
        }

        let cases = [
            (
                program(name, Value::Null),
                "Not on this machine",
                "provider-set-up",
            ),
            (out(false), "Installed, not signed in", "sign-in"),
            (out(true), "Signed out. Sign in again to go on", "sign-in"),
            (
                stopped("newer"),
                &*format!("This version of {title} is newer than what Flottille has checked"),
                "provider-check",
            ),
            (
                stopped("misdeed"),
                &*format!("This version of {title} does not work as Flottille needs"),
                "provider-check",
            ),
            (
                stopped("unchecked"),
                &*format!("Flottille could not check {title}"),
                "provider-check",
            ),
            (
                stopped("machine_settings"),
                &*format!(
                    "This machine has settings of its own for {title}, which go before Flottille's"
                ),
                "provider-check",
            ),
            // One a machine of before says without its kind.
            (
                stopped("something new"),
                &*format!("{title} cannot be used on this machine yet"),
                "provider-check",
            ),
        ];
        for (with, words, button) in cases {
            show(&shell, cx, vec![listed(name, title, with)]);
            assert_eq!(label(cx, &id("provider-state")).as_deref(), Some(words));
            assert!(present(cx, &id(button)), "{name}: {words}: {button}");
        }

        // On a Mac, nothing can be done about it.
        show(&shell, cx, vec![listed(name, title, stopped("system"))]);
        assert_eq!(
            label(cx, &id("provider-state")),
            Some(format!(
                "{title} does not work with Flottille on this system yet"
            ))
        );
        assert!(!present(cx, &id("provider-check")));

        // Being checked: it says so, and offers nothing.
        show(
            &shell,
            cx,
            vec![listed(name, title, json!({"checking": true}))],
        );
        assert_eq!(
            label(cx, &id("provider-state")).as_deref(),
            Some("Checking…")
        );

        // Off: what runs goes on, and the switch stays.
        let off = json!({"enabled": false, "ready": false, "why": "is not enabled", "why_kind": "disabled"});
        show(&shell, cx, vec![listed(name, title, off)]);
        assert_eq!(
            label(cx, &id("provider-state")).as_deref(),
            Some("Off. What already runs goes on")
        );
        assert!(present(cx, &id("provider-switch")));
        assert!(!present(cx, &format!("account-{name}-Default")));
    }
}

#[gpui_kit::test]
fn an_account_at_its_limit_says_until_when(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = on_programs(&user, cx);
    let back = now() + 40 * 24 * 3_600_000;
    for (name, title) in THREE {
        let limits = json!([{"minutes": 300, "used_percent": 100, "resets_at": back},
                            {"minutes": 10_080, "used_percent": 71, "resets_at": back}]);
        let account = json!({"name": "Default", "folder": "/srv/one", "signed_in": true,
                             "active": true, "limits": limits, "limits_at": 1});
        show(
            &shell,
            cx,
            vec![listed(name, title, json!({"accounts": [account]}))],
        );
        let said = label(cx, &format!("account-{name}-Default-line")).unwrap();
        assert!(said.starts_with("At its limit. It resets "), "{said}");
        // The program itself is ready.
        assert_eq!(
            label(cx, &format!("provider-state-{name}")).as_deref(),
            Some("Version 9.8.7")
        );
    }
}

#[gpui_kit::test]
fn a_codex_newer_than_what_was_checked_says_so_and_keeps_the_rest_under_details(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_codex();
    user.write_providers("[claude]\nenabled = false\n[codex]\nenabled = true\n");
    user.codex_script(json!({"check": {"asks": ["/backend-api/invented"]}}));
    let user = signed_in(user);
    let (shell, cx) = on_programs(&user, cx);
    says(
        &shell,
        cx,
        "provider-state-codex",
        "This version of Codex is newer than what Flottille has checked",
    );
    settle(&shell, cx);
    // Neither the address nor the line to write is the first thing one reads.
    assert!(!present(cx, "provider-why-codex"));
    assert!(!present(cx, "provider-accept-codex-0"));

    click(&shell, "provider-details-codex", cx);
    let why = label(cx, "provider-why-codex").unwrap();
    assert!(why.contains("chatgpt.com/backend-api/invented"), "{why}");
    let line = label(cx, "provider-accept-codex-0").unwrap();
    assert!(line.starts_with("accept_addresses = "), "{line}");
}

#[gpui_kit::test]
fn a_program_that_is_missing_says_who_needs_it(cx: &mut TestAppContext) {
    let user = signed_in(User::with_fake_claude());
    let bin = user.path("bin");
    let user = user.with_env("PATH", bin.to_str().unwrap());
    user.write_providers("[claude]\nenabled = true\n");
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
    )
    .unwrap();
    // A bot is made on a program that is there: it went since.
    std::fs::remove_file(bin.join("claude")).unwrap();
    let (shell, cx) = on_programs(&user, cx);
    says(&shell, cx, "provider-needed-claude", "Ada needs it");
    assert_eq!(
        label(cx, "provider-state-claude").as_deref(),
        Some("Not on this machine")
    );
    // Nobody waits for Codex: what it takes is said instead.
    assert_eq!(
        label(cx, "provider-needed-codex").as_deref(),
        Some("With a paid ChatGPT plan")
    );
    assert_eq!(
        label(cx, "programs-thinking-sentence").as_deref(),
        Some("Your bots cannot start yet. One of these is enough.")
    );

    // Setting it up opens the page of who makes it, and waits there.
    let opened: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let given = opened.clone();
    shell.update(cx, |s, _| {
        s.set_opener(Arc::new(move |path: &std::path::Path| {
            given.lock().unwrap().push(path.to_owned())
        }))
    });
    click(&shell, "provider-set-up-codex", cx);
    click(&shell, "sign-in-open-page", cx);
    assert_eq!(
        *opened.lock().unwrap(),
        [PathBuf::from("https://github.com/openai/codex")]
    );
    click(&shell, "sign-in-look", cx);
    says(
        &shell,
        cx,
        "sign-in-waiting-line",
        "It is not there yet. Is its installation done?",
    );
}

#[gpui_kit::test]
fn a_key_that_goes_before_the_accounts_is_said_without_its_name(cx: &mut TestAppContext) {
    let user = user().with_env("ANTHROPIC_API_KEY", "not-a-real-key");
    let (shell, cx) = on_programs(&user, cx);
    says(
        &shell,
        cx,
        "accounts-api-key-claude",
        "An API key is set on this machine. Claude uses it before these accounts, and what it uses is billed there.",
    );
    assert!(!present(cx, "provider-key-claude"));
    click(&shell, "provider-details-claude", cx);
    assert_eq!(
        label(cx, "provider-key-claude").as_deref(),
        Some("The key is in ANTHROPIC_API_KEY, where Flottille runs.")
    );
}

#[gpui_kit::test]
fn the_words_of_a_line_keep_their_room_beside_its_button(cx: &mut TestAppContext) {
    let user = user().with_sign_in_programs(&["gh"]);
    user.sign_in_script("gh", json!({"signed_in": true}));
    let (shell, cx) = on_programs(&user, cx);
    says(
        &shell,
        cx,
        "sign-in-state-gh",
        "Signed in as s*** on github.com",
    );
    settle(&shell, cx);
    let account = |name: &str, active: bool| {
        json!({"name": name, "folder": format!("/srv/{name}"), "signed_in": true,
               "active": active})
    };
    let two = json!({"accounts": [account("Default", true), account("Work", false)]});
    let absent = json!({"program": {"name": "codex", "path": null, "version": null}});
    let programs = vec![
        listed("claude", "Claude", two),
        listed("codex", "Codex", absent),
    ];
    show(&shell, cx, programs);
    let place = |cx: &mut VisualTestContext, id: &str| {
        let id = id.to_owned();
        cx.update(|window, _| window.find(id).bounds().size)
    };
    for (words, button) in [
        ("provider-state-codex", "provider-set-up-codex"),
        ("sign-in-state-gh", "forge-more-gh"),
        ("sign-in-state-glab", "sign-in-set-up-glab"),
    ] {
        assert!(place(cx, words).height < px(30.), "{words}: on one line");
        assert!(
            place(cx, button).width < px(150.),
            "{button}: its own width"
        );
    }
    for beside in ["account-mark-claude-Default", "account-default-claude-Work"] {
        assert!(
            place(cx, beside).width < px(150.),
            "{beside}: its own width"
        );
    }
}

// ── 2. An account in use is not removed; nothing changes account by itself ─────────────────────

#[gpui_kit::test]
fn an_account_in_use_is_not_removed(cx: &mut TestAppContext) {
    let user = user();
    added(&user, "Work", true);
    let bot = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap();
    let id = bot["bot"]["id"].as_str().unwrap();
    user.call("bot.set", json!({"bot": id, "account": "Work"}))
        .unwrap();
    let (shell, cx) = on_programs(&user, cx);
    until(&shell, cx, "Work is listed", |cx| {
        present(cx, "account-claude-Work")
    });
    settle(&shell, cx);

    click(&shell, "account-more-claude-Work", cx);
    click(&shell, "remove-account-claude-Work", cx);
    click(&shell, "account-removal-action", cx);
    until(&shell, cx, "the refusal", |cx| {
        shell.read_with(cx, |s, cx| {
            let toasts = s.toasts().read(cx);
            let mut toasts = toasts.toasts();
            toasts.any(|toast| {
                toast.title() == "The account Work was not removed"
                    && toast.second_line().is_some_and(|why| why.contains("Ada"))
            })
        })
    });
    settle(&shell, cx);
    assert!(present(cx, "account-claude-Work"));
    assert_eq!(accounts(&user).as_array().unwrap().len(), 2);
}

#[gpui_kit::test]
fn nothing_changes_account_by_itself(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = on_programs(&user, cx);
    let back = now() + 3_600_000;
    let account = |name: &str, active: bool, used: u64| {
        json!({"name": name, "folder": format!("/srv/{name}"), "signed_in": true,
               "active": active, "limits_at": 1,
               "limits": [{"minutes": 300, "used_percent": used, "resets_at": back}]})
    };
    let full = json!([account("Default", true, 100), account("Work", false, 3)]);
    show(
        &shell,
        cx,
        vec![listed("claude", "Claude", json!({"accounts": full}))],
    );
    // The one at its limit stays the default one; the other is offered, never taken.
    assert_eq!(
        label(cx, "account-mark-claude-Default").as_deref(),
        Some("Default")
    );
    assert!(!present(cx, "account-mark-claude-Work"));
    assert!(present(cx, "account-default-claude-Work"));
    let kept = accounts(&user);
    assert_eq!(
        (kept.as_array().unwrap().len(), &kept[0]["active"]),
        (1, &json!(true))
    );
}

#[gpui_kit::test]
fn make_default_moves_the_mark_and_nothing_else(cx: &mut TestAppContext) {
    let user = user();
    added(&user, "Work", true);
    let (shell, cx) = on_programs(&user, cx);
    until(&shell, cx, "the choice", |cx| {
        present(cx, "account-default-claude-Work")
    });
    settle(&shell, cx);
    click(&shell, "account-default-claude-Work", cx);
    until(&shell, cx, "the mark moves", |cx| {
        present(cx, "account-mark-claude-Work") && !present(cx, "account-mark-claude-Default")
    });
    assert_eq!(accounts(&user)[1]["active"], true);
}

// ── 3. A plan with a single limit ──────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn a_plan_with_a_single_limit_has_one_bar_named_by_its_length(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = on_programs(&user, cx);
    let back = now() + 40 * 24 * 3_600_000;
    let limit = |minutes: Value, used: u64| json!({"minutes": minutes, "used_percent": used, "resets_at": back});
    let account = |name: &str, active: bool, limits: Value| {
        json!({"name": name, "folder": format!("/srv/{name}"), "signed_in": true,
               "active": active, "limits": limits, "limits_at": 1})
    };
    let accounts = json!([
        account(
            "Default",
            true,
            json!([limit(json!(300), 12), limit(json!(10_080), 91)])
        ),
        account("Work", false, json!([limit(json!(10_080), 22)])),
        account("Spare", false, json!([])),
    ]);
    show(
        &shell,
        cx,
        vec![listed("codex", "Codex", json!({"accounts": accounts}))],
    );
    let used = |cx: &mut VisualTestContext, name: &str, at: usize| {
        label(cx, &format!("account-limit-codex-{name}-{at}-used"))
    };
    assert_eq!(used(cx, "Default", 0).as_deref(), Some("5 hours, 12%"));
    assert_eq!(used(cx, "Default", 1).as_deref(), Some("Week, 91%"));
    // The week alone: named by its length, never by its place, and no empty bar beside it.
    assert_eq!(used(cx, "Work", 0).as_deref(), Some("Week, 22%"));
    assert_eq!(used(cx, "Work", 1), None);
    assert_eq!(used(cx, "Spare", 0), None);
    // Its bar ends where the two of the other do.
    let right = |cx: &mut VisualTestContext, id: &str| {
        let id = id.to_owned();
        cx.update(|window, _| window.find(id).bounds().right())
    };
    let ends = right(cx, "account-limit-codex-Default-1");
    assert_eq!(right(cx, "account-limit-codex-Work-0"), ends);
}

// ── An account: added, named, signed in and out ────────────────────────────────────────────────

#[gpui_kit::test]
fn a_new_account_takes_a_name_and_goes_on_to_its_sign_in(cx: &mut TestAppContext) {
    let user = user().with_sign_in_programs(&["claude"]);
    user.sign_in_script("claude", json!({"sign_in": {"accepts": "pasted-0042"}}));
    let (shell, cx) = on_programs(&user, cx);
    click(&shell, "account-new-claude", cx);
    until(&shell, cx, "the dialog", |cx| present(cx, "account-name"));
    // Its folder is made from its name, and is not asked.
    assert!(!present(cx, "account-folder"));
    type_over(&shell, cx, "account-name", "Studio");
    click(&shell, "account-add", cx);

    until(&shell, cx, "its sign-in", |cx| {
        present(cx, "sign-in-pasted")
    });
    settle(&shell, cx);
    assert_eq!(accounts(&user)[1]["name"], "Studio");
    let folder = accounts(&user)[1]["folder"].as_str().unwrap().to_owned();
    assert!(folder.ends_with("/.claude-studio"), "{folder}");
    // The browser may still be on the other one.
    assert!(label(cx, "sign-in-hint").is_some_and(|hint| hint.contains("First account")));

    click(&shell, "sign-in-pasted", cx);
    cx.simulate_input("pasted-0042");
    click(&shell, "sign-in-send-code", cx);
    until(&shell, cx, "it is signed in", |cx| {
        !present(cx, "sign-in-pasted")
            && present(cx, "account-claude-Studio")
            && !present(cx, "account-signs-in-claude-Studio")
    });
    // On its own folder, and the first one was left as it was.
    assert!(PathBuf::from(&folder).join(".credentials.json").exists());
    assert_eq!(accounts(&user)[0]["signed_in"], true);
}

#[gpui_kit::test]
fn a_name_already_taken_is_said_under_the_field(cx: &mut TestAppContext) {
    let user = user();
    added(&user, "Work", true);
    let (shell, cx) = on_programs(&user, cx);
    click(&shell, "account-new-claude", cx);
    until(&shell, cx, "the dialog", |cx| present(cx, "account-name"));
    type_over(&shell, cx, "account-name", "Work");
    click(&shell, "account-add", cx);
    until(&shell, cx, "the refusal", |cx| present(cx, "account-error"));
    assert!(present(cx, "account-name"), "the dialog stays");
}

#[gpui_kit::test]
fn an_account_is_shown_by_the_name_it_is_given(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = on_programs(&user, cx);
    assert_eq!(
        label(cx, "account-claude-Default").as_deref(),
        Some("First account")
    );
    // The first one cannot be removed, and can be named.
    click(&shell, "account-more-claude-Default", cx);
    assert!(!present(cx, "remove-account-claude-Default"));
    click(&shell, "name-account-claude-Default", cx);
    until(&shell, cx, "the dialog", |cx| present(cx, "account-name"));
    assert!(label(cx, "account-place").is_some_and(|place| place.ends_with(".claude")));
    type_over(&shell, cx, "account-name", "Personal");
    click(&shell, "account-add", cx);
    says(&shell, cx, "account-claude-Default", "Personal");
    // Its key does not move.
    assert_eq!(accounts(&user)[0]["name"], "Default");
    assert_eq!(accounts(&user)[0]["shown"], "Personal");
}

#[gpui_kit::test]
fn a_program_that_signs_in_in_a_terminal_gives_the_line_to_paste(cx: &mut TestAppContext) {
    let user = user();
    let opencode = user.path("sign-in-bin/opencode");
    std::fs::write(&opencode, "#!/bin/sh\necho 1.19.0\n").unwrap();
    let runs = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&opencode, runs).unwrap();
    let (shell, cx) = on_programs(&user, cx);
    until(&shell, cx, "OpenCode's row", |cx| {
        present(cx, "provider-row-opencode")
    });
    let account =
        json!({"name": "Default", "folder": "/srv/one", "signed_in": false, "active": true});
    show(
        &shell,
        cx,
        vec![listed(
            "opencode",
            "OpenCode",
            json!({"login": {"present": false}, "accounts": [account]}),
        )],
    );
    click(&shell, "sign-in-opencode", cx);
    assert_eq!(
        label(cx, "sign-in-terminal-line").as_deref(),
        Some("opencode auth login")
    );
    assert!(!present(cx, "sign-in-address"));
}

// ── Code and tickets ───────────────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn code_and_tickets_says_each_state_and_who_needs_it(cx: &mut TestAppContext) {
    let user = user().with_sign_in_programs(&["gh", "acli", "bkt"]);
    user.sign_in_script("gh", json!({"signed_in": true}));
    user.sign_in_script("acli", json!({"signed_in": false}));
    let (shell, cx) = on_programs(&user, cx);
    assert_eq!(
        label(cx, "forges-title").as_deref(),
        Some("Code and tickets")
    );
    // By the names people know, never the command's.
    for (program, name) in [
        ("gh", "GitHub"),
        ("acli", "Jira"),
        ("bkt", "Bitbucket"),
        ("glab", "GitLab"),
    ] {
        assert_eq!(
            label(cx, &format!("sign-in-row-{program}")).as_deref(),
            Some(name)
        );
    }
    says(
        &shell,
        cx,
        "sign-in-state-gh",
        "Signed in as s*** on github.com",
    );
    says(&shell, cx, "sign-in-state-acli", "Not signed in");
    says(&shell, cx, "sign-in-state-glab", "Not on this machine");
    settle(&shell, cx);
    assert!(present(cx, "sign-in-acli"));
    assert!(present(cx, "sign-in-set-up-glab"));
    assert!(!present(cx, "sign-in-gh"));

    // Signing out is asked once.
    click(&shell, "forge-more-gh", cx);
    click(&shell, "sign-out-gh", cx);
    until(&shell, cx, "the question", |cx| {
        present(cx, "sign-out-action")
    });
    click(&shell, "sign-out-action", cx);
    says(&shell, cx, "sign-in-state-gh", "Not signed in");
}

#[gpui_kit::test]
fn a_forge_that_could_not_be_checked_is_checked_again_and_never_signed_in(cx: &mut TestAppContext) {
    let user = user().with_sign_in_programs(&["gh"]);
    user.sign_in_script(
        "gh",
        json!({"status_fail": "error connecting to api.github.com"}),
    );
    let (shell, cx) = on_programs(&user, cx);
    until(&shell, cx, "the check ended", |cx| {
        present(cx, "sign-in-check-gh")
    });
    settle(&shell, cx);
    assert!(
        label(cx, "sign-in-state-gh").is_some_and(|said| said.starts_with("Could not check")),
        "{:?}",
        label(cx, "sign-in-state-gh")
    );
    assert!(!present(cx, "sign-in-gh"));
}

// ── The page ───────────────────────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn a_program_is_turned_off_and_on_again(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = on_programs(&user, cx);
    assert!(present(cx, "account-claude-Default"));
    click(&shell, "provider-switch-claude", cx);
    says(
        &shell,
        cx,
        "provider-state-claude",
        "Off. What already runs goes on",
    );
    until(&shell, cx, "its accounts fold away", |cx| {
        !present(cx, "account-claude-Default")
    });
    click(&shell, "provider-switch-claude", cx);
    until(&shell, cx, "they are back", |cx| {
        present(cx, "account-claude-Default")
    });
}

#[gpui_kit::test]
fn programs_draws_no_frame_at_rest(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = on_programs(&user, cx);
    let mut quiet = 0;
    for _ in 0..2000 {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        quiet = if asked == 0 { quiet + 1 } else { 0 };
        if quiet >= 80 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(quiet >= 80, "the page never stopped asking for frames");
    cx.update(|window, _| window.reset_layout_stats());
    let mut asked = 0;
    for _ in 0..600 {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        asked += cx.update(|window, cx| window.simulate_next_frame(cx));
    }
    let drawn = cx.update(|window, _| window.layout_stats().frames);
    assert_eq!((drawn, asked), (0, 0), "(frames drawn, frames asked)");
}

//! What bots and sessions use, in the page of the settings (#2705): the vault, the memory and the
//! local services, each a subject (`docs/reference/gpui.md`, "A subject of the settings"). On
//! GPUI's test platform in front of a real daemon in temporary folders, its keyring in memory; the
//! services are the fake development server. No window opens on a screen.

use crate::common::{self, User};
use crate::remote::{Machine, pc_and_server_on};
use crate::window_any_machine::{self, click, present, runner, settle, step, until};

use std::sync::Arc;
use std::time::{Duration, Instant};

use flottille_window::Shell;
use flottille_window::services::ServicesPage;
use flottille_window::settings::frame::SettingsAsPage;
use flottille_window::vault::VaultSection;
use gpui_design_system::omarchy::Environment;
use gpui_kit::base::input::InputState;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

const SECRET: &str = "s3cret-of-the-test";

/// A user with the fake server in a folder of the test's own.
fn user() -> User {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    with_server(&user);
    user
}

fn with_server(user: &User) {
    std::fs::create_dir_all(user.path("bin")).unwrap();
    std::os::unix::fs::symlink(common::fake_server(), user.path("bin/fake-server")).unwrap();
}

/// A service of `user`'s machine, the fake server run with `does`.
fn service(user: &User, name: &str, does: &str, needs: &[&str]) -> String {
    let folder = user.path(&format!("home/tools/{name}"));
    std::fs::create_dir_all(&folder).unwrap();
    format!(
        "[services.{name}]\nfolder = \"{}\"\nline = \"{} {does}\"\nneeds = {}\nready = {{ line = \"listening on\" }}\n",
        folder.display(),
        user.path("bin/fake-server").display(),
        json!(needs)
    )
}

fn services(user: &User, all: &[String]) {
    std::fs::write(user.path("config/flottille/services.toml"), all.concat()).unwrap();
}

/// The project `app`, whose task `api` starts `needs` first and runs on.
fn project(user: &User, needs: &[&str]) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let line = format!("{} --listen 0", user.path("bin/fake-server").display());
    user.call(
        "task.add",
        json!({"project": "app", "name": "api", "line": line, "serve": true, "needs": needs}),
    )
    .unwrap();
}

/// A window whose settings are the page, open on `subject`.
fn window<'a>(
    user: &User,
    subject: &str,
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
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1440.), px(1200.)));
    until(&shell, cx, "the daemon is read", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).read())
    });
    open(&shell, subject, cx);
    (shell, cx)
}

fn open(shell: &Entity<Shell>, subject: &str, cx: &mut VisualTestContext) {
    click(shell, "settings", cx);
    click(shell, &format!("settings-subject-{subject}"), cx);
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn top(cx: &mut VisualTestContext, id: &str) -> gpui_kit::Pixels {
    let id = id.to_owned();
    cx.update(|window, _| window.find(id).bounds().top())
}

fn says(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, words: &str) {
    until(shell, cx, &format!("{id} says {words:?}"), |cx| {
        label(cx, id).as_deref() == Some(words)
    });
    settle(shell, cx);
}

fn typed(field: Entity<InputState>, text: &str, cx: &mut VisualTestContext) {
    let text = text.to_owned();
    cx.update(|window, cx| field.update(cx, |field, cx| field.set_value(text, window, cx)));
}

// ── The vault ──────────────────────────────────────────────────────────────────────────────────

fn vault(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<VaultSection> {
    shell.read_with(cx, |shell, cx| shell.vault(cx))
}

fn secret(section: &Entity<VaultSection>, cx: &mut VisualTestContext) -> (String, bool) {
    section.read_with(cx, |section, cx| {
        let field = section.secret_field().unwrap().read(cx);
        (field.value().to_string(), field.presentation().is_masked())
    })
}

#[gpui_kit::test]
fn a_secret_is_never_shown_again_once_kept(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, "vault", cx);
    until(&shell, cx, "the empty vault says so", |cx| {
        present(cx, "no-vault")
    });
    settle(&shell, cx);

    click(&shell, "add-first-vault-entry", cx);
    assert_eq!(label(cx, "vault-modal-title").as_deref(), Some("Add a key"));
    let section = vault(&shell, cx);
    let name = section.read_with(cx, |s, _| s.name_field().unwrap().clone());
    let key = section.read_with(cx, |s, _| s.secret_field().unwrap().clone());
    typed(name, "staging", cx);
    typed(key, SECRET, cx);
    assert_eq!(
        secret(&section, cx),
        (SECRET.to_owned(), true),
        "typed in a masked field"
    );
    click(&shell, "save-vault-entry", cx);
    assert_eq!(secret(&section, cx).0, "", "it left the field");
    until(&shell, cx, "the key is listed", |cx| {
        present(cx, "vault-staging")
    });
    settle(&shell, cx);
    assert!(!present(cx, "no-vault"));

    // Opened again, its field is empty, and says that empty keeps it.
    click(&shell, "vault-staging", cx);
    until(&shell, cx, "its form opens", |cx| {
        section.read_with(cx, |s, _| s.is_open())
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, "vault-modal-title").as_deref(),
        Some("Change staging")
    );
    assert_eq!(secret(&section, cx), (String::new(), true));
    let what_for = section.read_with(cx, |s, _| s.description_field().unwrap().clone());
    typed(what_for, "Tries what a visitor sees", cx);
    click(&shell, "save-vault-entry", cx);
    says(
        &shell,
        cx,
        "vault-staging-line",
        "Tries what a visitor sees",
    );
    // Nothing the window is given holds it.
    let listed = user.call("vault.list", json!({})).unwrap();
    assert!(!listed.to_string().contains(SECRET), "{listed}");
}

#[gpui_kit::test]
fn one_add_a_key_for_the_page_and_who_may_use_it_right_after_the_key(cx: &mut TestAppContext) {
    let user = user();
    project(&user, &[]);
    user.call(
        "vault.set",
        json!({"name": "npm", "secret": SECRET, "description": "Publishing"}),
    )
    .unwrap();
    user.call(
        "vault.set",
        json!({"name": "admin", "secret": SECRET, "project": "app", "group": "Test accounts",
            "url": ["https://staging.example.test", "https://sso.example.test"],
            "username": "admin@example.test"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, "vault", cx);
    until(&shell, cx, "the keys are listed", |cx| {
        present(cx, "vault-npm") && present(cx, "vault-admin")
    });
    settle(&shell, cx);

    // Every project's, then one's in its group, with its first address and how many more.
    assert!(top(cx, "add-vault-entry") < top(cx, "vault-part-every-title"));
    assert!(top(cx, "vault-npm") < top(cx, "vault-part-some-title"));
    assert!(top(cx, "vault-part-some-title") < top(cx, "vault-admin"));
    assert!(present(cx, "vault-group-some-test accounts"));
    assert_eq!(
        label(cx, "vault-admin-line").as_deref(),
        Some("staging.example.test +1")
    );

    // One button for the page: neither part has its own.
    assert!(!present(cx, "add-first-vault-entry"));
    click(&shell, "add-vault-entry", cx);
    let order = [
        "vault-name-field",
        "vault-secret-field",
        "vault-project-field",
        "vault-username-field",
        "vault-description-field",
        "vault-url-field",
        "vault-uses-field",
        "vault-group-field",
    ]
    .map(|id| (top(cx, &format!("{id}-label")), id));
    assert!(order.is_sorted(), "{order:?}");
}

#[gpui_kit::test]
fn a_key_removed_says_what_stops_with_it(cx: &mut TestAppContext) {
    let user = user();
    user.call(
        "vault.set",
        json!({"name": "notes-key", "secret": SECRET, "for": ["connection:notes"]}),
    )
    .unwrap();
    let (shell, cx) = window(&user, "vault", cx);
    until(&shell, cx, "the key is listed", |cx| {
        present(cx, "vault-notes-key")
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, "vault-notes-key-line").as_deref(),
        Some("for the connection notes alone")
    );
    click(&shell, "vault-more-notes-key", cx);
    click(&shell, "remove-vault-notes-key", cx);
    let said = label(cx, "vault-removal-sentence").unwrap();
    assert!(
        said.contains("the connection notes can no longer start"),
        "{said}"
    );
    click(&shell, "vault-removal-action", cx);
    until(&shell, cx, "it is gone", |_| {
        user.call("vault.list", json!({})).unwrap()["entries"] == json!([])
    });
}

// ── The memory ─────────────────────────────────────────────────────────────────────────────────

fn memory(user: &User) -> Value {
    user.call("memory.settings", json!({})).unwrap()
}

/// The memory was read, its settings before its kinds, which are folded: they can be changed.
fn memory_read(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    assert!(!present(cx, "memory-type-decision"));
    click(shell, "memory-kinds", cx);
    until(shell, cx, "the kinds are listed", |cx| {
        present(cx, "memory-type-decision")
    });
    settle(shell, cx);
}

/// Chooses `option` in the list of `select`.
fn choose(shell: &Entity<Shell>, select: &str, option: &str, cx: &mut VisualTestContext) {
    click(shell, select, cx);
    click(shell, &format!("{select}-{option}"), cx);
}

#[gpui_kit::test]
fn a_value_of_the_memory_is_chosen_at_once(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, "memory", cx);
    memory_read(&shell, cx);

    choose(&shell, "memory-given-choice", "1200", cx);
    until(&shell, cx, "30 lines are given", |_| {
        memory(&user)["digest"] == 1200
    });
    choose(&shell, "memory-keep-choice", "90", cx);
    until(&shell, cx, "notes are kept 90 days", |_| {
        memory(&user)["keep"]["recorded_days"] == 90
    });
    settle(&shell, cx);

    // Any other number is typed in the dialog, the last choice of the list, in sight.
    choose(&shell, "memory-given-choice", "other", cx);
    let page = shell.read_with(cx, |shell, cx| {
        let settings = shell.main().read(cx).settings_page().unwrap();
        settings.read(cx).memory().clone()
    });
    let field = page.read_with(cx, |page, _| page.input("memory-given-tokens").unwrap());
    typed(field, "250", cx);
    click(&shell, "memory-given-save", cx);
    until(&shell, cx, "it is given that much", |_| {
        memory(&user)["digest"] == 250
    });
}

#[gpui_kit::test]
fn the_two_caps_of_the_memory_are_folded_and_a_search_unfolds_them(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, "memory", cx);
    memory_read(&shell, cx);
    assert!(!present(cx, "memory-limit-session-name"));

    click(&shell, "settings-search", cx);
    cx.simulate_input("notes in one project");
    settle(&shell, cx);
    cx.simulate_keystrokes("enter");
    settle(&shell, cx);
    assert!(present(cx, "memory-limit-session-name") && present(cx, "memory-limit-project-name"));
    choose(&shell, "memory-notes-choice", "50", cx);
    choose(&shell, "memory-entries-choice", "5000", cx);
    until(&shell, cx, "both caps are kept", |_| {
        let keep = &memory(&user)["keep"];
        keep["notes"] == 50 && keep["entries"] == 5000
    });
}

// ── The local services ─────────────────────────────────────────────────────────────────────────

fn services_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<ServicesPage> {
    shell.read_with(cx, |shell, cx| {
        let settings = shell.main().read(cx).settings_page().unwrap();
        settings.read(cx).services().clone()
    })
}

#[gpui_kit::test]
fn stopping_a_service_that_others_need_says_which(cx: &mut TestAppContext) {
    let user = user();
    services(
        &user,
        &[
            service(&user, "db", "--listen 0", &[]),
            service(&user, "auth", "--listen 0", &["db"]),
        ],
    );
    project(&user, &["db"]);
    user.call("service.start", json!({"name": "auth"})).unwrap();
    user.call("task.run", json!({"project": "app", "name": "api"}))
        .unwrap();
    let (shell, cx) = window(&user, "services", cx);
    says(&shell, cx, "service-words-db", "On");
    // The links between services, and with the tasks.
    click(&shell, "service-auth", cx);
    assert_eq!(
        label(cx, "service-needs-auth").as_deref(),
        Some("Starts first db")
    );
    click(&shell, "service-db", cx);
    until(&shell, cx, "the api that runs is said", |cx| {
        label(cx, "service-needed-db").as_deref() == Some("Used by api of app, running")
    });
    until(&shell, cx, "what needs it now is read", |cx| {
        services_page(&shell, cx).read_with(cx, |page, _| {
            let mut listed = page.services().into_iter().flatten();
            listed.any(|info| info.name == "db" && info.needed_now.len() == 2)
        })
    });

    click(&shell, "service-stop-db", cx);
    let said = label(cx, "service-stopping-sentence").unwrap();
    assert!(
        said.contains("app's api") && said.contains("auth"),
        "{said}"
    );
    click(&shell, "service-stopping-cancel", cx);
    assert_eq!(label(cx, "service-words-db").as_deref(), Some("On"));

    click(&shell, "service-stop-db", cx);
    click(&shell, "service-stopping-action", cx);
    says(&shell, cx, "service-words-db", "Off");
    says(&shell, cx, "service-words-auth", "On, without db");
}

#[gpui_kit::test]
fn removing_one_that_a_task_needs_says_which_tasks(cx: &mut TestAppContext) {
    let user = user();
    services(
        &user,
        &[
            service(&user, "db", "--listen 0", &[]),
            service(&user, "mail", "--listen 0", &[]),
        ],
    );
    project(&user, &["db"]);
    let (shell, cx) = window(&user, "services", cx);
    says(&shell, cx, "service-words-db", "Off");

    click(&shell, "service-more-db", cx);
    click(&shell, "remove-service-db", cx);
    assert_eq!(
        label(cx, "service-removal-title").as_deref(),
        Some("db is still needed")
    );
    let why = label(cx, "service-removal-refused").unwrap();
    assert!(why.contains("api of app"), "{why}");
    click(&shell, "service-removal-action", cx);
    click(&shell, "service-removal-cancel", cx);
    assert!(present(cx, "service-db"), "it cannot be removed");

    // One nothing needs goes, once asked.
    click(&shell, "service-more-mail", cx);
    click(&shell, "remove-service-mail", cx);
    assert!(label(cx, "service-removal-refused").is_none());
    click(&shell, "service-removal-action", cx);
    until(&shell, cx, "it is gone", |cx| !present(cx, "service-mail"));
}

#[gpui_kit::test]
fn what_a_service_says_is_followed_at_the_right_and_searched(cx: &mut TestAppContext) {
    let user = user();
    let does = "--print index-built --wait 6000 --print last-word --listen 0";
    services(&user, &[service(&user, "db", does, &[])]);
    let (shell, cx) = window(&user, "services", cx);
    says(&shell, cx, "service-words-db", "Off");
    click(&shell, "service-start-db", cx);
    click(&shell, "service-db", cx);
    until(&shell, cx, "its line shows what it said last", |cx| {
        label(cx, "service-last-db").as_deref() == Some("index-built")
    });

    settle(&shell, cx);
    click(&shell, "service-output-db", cx);
    assert_eq!(
        label(cx, "service-said-title").as_deref(),
        Some("What db says")
    );
    let (panel, frame) = cx.update(|window, _| {
        (
            window.find("service-said").bounds(),
            window.find("settings-frame").bounds(),
        )
    });
    assert!(
        panel.right() == frame.right() && panel.left() > frame.center().x,
        "it stands at the right: {panel:?} in {frame:?}"
    );
    // Followed live, on the line and in the panel.
    until(&shell, cx, "what it says next comes", |cx| {
        label(cx, "service-said-line-1").as_deref() == Some("last-word")
    });
    until(&shell, cx, "it is on", |cx| {
        label(cx, "service-words-db").as_deref() == Some("On")
            && label(cx, "service-said-count").as_deref() == Some("3 lines")
    });

    // Nothing more comes: it is still read, and no frame is drawn. Before the field is clicked,
    // whose caret blinks.
    let page = services_page(&shell, cx);
    let (mut quiet, began) = (0, Instant::now());
    while quiet < 80 {
        assert!(began.elapsed() < Duration::from_secs(60), "never at rest");
        step(&shell, cx);
        let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        quiet = if asked == 0 { quiet + 1 } else { 0 };
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.update(|window, _| window.reset_layout_stats());
    let mut drawn = Vec::new();
    for n in 0..400 {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if cx.update(|window, _| window.layout_stats().frames) as usize > drawn.len() {
            drawn.push(n);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(page.read_with(cx, |page, _| page.follows_output()));
    assert!(
        drawn.is_empty(),
        "frames drawn while nothing came: {drawn:?}"
    );

    // Searched, whatever the case.
    click(&shell, "service-said-find", cx);
    cx.simulate_input("LAST");
    settle(&shell, cx);
    assert!(present(cx, "service-said-line-1"));
    assert!(!present(cx, "service-said-line-0") && !present(cx, "service-said-line-2"));
    assert_eq!(
        label(cx, "service-said-count").as_deref(),
        Some("1 of 3 lines")
    );
    cx.simulate_input("zzzz");
    settle(&shell, cx);
    assert_eq!(
        label(cx, "service-said-nothing").as_deref(),
        Some("Not said.")
    );
    click(&shell, "service-said-find-clear", cx);
    assert!(present(cx, "service-said-line-0"));

    // Closed, and the subject left, nothing more is read.
    click(&shell, "service-said-close", cx);
    assert!(!present(cx, "service-said"));
    click(&shell, "settings-subject-vault", cx);
    assert!(!page.read_with(cx, |page, _| page.follows_output()));
}

#[gpui_kit::test]
fn another_machine_s_services_are_started_from_its_settings(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(runner()), runner());
    for (user, name) in [(&pc.user, "mail"), (&server.user, "db")] {
        with_server(user);
        services(user, &[service(user, name, "--listen 0", &[])]);
    }
    cx.update(|cx| cx.set_global(SettingsAsPage(true)));
    let (shell, cx) = window_any_machine::window(&pc, cx);
    open(&shell, "services", cx);
    says(&shell, cx, "service-words-mail", "Off");

    click(&shell, "settings-machine", cx);
    click(&shell, "settings-machine-server", cx);
    says(&shell, cx, "service-words-db", "Off");
    assert!(!present(cx, "service-mail"), "each machine has its own");
    click(&shell, "service-start-db", cx);
    says(&shell, cx, "service-words-db", "On");
    let state = |user: &User, name: &str| {
        user.call("service.show", json!({"name": name})).unwrap()["state"].clone()
    };
    assert_eq!(state(&server.user, "db"), "ready");
    // What changes there without the window comes too.
    server
        .user
        .call("service.stop", json!({"name": "db"}))
        .unwrap();
    says(&shell, cx, "service-words-db", "Off");
    assert_eq!(state(&pc.user, "mail"), "stopped");
}

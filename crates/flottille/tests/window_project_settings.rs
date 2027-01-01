//! The project's Settings in five tabs (#703, `docs/design.md` §10, `docs/reference/gpui.md` rules
//! 13 and 14): Repositories (with the tracker), Workspaces, Tasks, Instructions and Features, the
//! Features tab a list that opens a page for each project-scoped feature. On GPUI's test platform
//! in front of a real daemon in temporary folders. No window opens on a screen.

use crate::common;

use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use flottille_window::project_settings::{ProjectSettingsPage, Reveal};
use flottille_window::providers::next_read;
use flottille_window::settings::SettingsPage;
use flottille_window::shell::Selection;
use gpui_design_system::omarchy::Environment;
use gpui_kit::base::input::Backspace;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Focusable as _, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_providers();
    user.provider_script(
        "claude",
        json!({"models": ["fake-small", "fake-large"], "efforts": ["low", "high"]}),
    );
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// A project over a throwaway repository.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    window_on(user, Arc::new(user.connector()), cx)
}

/// The window's connection to the daemon of `user`, through a relay that answers the methods
/// `slow` name only after `by`, as a loaded runner does. Any other request goes through at once.
fn delayed(user: &User, slow: &'static [&'static str], by: Duration) -> Connect {
    let real = user.connector();
    Arc::new(move || {
        let daemon = real()?;
        let (window, mut relay) = UnixStream::pair()?;
        let asked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (mut to_daemon, mut from_daemon, mut to_window) =
            (daemon.try_clone()?, daemon, relay.try_clone()?);
        let said = asked.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 65536];
            while let Ok(n @ 1..) = relay.read(&mut buf) {
                let text = String::from_utf8_lossy(&buf[..n]);
                if slow
                    .iter()
                    .any(|method| text.contains(&format!("\"{method}\"")))
                {
                    said.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                if to_daemon.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            let _ = to_daemon.shutdown(Shutdown::Write);
        });
        std::thread::spawn(move || {
            let mut buf = [0u8; 65536];
            while let Ok(n @ 1..) = from_daemon.read(&mut buf) {
                if asked.load(std::sync::atomic::Ordering::SeqCst) {
                    std::thread::sleep(by);
                }
                if to_window.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            let _ = to_window.shutdown(Shutdown::Both);
        });
        Ok(window)
    })
}

fn window_on<'a>(
    user: &User,
    connect: Connect,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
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
        cx.executor().advance_clock(Duration::from_millis(50));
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

fn top(cx: &mut VisualTestContext, id: &str) -> f32 {
    let id = id.to_owned();
    cx.update(|window, _| f32::from(window.find(id).bounds().origin.y))
}

fn left(cx: &mut VisualTestContext, id: &str) -> f32 {
    let id = id.to_owned();
    cx.update(|window, _| f32::from(window.find(id).bounds().origin.x))
}

/// How far an element that carries its fade says it is (0 to 1).
fn faded_by(cx: &mut VisualTestContext, id: &str) -> Option<f32> {
    cx.update(|_, _| gpui_design_system::seen::seen(id.to_owned()))
}

/// The window's clock and frames going on for `by`, with no wait for the daemon.
fn run_for(by: Duration, cx: &mut VisualTestContext) {
    let mut gone = Duration::ZERO;
    while gone < by {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        gone += Duration::from_millis(16);
    }
}

fn click(cx: &mut VisualTestContext, id: &str) {
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

/// The project's settings, once the daemon answered each of their sections.
fn open_settings(
    shell: &Entity<Shell>,
    project: &str,
    cx: &mut VisualTestContext,
) -> Entity<ProjectSettingsPage> {
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings(project.into()), window, cx)
    });
    until(shell, cx, "the project's settings are read", |cx| {
        shell
            .read_with(cx, |s, cx| {
                s.main().read(cx).project_settings_page().cloned()
            })
            .is_some_and(|page| {
                page.read_with(cx, |page, cx| {
                    page.name() == project && page.is_loaded() && page.has_read(cx)
                })
            })
    });
    settle(cx);
    shell
        .read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
        .unwrap()
}

fn tab(cx: &mut VisualTestContext, key: &str) {
    click(cx, &format!("project-settings-subject-{key}"));
}

fn turn(user: &User, name: &str, enabled: bool, project: Option<&str>) {
    user.call(
        "extension.set",
        json!({"name": name, "enabled": enabled, "project": project}),
    )
    .unwrap();
}

#[gpui_kit::test]
fn the_project_row_menu_opens_its_settings(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project's row is listed", |cx| {
        present(cx, "project-app")
    });
    settle(cx);
    cx.update(|window, cx| window.right_click("project-app", cx));
    settle(cx);
    // Settings… comes first, before Hide on this machine.
    let (settings, hide) = cx.update(|window, _| {
        (
            window.find("project-open-settings-app").bounds(),
            window.find("project-hide-app").bounds(),
        )
    });
    assert!(settings.top() < hide.top(), "Settings… first");
    assert_eq!(
        label(cx, "project-open-settings-app-label").as_deref(),
        Some("Settings…")
    );
    click(cx, "project-open-settings-app");
    until(&shell, cx, "the project's settings are open", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_settings_page()
                .is_some_and(|page| page.read(cx).name() == "app")
        })
    });
    settle(cx);
    assert!(visible(cx, "project-settings-subject-title"));
}

#[gpui_kit::test]
fn a_step_s_time_limit_is_a_duration(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, "app", cx);
    tab(cx, "workspaces");

    click(cx, "add-setup");
    click(cx, "setup-kind");
    assert!(visible(cx, "setup-kind"), "the form is open");
    click(cx, "setup-kind-run");
    assert!(
        present(cx, "setup-value-field-label"),
        "a run has its command line"
    );
    assert!(present(cx, "setup-limit-field-label"), "and a time limit");
    assert!(
        present(cx, "setup-limit"),
        "the limit is a select, not a field of seconds"
    );
    assert_eq!(
        label(cx, "setup-limit-field-label").as_deref(),
        Some("Time limit")
    );
    // Its list fades in, durations in words.
    click(cx, "setup-limit");
    assert_eq!(label(cx, "setup-limit-600").as_deref(), Some("10 min"));
    click(cx, "setup-limit-600");

    let value = shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .project_settings_page()
            .unwrap()
            .read(cx)
            .setup()
            .read(cx)
            .value_field()
            .unwrap()
            .clone()
    });
    cx.update(|window, cx| value.update(cx, |f, cx| f.set_value("npm ci", window, cx)));
    click(cx, "save-setup");
    until(&shell, cx, "the step is listed", |cx| {
        present(cx, "setup-step-1")
    });
    settle(cx);
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(file.contains("time_limit = 600"), "{file}");
    // The row says it in words, and where it is done.
    assert_eq!(
        label(cx, "setup-step-1-line").as_deref(),
        Some("in the project folder · stops after 10 min")
    );
}

#[gpui_kit::test]
fn the_teardown_part_adds_a_step_with_its_label_box_and_failure(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, "app", cx);
    tab(cx, "workspaces");
    assert!(visible(cx, "teardown-title"), "the Teardown part is shown");
    assert!(
        top(cx, "teardown-title") > top(cx, "setup-title"),
        "under the setup"
    );
    assert!(visible(cx, "no-teardown"));

    click(cx, "add-teardown");
    assert!(visible(cx, "teardown-label-field-label"), "a label to give");
    // A teardown runs a line or a task: what copies or links is not offered.
    click(cx, "teardown-kind");
    assert!(present(cx, "teardown-kind-run"));
    assert!(present(cx, "teardown-kind-task"));
    assert!(!present(cx, "teardown-kind-copy"));
    click(cx, "teardown-kind-run");
    assert!(visible(cx, "teardown-checked"), "its default box");
    // Unchecked by default, and blocking the removal when it fails.
    click(cx, "teardown-checked");
    click(cx, "teardown-failure");
    click(cx, "teardown-failure-block");

    let (label_field, value) = shell.read_with(cx, |s, cx| {
        let page = s.main().read(cx).project_settings_page().unwrap().read(cx);
        let section = page.teardown().read(cx);
        (
            section.label_field().unwrap().clone(),
            section.value_field().unwrap().clone(),
        )
    });
    cx.update(|window, cx| {
        label_field.update(cx, |f, cx| f.set_value("Drop the database", window, cx));
        value.update(cx, |f, cx| f.set_value("tools/db own --drop", window, cx));
    });
    click(cx, "save-teardown");
    until(&shell, cx, "the step is listed", |cx| {
        present(cx, "teardown-step-1")
    });
    settle(cx);

    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(
        file.contains(
            "[[teardown]]\nlabel = \"Drop the database\"\nchecked = false\nrun = \"tools/db own \
             --drop\"\non_failure = \"block\""
        ),
        "{file}"
    );
    assert!(!file.contains("[[setup]]"), "the setup was touched: {file}");
    assert_eq!(
        label(cx, "teardown-step-1").as_deref(),
        Some("Drop the database")
    );
    assert_eq!(
        label(cx, "teardown-step-1-line").as_deref(),
        Some(
            "Run tools/db own --drop · in the project folder · unchecked by default · blocks \
             the removal when it fails"
        )
    );
    assert!(!present(cx, "setup-step-1"), "the setup lists none");
}

#[gpui_kit::test]
fn the_setup_section_edits_a_step_s_label_and_box(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, "app", cx);
    tab(cx, "workspaces");

    click(cx, "add-setup");
    assert!(visible(cx, "setup-label-field-label"), "a label to give");
    assert!(visible(cx, "setup-checked"), "its default box");
    assert!(
        !present(cx, "setup-failure-field-label"),
        "a setup step's failure is no choice"
    );
    click(cx, "setup-kind");
    click(cx, "setup-kind-run");
    // Unchecked by default: a creation runs it only when chosen.
    click(cx, "setup-checked");
    let (label_field, value) = shell.read_with(cx, |s, cx| {
        let page = s.main().read(cx).project_settings_page().unwrap().read(cx);
        let section = page.setup().read(cx);
        (
            section.label_field().unwrap().clone(),
            section.value_field().unwrap().clone(),
        )
    });
    cx.update(|window, cx| {
        label_field.update(cx, |f, cx| f.set_value("Own database", window, cx));
        value.update(cx, |f, cx| f.set_value("tools/db own", window, cx));
    });
    click(cx, "save-setup");
    until(&shell, cx, "the step is listed", |cx| {
        present(cx, "setup-step-1")
    });
    settle(cx);

    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(
        file.contains(
            "[[setup]]\nlabel = \"Own database\"\nchecked = false\nrun = \"tools/db own\""
        ),
        "{file}"
    );
    assert_eq!(label(cx, "setup-step-1").as_deref(), Some("Own database"));
    assert_eq!(
        label(cx, "setup-step-1-line").as_deref(),
        Some("Run tools/db own · in the project folder · unchecked by default")
    );

    // Edited, the form holds its label and its box; checked again, the file says nothing of it.
    click(cx, "setup-step-1");
    assert_eq!(
        label_field.read_with(cx, |f, _| f.value().to_string()),
        "Own database"
    );
    assert!(
        cx.update(|window, _| window.find("setup-checked").selected()) != Some(true),
        "its box as saved"
    );
    click(cx, "setup-checked");
    click(cx, "save-setup");
    until(&shell, cx, "the step is saved", |cx| {
        label(cx, "setup-step-1-line").as_deref()
            == Some("Run tools/db own · in the project folder")
    });
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(!file.contains("checked"), "{file}");
}

#[gpui_kit::test]
fn the_global_page_names_a_project_that_turns_it_off(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "notes-app");
    project(&user, "shop");
    turn(&user, "review", true, None);
    let (shell, cx) = window(&user, cx);
    shell.update_in(cx, |s, window, cx| s.open(Selection::Settings, window, cx));
    until(&shell, cx, "the settings are in", |cx| {
        present(cx, "settings-subject-reviews")
    });
    click(cx, "settings-subject-reviews");
    until(&shell, cx, "its page is in", |cx| {
        visible(cx, "review-switch")
    });
    settle(cx);
    assert!(
        !present(cx, "review-projects"),
        "no line while every project follows"
    );

    turn(&user, "review", false, Some("notes-app"));
    until(&shell, cx, "the line names the project", |cx| {
        settle(cx);
        label(cx, "review-projects").is_some()
    });
    assert_eq!(
        label(cx, "review-projects").as_deref(),
        Some("notes-app turns it off")
    );
    // The project is a link: its settings open on its reviews.
    click(cx, "review-projects-notes-app");
    until(&shell, cx, "the project's settings open on it", |cx| {
        shell
            .read_with(cx, |s, cx| {
                s.main().read(cx).project_settings_page().cloned()
            })
            .is_some_and(|page| page.read_with(cx, |page, _| page.name() == "notes-app"))
            && label(cx, "project-settings-subject-title").as_deref() == Some("Their pull requests")
    });
}

#[gpui_kit::test]
fn a_project_s_rules_show_no_save_at_rest_and_one_once_they_are_changed(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    let page = open_settings(&shell, "app", cx);
    tab(cx, "told");
    let editor = page.read_with(cx, |page, _| page.rules().clone());
    until(&shell, cx, "the rules are shown", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some())
    });
    settle(cx);
    assert!(!present(cx, "rules-save-app"), "no Save at rest");

    let field = editor
        .read_with(cx, |editor, _| editor.field().cloned())
        .unwrap();
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.set_value("Name branches feat/<n>.", window, cx)
        })
    });
    cx.run_until_parked();
    settle(cx);
    assert!(visible(cx, "rules-save-app"), "Save unfolds once changed");

    cx.update(|window, cx| field.update(cx, |field, cx| field.set_value("", window, cx)));
    cx.run_until_parked();
    settle(cx);
    assert!(
        !present(cx, "rules-save-app"),
        "and folds away once set back"
    );
}

#[gpui_kit::test]
fn the_project_settings_say_why_the_agent_is_not_lent(cx: &mut TestAppContext) {
    // The account's `~/.ssh` is a link, which cannot be kept read-only to runs: the user's SSH
    // agent is then lent to no push.
    let user = user();
    let home = user.path("home");
    std::fs::create_dir_all(user.path("elsewhere")).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::os::unix::fs::symlink(user.path("elsewhere"), home.join(".ssh")).unwrap();
    project(&user, "app");
    let settings = user
        .call("project.settings", json!({"name": "app"}))
        .unwrap();
    let why = settings["pushes_unlent"].as_str().unwrap_or_default();
    assert!(why.contains("is not a folder"), "{settings}");
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, "app", cx);

    assert!(visible(cx, "project-settings-unlent"));
    let said = label(cx, "project-settings-unlent").unwrap_or_default();
    assert!(said.contains("over SSH are refused"), "{said}");
    assert!(said.contains("is not a folder"), "the reason: {said}");
    assert!(said.contains("flottille doctor"), "what to do: {said}");
}

#[gpui_kit::test]
fn the_window_says_why_a_push_is_not_lifted_without_landlock(cx: &mut TestAppContext) {
    // A kernel without Landlock, as a test build can play it: no push the gate lets through is
    // run outside the sandbox, over SSH or not.
    let user = user().with_env("FLOTTILLE_TEST_NO_LANDLOCK", "1");
    project(&user, "app");
    let settings = user
        .call("project.settings", json!({"name": "app"}))
        .unwrap();
    let why = settings["pushes_unlifted"].as_str().unwrap_or_default();
    assert!(why.contains("no Landlock"), "{settings}");
    assert!(
        why.contains("the folder a push runs from"),
        "one sentence, no run of spaces: {why}"
    );
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, "app", cx);

    assert!(visible(cx, "project-settings-unlent"));
    let said = label(cx, "project-settings-unlent").unwrap_or_default();
    assert!(said.contains("No push an agent asks for"), "{said}");
    assert!(
        !said.contains("over SSH"),
        "every push, not SSH's alone: {said}"
    );
    assert!(said.contains("no Landlock"), "the reason: {said}");
    assert!(said.contains("terminal of your own"), "what to do: {said}");
    assert!(said.contains("flottille doctor"), "{said}");
}

#[gpui_kit::test]
fn a_project_s_workspaces_folder_is_edited_in_a_dialog(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    let page = open_settings(&shell, "app", cx);
    tab(cx, "workspaces");
    let folder = page.read_with(cx, |page, _| page.workspaces_folder().clone());
    until(&shell, cx, "the folder is read", |cx| {
        folder.read_with(cx, |folder, _| folder.folder().is_some())
    });
    settle(cx);

    // A folder for this project is typed in a dialog over the project's settings, never on the
    // page.
    click(cx, "workspaces-choice-app-own");
    assert!(
        visible(cx, "workspaces-dialog-app-title"),
        "the dialog opened"
    );
    assert!(
        visible(cx, "workspaces-path-app"),
        "its field is in the dialog"
    );
    let trees = user.path("trees");
    let typed = format!("{}/<project>", trees.display());
    let made = format!("{}/app", trees.display());
    let field = folder
        .read_with(cx, |folder, _| folder.field().cloned())
        .expect("the field is made once the dialog is drawn");
    field.update_in(cx, |field, window, cx| field.set_value(&typed, window, cx));
    settle(cx);
    click(cx, "workspaces-save-app");
    until(&shell, cx, "the project's own folder is kept", |cx| {
        folder.read_with(cx, |folder, _| folder.folder() == Some(made.as_str()))
    });
    settle(cx);
    // The dialog closed; the page says the folder and holds Change, which opens it again.
    assert!(!present(cx, "workspaces-dialog-app-title"), "closed");
    assert!(!present(cx, "workspaces-path-app"), "no field on the page");
    assert_eq!(label(cx, "workspaces-own-app"), Some(typed.clone()));
    click(cx, "workspaces-change-app");
    assert!(visible(cx, "workspaces-dialog-app-title"));
    // Escape closes the dialog first, and the project's settings stay open.
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!present(cx, "workspaces-dialog-app-title"));
    assert!(visible(cx, "project-settings-subject-title"));
    let text = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(
        text.contains(&format!("workspaces_root = \"{typed}\"")),
        "{text}"
    );
}

#[gpui_kit::test]
fn a_project_s_settings_are_read_once_its_commit_checks_and_programs_are(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    // The daemon answers the two reads after the lists the page needs: a loaded runner does.
    let connect = delayed(
        &user,
        &["project.commit_checks", "project.programs"],
        Duration::from_millis(1500),
    );
    let (shell, cx) = window_on(&user, connect, cx);
    let page = open_settings(&shell, "app", cx);
    assert!(
        page.read_with(cx, |page, cx| page.programs().read(cx).checked().is_some()),
        "the programs are read"
    );
    tab(cx, "ends");
    assert!(
        visible(cx, "commit-checks-pre-commit-value-app-."),
        "the commit checks are with their pull requests"
    );
}

#[gpui_kit::test]
fn a_late_save_does_not_close_a_project_s_dialog_opened_since(cx: &mut TestAppContext) {
    use flottille_window::project_settings::Dialog;
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    let page = open_settings(&shell, "app", cx);
    // The window reads an answer only as it is polled: a repository's dialog is saved, then the
    // tracker's is opened.
    page.update_in(cx, |page, window, cx| {
        page.open_repository(".", window, cx);
        page.save_dialog(window, cx);
        assert!(page.dialog().is_some(), "the answer waits");
        page.close_dialog(cx);
        page.open_tracker(window, cx);
    });
    // The save changes nothing one could wait for: its answer has the time to come.
    let since = std::time::Instant::now();
    until(&shell, cx, "a moment", |_| {
        since.elapsed() > std::time::Duration::from_millis(500)
    });
    let dialog = page.read_with(cx, |page, _| page.dialog().cloned());
    assert_eq!(dialog, Some(Dialog::Tracker));

    // The branch prefix's, saved, then opened again.
    let field = page.update_in(cx, |page, window, cx| {
        page.close_dialog(cx);
        page.edit_branch_prefix(window, cx);
        page.branch_prefix_field().cloned().unwrap()
    });
    field.update_in(cx, |f, window, cx| f.set_value("team", window, cx));
    until(&shell, cx, "the repository's save is over", |cx| {
        page.read_with(cx, |page, cx| page.branch_prefix_savable(cx))
    });
    page.update_in(cx, |page, window, cx| {
        page.save_branch_prefix(cx);
        page.close_branch_prefix(cx);
        page.edit_branch_prefix(window, cx);
    });
    field.update_in(cx, |f, window, cx| f.set_value("crew", window, cx));
    until(&shell, cx, "the prefix is saved", |cx| {
        page.read_with(cx, |page, _| page.branch_prefix() == Some("team"))
    });
    let held = page.read_with(cx, |page, cx| {
        let typed = field.read(cx).value().to_string();
        (page.is_editing_branch_prefix(), typed)
    });
    assert_eq!(held, (true, "crew".to_owned()));
}

#[gpui_kit::test]
fn a_late_refusal_does_not_reach_a_project_s_dialog_opened_since(cx: &mut TestAppContext) {
    use flottille_window::project_settings::{Dialog, ForgeKind};
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    let page = open_settings(&shell, "app", cx);
    let said = |title: &'static str, cx: &mut VisualTestContext| {
        until(&shell, cx, title, |cx| {
            shell.read_with(cx, |s, cx| {
                let mut toasts = s.toasts().read(cx).toasts();
                toasts.any(|toast| toast.title() == title)
            })
        });
    };
    // A forge with no repository is refused; the window reads it only as it is polled.
    page.update_in(cx, |page, window, cx| {
        page.open_repository(".", window, cx);
        page.choose_forge(ForgeKind::Github, cx);
        page.save_dialog(window, cx);
        page.close_dialog(cx);
        page.open_tracker(window, cx);
    });
    said("Repository app was not saved", cx);
    let dialog = page.read_with(cx, |page, _| page.dialog().cloned());
    assert_eq!(dialog, Some(Dialog::Tracker));
    settle(cx);
    assert!(!visible(cx, "settings-modal-error"));

    // A prefix with a space is refused.
    let field = page.update_in(cx, |page, window, cx| {
        page.close_dialog(cx);
        page.edit_branch_prefix(window, cx);
        page.branch_prefix_field().cloned().unwrap()
    });
    field.update_in(cx, |f, window, cx| f.set_value("my app", window, cx));
    page.update_in(cx, |page, window, cx| {
        page.save_branch_prefix(cx);
        page.close_branch_prefix(cx);
        page.edit_branch_prefix(window, cx);
    });
    said("The branch prefix was not saved", cx);
    settle(cx);
    assert!(page.read_with(cx, |page, _| page.is_editing_branch_prefix()));
    assert!(!visible(cx, "branch-prefix-input-field-app-error"));
}

#[gpui_kit::test]
fn a_repository_opened_again_before_its_answer_shows_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let text = std::fs::read_to_string(user.project_file("app")).unwrap();
    let line = text
        .lines()
        .find(|line| line.starts_with("base = "))
        .unwrap();
    let text = text.replacen(line, "base = [\"develop\", \"main\"]", 1);
    user.write_project_file("app", &text);
    let (shell, cx) = window(&user, cx);
    let page = open_settings(&shell, "app", cx);
    let base = |cx: &mut VisualTestContext| page.read_with(cx, |page, _| page.bases().to_vec());
    page.update_in(cx, |page, window, cx| page.open_repository(".", window, cx));
    assert_eq!(base(cx), ["develop", "main"]);
    // The window reads an answer only as it is polled.
    page.update_in(cx, |page, window, cx| {
        page.remove_base(0, cx);
        page.save_dialog(window, cx);
        page.close_dialog(cx);
        page.open_repository(".", window, cx);
    });
    until(&shell, cx, "the repository is opened again", |cx| {
        page.read_with(cx, |page, _| page.dialog().is_some())
    });
    assert_eq!(base(cx), ["main"], "the one removed does not come back");
}

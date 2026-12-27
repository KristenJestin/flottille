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

/// The tabs, in order.
const TABS: [&str; 5] = [
    "repositories",
    "workspaces",
    "tasks",
    "instructions",
    "features",
];

/// The tabs of the project's settings before the redesign that are no tab now.
const FORMER: [&str; 5] = ["tracker", "setup", "skills", "commands", "rules"];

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
    click(cx, &format!("project-settings-tabs-{key}"));
}

fn turn(user: &User, name: &str, enabled: bool, project: Option<&str>) {
    user.call(
        "extension.set",
        json!({"name": name, "enabled": enabled, "project": project}),
    )
    .unwrap();
}

/// What `extension.list` says of `name`.
fn listed(user: &User, name: &str) -> Value {
    user.call("extension.list", json!({})).unwrap()["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == name)
        .cloned()
        .unwrap()
}

/// Whether a project's settings modal is drawn open.
fn project_modal_open(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| {
        window
            .try_find("project-settings-dialog-title")
            .is_some_and(|title| title.visible())
    })
}

/// The project page shown, if one is.
fn project_page_id(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Option<gpui_kit::EntityId> {
    shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .project_page()
            .map(|page| page.entity_id())
    })
}

#[gpui_kit::test]
fn a_project_s_settings_open_as_a_modal(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    until(&shell, cx, "the project's page is shown", |cx| {
        project_page_id(&shell, cx).is_some()
    });
    settle(cx);
    let page = project_page_id(&shell, cx);

    // The page's Settings: a modal over the project's page, which stays behind it.
    click(cx, "project-settings");
    until(&shell, cx, "the project's settings are open", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().is_some()
        })
    });
    settle(cx);
    assert!(project_modal_open(cx), "a modal");
    assert_eq!(
        label(cx, "project-settings-dialog-title").as_deref(),
        Some("app")
    );
    assert!(visible(cx, "project-settings-tabs-repositories"));
    assert_eq!(
        project_page_id(&shell, cx),
        page,
        "the project's page stays behind"
    );

    // Escape closes it, and the page is where it was.
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!project_modal_open(cx));
    assert!(shell.read_with(cx, |s, cx| {
        s.main().read(cx).project_settings_page().is_none()
    }));
    assert_eq!(project_page_id(&shell, cx), page);
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Project("app".into()))
    );

    // A click outside it closes it too.
    click(cx, "project-settings");
    settle(cx);
    assert!(project_modal_open(cx));
    cx.update(|window, cx| {
        window.click_at(
            "project-settings-dialog-scrim",
            gpui_kit::point(px(4.), px(4.)),
            cx,
        )
    });
    settle(cx);
    assert!(!project_modal_open(cx), "a click outside closes it");
}

#[gpui_kit::test]
fn a_modal_replacing_another_lets_it_leave_with_its_motion(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    until(&shell, cx, "the project's page is shown", |cx| {
        project_page_id(&shell, cx).is_some()
    });
    settle(cx);
    let page = project_page_id(&shell, cx);
    click(cx, "project-settings");
    settle(cx);
    assert!(project_modal_open(cx));

    // A link of the project's settings opens Settings (a feature off there): the project's modal
    // folds out with the kit's motion while Settings comes in, never gone in one frame.
    shell.update_in(cx, |s, window, cx| {
        s.open_settings_at(
            flottille_window::settings::Reveal::Feature("review".into()),
            window,
            cx,
        )
    });
    run_for(Duration::from_millis(48), cx);
    assert!(
        present(cx, "project-settings-dialog"),
        "the project's modal is still leaving"
    );
    assert!(present(cx, "settings-dialog"), "Settings is coming");
    settle(cx);
    assert!(!present(cx, "project-settings-dialog"), "it left");
    assert!(visible(cx, "settings-dialog-title"));

    // The feature's page has the keys once Settings is read: Escape goes back to its list. Then it
    // closes Settings, back to the page under both: the project's page, as it was.
    until(&shell, cx, "the feature's page is open", |cx| {
        present(cx, "features-page")
    });
    settle(cx);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(visible(cx, "settings-dialog-title"));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!present(cx, "settings-dialog-title"));
    assert!(!project_modal_open(cx));
    assert_eq!(project_page_id(&shell, cx), page);
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Project("app".into()))
    );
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
    assert!(project_modal_open(cx), "as a modal");
}

#[gpui_kit::test]
fn project_settings_have_five_tabs_and_open_on_repositories(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, "app", cx);

    for key in TABS {
        assert!(
            visible(cx, &format!("project-settings-tabs-{key}")),
            "{key}"
        );
    }
    for key in FORMER {
        assert!(
            !present(cx, &format!("project-settings-tabs-{key}")),
            "{key} is no tab now"
        );
    }
    assert!(!present(cx, "project-settings-tabs-specs"));
    let xs: Vec<f32> = TABS
        .iter()
        .map(|key| left(cx, &format!("project-settings-tabs-{key}")))
        .collect();
    assert!(
        xs.windows(2).all(|pair| pair[0] < pair[1]),
        "the tabs are in their order, left to right: {xs:?}"
    );
    cx.update(|window, _| {
        assert_eq!(
            window.find("project-settings-tabs-repositories").selected(),
            Some(true)
        );
    });
    assert!(visible(cx, "repositories-title"));
    assert!(!present(cx, "setup-title"), "one tab is shown at a time");

    // Each tab shows what it holds alone.
    for (key, first) in [
        ("workspaces", "setup-title"),
        ("tasks", "tasks-title"),
        ("instructions", "rules-title"),
        ("features", "project-features-list"),
    ] {
        tab(cx, key);
        assert!(visible(cx, first), "{key} shows {first}");
        assert!(!present(cx, "repositories-title"), "{key} is shown alone");
    }
}

#[gpui_kit::test]
fn the_tracker_is_a_section_of_repositories(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, "app", cx);

    assert!(
        visible(cx, "tracker-title"),
        "Tracker is under Repositories"
    );
    assert!(top(cx, "tracker-title") > top(cx, "repositories-title"));
    // Its row says where the tickets come from, `Nowhere` for a project with none.
    assert!(
        label(cx, "tracker-row").is_some_and(|row| row.contains("Nowhere")),
        "{:?}",
        label(cx, "tracker-row")
    );
    assert_eq!(
        label(cx, "tracker-tickets-from-label").as_deref(),
        Some("Tickets from")
    );
}

#[gpui_kit::test]
fn the_folder_offers_as_in_settings_with_the_folder_it_gives(cx: &mut TestAppContext) {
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

    assert_eq!(
        label(cx, "workspaces-section-app-title").as_deref(),
        Some("Folder")
    );
    assert!(
        !present(cx, "workspaces-section-app-sentence"),
        "the folder has no sentence"
    );
    assert_eq!(label(cx, "workspaces-choice-app").as_deref(), Some("Where"));
    assert_eq!(
        label(cx, "workspaces-choice-app-data").as_deref(),
        Some("As in Settings")
    );
    // Its line is the folder it gives, relative to `~`.
    let line = label(cx, "workspaces-choice-app-data-line").unwrap();
    // The folder the default gives for this project, here under the data folder.
    assert!(line.ends_with("workspaces/app"), "{line}");
    assert_eq!(
        label(cx, "workspaces-choice-app-own").as_deref(),
        Some("A folder for this project")
    );

    // The second choice opens its dialog: no field on the page.
    assert!(!visible(cx, "workspaces-path-app"));
    click(cx, "workspaces-choice-app-own");
    assert!(visible(cx, "workspaces-dialog-app-title"));
    assert!(visible(cx, "workspaces-path-app"));
    // Closed with nothing saved, the choice goes back to what is kept.
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!present(cx, "workspaces-path-app"), "closed again");
    assert_eq!(
        folder.read_with(cx, |folder, _| folder.place()),
        flottille_window::workspaces_folder::Place::Data
    );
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
fn commands_and_skills_are_sections_of_instructions(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    let page = open_settings(&shell, "app", cx);
    tab(cx, "instructions");

    // In order: Rules, Commands, Skills, the checks, the pull request template.
    let titles = [
        "rules-title",
        "commands-title",
        "skills-title",
        "message-checks-app-title",
        "pull-request-template-section-app-title",
    ];
    let mut at = f32::MIN;
    for id in titles {
        assert!(visible(cx, id), "{id}");
        let y = top(cx, id);
        assert!(y > at, "{id} is under the one before it");
        at = y;
    }
    assert_eq!(
        label(cx, "message-checks-app-title").as_deref(),
        Some("Commit and pull request checks")
    );
    assert_eq!(
        label(cx, "message-checks-field-app-label").as_deref(),
        Some("One command line per line")
    );
    // The fold of the rules every project has: it carries its name from the first frame it is
    // drawn, not once the daemon has sent the rules it holds, so each frame until then is read.
    let editor = page.read_with(cx, |page, _| page.rules().clone());
    until(&shell, cx, "the rules are shown", |cx| {
        assert_eq!(
            label(cx, "rules-global-toggle-app").as_deref(),
            Some("Rules for every project, read only")
        );
        editor.read_with(cx, |e, _| e.shown().is_some())
    });
    click(cx, "rules-global-toggle-app");
    assert_eq!(
        label(cx, "rules-global-edit-app").as_deref(),
        Some("Edit in Settings")
    );
    // New skill, as every gesture of adding is New.
    assert_eq!(label(cx, "add-skill").as_deref(), Some("New skill"));
    assert_eq!(label(cx, "add-command").as_deref(), Some("New command"));
}

/// The project's Features tab, with Specs on globally so that its row opens a page.
fn open_features(
    user: &User,
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Entity<ProjectSettingsPage> {
    let page = open_settings(shell, "app", cx);
    tab(cx, "features");
    until(shell, cx, "the features are listed", |cx| {
        present(cx, "project-features-specs") || present(cx, "project-features-review")
    });
    let _ = user;
    page
}

#[gpui_kit::test]
fn a_project_feature_page_offers_as_in_settings_first(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    turn(&user, "specs", true, None);
    let (shell, cx) = window(&user, cx);
    open_features(&user, &shell, cx);
    until(&shell, cx, "Specs is a row", |cx| {
        visible(cx, "project-features-specs")
    });
    click(cx, "project-features-specs");
    until(&shell, cx, "its page is in", |cx| {
        visible(cx, "project-specs-switch")
    });
    settle(cx);

    assert_eq!(
        label(cx, "project-features-path").as_deref(),
        Some("Features / Specs")
    );
    // The global switch's label, its hint says it is on everywhere until turned off here.
    assert_eq!(
        label(cx, "project-specs-switch-label").as_deref(),
        Some("Write specs before building")
    );
    assert_eq!(
        label(cx, "project-specs-switch-hint").as_deref(),
        Some("On in every project unless you turn it off here.")
    );
    assert!(
        label(cx, "project-specs-usage").is_some_and(|usage| usage.contains("Write the spec")),
        "the same usage line"
    );
    // Its value offers As in Settings first.
    assert_eq!(
        label(cx, "project-specs-setting-language-label").as_deref(),
        Some("Written in")
    );
    click(cx, "project-specs-setting-language-select");
    assert!(
        label(cx, "project-specs-setting-language-select-default")
            .is_some_and(|first| first.starts_with("As in Settings")),
        "{:?}",
        label(cx, "project-specs-setting-language-select-default")
    );
    assert!(
        !present(cx, "project-specs-setting-language-set"),
        "nothing is set here yet"
    );
}

#[gpui_kit::test]
fn a_value_set_in_the_project_says_set_here_and_can_go_back(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    turn(&user, "specs", true, None);
    let (shell, cx) = window(&user, cx);
    open_features(&user, &shell, cx);
    until(&shell, cx, "Specs is a row", |cx| {
        visible(cx, "project-features-specs")
    });
    click(cx, "project-features-specs");
    until(&shell, cx, "its page is in", |cx| {
        visible(cx, "project-specs-setting-language-select")
    });

    click(cx, "project-specs-setting-language-select");
    click(cx, "project-specs-setting-language-select-fr");
    until(&shell, cx, "the project has its own language", |_| {
        listed(&user, "specs")["projects"][0]["settings"]["language"] == "fr"
    });
    until(&shell, cx, "the dot is shown", |cx| {
        settle(cx);
        visible(cx, "project-specs-setting-language-set")
    });
    assert_eq!(
        label(cx, "project-specs-setting-language-set").as_deref(),
        Some("set here")
    );
    assert_eq!(
        label(cx, "project-specs-setting-language-reset").as_deref(),
        Some("Use Settings' value")
    );

    click(cx, "project-specs-setting-language-reset");
    until(
        &shell,
        cx,
        "the project goes back to Settings' value",
        |_| {
            listed(&user, "specs")["projects"][0]["settings"]
                .get("language")
                .is_none_or(Value::is_null)
        },
    );
    until(&shell, cx, "the dot goes", |cx| {
        settle(cx);
        !present(cx, "project-specs-setting-language-set")
            && !present(cx, "project-specs-setting-language-reset")
    });
}

#[gpui_kit::test]
fn a_project_overrides_the_default_mode_and_goes_back_to_settings(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    turn(&user, "specs", true, None);
    let (shell, cx) = window(&user, cx);
    open_features(&user, &shell, cx);
    until(&shell, cx, "Specs is a row", |cx| {
        visible(cx, "project-features-specs")
    });
    click(cx, "project-features-specs");
    until(&shell, cx, "its radios are in", |cx| {
        visible(cx, "project-specs-setting-mode-default")
    });
    settle(cx);

    // As in Settings is the first radio, and says what Settings gives.
    assert_eq!(
        label(cx, "project-specs-setting-mode-default").as_deref(),
        Some("As in Settings (Kept in Flottille)")
    );
    let chosen = |cx: &mut VisualTestContext, id: &str| {
        cx.update(|window, _| window.find(id.to_owned()).selected() == Some(true))
    };
    assert!(chosen(cx, "project-specs-setting-mode-default"));
    assert!(!present(cx, "project-specs-setting-mode-set"));

    click(cx, "project-specs-setting-mode-ticket");
    until(&shell, cx, "the project has its own default", |_| {
        listed(&user, "specs")["projects"][0]["settings"]["mode"] == "ticket"
    });
    until(&shell, cx, "the dot is shown", |cx| {
        settle(cx);
        visible(cx, "project-specs-setting-mode-set")
    });
    assert!(chosen(cx, "project-specs-setting-mode-ticket"));

    click(cx, "project-specs-setting-mode-reset");
    until(&shell, cx, "the project goes back to Settings", |_| {
        listed(&user, "specs")["projects"][0]["settings"]
            .get("mode")
            .is_none_or(Value::is_null)
    });
    until(
        &shell,
        cx,
        "the dot goes and the first radio is chosen",
        |cx| {
            settle(cx);
            !present(cx, "project-specs-setting-mode-set")
                && chosen(cx, "project-specs-setting-mode-default")
        },
    );
}

#[gpui_kit::test]
fn a_feature_off_globally_is_a_faded_row_with_a_link(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    turn(&user, "review", true, None);
    // Specs stays off in Settings.
    let (shell, cx) = window(&user, cx);
    open_features(&user, &shell, cx);
    until(&shell, cx, "both rows are drawn", |cx| {
        visible(cx, "project-features-specs") && visible(cx, "project-features-review")
    });

    assert_eq!(
        label(cx, "project-features-specs-off").as_deref(),
        Some("Off in Settings")
    );
    assert_eq!(
        faded_by(cx, "project-features-specs-off"),
        Some(1.0),
        "the row is faded"
    );
    assert!(
        !present(cx, "project-features-review-off"),
        "a feature on in Settings is no faded row"
    );
    // In the order the daemon lists them, not under the others.
    let order: Vec<String> = user.call("extension.list", json!({})).unwrap()["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["name"].as_str())
        .filter(|name| ["review", "specs"].contains(name))
        .map(str::to_owned)
        .collect();
    assert_eq!(order.len(), 2);
    assert!(
        top(cx, &format!("project-features-{}", order[0]))
            < top(cx, &format!("project-features-{}", order[1])),
        "in their declared order: {order:?}"
    );
    // It opens nothing of the project.
    click(cx, "project-features-specs");
    assert!(
        !present(cx, "project-features-path"),
        "no page of the project"
    );
    // The faded row opens nothing of the project: its link opens the feature's page in Settings.
    click(cx, "project-features-specs-off");
    until(&shell, cx, "Settings opens on the page", |cx| {
        shell
            .read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned())
            .is_some_and(|page: Entity<SettingsPage>| {
                page.read_with(cx, |page, _| page.open_feature() == Some("specs"))
            })
    });
}

#[gpui_kit::test]
fn the_global_page_names_a_project_that_turns_it_off(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "notes-app");
    project(&user, "shop");
    turn(&user, "specs", true, None);
    let (shell, cx) = window(&user, cx);
    shell.update_in(cx, |s, window, cx| s.open(Selection::Settings, window, cx));
    until(&shell, cx, "the features are listed", |cx| {
        present(cx, "settings-tabs-features")
    });
    click(cx, "settings-tabs-features");
    until(&shell, cx, "Specs is a row", |cx| {
        present(cx, "features-specs")
    });
    click(cx, "features-specs");
    until(&shell, cx, "its page is in", |cx| {
        visible(cx, "specs-switch")
    });
    settle(cx);
    assert!(
        !present(cx, "specs-projects"),
        "no line while every project follows"
    );

    turn(&user, "specs", false, Some("notes-app"));
    until(&shell, cx, "the line names the project", |cx| {
        settle(cx);
        label(cx, "specs-projects").is_some()
    });
    assert_eq!(
        label(cx, "specs-projects").as_deref(),
        Some("notes-app turns it off")
    );
    // The project is a link: its Settings open on the feature's page.
    click(cx, "specs-projects-notes-app");
    until(&shell, cx, "the project's settings open on it", |cx| {
        shell
            .read_with(cx, |s, cx| {
                s.main().read(cx).project_settings_page().cloned()
            })
            .is_some_and(|page| {
                page.read_with(cx, |page, _| {
                    page.name() == "notes-app"
                        && TABS[page.tab()] == "features"
                        && page.open_feature() == Some("specs")
                })
            })
    });
}

#[gpui_kit::test]
fn a_feature_that_turns_off_in_settings_fades_in_its_place_and_back(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    turn(&user, "review", true, None);
    turn(&user, "specs", true, None);
    let (shell, cx) = window(&user, cx);
    open_features(&user, &shell, cx);
    until(&shell, cx, "both rows are drawn", |cx| {
        visible(cx, "project-features-specs") && visible(cx, "project-features-review")
    });
    settle(cx);
    let (review, specs) = (
        top(cx, "project-features-review"),
        top(cx, "project-features-specs"),
    );
    assert!(!present(cx, "project-features-specs-off"));

    turn(&user, "specs", false, None);
    until(&shell, cx, "Specs begins to fade", |cx| {
        faded_by(cx, "project-features-specs-off").is_some()
    });
    run_for(Duration::from_millis(100), cx);
    let part = faded_by(cx, "project-features-specs-off");
    assert!(
        part.is_some_and(|part| 0.0 < part && part < 1.0),
        "the fade is on its way: {part:?}"
    );
    settle(cx);
    assert_eq!(faded_by(cx, "project-features-specs-off"), Some(1.0));
    assert_eq!(top(cx, "project-features-review"), review);
    assert_eq!(top(cx, "project-features-specs"), specs, "no card moved");

    turn(&user, "specs", true, None);
    until(&shell, cx, "Specs is on again", |cx| {
        settle(cx);
        !present(cx, "project-features-specs-off")
    });
    assert_eq!(top(cx, "project-features-specs"), specs);
}

#[gpui_kit::test]
fn each_section_of_a_tab_enters_in_its_turn(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, "app", cx);
    let ids = ["workspaces", "branches", "setup", "teardown"]
        .map(|part| format!("enter-settings-app-{part}"));
    let y = |id: &String, cx: &mut VisualTestContext| top(cx, id);

    cx.update(|window, cx| window.click("project-settings-tabs-workspaces", cx));
    run_for(Duration::from_millis(300), cx);
    let waiting: Vec<f32> = ids.iter().map(|id| y(id, cx)).collect();
    settle(cx);
    let arrived: Vec<f32> = ids.iter().map(|id| y(id, cx)).collect();
    let rise = |at: usize| waiting[at] - arrived[at];
    assert!(
        rise(0) + 0.5 < rise(1) && rise(1) + 0.5 < rise(2) && rise(2) + 0.5 < rise(3),
        "each section has risen less than the one after it: {:?}",
        [rise(0), rise(1), rise(2), rise(3)]
    );
}

#[gpui_kit::test]
fn the_tickets_open_settings_shows_the_tracker_in_view(cx: &mut TestAppContext) {
    let user = user();
    let folder = user.path("work/many");
    for at in 0..14 {
        let dir = folder.join(format!("r{at:02}"));
        user.git_init(&dir);
        std::fs::write(dir.join("README.md"), "start\n").unwrap();
        user.git(&dir, &["add", "."]);
        user.git(&dir, &["commit", "--quiet", "-m", "start"]);
    }
    user.call("project.add", json!({"folder": folder, "name": "many"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(1280.), px(720.)));
    let in_view = |id: &str, cx: &mut VisualTestContext| {
        let id = id.to_owned();
        cx.update(|window, _| {
            let page = window.find("project-settings-page").bounds();
            let at = window.find(id).bounds();
            at.origin.y >= page.origin.y && at.bottom() <= page.bottom()
        })
    };

    open_settings(&shell, "many", cx);
    assert!(
        !in_view("tracker-title", cx),
        "the fourteen repositories push the tracker out of the window"
    );
    // The tickets' Open Settings, a repository's chip, the vault's link: all of them go here.
    shell.update_in(cx, |s, window, cx| {
        s.open_project_settings_at("many", Reveal::Tracker, window, cx)
    });
    settle(cx);
    assert!(
        in_view("tracker-title", cx),
        "the tracker is brought in view"
    );

    // Another tab starts at its top, not where the page was scrolled to.
    shell.update_in(cx, |s, window, cx| {
        s.open_project_settings_at("many", Reveal::Tasks, window, cx)
    });
    settle(cx);
    assert!(in_view("tasks-title", cx), "the tasks start at the top");
    shell.update_in(cx, |s, window, cx| {
        s.open_project_settings_at("many", Reveal::Tracker, window, cx)
    });
    run_for(Duration::from_millis(2000), cx);
    assert!(
        in_view("tracker-title", cx),
        "also from another tab, whose rows enter above it, and once they have"
    );
}

/// A project with fourteen repositories, so that its Tracker is below the fold of a short window.
fn many_repositories(user: &User) {
    let folder = user.path("work/many");
    for at in 0..14 {
        let dir = folder.join(format!("r{at:02}"));
        user.git_init(&dir);
        std::fs::write(dir.join("README.md"), "start\n").unwrap();
        user.git(&dir, &["add", "."]);
        user.git(&dir, &["commit", "--quiet", "-m", "start"]);
    }
    user.call("project.add", json!({"folder": folder, "name": "many"}))
        .unwrap();
}

/// Whether the element is inside the visible part of the project's page.
fn in_view(cx: &mut VisualTestContext, id: &str) -> bool {
    let id = id.to_owned();
    cx.update(|window, _| {
        let page = window.find("project-settings-page").bounds();
        let at = window.find(id).bounds();
        at.origin.y >= page.origin.y && at.bottom() <= page.bottom()
    })
}

#[gpui_kit::test]
fn a_tab_chosen_while_the_tracker_is_held_starts_at_its_top(cx: &mut TestAppContext) {
    let user = user();
    many_repositories(&user);
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(1280.), px(720.)));
    open_settings(&shell, "many", cx);

    shell.update_in(cx, |s, window, cx| {
        s.open_project_settings_at("many", Reveal::Tracker, window, cx)
    });
    run_for(Duration::from_millis(100), cx);
    // Another tab, well within the hold: its first section is the one in view, not its second.
    cx.update(|window, cx| window.click("project-settings-tabs-instructions", cx));
    run_for(Duration::from_millis(2000), cx);
    assert!(
        in_view(cx, "rules-title"),
        "Instructions start at Rules, the first of its sections"
    );
}

#[gpui_kit::test]
fn the_user_s_wheel_ends_the_hold_on_the_tracker(cx: &mut TestAppContext) {
    let user = user();
    many_repositories(&user);
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(1280.), px(720.)));
    open_settings(&shell, "many", cx);

    shell.update_in(cx, |s, window, cx| {
        s.open_project_settings_at("many", Reveal::Tracker, window, cx)
    });
    run_for(Duration::from_millis(100), cx);
    let page = cx.update(|window, _| window.find("project-settings-page").bounds());
    let held = top(cx, "tracker-title") - f32::from(page.origin.y);
    // The user reads what is above it: the wheel moves the page up by 200 px.
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: page.center(),
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(200.))),
        ..Default::default()
    });
    run_for(Duration::from_millis(1500), cx);
    let after = top(cx, "tracker-title") - f32::from(page.origin.y);
    assert!(
        after > held + 100.0,
        "the page stays where the user put it: the tracker was {held} px under the top, now {after}"
    );
}

#[gpui_kit::test]
fn a_project_s_rules_show_no_save_at_rest_and_one_once_they_are_changed(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    let page = open_settings(&shell, "app", cx);
    tab(cx, "instructions");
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
fn a_project_overrides_a_subject_and_goes_back_to_settings(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    open_features(&user, &shell, cx);
    until(&shell, cx, "the automatic subscriptions are a row", |cx| {
        visible(cx, "project-features-autosubscriptions")
    });
    click(cx, "project-features-autosubscriptions");
    until(&shell, cx, "its page is in", |cx| {
        visible(cx, "project-autosubscriptions-setting-ticket-commented")
    });
    settle(cx);
    assert!(!present(cx, "project-autosubscriptions-setting-ticket-set"));

    // The project's own events, said set here.
    click(cx, "project-autosubscriptions-setting-ticket-commented");
    until(&shell, cx, "the project has its own events", |_| {
        listed(&user, "autosubscriptions")["projects"][0]["settings"]["ticket"]
            == json!(["commented"])
    });
    until(&shell, cx, "the dot is shown", |cx| {
        settle(cx);
        visible(cx, "project-autosubscriptions-setting-ticket-set")
    });
    assert_eq!(
        label(cx, "project-autosubscriptions-setting-ticket-set").as_deref(),
        Some("set here")
    );
    // Settings keep theirs.
    assert!(
        listed(&user, "autosubscriptions")["settings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["key"] == "ticket" && s["value"] == json!([]) && s["set"] == false)
    );

    // And back to Settings' value, the dot fading away.
    click(cx, "project-autosubscriptions-setting-ticket-reset");
    until(&shell, cx, "the project goes back to Settings", |_| {
        listed(&user, "autosubscriptions")["projects"][0]["settings"]
            .get("ticket")
            .is_none_or(Value::is_null)
    });
    until(&shell, cx, "the dot goes", |cx| {
        settle(cx);
        !present(cx, "project-autosubscriptions-setting-ticket-set")
            && !present(cx, "project-autosubscriptions-setting-ticket-reset")
    });
    settle(cx);
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves at rest"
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
    assert!(
        project_modal_open(cx),
        "the project's settings stay behind it"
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
    assert!(project_modal_open(cx));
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
    tab(cx, "instructions");
    assert!(
        visible(cx, "commit-checks-pre-commit-value-app-."),
        "the commit checks are on the Instructions tab"
    );
}

#[gpui_kit::test]
fn no_field_of_a_project_s_settings_is_typed_in_place(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    let page = open_settings(&shell, "app", cx);
    // No text field is on the page of any tab: each is in a dialog. The rules editor is the one
    // exception, a document edited in place (rule 13). Every text field is a tab stop that takes
    // the input's actions: the focus goes round every stop of the window, and those within the
    // settings' modal, which takes the focus as it opens, are counted.
    let modal = cx
        .update(|window, cx| window.focused(cx))
        .expect("the settings' modal takes the focus");
    for key in TABS.into_iter().chain(["vault"]) {
        tab(cx, key);
        // The rules editor's text, and what was added to it from the memory, under it.
        let rules: Vec<_> = page.read_with(cx, |page, cx| {
            let editor = page.rules().read(cx);
            [editor.field(), editor.added_field()]
                .into_iter()
                .flatten()
                .map(|field| field.read(cx).focus_handle(cx))
                .collect()
        });
        cx.update(|window, cx| window.focus(&modal, cx));
        let mut seen = Vec::new();
        let mut typed = 0;
        for _ in 0..400 {
            cx.update(|window, cx| window.focus_next(cx));
            cx.run_until_parked();
            let Some(focused) = cx.update(|window, cx| window.focused(cx)) else {
                break;
            };
            if seen.contains(&focused) {
                break;
            }
            seen.push(focused.clone());
            let field = cx.update(|window, cx| {
                modal.contains(&focused, window) && window.is_action_available(&Backspace, cx)
            });
            if field && !rules.contains(&focused) {
                typed += 1;
            }
        }
        assert_eq!(typed, 0, "text fields typed in place on {key}");
    }

    // Each value shows on its row with Edit, which opens its dialog.
    for (key, value, edit, dialog, field) in [
        (
            "workspaces",
            "branch-prefix-value-app",
            "branch-prefix-edit-app",
            "branch-prefix-dialog-app-title",
            "branch-prefix-input-app",
        ),
        (
            "workspaces",
            "branch-format-value-app",
            "branch-format-edit-app",
            "branch-format-dialog-app-title",
            "branch-format-input-app",
        ),
        (
            "instructions",
            "message-checks-value-app",
            "message-checks-edit-app",
            "message-checks-dialog-app-title",
            "message-checks-text-app",
        ),
        (
            "instructions",
            "commit-checks-pre-commit-value-app-.",
            "commit-checks-pre-commit-edit-app-.",
            "commit-checks-dialog-app-title",
            "commit-checks-pre-commit-text-app-.",
        ),
        (
            "instructions",
            "pull-request-template-value-app",
            "pull-request-template-edit-app",
            "pull-request-template-dialog-app-title",
            "pull-request-template-text-app",
        ),
    ] {
        tab(cx, key);
        assert!(visible(cx, value), "{value}");
        click(cx, edit);
        assert!(visible(cx, dialog), "{dialog}");
        assert!(visible(cx, field), "{field}");
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(!present(cx, dialog), "{dialog} closed");
        assert!(project_modal_open(cx));
    }

    // The prefix is saved from its dialog, which closes, and the row says the new value.
    tab(cx, "workspaces");
    click(cx, "branch-prefix-edit-app");
    let field = page
        .read_with(cx, |page, _| page.branch_prefix_field().cloned())
        .expect("the field is made once the dialog is drawn");
    field.update_in(cx, |field, window, cx| field.set_value("team", window, cx));
    settle(cx);
    click(cx, "branch-prefix-save-app");
    until(&shell, cx, "the daemon keeps the prefix", |cx| {
        page.read_with(cx, |page, _| page.branch_prefix() == Some("team"))
    });
    settle(cx);
    assert!(!present(cx, "branch-prefix-dialog-app-title"), "closed");
    assert_eq!(
        label(cx, "branch-prefix-value-app").as_deref(),
        Some("team")
    );
}

/// The bottom edge of the element `id`.
fn bottom(cx: &mut VisualTestContext, id: &str) -> f32 {
    let id = id.to_owned();
    cx.update(|window, _| f32::from(window.find(id).bounds().bottom()))
}

/// The project's settings `name` as the daemon reads them, with nothing to say above the tabs,
/// whatever the host's kernel lends a push: the page is given them.
fn said_nothing(user: &User, name: &str) -> Value {
    let mut settings = user
        .call("project.settings", json!({"name": name}))
        .unwrap();
    settings["pushes_unlent"] = Value::Null;
    settings["pushes_unlifted"] = Value::Null;
    settings["obsolete"] = json!([]);
    settings
}

/// Within a pixel: layout rounds.
fn about(a: f32, b: f32, what: &str) {
    assert!((a - b).abs() <= 1.0, "{what}: {a} and {b}");
}

#[gpui_kit::test]
fn the_tabs_sit_under_the_header_with_the_page_s_usual_space(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    let page = open_settings(&shell, "app", cx);
    let settings = said_nothing(&user, "app");
    page.update_in(cx, |page, window, cx| {
        page.answered(next_read(), Ok(settings), None, window, cx)
    });
    settle(cx);

    // Nothing sits between the header (the project's folder, its last line) and the tabs: the
    // modal's own padding alone, as in Settings, and no empty band.
    for notice in [
        "project-settings-unread",
        "project-settings-unlent",
        "project-settings-error",
    ] {
        assert!(!present(cx, notice), "{notice} is not drawn");
    }
    about(
        top(cx, "project-settings-tabs") - bottom(cx, "project-settings-header-path"),
        f32::from(gpui_design_system::space::LG),
        "the space between the header and the tabs",
    );
}

#[gpui_kit::test]
fn a_notice_above_the_tabs_unfolds_and_folds_away_with_its_space(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    let page = open_settings(&shell, "app", cx);
    let settings = said_nothing(&user, "app");
    page.update_in(cx, |page, window, cx| {
        page.answered(next_read(), Ok(settings), None, window, cx)
    });
    settle(cx);
    let usual = f32::from(gpui_design_system::space::LG);
    let rest = top(cx, "project-settings-tabs");
    let header = bottom(cx, "project-settings-header-path");

    // A settings read that fails says so above the tabs: the notice unfolds, the tabs slide down.
    page.update_in(cx, |page, window, cx| {
        page.answered(
            next_read(),
            Err("the store is busy".into()),
            None,
            window,
            cx,
        )
    });
    run_for(gpui_design_system::motion::PANEL / 2, cx);
    let midway = top(cx, "project-settings-tabs");
    settle(cx);
    assert!(visible(cx, "project-settings-error"));
    let notice = top(cx, "project-settings-error");
    let shown = top(cx, "project-settings-tabs");
    about(notice - header, usual, "the space above the notice");
    about(
        shown - bottom(cx, "project-settings-error"),
        usual,
        "the space between the notice and the tabs",
    );
    assert!(
        rest < midway && midway < shown,
        "the tabs slide down as the notice unfolds: {rest}, {midway}, {shown}"
    );

    // Read again, it folds away with its space: the tabs slide back under the header.
    let settings = said_nothing(&user, "app");
    page.update_in(cx, |page, window, cx| {
        page.answered(next_read(), Ok(settings), None, window, cx)
    });
    run_for(gpui_design_system::motion::PANEL / 2, cx);
    let midway = top(cx, "project-settings-tabs");
    assert!(
        rest < midway && midway < shown,
        "the tabs slide back as the notice folds away: {rest}, {midway}, {shown}"
    );
    settle(cx);
    assert!(!present(cx, "project-settings-error"));
    about(
        top(cx, "project-settings-tabs"),
        rest,
        "the tabs back under the header",
    );
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves at rest"
    );
}

#[gpui_kit::test]
fn a_late_save_does_not_close_a_project_s_dialog_opened_since(cx: &mut TestAppContext) {
    use flottille_window::project_settings::Dialog;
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
    // The window reads an answer only as it is polled: a repository's dialog is saved, then the
    // tracker's is opened.
    page.update_in(cx, |page, window, cx| {
        page.open_repository(".", window, cx);
        page.save_dialog(window, cx);
        assert!(page.dialog().is_some(), "the answer waits");
        page.close_dialog(cx);
        page.open_tracker(window, cx);
    });
    said("Repository app saved", cx);
    let dialog = page.read_with(cx, |page, _| page.dialog().cloned());
    assert_eq!(dialog, Some(Dialog::Tracker));

    // The branch prefix's, saved, then opened again.
    let field = page.update_in(cx, |page, window, cx| {
        page.close_dialog(cx);
        page.edit_branch_prefix(window, cx);
        page.branch_prefix_field().cloned().unwrap()
    });
    field.update_in(cx, |f, window, cx| f.set_value("team", window, cx));
    page.update_in(cx, |page, window, cx| {
        page.save_branch_prefix(cx);
        page.close_branch_prefix(cx);
        page.edit_branch_prefix(window, cx);
    });
    field.update_in(cx, |f, window, cx| f.set_value("crew", window, cx));
    said("Branch prefix saved", cx);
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
            && shell.read_with(cx, |s, cx| {
                let mut toasts = s.toasts().read(cx).toasts();
                toasts.any(|toast| toast.title() == "Repository app saved")
            })
    });
    assert_eq!(base(cx), ["main"], "the one removed does not come back");
}

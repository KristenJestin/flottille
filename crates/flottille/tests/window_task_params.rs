//! The scenarios of #1842 in the window, a task's parameters: a place's ▶ asks the values of a
//! task that has some in a dialog, a field per parameter and a box per boolean, says an invalid
//! value under its field and runs nothing, then runs it with the values given; the Tasks tab's
//! form edits the parameters. On GPUI's test platform in front of a real daemon, on a throwaway
//! repository. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::shell::Selection;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// The project `atlas` over a throwaway repository holding `args.sh`, which prints each argument
/// it is given between brackets.
fn project(user: &User) {
    let folder = user.path("work/atlas");
    user.git_init(&folder);
    let args = folder.join("args.sh");
    std::fs::write(
        &args,
        "#!/bin/sh\nfor word in \"$@\"; do echo \"[$word]\"; done\n",
    )
    .unwrap();
    std::fs::set_permissions(&args, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "atlas"}))
        .unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn runs(user: &User) -> Vec<Value> {
    user.call("run.list", json!({"project": "atlas", "ended": true}))
        .unwrap()["commands"]
        .as_array()
        .unwrap()
        .clone()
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
    for _ in 0..90 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn has(id: impl Into<ElementId>, cx: &mut VisualTestContext) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn open_project(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("atlas".into()), window, cx)
    });
    until(shell, cx, "the project's page is shown", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_page()
                .is_some_and(|page| page.read(cx).name() == "atlas")
        })
    });
    settle(cx);
}

fn dialog(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Entity<flottille_window::run_params::RunParams> {
    shell.read_with(cx, |s, _| s.run_params().clone())
}

#[gpui_kit::test]
fn running_a_task_with_parameters_asks_them_and_refuses_an_invalid_one_in_place(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user);
    user.call(
        "task.add",
        json!({"project": "atlas", "name": "seed", "line": "./args.sh seed", "params": [
            {"name": "from", "kind": "string", "pattern": "^app(-[a-z]+)?$", "flag": "--from"},
            {"name": "no_seed", "kind": "boolean", "flag": "--no-seed"},
            {"name": "size", "kind": "choice", "values": ["small", "large"], "flag": "--size", "optional": true},
        ]}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    open_project(&shell, cx);
    until(&shell, cx, "the project's tasks are read", |cx| {
        let page = shell.read_with(cx, |s, cx| s.main().read(cx).project_page().cloned());
        page.is_some_and(|page| {
            page.read_with(cx, |page, cx| {
                page.tasks()
                    .read(cx)
                    .tasks()
                    .is_some_and(|tasks| tasks.iter().any(|task| !task.params.is_empty()))
            })
        })
    });
    settle(cx);

    cx.update(|window, cx| window.hover("place-row-main", cx));
    settle(cx);
    cx.update(|window, cx| window.click("place-run-main", cx));
    settle(cx);
    cx.update(|window, cx| window.click("place-run-main-seed", cx));
    settle(cx);
    let dialog = dialog(&shell, cx);
    assert!(dialog.read_with(cx, |d, _| d.is_open()), "the dialog opens");
    for field in [
        "run-param-from-field-label",
        "run-param-no_seed",
        "run-param-size",
    ] {
        assert!(has(field, cx), "{field} is drawn");
    }

    // Left empty, then outside its pattern: said under the field, nothing runs.
    cx.update(|window, cx| window.click("run-params-run", cx));
    settle(cx);
    assert_eq!(
        dialog.read_with(cx, |d, _| d.error("from").map(str::to_owned)),
        Some("Required: a string matching ^app(-[a-z]+)?$, as --from <value>.".to_owned())
    );
    assert!(has("run-param-from-field-error", cx));
    let from = dialog.read_with(cx, |d, _| d.field("from").unwrap().clone());
    // The field took the focus as the dialog opened: typing goes to it.
    cx.simulate_input("prod");
    settle(cx);
    assert_eq!(
        dialog.read_with(cx, |d, _| d.error("from").map(str::to_owned)),
        None,
        "typing clears it"
    );
    cx.update(|window, cx| window.click("run-params-run", cx));
    settle(cx);
    assert_eq!(
        dialog.read_with(cx, |d, _| d.error("from").map(str::to_owned)),
        Some("From must match ^app(-[a-z]+)?$.".to_owned())
    );
    assert!(dialog.read_with(cx, |d, _| d.is_open()), "it stays open");
    assert_eq!(runs(&user), Vec::<Value>::new(), "nothing ran");

    // Within their bounds: the task runs with them, and the dialog closes.
    cx.update(|window, cx| from.update(cx, |f, cx| f.set_value("app-demo", window, cx)));
    cx.update(|window, cx| window.click("run-param-no_seed", cx));
    settle(cx);
    cx.update(|window, cx| window.click("run-params-run", cx));
    settle(cx);
    assert!(!dialog.read_with(cx, |d, _| d.is_open()), "it closes");
    eventually("the task ran", || !runs(&user).is_empty());
    assert_eq!(
        runs(&user)[0]["line"],
        "./args.sh seed --from app-demo --no-seed"
    );
}

#[gpui_kit::test]
fn the_tasks_tab_edits_a_task_s_parameters(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    user.call(
        "task.add",
        json!({"project": "atlas", "name": "e2e", "line": "./args.sh e2e"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    open_project(&shell, cx);
    cx.update(|window, cx| window.click("project-settings", cx));
    until(&shell, cx, "the settings are read", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_settings_page()
                .is_some_and(|page| page.read(cx).is_loaded())
        })
    });
    settle(cx);
    cx.update(|window, cx| window.click("project-settings-subject-runs", cx));
    settle(cx);
    let section = shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .project_settings_page()
            .unwrap()
            .read(cx)
            .tasks()
            .clone()
    });
    until(&shell, cx, "the task is listed", |cx| {
        section.read_with(cx, |s, _| s.tasks().is_some_and(|t| !t.is_empty()))
    });
    settle(cx);
    cx.update(|window, cx| window.click("task-e2e", cx));
    settle(cx);
    assert!(has("task-section-params-title", cx));
    assert!(
        !has("task-param-name-field-label", cx),
        "the form is folded"
    );

    // A choice after a flag.
    cx.update(|window, cx| window.click("task-param-add", cx));
    settle(cx);
    assert!(section.read_with(cx, |s, _| s.is_editing_param()));
    let field = |which: &str, cx: &mut VisualTestContext| {
        section.read_with(cx, |s, _| s.param_field(which).unwrap().clone())
    };
    let name = field("name", cx);
    cx.update(|window, cx| name.update(cx, |f, cx| f.set_value("scenario", window, cx)));
    cx.update(|window, cx| window.click("task-param-kind-choice", cx));
    settle(cx);
    assert!(has("task-param-values-field-label", cx));
    assert!(!has("task-param-pattern-field-label", cx));
    let values = field("values", cx);
    cx.update(|window, cx| values.update(cx, |f, cx| f.set_value("login, checkout", window, cx)));
    cx.update(|window, cx| window.click("task-param-where-flag", cx));
    settle(cx);
    let flag = field("flag", cx);
    cx.update(|window, cx| flag.update(cx, |f, cx| f.set_value("--scenario", window, cx)));
    cx.update(|window, cx| window.click("task-param-keep", cx));
    settle(cx);
    assert!(!section.read_with(cx, |s, _| s.is_editing_param()));
    assert!(has("task-param-scenario", cx), "its row unfolds");

    // A text with no pattern: said under the form, which stays open.
    cx.update(|window, cx| window.click("task-param-add", cx));
    settle(cx);
    cx.update(|window, cx| name.update(cx, |f, cx| f.set_value("name", window, cx)));
    cx.update(|window, cx| window.click("task-param-kind-string", cx));
    let position = field("position", cx);
    cx.update(|window, cx| position.update(cx, |f, cx| f.set_value("1", window, cx)));
    let pattern = field("pattern", cx);
    cx.update(|window, cx| pattern.update(cx, |f, cx| f.set_value("(", window, cx)));
    cx.update(|window, cx| window.click("task-param-keep", cx));
    settle(cx);
    let error = section.read_with(cx, |s, _| s.param_error().map(str::to_owned));
    assert!(
        error
            .as_deref()
            .is_some_and(|e| e.contains("is not a regular expression")),
        "{error:?}"
    );
    assert!(has("task-param-error", cx));
    cx.update(|window, cx| window.click("task-param-cancel", cx));
    settle(cx);
    assert_eq!(section.read_with(cx, |s, _| s.params().len()), 1);

    cx.update(|window, cx| window.click("save-task", cx));
    let file = || std::fs::read_to_string(user.project_file("atlas")).unwrap();
    until(&shell, cx, "the file holds the parameter", |_| {
        file().contains(
            "params = [{ name = \"scenario\", kind = \"choice\", values = [\"login\", \"checkout\"], flag = \"--scenario\" }]",
        )
    });
}

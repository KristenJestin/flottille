//! The scenarios of #2697 the window holds (`docs/projects.md`, "Adding a project"): the one form
//! that adds a project, opened from New bot, from a new session and from the settings, each way on
//! this machine and on another, and what the form it was asked from gets back. On GPUI's test
//! platform in front of two real daemons, each with its own temporary HOME and XDG folders, and a
//! hub served in the test. No window opens on a screen.

use crate::common::User;
use crate::remote::{Machine, TestHub, pc_and_server_on};
use crate::window_any_machine::{click, present, project, runner, settle, until, window};

use std::os::unix::fs::PermissionsExt;

use flottille_window::Shell;
use flottille_window::shell::Selection;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

/// A hub, `pc` its first member and `server` a runner, each with the project `app`.
fn two_machines(pc: User) -> (TestHub, Machine, Machine) {
    let (hub, pc, server) = pc_and_server_on(Machine::of(pc), runner());
    project(&pc.user, "app");
    project(&server.user, "app");
    (hub, pc, server)
}

/// A folder of `user`'s with a file and no repository.
fn notes(user: &User) -> std::path::PathBuf {
    let folder = user.path("home/code/notes");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("todo.txt"), "water the plants\n").unwrap();
    folder
}

fn shown_project(user: &User, name: &str) -> Value {
    user.call("project.show", json!({ "name": name })).unwrap()
}

fn said(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn added(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    click(shell, "add-project-next", cx);
    until(shell, cx, "the project is added", |cx| {
        shell.read_with(cx, |s, cx| !s.add_project_form().read(cx).is_open())
    });
    settle(shell, cx);
}

/// New bot on `machine`, named, its scope no longer every project.
fn new_bot(shell: &Entity<Shell>, machine: Option<&str>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |s, window, cx| s.new_bot(window, cx));
    settle(shell, cx);
    click(shell, "new-bot-name", cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Nina");
    if let Some(machine) = machine {
        let dialog = shell.read_with(cx, |s, _| s.new_bot_dialog().clone());
        dialog.update_in(cx, |dialog, window, cx| {
            dialog.choose_machine(machine, window, cx)
        });
    }
    settle(shell, cx);
    click(shell, "new-bot-scope-some", cx);
}

/// The name and the scope New bot would send now.
fn bot(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (Value, Value) {
    let params = shell.read_with(cx, |s, cx| s.new_bot_dialog().read(cx).params(cx).unwrap());
    (params["name"].clone(), params["scope"].clone())
}

#[gpui_kit::test]
fn a_new_bot_gets_a_project_made_from_nothing_on_another_machine(cx: &mut TestAppContext) {
    let (_hub, pc, server) = two_machines(runner());
    let (shell, cx) = window(&pc, cx);
    new_bot(&shell, Some("server"), cx);

    click(&shell, "new-bot-scope-new-project", cx);
    until(&shell, cx, "the form is open on the server", |cx| {
        shell.read_with(cx, |s, cx| {
            let form = s.add_project_form().read(cx);
            form.is_open() && form.machine() == Some("server")
        })
    });
    settle(&shell, cx);
    click(&shell, "add-project-way-nothing", cx);
    cx.simulate_input("Garden plans");
    until(&shell, cx, "the server says where it goes", |cx| {
        present(cx, "add-project-made")
    });
    // Beside the server's own projects, never this machine's.
    assert!(
        said(cx, "add-project-goes")
            .unwrap()
            .contains("~/code/garden-plans")
    );
    assert!(!server.user.path("home/code/garden-plans").exists());
    settle(&shell, cx);
    added(&shell, cx);

    assert!(server.user.path("home/code/garden-plans/.git").is_dir());
    assert_eq!(
        shown_project(&server.user, "garden-plans")["name"],
        "garden-plans"
    );
    assert!(!pc.user.path("home/code/garden-plans").exists());
    // Back to the form, as it was, the project in its scope.
    assert_eq!(
        bot(&shell, cx),
        (json!("Nina"), json!(["app", "garden-plans"]))
    );
    assert!(present(cx, "new-bot-scope-projects-garden-plans"));
    assert!(shell.read_with(cx, |s, cx| s.new_bot_dialog().read(cx).is_open()));
}

#[gpui_kit::test]
fn a_new_bot_gets_a_folder_of_this_machine_that_had_no_history(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = two_machines(runner());
    let folder = notes(&pc.user);
    std::fs::write(folder.join(".env"), "KEY=1\n").unwrap();
    std::fs::create_dir(folder.join("node_modules")).unwrap();
    let (shell, cx) = window(&pc, cx);
    new_bot(&shell, None, cx);

    click(&shell, "new-bot-scope-new-project", cx);
    // The folders beside this machine's projects are offered: the only one not added.
    until(&shell, cx, "the folders beside are offered", |cx| {
        present(cx, "add-project-nearby-0")
    });
    settle(&shell, cx);
    assert!(!present(cx, "add-project-nearby-1"), "app is a project");
    click(&shell, "add-project-nearby-0", cx);
    until(&shell, cx, "what will be done is said", |cx| {
        present(cx, "add-project-detected")
    });
    assert_eq!(
        said(cx, "add-project-repositories").as_deref(),
        Some("Repository: None yet: Flottille starts one")
    );
    assert_eq!(
        said(cx, "add-project-left-out").as_deref(),
        Some("Left out: .env and node_modules.")
    );
    assert!(!folder.join(".git").exists(), "said before it is done");
    settle(&shell, cx);
    added(&shell, cx);

    assert!(folder.join(".git").is_dir());
    assert_eq!(bot(&shell, cx), (json!("Nina"), json!(["app", "notes"])));
}

/// A folder found by its name; its branch, the forge its address names and its tickets as shown.
#[gpui_kit::test]
fn a_folder_is_found_by_its_name_and_added_with_what_was_chosen(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = two_machines(runner());
    notes(&pc.user);
    let shop = pc.user.path("home/code/shop");
    pc.user.git_init(&shop);
    let git = |args: &[&str]| pc.user.git(&shop, args);
    git(&["commit", "--quiet", "--allow-empty", "-m", "start"]);
    git(&["branch", "develop"]);
    git(&[
        "remote",
        "add",
        "origin",
        "https://github.com/acme/shop.git",
    ]);
    let (shell, cx) = window(&pc, cx);
    new_bot(&shell, None, cx);
    click(&shell, "new-bot-scope-new-project", cx);
    until(&shell, cx, "both folders are offered", |cx| {
        present(cx, "add-project-nearby-1")
    });
    settle(&shell, cx);

    cx.simulate_input("sho");
    settle(&shell, cx);
    assert_eq!(said(cx, "add-project-nearby-0").as_deref(), Some("shop"));
    assert!(!present(cx, "add-project-nearby-1"));
    assert!(!present(cx, "add-project-error"), "words are no path");
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "what it will be is said", |cx| {
        present(cx, "add-project-detected")
    });
    settle(&shell, cx);
    assert_eq!(said(cx, "add-project-forge").as_deref(), Some("GitHub"));
    assert!(!present(cx, "add-project-left-out"), "nothing is left out");
    click(&shell, "add-project-branch", cx);
    click(&shell, "add-project-branch-develop", cx);
    added(&shell, cx);

    let project = shown_project(&pc.user, "shop");
    assert_eq!(project["repositories"][0]["base"], json!(["develop"]));
    assert_eq!(
        project["repositories"][0]["forge"]["repository"],
        "acme/shop"
    );
    assert_eq!(
        project["tracker"],
        json!({"kind": "github", "repository": "."})
    );
}

#[gpui_kit::test]
fn a_folder_with_no_history_is_added_on_another_machine_from_the_settings(cx: &mut TestAppContext) {
    let (_hub, pc, server) = two_machines(runner());
    let folder = notes(&server.user);
    let (shell, cx) = window(&pc, cx);
    click(&shell, "settings", cx);
    click(&shell, "settings-tabs-general", cx);

    click(&shell, "settings-new-project", cx);
    click(&shell, "add-project-machine-server", cx);
    until(&shell, cx, "the server is chosen", |cx| {
        shell.read_with(cx, |s, cx| {
            s.add_project_form().read(cx).machine() == Some("server")
        })
    });
    click(&shell, "add-project-step-next", cx);
    for open in ["add-project-folder-code", "add-project-folder-notes"] {
        until(&shell, cx, "its folders are listed", |cx| present(cx, open));
        settle(&shell, cx);
        click(&shell, open, cx);
    }
    until(&shell, cx, "the folder is open", |cx| {
        said(cx, "add-project-path").as_deref() == Some("server: ~/code/notes")
    });
    settle(&shell, cx);
    click(&shell, "add-project-this-folder", cx);
    until(&shell, cx, "what will be done is said", |cx| {
        present(cx, "add-project-detected")
    });
    settle(&shell, cx);
    added(&shell, cx);

    assert!(folder.join(".git").is_dir());
    assert_eq!(shown_project(&server.user, "notes")["name"], "notes");
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::ProjectSettings("notes".into()))
    );
}

#[gpui_kit::test]
fn a_new_session_starts_in_the_project_made_for_it_with_what_was_written(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = two_machines(runner());
    let (shell, cx) = window(&pc, cx);
    shell.update_in(cx, |s, window, cx| s.new_session(window, cx));
    settle(&shell, cx);
    cx.simulate_input("Plan the beds");
    settle(&shell, cx);

    click(&shell, "new-session-new-project", cx);
    until(&shell, cx, "the form is open", |cx| {
        shell.read_with(cx, |s, cx| s.add_project_form().read(cx).is_open())
    });
    settle(&shell, cx);
    click(&shell, "add-project-way-nothing", cx);
    cx.simulate_input("garden");
    until(&shell, cx, "where it goes is said", |cx| {
        present(cx, "add-project-made")
    });
    settle(&shell, cx);
    added(&shell, cx);

    until(&shell, cx, "the dialog is on the project", |cx| {
        shell.read_with(cx, |s, cx| {
            let form = s.new_session_form().read(cx);
            form.is_open() && form.on() == Some(&(None, "garden".to_owned()))
        })
    });
    settle(&shell, cx);
    let written = shell.read_with(cx, |s, cx| {
        let composer = s.composer_of("garden").unwrap().read(cx);
        composer.field().read(cx).value().to_string()
    });
    assert_eq!(written, "Plan the beds");
}

#[gpui_kit::test]
fn a_name_taken_and_a_folder_that_cannot_be_written_are_said_then_another_goes_on(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, _server) = two_machines(runner());
    let locked = pc.user.path("home/locked");
    std::fs::create_dir_all(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    let (shell, cx) = window(&pc, cx);
    new_bot(&shell, None, cx);
    click(&shell, "new-bot-scope-new-project", cx);
    click(&shell, "add-project-way-nothing", cx);
    let refused = |cx: &mut VisualTestContext, why: &str| {
        until(&shell, cx, why, |cx| {
            shell.read_with(cx, |s, cx| {
                let form = s.add_project_form().read(cx);
                form.placed().is_none() && form.error().is_some_and(|error| error.contains(why))
            })
        });
        settle(&shell, cx);
        assert!(present(cx, "add-project-error"));
    };

    cx.simulate_input("app");
    refused(cx, "app already exists");
    cx.simulate_input("les");
    until(&shell, cx, "apples has its place", |cx| {
        present(cx, "add-project-made") && !present(cx, "add-project-error")
    });
    settle(&shell, cx);
    // Another folder, one nothing can be written in, then one it can.
    click(&shell, "add-project-place", cx);
    click(&shell, "add-project-place-another", cx);
    cx.simulate_input("~/locked");
    refused(cx, "cannot write in");
    let form = shell.read_with(cx, |s, _| s.add_project_form().clone());
    assert!(form.read_with(cx, |form, _| form.is_open()), "still there");
    click(&shell, "add-project-place", cx);
    click(&shell, "add-project-place-1", cx);
    until(&shell, cx, "Flottille's own folder", |cx| {
        said(cx, "add-project-goes").is_some_and(|goes| goes.contains("~/Flottille/apples"))
    });
    settle(&shell, cx);
    added(&shell, cx);

    assert!(pc.user.path("home/Flottille/apples/.git").is_dir());
    assert_eq!(bot(&shell, cx).1, json!(["app", "apples"]));
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[gpui_kit::test]
fn who_signs_is_asked_only_when_git_has_no_name(cx: &mut TestAppContext) {
    let nameless = ["AUTHOR", "COMMITTER"]
        .into_iter()
        .fold(runner(), |user, who| {
            user.with_env(&format!("GIT_{who}_NAME"), "")
                .with_env(&format!("GIT_{who}_EMAIL"), "")
        });
    let (_hub, pc, _server) = two_machines(nameless);
    let (shell, cx) = window(&pc, cx);
    new_bot(&shell, None, cx);
    click(&shell, "new-bot-scope-new-project", cx);
    assert!(!present(cx, "add-project-author"));
    click(&shell, "add-project-way-nothing", cx);
    cx.simulate_input("garden");
    until(&shell, cx, "who signs is asked", |cx| {
        present(cx, "add-project-author")
    });
    settle(&shell, cx);

    click(&shell, "add-project-next", cx);
    assert!(
        !pc.user.path("home/code/garden").exists(),
        "nothing before both are given"
    );
    for (field, text) in [
        ("add-project-author-name", "Robin"),
        ("add-project-author-email", "robin@example.invalid"),
    ] {
        click(&shell, field, cx);
        cx.simulate_input(text);
    }
    settle(&shell, cx);
    added(&shell, cx);

    let folder = pc.user.path("home/code/garden");
    let author = pc.user.git_output(&folder, &["log", "--format=%an <%ae>"]);
    assert_eq!(author.trim(), "Robin <robin@example.invalid>");
}

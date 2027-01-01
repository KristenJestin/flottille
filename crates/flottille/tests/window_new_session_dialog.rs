//! The scenarios of #2698, a new session asked in a dialog: what to do, where, on what it runs,
//! then Start, by the keyboard alone as by the pointer; what is written stays when it closes and
//! goes with the project chosen; every way to start a session opens it. On GPUI's test platform in
//! front of a real daemon whose agent is the fake ACP agent, with a throwaway user. No window opens
//! on a screen.

use crate::common;
use crate::kit_common::pictured;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::composer::{Choice, Composer, project_choice_id};
use flottille_window::new_session::NEW_SESSION;
use flottille_window::shell::{STARTING, Selection};
use flottille_window::tree::{Part, project_id, session_id};
use gpui_design_system::omarchy::Environment;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, ElementId, Entity, Focusable as _, TestAppContext, VisualTestContext, px, size,
};
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_providers().with_env("FLOTTILLE_TEST_LIST_MODELS", "1");
    user.provider_script(
        "claude",
        json!({"models": ["fake-small", "fake-large"], "efforts": ["low", "high"]}),
    );
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

/// The window under the root the real one has, which moves the focus on Tab, on `atlas`'s page.
fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect = Arc::new(user.connector());
    let mut built = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(|cx| Shell::new_polled(connect, window, cx));
        built = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    let shell = built.unwrap();
    cx.simulate_resize(size(px(1280.), px(900.)));
    until(
        &shell,
        cx,
        "the projects and the providers are read",
        |cx| present(cx, project_id("atlas")) && shell.read_with(cx, |s, _| s.providers().known),
    );
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("atlas".into()), window, cx)
    });
    settle(&shell, cx);
    (shell, cx)
}

fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        step(shell, cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        step(shell, cx);
    }
}

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

fn keys(shell: &Entity<Shell>, cx: &mut VisualTestContext, pressed: &str) {
    cx.simulate_keystrokes(pressed);
    settle(shell, cx);
}

/// The project the dialog is open on, `None` while it is closed.
fn asked_on(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    shell.read_with(cx, |s, cx| {
        let form = s.new_session_form().read(cx);
        let on = form.on().filter(|_| form.is_open())?;
        Some(on.1.clone())
    })
}

fn composer(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<Composer> {
    shell
        .read_with(cx, |s, cx| {
            s.new_session_form().read(cx).composer().cloned()
        })
        .expect("the dialog was opened")
}

fn written(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    composer(shell, cx).read_with(cx, |c, cx| c.field().read(cx).value().to_string())
}

fn writing(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    let field = composer(shell, cx).read_with(cx, |c, _| c.field().clone());
    cx.update(|window, cx| field.read(cx).focus_handle(cx).is_focused(window))
}

/// Whether the keys are on the line of the project `name` in "Where".
fn on_the_line_of(cx: &mut VisualTestContext, name: &str) -> bool {
    let line = project_choice_id(name);
    cx.update(|window, _| window.try_find(line).and_then(|found| found.focused())) == Some(true)
}

fn sessions(user: &User) -> Vec<Value> {
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .clone()
}

fn session(user: &User, project: &str, message: &str) -> String {
    user.call(
        "agent.start",
        json!({"project": project, "message": message}),
    )
    .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Issue scenario 1.
#[gpui_kit::test]
fn by_keyboard_alone(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "borealis");
    let (shell, cx) = window(&user, cx);

    // Ctrl K, its line, and what to do: the caret is there.
    keys(&shell, cx, "ctrl-k");
    cx.simulate_input("New session");
    settle(&shell, cx);
    keys(&shell, cx, "enter");
    assert_eq!(asked_on(&shell, cx).as_deref(), Some("atlas"));
    assert!(writing(&shell, cx), "the caret is in the field");
    cx.simulate_input("Find out why the nightly runs twice");

    // Tab goes round the dialog, and a line of "Where" is chosen with Space.
    for _ in 0..30 {
        keys(&shell, cx, "tab");
        if on_the_line_of(cx, "borealis") {
            break;
        }
    }
    assert!(on_the_line_of(cx, "borealis"), "Tab never reached the line");
    // Down and up: a key presses what has the focus as it is let go.
    cx.update(|window, cx| window.press("space", cx));
    settle(&shell, cx);
    assert_eq!(asked_on(&shell, cx).as_deref(), Some("borealis"));
    assert_eq!(
        written(&shell, cx),
        "Find out why the nightly runs twice",
        "what is written goes with the project"
    );

    // Then Enter, in the field, starts it there.
    assert!(writing(&shell, cx), "and the caret is back in it");
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the session started", |cx| {
        asked_on(&shell, cx).is_none() && sessions(&user).len() == 1
    });
    assert_eq!(sessions(&user)[0]["project"], "borealis");
}

/// Issue scenario 2: the list's "+", closed or open, Ctrl K, a project's page, a place of it, a
/// session that did not start, and a window with no project to start it in.
#[gpui_kit::test]
fn every_way_to_start_a_session_today_opens_it(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    user.call(
        "workspace.create",
        json!({"project": "atlas", "name": "login"}),
    )
    .unwrap();
    let id = session(&user, "atlas", "Read the code");
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the workspace is ready", |cx| {
        present(cx, "place-new-session-login")
            && user
                .call(
                    "workspace.show",
                    json!({"project": "atlas", "name": "login"}),
                )
                .unwrap()["state"]
                == "ready"
    });
    settle(&shell, cx);
    let opened = |cx: &mut VisualTestContext, way: &str| {
        assert!(present(cx, NEW_SESSION), "{way} opens the dialog");
        assert_eq!(asked_on(&shell, cx).as_deref(), Some("atlas"), "{way}");
        assert!(writing(&shell, cx), "{way}: the caret is in the field");
        keys(&shell, cx, "escape");
        assert!(!present(cx, NEW_SESSION), "{way}: Escape closes it");
    };

    click(&shell, cx, "new-session");
    opened(cx, "the list");
    click(&shell, cx, "project-new-session");
    opened(cx, "the project's page");
    click(&shell, cx, "place-new-session-login");
    assert_eq!(
        composer(&shell, cx).read_with(cx, |c, _| c.choice().clone()),
        Choice::Workspace("login".into())
    );
    opened(cx, "a place of the project");
    keys(&shell, cx, "ctrl-k");
    cx.simulate_input("New session");
    settle(&shell, cx);
    keys(&shell, cx, "enter");
    opened(cx, "Ctrl K");

    // Over a session's page, which stays behind.
    click(&shell, cx, session_id(&id));
    click(&shell, cx, "new-session");
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Session(id))
    );
    opened(cx, "the list, over a session");
    // With the list closed to its faces.
    shell.update_in(cx, |s, window, cx| s.toggle_list(window, cx));
    settle(&shell, cx);
    click(&shell, cx, Part::Sessions.button_id());
    click(&shell, cx, "new-session");
    opened(cx, "the closed list");
}

#[gpui_kit::test]
fn with_no_project_one_is_made_first_then_the_dialog_opens_on_it(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, cx);
    user.call("project.remove", json!({"name": "atlas"}))
        .unwrap();
    until(&shell, cx, "no project is left", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().projects.is_empty())
    });
    settle(&shell, cx);
    shell.update_in(cx, |s, window, cx| s.new_session(window, cx));
    settle(&shell, cx);
    assert!(
        shell.read_with(cx, |s, cx| s.add_project_form().read(cx).is_open()),
        "a project is asked first"
    );
    assert!(asked_on(&shell, cx).is_none());
    click(&shell, cx, "add-project-way-nothing");
    cx.simulate_input("garden");
    until(&shell, cx, "where it goes is said", |cx| {
        present(cx, "add-project-made")
    });
    settle(&shell, cx);
    click(&shell, cx, "add-project-next");
    until(&shell, cx, "the dialog is on it", |cx| {
        asked_on(&shell, cx).as_deref() == Some("garden")
    });
}

#[gpui_kit::test]
fn closed_it_keeps_what_was_written_and_opens_on_it_again(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "borealis");
    let (shell, cx) = window(&user, cx);
    click(&shell, cx, "project-new-session");
    cx.simulate_input("Fix the login");
    settle(&shell, cx);
    click(&shell, cx, format!("{NEW_SESSION}-close"));
    assert!(asked_on(&shell, cx).is_none());

    // From another project's page too: what is written is found again where it was.
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("borealis".into()), window, cx)
    });
    settle(&shell, cx);
    click(&shell, cx, "new-session");
    assert_eq!(asked_on(&shell, cx).as_deref(), Some("atlas"));
    assert_eq!(written(&shell, cx), "Fix the login");

    // Erased, there is nothing to find: it opens on the project in front.
    keys(&shell, cx, "ctrl-a backspace escape");
    click(&shell, cx, "new-session");
    assert_eq!(asked_on(&shell, cx).as_deref(), Some("borealis"));
}

#[gpui_kit::test]
fn what_is_chosen_goes_with_the_project(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "borealis");
    let (shell, cx) = window(&user, cx);
    click(&shell, cx, "project-new-session");
    let atlas = composer(&shell, cx);
    cx.simulate_input("Look at ");
    let file = user.path("notes.txt");
    std::fs::write(&file, "three lines\n").unwrap();
    atlas.update_in(cx, |c, _, cx| c.attach_file(&file, cx));
    settle(&shell, cx);
    click(&shell, cx, "start-mode");
    click(&shell, cx, "start-mode-ask");
    atlas.update(cx, |c, cx| c.pick_model(Some("fake-large".into()), cx));

    assert_eq!(
        pictured(cx, "new-session-project-borealis-leading").as_deref(),
        Some("project:borealis")
    );
    click(&shell, cx, project_choice_id("borealis"));
    assert_eq!(asked_on(&shell, cx).as_deref(), Some("borealis"));
    let borealis = composer(&shell, cx);
    assert_ne!(atlas, borealis);
    assert_eq!(written(&shell, cx), "Look at File 1");
    assert_eq!(
        atlas.read_with(cx, |c, cx| c.field().read(cx).value().to_string()),
        "",
        "nothing of it is left behind"
    );
    click(&shell, cx, "send");
    until(&shell, cx, "the session started", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .session_page()
                .is_some_and(|page| !page.read(cx).id().starts_with(STARTING))
        })
    });
    let id = sessions(&user)[0]["id"].as_str().unwrap().to_owned();
    let agent = user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone();
    assert_eq!(agent["project"], "borealis");
    assert_eq!(agent["gate_mode"], "ask");
    assert_eq!(agent["chosen"]["model"], "fake-large");
    until(&shell, cx, "the agent got the file", |_| {
        user.provider_received("claude")
            .iter()
            .any(|sent| sent.to_string().contains("[File 1: notes.txt"))
    });
}

#[gpui_kit::test]
fn a_project_removed_while_the_dialog_is_on_it_leaves_what_is_written_to_another(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    project(&user, "borealis");
    let (shell, cx) = window(&user, cx);
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("borealis".into()), window, cx)
    });
    settle(&shell, cx);
    click(&shell, cx, "project-new-session");
    cx.simulate_input("Draw the map");
    user.call("project.remove", json!({"name": "borealis"}))
        .unwrap();
    until(&shell, cx, "the dialog is on the one left", |cx| {
        asked_on(&shell, cx).as_deref() == Some("atlas")
    });
    settle(&shell, cx);
    assert_eq!(written(&shell, cx), "Draw the map");
    assert!(!present(cx, project_choice_id("borealis")));
}

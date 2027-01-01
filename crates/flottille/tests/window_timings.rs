//! The window's timings (`docs/developer.md`, "Timings"): with Record timings on, opening a
//! session writes its requests and the time to its first frame with content, a slow frame says
//! its view, Settings' Developer mode holds the switch, the summary and Copy summary, and two
//! windows of one process each record their own. On GPUI's test platform in front of real
//! daemons in temporary folders. No window opens on a screen.

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::timings::Timings;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn timings_file(user: &User) -> PathBuf {
    user.path("state/flottille/timings.jsonl")
}

/// What the window wrote, beside the daemon's file.
fn window_file(user: &User) -> PathBuf {
    user.path("state/flottille/timings-window.jsonl")
}

fn lines_of(file: &Path) -> Vec<Value> {
    std::fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn actions_of(file: &Path, action: &str) -> Vec<Value> {
    lines_of(file)
        .into_iter()
        .filter(|line| line["kind"] == "action" && line["action"] == action)
        .collect()
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(3600.)));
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
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

fn present(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn click(cx: &mut VisualTestContext, id: &str) {
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

fn recording(cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| flottille_window::timings::on(cx))
}

/// A project and a session of it, every name of it invented and distinctive: its agent's id.
fn session(user: &User) -> String {
    let folder = user.path("work/zebra-orchard-7731");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "quokka\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call(
        "project.add",
        json!({"folder": folder, "name": "marmalade-heron"}),
    )
    .unwrap();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "marmalade-heron", "message": "paint the quokka lighthouse 4821"}),
        )
        .unwrap();
    let agent = answer["agent"]["id"].as_str().unwrap().to_owned();
    user.call(
        "agent.rename",
        json!({"agent": agent, "title": "Velvet tangerine expedition"}),
    )
    .unwrap();
    agent
}

fn open_session(shell: &Entity<Shell>, cx: &mut VisualTestContext, agent: &str) {
    until(shell, cx, "the window follows the daemon", recording);
    until(shell, cx, "the session is in the tree", |cx| {
        present(cx, session_id(agent))
    });
    settle(cx);
    cx.update(|window, cx| window.click(session_id(agent), cx));
}

fn open_settings(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click("settings", cx));
    until(shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
}

#[gpui_kit::test]
fn opening_a_session_records_its_round_trips_and_first_frame(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    let agent = session(&user);
    user.call("developer.set", json!({"timings": true}))
        .unwrap();
    let (shell, cx) = window(&user, cx);

    open_session(&shell, cx, &agent);

    let file = window_file(&user);
    until(&shell, cx, "the session's opening is written", |_| {
        !actions_of(&file, "session").is_empty()
    });
    let lines = lines_of(&file);
    let action = &actions_of(&file, "session")[0];
    assert!(action["first_frame_ms"].as_f64().unwrap() > 0.0, "{action}");
    let id = action["id"].as_u64().unwrap();
    let trips: Vec<&Value> = lines
        .iter()
        .filter(|line| line["kind"] == "round_trip" && line["action"] == id)
        .collect();
    assert!(!trips.is_empty(), "{lines:#?}");
    assert_eq!(action["requests"], trips.len(), "{lines:#?}");
    assert!(
        trips.iter().all(|trip| trip["ms"].as_f64().is_some()),
        "{trips:?}"
    );
    // The daemon answered them, and said so in its own file. A window's presence is answered
    // before the daemon times anything (it belongs to the connection), whichever trip came first.
    let timed = trips
        .iter()
        .find(|trip| trip["method"] != "presence.set")
        .expect("a trip the daemon times");
    assert!(
        lines_of(&timings_file(&user))
            .iter()
            .any(|line| line["kind"] == "request" && line["method"] == timed["method"]),
        "{lines:#?}"
    );
    // Nothing the user wrote, named or chose, in either file.
    let text = std::fs::read_to_string(&file).unwrap()
        + &std::fs::read_to_string(timings_file(&user)).unwrap();
    for content in [
        "zebra-orchard-7731",
        "marmalade-heron",
        "quokka",
        "Velvet tangerine",
        &agent,
        user.path("").to_str().unwrap(),
    ] {
        assert!(!text.contains(content), "{content} in {text}");
    }
}

#[test]
fn the_frames_say_which_views_were_built_by_type_and_nothing_while_off() {
    struct Quiet;
    struct Often;
    let dir = tempfile::tempdir().unwrap();
    let daemon_file = dir.path().join("timings.jsonl");
    let file = dir.path().join("timings-window.jsonl");
    let timings = Arc::new(Timings::default());
    // Off, nothing is counted.
    timings.built::<Often>();
    timings.frames();
    timings.follow(true, &daemon_file);
    for _ in 0..3 {
        timings.built::<Often>();
    }
    timings.built::<Quiet>();
    timings.ticked(["face", "thought"]);
    timings.ticked(["face"]);
    timings.frames();

    let deadline = Instant::now() + Duration::from_secs(10);
    while lines_of(&file).is_empty() {
        assert!(Instant::now() < deadline, "no line");
        std::thread::sleep(Duration::from_millis(20));
    }
    let lines = lines_of(&file);
    assert_eq!(lines.len(), 1, "{lines:?}");
    let built = lines[0]["built"].as_array().unwrap();
    let said: Vec<(bool, u64)> = built
        .iter()
        .map(|row| {
            let often = row["view"].as_str().unwrap().ends_with("::Often");
            (often, row["count"].as_u64().unwrap())
        })
        .collect();
    assert_eq!(said, [(true, 3), (false, 1)], "the most often first");
    let summary = flottille_core::timings::summary(&lines, None);
    assert_eq!(summary["frames"]["a_second"], 0.0, "no window drew");
    let text = flottille_core::timings::said(&summary).join("\n");
    assert!(
        text.contains("The window last drew 0.0 frames a second"),
        "{text}"
    );
    assert!(
        text.contains("its clock drew for face × 2, thought × 1"),
        "{text}"
    );
}

#[test]
fn a_slow_frame_is_recorded_with_its_view() {
    let dir = tempfile::tempdir().unwrap();
    let daemon_file = dir.path().join("timings.jsonl");
    let file = dir.path().join("timings-window.jsonl");
    let timings = Arc::new(Timings::default());
    timings.follow(true, &daemon_file);

    {
        let _frame = timings.frame("conversation");
        std::thread::sleep(flottille_window::timings::SLOW_FRAME + Duration::from_millis(20));
    }
    drop(timings.frame("a-quick-view"));

    let deadline = Instant::now() + Duration::from_secs(10);
    while !lines_of(&file)
        .iter()
        .any(|line| line["kind"] == "slow_frame" && line["view"] == "conversation")
    {
        assert!(Instant::now() < deadline, "{:?}", lines_of(&file));
        std::thread::sleep(Duration::from_millis(20));
    }
    let lines = lines_of(&file);
    let slow = lines
        .iter()
        .find(|line| line["view"] == "conversation")
        .unwrap();
    assert!(slow["ms"].as_f64().unwrap() >= 50.0, "{slow}");
    assert!(
        !lines.iter().any(|line| line["view"] == "a-quick-view"),
        "{lines:#?}"
    );
    // Written beside the daemon's file, never into it.
    assert!(!daemon_file.exists());
}

#[gpui_kit::test]
fn the_switch_records_timings_and_copies_their_summary(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, cx);
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned())
        .unwrap();
    until(&shell, cx, "the general tab is there", |cx| {
        present(cx, "settings-subject-version")
    });
    click(cx, "settings-subject-version");
    until(&shell, cx, "the developer mode is read", |cx| {
        page.read_with(cx, |p, _| p.developer().is_some())
    });
    assert!(!page.read_with(cx, |p, _| p.timings_on()));
    assert!(!present(cx, "timings-summary"));

    click(cx, "timings-switch");
    until(&shell, cx, "the summary is read", |cx| {
        page.read_with(cx, |p, _| p.timings_said().is_some())
    });
    until(&shell, cx, "the summary is shown", |cx| {
        present(cx, "timings-summary")
    });
    assert_eq!(
        user.call("developer.show", json!({})).unwrap()["timings"],
        true
    );
    until(&shell, cx, "the window records too", recording);

    click(cx, "timings-copy");
    until(&shell, cx, "the summary is copied", |cx| {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .is_some_and(|text| text.contains("lines of timings."))
    });
    until(&shell, cx, "a toast says it", |cx| {
        shell.read_with(cx, |s, cx| {
            s.toasts()
                .read(cx)
                .toasts()
                .any(|toast| toast.title() == "Summary copied")
        })
    });

    click(cx, "timings-switch");
    until(&shell, cx, "the summary folds away", |cx| {
        !present(cx, "timings-summary")
    });
    until(&shell, cx, "the window stops recording", |cx| {
        !recording(cx)
    });
    assert_eq!(
        user.call("developer.show", json!({})).unwrap()["timings"],
        false
    );
}

#[gpui_kit::test]
fn two_windows_of_one_process_record_apart(a: &mut TestAppContext, b: &mut TestAppContext) {
    let (first, second) = (User::with_fake_agent(), User::new());
    let agent = session(&first);
    first
        .call("developer.set", json!({"timings": true}))
        .unwrap();
    second
        .call("developer.set", json!({"timings": true}))
        .unwrap();
    let (first_shell, a) = window(&first, a);
    let (second_shell, b) = window(&second, b);
    until(&second_shell, b, "the second window records", recording);

    open_session(&first_shell, a, &agent);
    open_settings(&second_shell, b);

    until(
        &first_shell,
        a,
        "the first window's session is written",
        |_| !actions_of(&window_file(&first), "session").is_empty(),
    );
    until(
        &second_shell,
        b,
        "the second window's Settings are written",
        |_| !actions_of(&window_file(&second), "settings").is_empty(),
    );
    // Each its own: neither file holds the other window's action or requests.
    assert!(actions_of(&window_file(&first), "settings").is_empty());
    assert!(actions_of(&window_file(&second), "session").is_empty());
    let asked_of = |user: &User, method: &str| {
        lines_of(&window_file(user))
            .iter()
            .any(|line| line["kind"] == "round_trip" && line["method"] == method)
    };
    assert!(asked_of(&first, "agent.show") || asked_of(&first, "agent.tree"));
    assert!(!asked_of(&second, "agent.show") && !asked_of(&second, "agent.tree"));
}

#[gpui_kit::test]
fn opening_the_agents_panel_is_recorded_as_a_panel(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    let agent = session(&user);
    user.call("developer.set", json!({"timings": true}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    // Not wide: the session's rail, with its Agents, is a drawer the user opens.
    cx.simulate_resize(size(px(1000.), px(1600.)));
    open_session(&shell, cx, &agent);
    let file = window_file(&user);
    until(&shell, cx, "the session's opening is written", |_| {
        !actions_of(&file, "session").is_empty()
    });
    until(&shell, cx, "Session details is there", |cx| {
        present(cx, "open-rail")
    });

    click(cx, "open-rail");

    until(&shell, cx, "the panel's opening is written", |_| {
        !actions_of(&file, "panel").is_empty()
    });
    let panel = &actions_of(&file, "panel")[0];
    assert!(panel["first_frame_ms"].as_f64().unwrap() >= 0.0, "{panel}");
}

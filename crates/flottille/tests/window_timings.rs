//! The window's timings (`docs/developer.md`, "Timings"): with Record timings on, opening a
//! session writes its requests and the time to its first frame with content, a slow frame says
//! its view, and Settings' Developer mode holds the switch, the summary and Copy summary. On GPUI's
//! test platform in front of a real daemon in temporary folders. No window opens on a screen.
//!
//! The window records for its process: each test turns it off again for its own file when it
//! ends (`Recording`), and a window of another test's daemon never turns this one's off.

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// The window records for its process, to one file: the tests of this file, each with a daemon
/// and a file of its own, take turns.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// This test's turn, and the window's recording turned off for `file` when it ends, however it
/// ends.
struct Recording(
    PathBuf,
    #[allow(dead_code)] std::sync::MutexGuard<'static, ()>,
);

impl Recording {
    fn of(file: PathBuf) -> Recording {
        let turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        Recording(file, turn)
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        flottille_window::timings::follow(false, &self.0);
    }
}

fn timings_file(user: &User) -> PathBuf {
    user.path("state/flottille/timings.jsonl")
}

fn lines_of(file: &Path) -> Vec<Value> {
    std::fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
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

#[gpui_kit::test]
fn opening_a_session_records_its_round_trips_and_first_frame(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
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
    user.call("developer.set", json!({"timings": true}))
        .unwrap();
    let file = timings_file(&user);
    let _recording = Recording::of(file.clone());
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the window follows the daemon", |_| {
        flottille_window::timings::on()
    });
    until(&shell, cx, "the session is in the tree", |cx| {
        present(cx, session_id(&agent))
    });
    settle(cx);

    cx.update(|window, cx| window.click(session_id(&agent), cx));

    until(&shell, cx, "the session's opening is written", |_| {
        lines_of(&file)
            .iter()
            .any(|line| line["kind"] == "action" && line["action"] == "session")
    });
    let lines = lines_of(&file);
    let action = lines
        .iter()
        .find(|line| line["kind"] == "action" && line["action"] == "session")
        .unwrap();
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
    // The daemon answered them, and said so in the same file.
    assert!(
        lines
            .iter()
            .any(|line| line["kind"] == "request" && line["method"] == trips[0]["method"]),
        "{lines:#?}"
    );
    // Nothing the user wrote, named or chose.
    let text = std::fs::read_to_string(&file).unwrap();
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
fn a_slow_frame_is_recorded_with_its_view() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("timings.jsonl");
    let _recording = Recording::of(file.clone());
    flottille_window::timings::follow(true, &file);

    {
        let _frame = flottille_window::timings::frame("conversation");
        std::thread::sleep(flottille_window::timings::SLOW_FRAME + Duration::from_millis(20));
    }
    drop(flottille_window::timings::frame("a-quick-view"));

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
}

#[gpui_kit::test]
fn the_switch_records_timings_and_copies_their_summary(cx: &mut TestAppContext) {
    let user = User::new();
    let _recording = Recording::of(timings_file(&user));
    let (shell, cx) = window(&user, cx);
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned())
        .unwrap();
    until(&shell, cx, "the general tab is there", |cx| {
        present(cx, "settings-tabs-general")
    });
    click(cx, "settings-tabs-general");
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
    until(&shell, cx, "the window records too", |_| {
        flottille_window::timings::on()
    });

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
    assert_eq!(
        user.call("developer.show", json!({})).unwrap()["timings"],
        false
    );
}

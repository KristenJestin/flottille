//! The window's side of #1119: the Version section of Settings, General, and the top bar's button
//! (#1574) say the update, Restart to update asks first when agents run, and a window whose daemon came
//! back on another build starts again from the new binary, on the page it showed. On GPUI's test
//! platform in front of a real daemon in temporary folders, its agents the fake ACP agent, its
//! binary a link to the real one in a folder of its own: no window opens on a screen, nothing is
//! written beside the real binary.

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::window_whats_new::{Kept, silent_releases};
use common::User;
use flottille_window::Shell;
use flottille_window::shell::Selection;
use gpui_design_system::motion::PANEL;
use gpui_design_system::omarchy::Environment;
use gpui_design_system::{palette, seen};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// A version above any this build can have.
const NEWER: &str = "99.0.0";

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    window_from(Path::new(env!("CARGO_BIN_EXE_flottille")), user, cx)
}

/// [`window`], run from `binary` as an installed one is from the daemon's: while the daemon starts
/// again, a connection of the window's may start one first, from the window's own binary.
fn window_from<'a>(
    binary: &Path,
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    window_on(user, Arc::new(user.connector_through(binary)), cx)
}

/// [`window`], its connections made by `connect`.
fn window_on<'a>(
    user: &User,
    connect: flottille_window::link::Connect,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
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

fn click(cx: &mut VisualTestContext, id: &str) {
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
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

/// Flottille's binary in a folder of its own (a link to the real one): the daemon started
/// through it stages beside it, never beside the real binary.
struct Installed {
    _folder: tempfile::TempDir,
    path: PathBuf,
}

fn installed() -> Installed {
    let folder = tempfile::Builder::new()
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let path = folder.path().join("flottille");
    if std::fs::hard_link(env!("CARGO_BIN_EXE_flottille"), &path).is_err() {
        let copied = std::process::Command::new("cp")
            .arg(env!("CARGO_BIN_EXE_flottille"))
            .arg(&path)
            .status()
            .unwrap();
        assert!(copied.success());
    }
    Installed {
        _folder: folder,
        path,
    }
}

/// The daemon of `user` started through `binary`: the window's connections then reach it. It
/// runs from that copy, never from the shared test binary, beside which it would stage.
fn start_through(user: &User, binary: &Path) {
    let output = user
        .command_through(binary, &["status", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let status: Value = serde_json::from_slice(&output.stdout).unwrap();
    let pid = status["pid"].as_u64().unwrap_or_else(|| panic!("{status}"));
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).unwrap();
    assert_eq!(exe, binary.canonicalize().unwrap());
}

/// A build at `NEWER` staged beside `binary`, as a download leaves it.
fn staged_beside(binary: &Path) {
    let staging = binary.with_file_name("flottille.next");
    std::fs::create_dir(&staging).unwrap();
    std::fs::write(staging.join("flottille"), "#!/bin/sh\n").unwrap();
    std::fs::write(
        staging.join("staged.json"),
        json!({"version": NEWER, "sha256": "0", "channel": "stable", "notes": []}).to_string(),
    )
    .unwrap();
}

/// A user whose fake agent works long on "work long", its project `app` added.
fn with_a_long_turn() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "work long", "do": [{"wait": 60000}, {"say": "done"}]},
        {"when": "hello", "do": [{"say": "hi"}]}
    ]}));
    let folder = user.path("work/app");
    user.git_init(&folder);
    user.git(
        &folder,
        &["commit", "--quiet", "--allow-empty", "-m", "start"],
    );
    user
}

fn add_project(user: &User) {
    user.call(
        "project.add",
        json!({"folder": user.path("work/app"), "name": "app"}),
    )
    .unwrap();
}

fn start(user: &User, message: &str) -> String {
    user.call("agent.start", json!({"project": "app", "message": message}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn shown(user: &User) -> Value {
    user.call("update.show", json!({})).unwrap()
}

#[gpui_kit::test]
fn the_version_section_and_the_top_bar_say_a_build_staged(cx: &mut TestAppContext) {
    let user = User::new();
    let binary = installed();
    start_through(&user, &binary.path);
    staged_beside(&binary.path);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the window reads the update", |cx| {
        shell.read_with(cx, |s, cx| s.version().read(cx).shown().is_some())
    });
    // The window read it at its connection, before the build was staged: Check now reads again.
    shell.update_in(cx, |shell, window, cx| {
        shell.open_settings_at(flottille_window::settings::Reveal::Version, window, cx)
    });
    settle(cx);
    click(cx, "version-check-now");

    until(&shell, cx, "the build staged is said", |cx| {
        label(cx, "version-state-text").as_deref() == Some(flottille_window::version::READY)
    });
    let this = shown(&user)["version"].as_str().unwrap().to_owned();
    assert!(
        label(cx, "version-build-text").is_some_and(|said| said.starts_with(&this)),
        "{:?}",
        label(cx, "version-build-text")
    );
    assert!(visible(cx, "version-restart-button"));
    until(&shell, cx, "the top bar says it", |cx| {
        label(cx, "update").as_deref() == Some("Ready: restart to update")
    });
}

/// #2189: Check now while the daemon checks already. The answer was made before that check failed
/// and comes after: the section still says that it failed, not that it checks.
#[gpui_kit::test]
fn an_answer_older_than_the_check_s_end_does_not_take_it_back(cx: &mut TestAppContext) {
    let (releases, hang_up) = silent_releases();
    let user = User::new()
        .with_update_check()
        .with_env("FLOTTILLE_RELEASES", &releases);
    let answer = Kept::of("update.check");
    let (between, connector) = (answer.clone(), user.connector());
    let (shell, cx) = window_on(&user, Arc::new(move || between.through(connector()?)), cx);
    let section = shell.read_with(cx, |s, _| s.version().clone());
    let says = |cx: &mut VisualTestContext| {
        section.read_with(cx, |section, _| {
            section
                .shown()
                .map(|shown| (shown.checking, shown.failed.is_some()))
        })
    };
    until(&shell, cx, "the daemon checks", |cx| {
        says(cx) == Some((true, false))
    });
    section.update(cx, |section, cx| section.check_now(cx));
    until(&shell, cx, "the answer is made", |_| {
        answer.came.load(Ordering::SeqCst)
    });

    hang_up.store(true, Ordering::SeqCst);
    until(&shell, cx, "the check failed", |cx| {
        says(cx) == Some((false, true))
    });
    answer.let_go.store(true, Ordering::SeqCst);
    until(&shell, cx, "the answer comes", |_| {
        answer.given.load(Ordering::SeqCst)
    });
    // Taken by the window: it may ask again.
    let rounds = std::cell::Cell::new(0);
    until(&shell, cx, "the window took it", |_| {
        rounds.set(rounds.get() + 1);
        rounds.get() > 40
    });
    assert_eq!(says(cx), Some((false, true)), "it still says so");
}

#[test]
fn the_download_s_progress_moves_its_amount_not_its_lines() {
    let at = |done: u64| {
        flottille_window::version::Shown::of(&json!({
            "latest": NEWER,
            "downloading": {"done": done, "total": 40_000_000},
        }))
    };
    let (start, later) = (at(1_000_000), at(20_000_000));
    // The top bar's tooltip says the share, which the ring shows too; the line never the amount.
    assert_eq!(
        start.mark(None).unwrap().tooltip,
        format!("Downloading {NEWER} · 3 %")
    );
    assert_eq!(later.mark(None).unwrap().share, Some(0.5));
    // The section's line says the state alone; the amount is beside the bar.
    assert_eq!(start.state_line(), "Downloading…");
    assert_eq!(later.state_line(), start.state_line());
    assert_eq!(start.amount_line().as_deref(), Some("1.0 MB of 40.0 MB"));
    assert_eq!(later.amount_line().as_deref(), Some("20.0 MB of 40.0 MB"));
    // The share received, when the server said the size.
    assert_eq!(later.share(), Some(0.5));
}

#[test]
fn a_download_of_unknown_size_says_the_bytes_and_no_share() {
    let shown = flottille_window::version::Shown::of(&json!({
        "latest": NEWER,
        "downloading": {"done": 5_000_000, "total": null},
    }));
    assert_eq!(shown.amount_line().as_deref(), Some("5.0 MB"));
    assert_eq!(shown.share(), None);
    let none = flottille_window::version::Shown::of(&json!({"latest": NEWER}));
    assert_eq!(none.amount_line(), None);
}

#[gpui_kit::test]
fn restart_to_update_with_agents_running_asks_first(cx: &mut TestAppContext) {
    let user = with_a_long_turn();
    let binary = installed();
    start_through(&user, &binary.path);
    add_project(&user);
    staged_beside(&binary.path);
    let agent = start(&user, "work long");
    let deadline = Instant::now() + Duration::from_secs(20);
    while user.status()["agents"]["running"] != 1 {
        assert!(Instant::now() < deadline, "the agent never ran");
        std::thread::sleep(Duration::from_millis(50));
    }
    let pid = user.status()["pid"].clone();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session runs in the window", |cx| {
        shell.read_with(cx, |s, _| {
            s.snapshot()
                .sessions
                .iter()
                .any(|session| session.id == agent && session.mark.is_some())
        })
    });
    shell.update_in(cx, |shell, window, cx| {
        shell.open_settings_at(flottille_window::settings::Reveal::Version, window, cx)
    });
    // The section unfolds as it shows up: its clock runs, or its last row stays folded away.
    until(&shell, cx, "Restart to update is offered", |cx| {
        settle(cx);
        visible(cx, "version-restart-button")
    });

    click(cx, "version-restart-button");

    let section = shell.read_with(cx, |s, _| s.version().clone());
    // The daemon is asked which sessions a restart stops first.
    until(&shell, cx, "the restart asks first", |cx| {
        section.read_with(cx, |section, _| section.is_confirming())
    });
    settle(cx);
    assert!(
        visible(cx, "version-restart"),
        "the one confirmation dialog"
    );
    assert_eq!(
        section.read_with(cx, |section, _| section.stopping().len()),
        1,
        "it says which sessions stop"
    );
    assert!(visible(cx, "version-restart-session-0") || visible(cx, "version-restart-sessions"));
    // Nothing is asked of the daemon before the user answers.
    assert_eq!(shown(&user)["restart"], Value::Null);
    assert_eq!(user.status()["pid"], pid);

    click(cx, "version-restart-idle");

    until(&shell, cx, "the restart waits for no agent to run", |cx| {
        label(cx, "version-state-text").is_some_and(|said| said.contains("once Flottille is idle"))
    });
    assert_eq!(shown(&user)["restart"], "idle");
    assert_eq!(
        user.status()["pid"],
        pid,
        "the daemon runs on while the agent works"
    );
    assert!(!section.read_with(cx, |section, _| section.is_confirming()));
}

#[gpui_kit::test]
fn restart_to_update_asks_while_a_session_only_waits(cx: &mut TestAppContext) {
    let user = with_a_long_turn();
    let binary = installed();
    start_through(&user, &binary.path);
    add_project(&user);
    staged_beside(&binary.path);
    // Its turn ended: no agent works, but its process lives on, and a restart stops it.
    let agent = start(&user, "hello");
    let deadline = Instant::now() + Duration::from_secs(20);
    while user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] != "idle" {
        assert!(Instant::now() < deadline, "the turn never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(user.status()["agents"]["running"], 0);
    let pid = user.status()["pid"].clone();
    let (shell, cx) = window(&user, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_settings_at(flottille_window::settings::Reveal::Version, window, cx)
    });
    // The section unfolds as it shows up: its clock runs, or its last row stays folded away.
    until(&shell, cx, "Restart to update is offered", |cx| {
        settle(cx);
        visible(cx, "version-restart-button")
    });

    // The section has finished unfolding: a click while it still fades in can land on nothing.
    settle(cx);
    click(cx, "version-restart-button");

    let section = shell.read_with(cx, |s, _| s.version().clone());
    until(&shell, cx, "the restart asks first", |cx| {
        section.read_with(cx, |section, _| section.is_confirming())
    });
    assert_eq!(
        section.read_with(cx, |section, _| section.stopping().len()),
        1,
        "it says which sessions stop"
    );
    assert_eq!(shown(&user)["restart"], Value::Null);
    assert_eq!(
        user.status()["pid"],
        pid,
        "nothing restarted before the answer"
    );
}

/// The daemon started again through `binary` and read what was staged beside it: what
/// `staged_beside` leaves is no build (its sum is wrong), which only a start removes.
fn restarted_and_read_the_staging(binary: &Path) {
    let staging = binary.with_file_name("flottille.next");
    let deadline = Instant::now() + Duration::from_secs(20);
    while staging.exists() {
        assert!(Instant::now() < deadline, "the daemon never restarted");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// #2062, the maintainer's sequence: a build downloaded, Ready, no session running. Restart to
/// update, in the place Download had, offers Restart now and Restart when idle; this build stays
/// what runs until Restart now.
#[gpui_kit::test]
fn restart_to_update_with_no_session_offers_restart_now(cx: &mut TestAppContext) {
    let user = User::new();
    let binary = installed();
    start_through(&user, &binary.path);
    staged_beside(&binary.path);
    let pid = user.status()["pid"].clone();
    let this = shown(&user)["version"].as_str().unwrap().to_owned();
    let (shell, cx) = window_from(&binary.path, &user, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_settings_at(flottille_window::settings::Reveal::Version, window, cx)
    });
    // The section unfolds as it shows up: its clock runs, or its last row stays folded away.
    until(&shell, cx, "Restart to update is offered", |cx| {
        settle(cx);
        visible(cx, "version-restart-button")
    });
    settle(cx);
    assert_eq!(
        label(cx, "version-state-text").as_deref(),
        Some(flottille_window::version::READY)
    );
    assert!(
        label(cx, "version-build-text").is_some_and(|said| said.starts_with(&this)),
        "this build is what runs: {:?}",
        label(cx, "version-build-text")
    );

    click(cx, "version-restart-button");

    let section = shell.read_with(cx, |s, _| s.version().clone());
    until(&shell, cx, "the restart asks first", |cx| {
        section.read_with(cx, |section, _| section.is_confirming())
    });
    settle(cx);
    assert!(
        visible(cx, "version-restart"),
        "the one confirmation dialog"
    );
    assert_eq!(
        label(cx, "version-restart-action").as_deref(),
        Some("Restart now")
    );
    assert!(visible(cx, "version-restart-idle"), "Restart when idle");
    assert!(
        section.read_with(cx, |section, _| section.stopping().is_empty()),
        "no session stops"
    );
    // Nothing is applied before the user answers.
    let said = shown(&user);
    assert_eq!(said["restart"], Value::Null, "{said}");
    assert_eq!(said["staged"], NEWER, "{said}");
    assert_eq!(said["version"], this.as_str(), "{said}");
    assert_eq!(user.status()["pid"], pid, "nothing restarted");
    assert!(
        label(cx, "version-build-text").is_some_and(|said| said.starts_with(&this)),
        "{:?}",
        label(cx, "version-build-text")
    );

    click(cx, "version-restart-action");

    restarted_and_read_the_staging(&binary.path);
    assert!(!section.read_with(cx, |section, _| section.is_confirming()));
}

/// #2062: the top bar's popover asks the same, with no session running.
#[gpui_kit::test]
fn restart_from_the_popover_with_no_session_offers_restart_now(cx: &mut TestAppContext) {
    let user = User::new();
    let binary = installed();
    start_through(&user, &binary.path);
    staged_beside(&binary.path);
    let pid = user.status()["pid"].clone();
    let (shell, cx) = window_from(&binary.path, &user, cx);
    until(&shell, cx, "the top bar offers the restart", |cx| {
        label(cx, "update").as_deref() == Some("Ready: restart to update")
    });
    settle(cx);
    click(cx, "update");
    until(&shell, cx, "Restart to update is offered", |cx| {
        visible(cx, "update-restart")
    });

    click(cx, "update-restart");

    assert!(gone(cx, "update-popover-menu"));
    let section = shell.read_with(cx, |s, _| s.version().clone());
    until(&shell, cx, "the restart asks first", |cx| {
        section.read_with(cx, |section, _| section.is_confirming())
    });
    settle(cx);
    assert!(
        visible(cx, "version-restart"),
        "the one confirmation dialog"
    );
    assert!(visible(cx, "version-restart-idle"), "Restart when idle");
    assert_eq!(shown(&user)["restart"], Value::Null);
    assert_eq!(user.status()["pid"], pid, "nothing restarted");

    click(cx, "version-restart-idle");

    // Nothing runs: idle at once, the daemon restarts.
    restarted_and_read_the_staging(&binary.path);
}

#[gpui_kit::test]
fn the_window_comes_back_on_its_page_after_the_update(
    cx: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    let user = with_a_long_turn();
    add_project(&user);
    let agent = start(&user, "hello");
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is listed", |cx| {
        shell.read_with(cx, |s, _| {
            s.snapshot()
                .sessions
                .iter()
                .any(|session| session.id == agent)
        })
    });
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Session(agent.clone()), window, cx)
    });
    settle(cx);
    let asked: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
    let asking = asked.clone();
    // This window says another build than the daemon's: the daemon started again from a new one.
    shell.update(cx, |shell, _| {
        shell.set_build(
            "0.0.0 (test, 000000000000)".to_owned(),
            Arc::new(move |page| {
                asking.lock().unwrap().push(page);
                true
            }),
        )
    });

    // Anything the daemon says of the update shows its build.
    user.call("update.set", json!({"check": "never"})).unwrap();

    until(&shell, cx, "the window asks to start again", |_| {
        !asked.lock().unwrap().is_empty()
    });
    settle(cx);
    let page = asked.lock().unwrap().clone();
    assert_eq!(
        page,
        [Some(format!("session:{agent}"))],
        "once, with its page"
    );

    // The window started again from the new binary opens that page.
    let (again, cx) = window(&user, second);
    again.update(cx, |shell, _| shell.reopen(page[0].as_deref().unwrap()));
    until(&again, cx, "the page shown before", |cx| {
        again.read_with(cx, |s, _| {
            s.selected() == Some(&Selection::Session(agent.clone()))
        })
    });
}

#[gpui_kit::test]
fn a_window_of_the_daemon_s_build_does_not_start_again(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = window(&user, cx);
    let full = shown(&user)["full"].as_str().unwrap().to_owned();
    let asked: Arc<Mutex<usize>> = Arc::default();
    let asking = asked.clone();
    shell.update(cx, |shell, _| {
        shell.set_build(
            full,
            Arc::new(move |_| {
                *asking.lock().unwrap() += 1;
                true
            }),
        )
    });

    user.call("update.set", json!({"check": "never"})).unwrap();
    until(&shell, cx, "the window reads the update", |cx| {
        shell.read_with(cx, |s, cx| {
            s.version()
                .read(cx)
                .shown()
                .is_some_and(|shown| !shown.automatically)
        })
    });

    assert_eq!(*asked.lock().unwrap(), 0);
}

// ── The download's bar ─────────────────────────────────────────────────────────────────────────

/// The Version section of Settings open on a window whose daemon has read the update.
fn version_open<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the window reads the update", |cx| {
        shell.read_with(cx, |s, cx| s.version().read(cx).shown().is_some())
    });
    shell.update_in(cx, |shell, window, cx| {
        shell.open_settings_at(flottille_window::settings::Reveal::Version, window, cx)
    });
    settle(cx);
    (shell, cx)
}

/// What the daemon says while it downloads `done` bytes of `total`.
fn downloading(done: u64, total: Option<u64>) -> flottille_window::version::Shown {
    flottille_window::version::Shown::of(&json!({
        "latest": NEWER,
        "downloading": {"done": done, "total": total},
    }))
}

fn say(shell: &Entity<Shell>, shown: flottille_window::version::Shown, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, cx| {
        shell
            .version()
            .update(cx, |section, cx| section.set_shown(shown, cx))
    });
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn advance(cx: &mut VisualTestContext, by: Duration) {
    let mut gone = Duration::ZERO;
    while gone < by {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        gone += Duration::from_millis(16);
    }
}

fn width(cx: &mut VisualTestContext, id: &str) -> Option<f32> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .map(|found| f32::from(found.bounds().size.width))
    })
}

fn left(cx: &mut VisualTestContext, id: &str) -> f32 {
    cx.update(|window, _| f32::from(window.find(id.to_owned()).bounds().origin.x))
}

/// How much of the bar `bar` is filled, 0 to 1.
fn filled(cx: &mut VisualTestContext, bar: &str) -> f32 {
    let track = width(cx, bar).expect("the bar is drawn");
    width(cx, &format!("{bar}-fill")).expect("its fill is drawn") / track
}

#[gpui_kit::test]
fn a_download_shows_a_bar_that_fills(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = version_open(&user, cx);
    assert!(!visible(cx, "version-bar-1"), "no bar before a download");

    say(&shell, downloading(20_000_000, Some(40_000_000)), cx);
    advance(cx, Duration::from_millis(600));
    assert!(visible(cx, "version-bar-1"));
    assert!((filled(cx, "version-bar-1") - 0.5).abs() < 0.01);
    assert_eq!(
        label(cx, "version-download-amount").as_deref(),
        Some("20.0 MB of 40.0 MB")
    );
    assert!(visible(cx, "version-download-cancel"));

    // Between two readings the fill moves smoothly, and never back.
    say(&shell, downloading(30_000_000, Some(40_000_000)), cx);
    advance(cx, Duration::from_millis(100));
    let mid = filled(cx, "version-bar-1");
    assert!(mid > 0.5 && mid < 0.75, "on its way: {mid}");
    say(&shell, downloading(25_000_000, Some(40_000_000)), cx);
    advance(cx, Duration::from_millis(600));
    assert!(
        (filled(cx, "version-bar-1") - 0.75).abs() < 0.01,
        "a lower reading does not take it back"
    );
    assert_eq!(
        label(cx, "version-download-amount").as_deref(),
        Some("25.0 MB of 40.0 MB"),
        "the amount is the daemon's last word"
    );
}

#[gpui_kit::test]
fn a_download_of_unknown_size_shows_a_moving_bar(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = version_open(&user, cx);

    say(&shell, downloading(5_000_000, None), cx);
    advance(cx, Duration::from_millis(600));

    assert!(visible(cx, "version-bar-1"));
    assert_eq!(
        label(cx, "version-download-amount").as_deref(),
        Some("5.0 MB"),
        "the bytes received, no total"
    );
    let track = width(cx, "version-bar-1").unwrap();
    let stripe = width(cx, "version-bar-1-fill").unwrap();
    assert!(stripe > 0. && stripe < track, "a stripe, not a fill");
    let first = left(cx, "version-bar-1-fill");
    advance(cx, Duration::from_millis(300));
    assert_ne!(left(cx, "version-bar-1-fill"), first, "the stripe moves");
}

#[gpui_kit::test]
fn a_finished_download_folds_the_bar_and_offers_restart(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = version_open(&user, cx);
    say(&shell, downloading(20_000_000, Some(40_000_000)), cx);
    advance(cx, Duration::from_millis(600));

    let done = flottille_window::version::Shown::of(&json!({"latest": NEWER, "staged": NEWER}));
    say(&shell, done, cx);
    // The bar fills before it folds away.
    advance(cx, Duration::from_millis(100));
    assert!(visible(cx, "version-bar-1"));
    advance(cx, Duration::from_millis(200));
    assert!(
        filled(cx, "version-bar-1") > 0.95,
        "the bar fills: {}",
        filled(cx, "version-bar-1")
    );
    advance(cx, Duration::from_millis(1000));

    assert!(!visible(cx, "version-bar-1"), "the bar folded away");
    assert!(!visible(cx, "version-download-cancel"));
    assert_eq!(
        label(cx, "version-state-text").as_deref(),
        Some(flottille_window::version::READY)
    );
    assert!(visible(cx, "version-restart-button"));
}

/// #1782: the daemon runs on while a newer build was installed at its path: the section offers
/// the restart that applies it, not a download the daemon would refuse.
#[gpui_kit::test]
fn a_daemon_older_than_its_installed_binary_offers_a_restart_not_a_download(
    cx: &mut TestAppContext,
) {
    let user = User::new();
    let (shell, cx) = version_open(&user, cx);

    say(
        &shell,
        flottille_window::version::Shown::of(&json!({"latest": NEWER, "installed": NEWER})),
        cx,
    );
    settle(cx);

    assert_eq!(
        label(cx, "version-state-text").as_deref(),
        Some(flottille_window::version::READY)
    );
    assert!(visible(cx, "version-restart-button"));
    assert!(!visible(cx, "version-download"));
}

#[gpui_kit::test]
fn a_failed_download_folds_the_bar_and_says_why(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = version_open(&user, cx);
    say(&shell, downloading(20_000_000, Some(40_000_000)), cx);
    advance(cx, Duration::from_millis(600));

    let failed = flottille_window::version::Shown::of(
        &json!({"latest": NEWER, "download_failed": "cannot read the archive"}),
    );
    say(&shell, failed, cx);
    advance(cx, Duration::from_millis(1000));

    assert!(!visible(cx, "version-bar-1"));
    assert_eq!(
        label(cx, "version-message").as_deref(),
        Some("cannot read the archive")
    );
    assert!(visible(cx, "version-download"), "it can be tried again");
}

#[gpui_kit::test]
fn cancel_stops_the_download(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = version_open(&user, cx);
    say(&shell, downloading(20_000_000, Some(40_000_000)), cx);
    advance(cx, Duration::from_millis(600));
    assert!(visible(cx, "version-download-cancel"));

    // The daemon, which downloads nothing here, answers that it does not: the bar goes.
    click(cx, "version-download-cancel");
    until(&shell, cx, "the bar folds away", |cx| {
        advance(cx, Duration::from_millis(300));
        !visible(cx, "version-bar-1")
    });

    assert!(!visible(cx, "version-download-cancel"));
    assert_eq!(label(cx, "version-message"), None, "a cancel is no failure");
}

#[gpui_kit::test]
fn a_second_download_starts_from_nothing(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = version_open(&user, cx);
    say(&shell, downloading(36_000_000, Some(40_000_000)), cx);
    advance(cx, Duration::from_millis(600));
    say(
        &shell,
        flottille_window::version::Shown::of(&json!({"latest": NEWER})),
        cx,
    );
    advance(cx, Duration::from_millis(1000));
    assert!(!visible(cx, "version-bar-1"));

    say(&shell, downloading(2_000_000, Some(40_000_000)), cx);
    advance(cx, Duration::from_millis(600));

    assert!(
        (filled(cx, "version-bar-2") - 0.05).abs() < 0.01,
        "not the 90 % of the one before: {}",
        filled(cx, "version-bar-2")
    );
}

#[gpui_kit::test]
fn the_what_s_new_row_is_a_link_aligned_with_the_other_values(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = version_open(&user, cx);
    shell.update(cx, |shell, cx| {
        shell.version().update(cx, |section, cx| {
            section.set_whats_new(Some("0.4.0-beta.133".into()), cx)
        })
    });
    advance(cx, Duration::from_millis(600));

    assert_eq!(
        label(cx, "version-whats-new-open").as_deref(),
        Some("Since 0.4.0-beta.133")
    );
    assert_eq!(
        left(cx, "version-whats-new-open"),
        left(cx, "version-state-text"),
        "it starts where the other values do, not indented like a button"
    );
}

fn selected(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .is_some_and(|found| found.selected() == Some(true))
    })
}

/// A user whose last `flottille update --channel` chose `kept`, as the state folder says it.
fn remembering(kept: &str) -> User {
    let user = User::new();
    let file = user.path("state/flottille/update-channel.json");
    // The folder is the daemon's own: private, or it refuses to start.
    std::os::unix::fs::DirBuilderExt::mode(std::fs::DirBuilder::new().recursive(true), 0o700)
        .create(file.parent().unwrap())
        .unwrap();
    std::fs::write(file, kept).unwrap();
    user
}

#[gpui_kit::test]
fn choosing_beta_remembers_it_and_checks_for_an_update(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = version_open(&user, cx);
    assert!(selected(cx, "version-channel-stable"));
    assert!(!selected(cx, "version-channel-beta"));

    click(cx, "version-channel-beta");

    // The daemon remembers it, as `--channel` does, and checks at once: nothing listens where the
    // test's releases are, so the check says it failed on the Update row.
    until(&shell, cx, "the channel is chosen and checked", |cx| {
        shell.read_with(cx, |s, cx| {
            s.version()
                .read(cx)
                .shown()
                .is_some_and(|shown| shown.channel == "beta" && shown.failed.is_some())
        })
    });
    assert_eq!(shown(&user)["channel"], "beta");
    let kept = std::fs::read_to_string(user.path("state/flottille/update-channel.json")).unwrap();
    assert!(kept.contains("beta"), "{kept}");
    settle(cx);
    assert!(selected(cx, "version-channel-beta"));
    assert!(!selected(cx, "version-channel-stable"));
    assert_eq!(
        label(cx, "version-state-text").as_deref(),
        Some("Could not check for an update")
    );
}

#[gpui_kit::test]
fn the_version_section_offers_next_and_says_what_it_is(cx: &mut TestAppContext) {
    let user = User::new();
    let (_shell, cx) = version_open(&user, cx);

    assert!(visible(cx, "version-channel-next"));
    assert!(!selected(cx, "version-channel-next"));
    assert_eq!(
        label(cx, "version-channel-next-line").as_deref(),
        Some("Next is the version after the stable one, built on every change")
    );
}

#[gpui_kit::test]
fn choosing_next_remembers_it_and_checks_for_an_update(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = version_open(&user, cx);

    click(cx, "version-channel-next");

    // The same daemon method as Stable and Beta: remembered as `--channel next` keeps it, and
    // checked at once (nothing listens where the test's releases are: the check fails).
    until(&shell, cx, "next is chosen and checked", |cx| {
        shell.read_with(cx, |s, cx| {
            s.version()
                .read(cx)
                .shown()
                .is_some_and(|shown| shown.channel == "next" && shown.failed.is_some())
        })
    });
    assert_eq!(shown(&user)["channel"], "next");
    let kept = std::fs::read_to_string(user.path("state/flottille/update-channel.json")).unwrap();
    assert!(kept.contains(r#""channel":"next""#), "{kept}");
    settle(cx);
    assert!(selected(cx, "version-channel-next"));
    assert!(!selected(cx, "version-channel-stable"));
}

#[gpui_kit::test]
fn leaving_next_for_an_older_stable_says_the_store_is_not_migrated_down(cx: &mut TestAppContext) {
    let user = remembering(r#"{"channel":"next"}"#);
    let (shell, cx) = version_open(&user, cx);
    assert!(selected(cx, "version-channel-next"));

    say(
        &shell,
        flottille_window::version::Shown::of(&json!({"channel": "stable", "ahead_of": "0.6.3"})),
        cx,
    );
    advance(cx, Duration::from_millis(400));

    assert_eq!(
        label(cx, "version-state-text").as_deref(),
        Some(
            "This build is newer than stable 0.6.3: it stays until a newer one is out, as the \
             store is not migrated down"
        )
    );
    assert!(!visible(cx, "version-download"));
}

#[gpui_kit::test]
fn next_with_its_line_merged_says_there_is_no_next_version_right_now(cx: &mut TestAppContext) {
    let user = remembering(r#"{"channel":"next"}"#);
    let (shell, cx) = version_open(&user, cx);

    let none = "there is no next version right now (its line is in beta 0.7.0-beta.1)";
    say(
        &shell,
        flottille_window::version::Shown::of(&json!({"channel": "next", "no_next": none})),
        cx,
    );
    advance(cx, Duration::from_millis(400));

    // The channel's state, said as such: no failure, nothing to download.
    assert_eq!(
        label(cx, "version-state-text").as_deref(),
        Some("There is no next version right now (its line is in beta 0.7.0-beta.1)")
    );
    assert!(!visible(cx, "version-download"));
}

#[gpui_kit::test]
fn back_to_stable_keeps_a_newer_beta_until_a_stable_passes_it(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = version_open(&user, cx);

    say(
        &shell,
        flottille_window::version::Shown::of(&json!({"channel": "stable", "ahead_of": "0.4.0"})),
        cx,
    );
    advance(cx, Duration::from_millis(400));

    // Neither an update nor "up to date": the build stays, and the row says why.
    assert_eq!(
        label(cx, "version-state-text").as_deref(),
        Some(
            "This build is newer than stable 0.4.0: it stays until a newer one is out, as the \
             store is not migrated down"
        )
    );
    assert!(!visible(cx, "version-download"));

    say(
        &shell,
        flottille_window::version::Shown::of(&json!({"channel": "stable", "latest": "0.5.0"})),
        cx,
    );
    advance(cx, Duration::from_millis(400));

    assert_eq!(
        label(cx, "version-state-text").as_deref(),
        Some("0.5.0 is available")
    );
    assert!(visible(cx, "version-download"));
}

#[gpui_kit::test]
fn an_alpha_build_shows_its_branch_and_offers_stable_beta_or_next(cx: &mut TestAppContext) {
    let user = remembering(r#"{"channel":"alpha","branch":"feat/x"}"#);
    let (shell, cx) = version_open(&user, cx);
    advance(cx, Duration::from_millis(400));

    // The command line's choice is said, never offered: no segment for it.
    assert_eq!(
        label(cx, "version-channel-other").as_deref(),
        Some("alpha · feat/x")
    );
    assert!(!visible(cx, "version-channel"));
    assert!(visible(cx, "version-channel-stable"));
    assert!(visible(cx, "version-channel-beta"));
    assert!(visible(cx, "version-channel-next"));

    click(cx, "version-channel-stable");
    until(&shell, cx, "the way back", |cx| {
        shell.read_with(cx, |s, cx| {
            s.version()
                .read(cx)
                .shown()
                .is_some_and(|shown| shown.channel == "stable")
        })
    });
    advance(cx, Duration::from_millis(600));

    assert!(visible(cx, "version-channel"));
    assert!(selected(cx, "version-channel-stable"));
    assert!(!visible(cx, "version-channel-other"));
    let kept = std::fs::read_to_string(user.path("state/flottille/update-channel.json")).unwrap();
    assert!(
        !kept.contains("feat/x"),
        "the branch goes with the alpha: {kept}"
    );
}

/// #1582: the update replaced the `flottille` file while the window runs: Restart runs
/// `daemon stop` with the program the binary gives the window (`program::own`), on the file that
/// can be started, never by the name `current_exe` then has (`… (deleted)`; the guard of
/// `program.rs` keeps that call out of the window).
#[gpui_kit::test]
fn the_window_restarts_flottille_after_the_binary_was_replaced(cx: &mut TestAppContext) {
    let user = User::new();
    let folder = tempfile::tempdir().unwrap();
    let installed = folder.path().join("flottille");
    let ran = folder.path().join("ran");
    // A test install: a stand-in that notes what it was run with, then replaced as an update does.
    let build = |path: &Path, name: &str| {
        std::fs::write(
            path,
            format!("#!/bin/sh\necho \"{name} $*\" >> '{}'\n", ran.display()),
        )
        .unwrap();
        std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
    };
    build(&installed, "old");
    let new = folder.path().join("flottille.new");
    build(&new, "new");
    let (shell, cx) = window(&user, cx);
    let program = installed.clone();
    shell.update(cx, |shell, _| {
        shell.set_program(Arc::new(move || Ok(program.clone())))
    });
    std::fs::rename(&new, &installed).unwrap();

    shell.update(cx, |shell, cx| shell.restart(cx));

    until(&shell, cx, "Restart ran the installed program", |_| {
        std::fs::read_to_string(&ran).is_ok_and(|said| said.ends_with('\n'))
    });
    assert_eq!(std::fs::read_to_string(&ran).unwrap(), "new daemon stop\n");
}

// ── The top bar's button and its popover (#1574) ───────────────────────────────────────────────

const BUILD: &str = "0.4.5-beta.5";
const LATEST: &str = "0.4.5-beta.6";

/// What the daemon says of this build, with `extra` on top.
fn build_says(extra: Value) -> flottille_window::version::Shown {
    let mut said = json!({
        "version": BUILD, "full": "", "build_channel": "beta", "commit": "3f9a2c1", "channel": "beta",
    });
    said.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    flottille_window::version::Shown::of(&said)
}

/// A window whose daemon has said the update, the top bar settled.
fn bar_window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the window reads the update", |cx| {
        shell.read_with(cx, |s, cx| s.version().read(cx).shown().is_some())
    });
    // What the daemon said at the connection, replaced by the test's own words.
    say(&shell, build_says(json!({})), cx);
    settle(cx);
    (shell, cx)
}

/// What is new since `since`, as the daemon says it, read or not.
fn new_since(shell: &Entity<Shell>, since: Option<&str>, seen: bool, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, cx| {
        shell.whats_new().update(cx, |page, cx| {
            page.set_notes(
                flottille_window::whats_new::Notes::of(
                    &json!({"version": BUILD, "since": since, "seen": seen}),
                ),
                cx,
            )
        })
    });
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn near(found: Option<gpui_kit::Hsla>, wanted: gpui_kit::Hsla) -> bool {
    let close = |a: f32, b: f32| (a - b).abs() < 0.001;
    found.is_some_and(|found| {
        let (a, b) = (found.to_rgb(), wanted.to_rgb());
        close(a.r, b.r) && close(a.g, b.g) && close(a.b, b.b) && close(a.a, b.a)
    })
}

/// The kind of dot on the top bar's button, read from its colours: none when it has none.
fn dot(cx: &mut VisualTestContext) -> Option<&'static str> {
    if !visible(cx, "update-dot") {
        return None;
    }
    let p = cx.update(|_, cx| palette(cx));
    // A colour that faded to another is it but for a rounding.
    let is = |a: gpui_kit::Hsla, b: gpui_kit::Hsla| near(Some(a), b);
    let (fill, ring) = (
        seen::colour("update-dot-fill").unwrap(),
        seen::colour("update-dot-ring").unwrap(),
    );
    Some(if is(fill, p.run) {
        "run"
    } else if is(fill, p.ok) {
        "ok"
    } else if is(fill, p.wait) {
        "needs"
    } else if is(fill, p.text) {
        "ink"
    } else if fill.a == 0.0 && is(ring, p.text) {
        "hollow"
    } else {
        panic!("a dot of no kind: {fill:?} {ring:?}")
    })
}

fn gone(cx: &mut VisualTestContext, id: &str) -> bool {
    advance(cx, PANEL * 2);
    !visible(cx, id)
}

#[gpui_kit::test]
fn nothing_new_and_up_to_date_shows_no_button(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = bar_window(&user, cx);

    assert!(!visible(cx, "update"), "no button");
    assert_eq!(dot(cx), None);
    assert!(!visible(cx, "update-popover-menu"), "and no panel under it");
    shell.read_with(cx, |s, cx| {
        assert_eq!(s.version().read(cx).shown().unwrap().version, BUILD)
    });
    assert_eq!(pending(cx), 0, "nothing is redrawn at rest");
}

/// The frames asked and not yet drawn.
fn pending(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| window.simulate_next_frame(cx))
}

#[gpui_kit::test]
fn the_top_bar_s_dot_says_each_state_of_the_update(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = bar_window(&user, cx);
    let said = |cx: &mut VisualTestContext, kind: Option<&str>, tooltip: &str| {
        advance(cx, PANEL * 2);
        assert_eq!(label(cx, "update").as_deref(), Some(tooltip));
        assert_eq!(dot(cx), kind, "{tooltip}");
    };

    say(&shell, build_says(json!({"latest": LATEST})), cx);
    said(cx, Some("run"), "0.4.5-beta.6 is available");

    // A download has no dot: a ring around the icon says how far it is.
    say(
        &shell,
        build_says(
            json!({"latest": LATEST, "downloading": {"done": 41_000_000, "total": 100_000_000}}),
        ),
        cx,
    );
    said(cx, None, "Downloading 0.4.5-beta.6 · 41 %");
    let share = seen::seen("update-ring-1").expect("the ring is drawn");
    assert!((share - 0.41).abs() < 0.01, "{share}");

    say(&shell, build_says(json!({"staged": LATEST})), cx);
    said(cx, Some("ok"), "Ready: restart to update");

    say(
        &shell,
        build_says(json!({"staged": LATEST, "restart": "idle"})),
        cx,
    );
    said(cx, Some("hollow"), "Updates once Flottille is idle");

    say(&shell, build_says(json!({"failed": "offline"})), cx);
    said(cx, Some("needs"), "Could not check for an update");

    say(&shell, build_says(json!({})), cx);
    advance(cx, PANEL * 2);
    assert!(!visible(cx, "update"), "nothing left, no button");

    new_since(&shell, Some("0.4.5-beta.3"), false, cx);
    said(cx, Some("ink"), "What's new in 0.4: since 0.4.5-beta.3");

    // Up to date with nothing unread has no button but while its panel is open: it says so.
    click(cx, "update");
    new_since(&shell, Some("0.4.5-beta.3"), true, cx);
    said(cx, None, "Flottille 0.4.5-beta.5 · up to date");
}

#[gpui_kit::test]
fn the_top_bar_s_dot_cross_fades_between_states(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = bar_window(&user, cx);
    let p = cx.update(|_, cx| palette(cx));
    say(&shell, build_says(json!({"latest": LATEST})), cx);
    advance(cx, PANEL / 4);
    let coming = seen::seen("update-dot").unwrap();
    assert!(0.0 < coming && coming < 1.0, "the dot fades in: {coming}");
    advance(cx, PANEL * 2);
    assert!(near(seen::colour("update-dot-fill"), p.run));

    say(&shell, build_says(json!({"staged": LATEST})), cx);
    advance(cx, PANEL / 2);
    let mid = seen::colour("update-dot-fill").unwrap();
    assert!(mid != p.run && mid != p.ok, "between the two: {mid:?}");
    advance(cx, PANEL * 2);
    assert!(near(seen::colour("update-dot-fill"), p.ok));
    assert_eq!(pending(cx), 0, "at rest again");
}

#[gpui_kit::test]
fn the_button_unfolds_when_something_comes_and_folds_away_when_nothing_is_left(
    cx: &mut TestAppContext,
) {
    let user = User::new();
    let (shell, cx) = bar_window(&user, cx);
    let search = left(cx, "top-search");

    say(&shell, build_says(json!({"latest": LATEST})), cx);
    advance(cx, PANEL / 3);
    let part = width(cx, "update-slot").expect("the slot is drawn");
    assert!(0.0 < part && part < 32., "it unfolds: {part}");
    advance(cx, PANEL * 2);
    assert_eq!(width(cx, "update-slot"), Some(32.));
    assert!(
        left(cx, "update-slot") + 32. <= left(cx, "top-search"),
        "the button is left of Search"
    );
    assert_eq!(
        left(cx, "top-search"),
        search,
        "the controls at its right stay"
    );

    say(&shell, build_says(json!({})), cx);
    advance(cx, PANEL / 3);
    let part = width(cx, "update-slot").expect("still drawn while it folds");
    assert!(0.0 < part && part < 32., "it folds away: {part}");
    advance(cx, PANEL * 2);
    assert!(!visible(cx, "update"));
    assert_eq!(pending(cx), 0);
}

#[gpui_kit::test]
fn a_failed_check_is_said_by_the_top_bar_and_not_by_a_toast(cx: &mut TestAppContext) {
    // A daemon that checks, where nothing answers: the check fails, as offline does.
    let user = User::new()
        .with_update_check()
        .with_env("FLOTTILLE_RELEASES", "http://127.0.0.1:9/repos/o/r");
    let (shell, cx) = window(&user, cx);

    until(&shell, cx, "the top bar says the check failed", |cx| {
        label(cx, "update").as_deref() == Some("Could not check for an update")
    });
    advance(cx, PANEL * 2);
    assert_eq!(dot(cx), Some("needs"));
    click(cx, "update");
    assert_eq!(
        label(cx, "update-state-text").as_deref(),
        Some("Could not check for an update"),
        "and the panel's first line"
    );
    assert!(label(cx, "update-message").is_some(), "with its reason");

    // Check again reaches the daemon, which fails again: still no toast.
    click(cx, "update-check");
    until(&shell, cx, "the daemon checked again", |cx| {
        advance(cx, Duration::from_millis(200));
        !shell.read_with(cx, |s, cx| s.version().read(cx).shown().unwrap().checking)
    });
    advance(cx, PANEL * 2);
    assert_eq!(dot(cx), Some("needs"));
    let toasts = shell.read_with(cx, |s, cx| s.toasts().read(cx).toasts().count());
    assert_eq!(toasts, 0, "the bar says it, nothing pops up");
}

#[gpui_kit::test]
fn the_popover_says_the_state_and_offers_its_action(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = bar_window(&user, cx);
    say(&shell, build_says(json!({"latest": LATEST})), cx);
    advance(cx, PANEL * 2);
    assert!(!visible(cx, "update-popover-menu"), "closed until a click");

    click(cx, "update");

    assert!(visible(cx, "update-popover-menu"));
    assert_eq!(
        label(cx, "update-title").as_deref(),
        Some("Flottille 0.4.5-beta.5")
    );
    assert_eq!(label(cx, "update-build").as_deref(), Some("beta · 3f9a2c1"));
    assert_eq!(
        label(cx, "update-state-text").as_deref(),
        Some("0.4.5-beta.6 is available")
    );
    assert!(visible(cx, "update-download"), "Download");
    assert!(visible(cx, "update-settings"), "Version settings");
    assert!(!visible(cx, "update-restart") && !visible(cx, "update-check"));

    say(&shell, build_says(json!({"staged": LATEST})), cx);
    advance(cx, PANEL * 2);
    assert_eq!(
        label(cx, "update-state-text").as_deref(),
        Some(flottille_window::version::READY)
    );
    assert!(visible(cx, "update-restart"), "Restart to update");
    assert!(gone(cx, "update-download"), "the other action folds away");

    say(
        &shell,
        build_says(json!({"staged": LATEST, "restart": "idle"})),
        cx,
    );
    advance(cx, PANEL * 2);
    assert!(visible(cx, "update-restart-now"), "Restart now");
    assert!(!visible(cx, "update-restart"));

    say(&shell, build_says(json!({"failed": "offline"})), cx);
    advance(cx, PANEL * 2);
    assert!(visible(cx, "update-check"), "Check again");
    assert!(!visible(cx, "update-restart-now"));
}

#[gpui_kit::test]
fn the_popover_closes_on_escape_a_click_outside_and_the_button_again(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = bar_window(&user, cx);
    say(&shell, build_says(json!({"latest": LATEST})), cx);
    advance(cx, PANEL * 2);

    click(cx, "update");
    assert!(visible(cx, "update-popover-menu"));
    click(cx, "update");
    assert!(gone(cx, "update-popover-menu"), "the button again");

    click(cx, "update");
    assert!(visible(cx, "update-popover-menu"));
    click(cx, "update-popover-backdrop");
    assert!(gone(cx, "update-popover-menu"), "a click outside");

    click(cx, "update");
    cx.simulate_keystrokes("escape");
    advance(cx, PANEL * 2);
    assert!(!visible(cx, "update-popover-menu"), "Escape");
}

#[gpui_kit::test]
fn the_popover_rises_in_and_fades_out(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = bar_window(&user, cx);
    say(&shell, build_says(json!({"latest": LATEST})), cx);
    advance(cx, PANEL * 2);

    cx.update(|window, cx| window.click("update".to_owned(), cx));
    advance(cx, PANEL / 3);
    let coming = seen::seen("update-popover-fade").unwrap();
    assert!(0.0 < coming && coming < 1.0, "it fades in: {coming}");
    advance(cx, PANEL * 2);
    assert_eq!(seen::seen("update-popover-fade"), Some(1.0));
    assert_eq!(pending(cx), 0, "open and at rest");

    cx.update(|window, cx| window.click("update".to_owned(), cx));
    advance(cx, PANEL / 3);
    let leaving = seen::seen("update-popover-fade").unwrap();
    assert!(0.0 < leaving && leaving < 1.0, "it fades out: {leaving}");
    assert!(visible(cx, "update-popover-menu"), "drawn until it has");
    advance(cx, PANEL * 2);
    assert!(!visible(cx, "update-popover-menu"));
    assert_eq!(pending(cx), 0, "closed and at rest");
}

#[gpui_kit::test]
fn the_popover_s_state_line_cross_fades(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = bar_window(&user, cx);
    say(&shell, build_says(json!({"latest": LATEST})), cx);
    advance(cx, PANEL * 2);
    click(cx, "update");

    say(&shell, build_says(json!({"staged": LATEST})), cx);
    advance(cx, Duration::from_millis(40));
    let part = seen::seen("update-state").unwrap();
    assert!(part < 1.0, "the line fades back in: {part}");
    advance(cx, PANEL * 2);
    assert_eq!(seen::seen("update-state"), Some(1.0));
}

#[gpui_kit::test]
fn download_from_the_popover_shows_its_progress_and_cancel(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = bar_window(&user, cx);
    say(&shell, build_says(json!({"latest": LATEST})), cx);
    advance(cx, PANEL * 2);
    click(cx, "update");

    // The daemon is asked to download; it has nothing to read here, and says so.
    click(cx, "update-download");
    until(&shell, cx, "the daemon was asked to download", |_| {
        shown(&user)["download_failed"].is_string()
    });

    say(
        &shell,
        build_says(
            json!({"latest": LATEST, "downloading": {"done": 25_100_000, "total": 93_100_000}}),
        ),
        cx,
    );
    advance(cx, PANEL * 2);
    assert_eq!(
        label(cx, "update-state-text").as_deref(),
        Some("Downloading…")
    );
    assert_eq!(
        label(cx, "update-amount").as_deref(),
        Some("25.1 MB of 93.1 MB")
    );
    // A download of its own: the one the daemon failed to start was the first.
    let bar = shell.read_with(cx, |s, cx| {
        format!("update-bar-{}", s.version().read(cx).downloads())
    });
    assert!(visible(cx, &bar));
    assert!((filled(cx, &bar) - 0.27).abs() < 0.01);
    assert!(visible(cx, "update-cancel"));
    assert!(!visible(cx, "update-download"), "no second download");

    click(cx, "update-cancel");
    until(&shell, cx, "the bar folds away", |cx| {
        advance(cx, Duration::from_millis(300));
        !visible(cx, &bar)
    });
    assert!(!visible(cx, "update-cancel"));
}

#[gpui_kit::test]
fn restart_from_the_popover_asks_when_an_agent_runs(cx: &mut TestAppContext) {
    let user = with_a_long_turn();
    let binary = installed();
    start_through(&user, &binary.path);
    add_project(&user);
    staged_beside(&binary.path);
    let agent = start(&user, "work long");
    let deadline = Instant::now() + Duration::from_secs(20);
    while user.status()["agents"]["running"] != 1 {
        assert!(Instant::now() < deadline, "the agent never ran");
        std::thread::sleep(Duration::from_millis(50));
    }
    let pid = user.status()["pid"].clone();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session runs in the window", |cx| {
        shell.read_with(cx, |s, _| {
            s.snapshot()
                .sessions
                .iter()
                .any(|session| session.id == agent && session.mark.is_some())
        })
    });
    until(&shell, cx, "the top bar offers the restart", |cx| {
        label(cx, "update").as_deref() == Some("Ready: restart to update")
    });
    settle(cx);
    click(cx, "update");
    until(&shell, cx, "Restart to update is offered", |cx| {
        visible(cx, "update-restart")
    });

    click(cx, "update-restart");

    // The panel gives way to the dialog.
    assert!(gone(cx, "update-popover-menu"));
    let section = shell.read_with(cx, |s, _| s.version().clone());
    until(&shell, cx, "the restart asks first", |cx| {
        section.read_with(cx, |section, _| section.is_confirming())
    });
    settle(cx);
    assert!(
        visible(cx, "version-restart"),
        "the one confirmation dialog"
    );
    assert_eq!(
        section.read_with(cx, |section, _| section.stopping().len()),
        1,
        "it says which sessions stop"
    );
    assert_eq!(shown(&user)["restart"], Value::Null);
    assert_eq!(
        user.status()["pid"],
        pid,
        "nothing restarted before the answer"
    );

    click(cx, "version-restart-idle");
    until(&shell, cx, "the restart waits for no agent to run", |cx| {
        label(cx, "update").as_deref() == Some("Updates once Flottille is idle")
    });
    assert_eq!(shown(&user)["restart"], "idle");
    assert_eq!(
        user.status()["pid"],
        pid,
        "the daemon runs on while the agent works"
    );
}

#[gpui_kit::test]
fn version_settings_opens_settings_at_the_version(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = bar_window(&user, cx);
    say(&shell, build_says(json!({"latest": LATEST})), cx);
    advance(cx, PANEL * 2);
    click(cx, "update");

    click(cx, "update-settings");

    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Settings)
    );
    until(&shell, cx, "the Version section is shown", |cx| {
        visible(cx, "version-check-now")
    });
    assert!(gone(cx, "update-popover-menu"), "the panel closed");
}

#[gpui_kit::test]
fn the_sidebar_s_foot_holds_ended_alone(cx: &mut TestAppContext) {
    // A session ended: the foot has its Ended group.
    let user = with_a_long_turn();
    add_project(&user);
    let agent = start(&user, "hello");
    let deadline = Instant::now() + Duration::from_secs(20);
    while user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] != "idle" {
        assert!(Instant::now() < deadline, "the turn never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
    user.call("agent.stop", json!({"agent": agent})).unwrap();
    let (shell, cx) = bar_window(&user, cx);
    until(&shell, cx, "the foot holds Ended", |cx| {
        visible(cx, "ended-footer")
    });
    // An update and what is new waiting: they are in the top bar, whatever they say.
    say(&shell, build_says(json!({"latest": LATEST})), cx);
    new_since(&shell, Some("0.4.5-beta.3"), false, cx);
    advance(cx, PANEL * 2);

    assert!(visible(cx, "update"));
    for id in [
        "sidebar-whats-new",
        "sidebar-whats-new-dot",
        "sidebar-version",
    ] {
        assert!(!visible(cx, id), "{id}");
    }
    // Nothing is under Ended: its footer is the sidebar's last row.
    let bottom = |cx: &mut VisualTestContext, id: &str| {
        cx.update(|window, _| f32::from(window.find(id.to_owned()).bounds().bottom()))
    };
    let (ended, sidebar) = (bottom(cx, "ended-footer"), bottom(cx, "sidebar"));
    assert!(
        (ended - sidebar).abs() < 0.5,
        "the foot ends with Ended: {ended} against {sidebar}"
    );
}

#[gpui_kit::test]
fn a_recheck_after_a_failed_check_keeps_the_button(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = bar_window(&user, cx);
    say(&shell, build_says(json!({"failed": "offline"})), cx);
    advance(cx, PANEL * 2);
    assert_eq!(dot(cx), Some("needs"));

    // The daemon keeps the failure while it checks again (every 6 hours, or Check again).
    say(
        &shell,
        build_says(json!({"failed": "offline", "checking": true})),
        cx,
    );
    advance(cx, PANEL * 2);
    assert!(visible(cx, "update"), "the button stays while it checks");
    assert_eq!(width(cx, "update-slot"), Some(32.), "and does not fold");
    assert_eq!(dot(cx), Some("needs"));
    click(cx, "update");
    assert_eq!(
        label(cx, "update-state-text").as_deref(),
        Some("Checking…"),
        "the panel says it checks"
    );

    // Still offline: the failure is as it was.
    say(&shell, build_says(json!({"failed": "offline"})), cx);
    advance(cx, PANEL * 2);
    assert_eq!(dot(cx), Some("needs"));
    assert_eq!(width(cx, "update-slot"), Some(32.));
}

#[gpui_kit::test]
fn a_download_of_unknown_size_says_so_in_the_top_bar(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = bar_window(&user, cx);

    say(&shell, downloading(5_000_000, None), cx);
    advance(cx, PANEL * 2);

    // No share to fill a ring with: the dot of a build to download, the tooltip without a share.
    assert_eq!(dot(cx), Some("run"));
    assert!(!visible(cx, "update-ring-1"), "no ring");
    assert_eq!(
        label(cx, "update").as_deref(),
        Some(format!("Downloading {NEWER}").as_str())
    );
    click(cx, "update");
    assert_eq!(
        label(cx, "update-state-text").as_deref(),
        Some("Downloading…")
    );
    assert_eq!(
        label(cx, "update-amount").as_deref(),
        Some("5.0 MB"),
        "the bytes received, no total"
    );
    let track = width(cx, "update-bar-1").unwrap();
    let stripe = width(cx, "update-bar-1-fill").unwrap();
    assert!(stripe > 0. && stripe < track, "an indeterminate stripe");
    let first = left(cx, "update-bar-1-fill");
    advance(cx, Duration::from_millis(300));
    assert_ne!(left(cx, "update-bar-1-fill"), first, "the stripe moves");
}

// ── Install when idle (#1572) ──────────────────────────────────────────────────────────────────

/// The sidebar's foot of the issue is the top bar's button since #1574: its hollow dot and its
/// tooltip, and its popover's state line, say what will be installed when idle.
#[gpui_kit::test]
fn the_top_bar_says_what_will_be_installed_when_idle(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = bar_window(&user, cx);
    let waiting =
        json!({"check": "install", "latest": LATEST, "staged": LATEST, "restart": "idle"});

    say(&shell, build_says(waiting), cx);

    advance(cx, PANEL * 2);
    assert_eq!(dot(cx), Some("hollow"));
    let said = "0.4.5-beta.6 will be installed when idle";
    assert_eq!(label(cx, "update").as_deref(), Some(said));
    click(cx, "update");
    assert_eq!(label(cx, "update-state-text").as_deref(), Some(said));
    assert!(
        visible(cx, "update-restart-now"),
        "Restart now stays offered"
    );
    // The one-time Restart when idle of Check only says it as before.
    say(
        &shell,
        build_says(json!({"staged": LATEST, "restart": "idle"})),
        cx,
    );
    advance(cx, PANEL * 2);
    assert_eq!(
        label(cx, "update-state-text").as_deref(),
        Some("Restarts to update once Flottille is idle")
    );
}

#[gpui_kit::test]
fn the_restart_is_a_toast_after_it(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = bar_window(&user, cx);
    say(
        &shell,
        build_says(json!({"check": "install", "staged": LATEST, "restart": "idle"})),
        cx,
    );
    assert!(crate::window_any_machine::toasts(&shell, cx).is_empty());

    // The daemon came back on the build it staged.
    let mut back = build_says(json!({"check": "install"}));
    back.version = LATEST.to_owned();
    say(&shell, back, cx);

    assert_eq!(
        crate::window_any_machine::toasts(&shell, cx),
        ["Updated to 0.4.5-beta.6"]
    );
    advance(cx, PANEL * 2);
    assert!(!visible(cx, "update"), "nothing left to say");
}

#[gpui_kit::test]
fn a_window_started_again_after_the_update_says_it(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = window(&user, cx);
    shell.update(cx, |shell, cx| shell.after_update(cx));

    until(&shell, cx, "the window reads the update", |cx| {
        shell.read_with(cx, |s, cx| s.version().read(cx).shown().is_some())
    });

    let version = shown(&user)["version"].as_str().unwrap().to_owned();
    assert_eq!(
        crate::window_any_machine::toasts(&shell, cx),
        [format!("Updated to {version}")]
    );
}

#[gpui_kit::test]
fn the_update_s_choice_offers_install_when_idle(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = version_open(&user, cx);
    assert!(selected(cx, "version-check-never"));
    assert!(visible(cx, "version-check-automatically"), "Check only");

    click(cx, "version-check-install");

    until(&shell, cx, "the daemon installs when idle", |cx| {
        shell.read_with(cx, |s, cx| {
            s.version()
                .read(cx)
                .shown()
                .is_some_and(|shown| shown.install)
        })
    });
    assert_eq!(shown(&user)["check"], "install");
    assert_eq!(
        std::fs::read_to_string(user.path("config/flottille/updates.toml")).unwrap(),
        "check = \"install\"\n"
    );
    settle(cx);
    assert!(selected(cx, "version-check-install"));
    assert!(!selected(cx, "version-check-never"));
}

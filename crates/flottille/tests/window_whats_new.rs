//! The scenarios of #1120 and #1575: after an update the window says, quietly, that there is
//! something new (a dot on the top bar's update button, #1574, never a dialog that opens by
//! itself), What's new, a dialog over the page it is asked from, lists every change since the
//! version last run, and it is found again in Settings, General, Version. On GPUI's test platform in front of a real daemon in temporary folders: no window
//! opens on a screen and nothing reaches the network. The daemon's memory of the version last
//! run (`whats-new.json` of the state folder) is written by the test, as a daemon that ran an
//! older build left it.

use crate::common;

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{Shutdown, TcpListener};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::shell::Selection;
use flottille_window::shell::switcher::action_key;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Entity, Focusable as _, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px,
    size,
};
use serde_json::{Value, json};

/// What's new, the kit's modal: its title `<id>-title`, its close button `<id>-close`, its scrim
/// `<id>-scrim`.
const DIALOG: &str = "whats-new-dialog";

/// The version the user last ran.
const SINCE: &str = "0.4.0-beta.103";

/// This build's version, which the daemon runs as.
fn this_version() -> String {
    let said = std::process::Command::new(env!("CARGO_BIN_EXE_flottille"))
        .arg("--version")
        .output()
        .unwrap();
    String::from_utf8_lossy(&said.stdout)
        .split_whitespace()
        .nth(1)
        .unwrap()
        .to_owned()
}

/// What a daemon that ran this build before left in its state folder: the version last run
/// before it (`since`, none when this build is the first the user ran), whether the page was
/// opened, and the release notes of the versions between, as the daemon's download kept them.
fn kept(user: &User, since: Option<&str>, seen: bool, notes: Value) {
    let folder = user.path("state/flottille");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)
        .unwrap();
    std::fs::write(
        folder.join("whats-new.json"),
        json!({"version": this_version(), "since": since, "seen": seen, "notes": notes})
            .to_string(),
    )
    .unwrap();
}

use std::os::unix::fs::DirBuilderExt as _;

fn note(version: &str, body: &str) -> Value {
    json!({"version": version, "published_at": "2026-11-10T10:00:00Z", "body": body})
}

/// Three betas' notes in the shape the changelog gives them (#1178): one note in two of them (a
/// rerun of the same fix), a Remote and a Window note in the last, and a commit that has no note,
/// which is only in the raw list.
fn betas() -> Value {
    json!([
        note(
            "0.4.0-beta.104",
            "### Window\n\n- See what is new from the sidebar. (#1101)\n\n### Other\n\n- Read what is new from the command line. (#1102)\n\n### Fixed\n\n- A link opens. (#1103)\n\n### All changes\n\n#### Features\n\n- **gui**: the sidebar says what is new (#1101)\n- **cli**: changes prints it (#1102)\n\n#### Fixes\n\n- **gui**: a link opens (#1103)"
        ),
        note(
            "0.4.0-beta.105",
            "### Fixed\n\n- A link opens. (#1103)\n- The check for updates waits for the network. (#1104)\n\n### All changes\n\n#### Fixes\n\n- **gui**: a link opens (#1103)\n- **daemon**: the check waits (#1104)"
        ),
        note(
            "0.4.0-beta.106",
            "### Remote\n\n- Update a machine from the hub. (#1105)\n\n### Window\n\n- Open a link from a note. (#1106)\n\n### All changes\n\n#### Features\n\n- **protocol**: update.show says more (#1105)\n- **gui**: a link in a note (#1106)\n- one line with no scope (#1107)\n\n#### Other changes\n\n- **repo**: tidy (#1108)"
        ),
    ])
}

/// The notes of `betas()`, in the order of the page: the areas in theirs, each oldest first.
const NOTES: [&str; 6] = [
    "Update a machine from the hub.",
    "See what is new from the sidebar.",
    "Open a link from a note.",
    "Read what is new from the command line.",
    "A link opens.",
    "The check for updates waits for the network.",
];

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    window_through(user, Arc::new(user.connector()), cx)
}

/// [`window`], reaching its daemon by `connect`.
fn window_through<'a>(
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
        // Its clock moves, or what folds in (the mark) never gets a height.
        cx.executor().advance_clock(Duration::from_millis(16));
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

fn width_of(cx: &mut VisualTestContext, id: &str) -> f32 {
    cx.update(|window, _| f32::from(window.find(id.to_owned()).bounds().size.width))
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

fn opened_links(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Arc<Mutex<Vec<PathBuf>>> {
    let opened: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let given = opened.clone();
    shell.update(cx, |s, _| {
        s.set_opener(Arc::new(move |path: &Path| {
            given.lock().unwrap().push(path.to_owned())
        }))
    });
    opened
}

/// What the page's title says of this build: `What's new in 0.4`.
fn title() -> String {
    let version = this_version();
    let line: Vec<&str> = version.split('.').take(2).collect();
    format!("What's new in {}", line.join("."))
}

/// The change lines the page draws, in order: their words.
fn changes(cx: &mut VisualTestContext) -> Vec<String> {
    (0..)
        .map(|n| label(cx, &format!("whats-new-change-{n}")))
        .take_while(Option::is_some)
        .flatten()
        .collect()
}

#[gpui_kit::test]
fn a_newer_version_marks_what_is_new_without_opening_it(cx: &mut TestAppContext) {
    let user = User::new();
    kept(&user, Some(SINCE), false, betas());
    let (shell, cx) = window(&user, cx);

    until(&shell, cx, "the button appears", |cx| visible(cx, "update"));
    settle(cx);

    assert_eq!(
        label(cx, "update").as_deref(),
        Some(format!("{}: since {SINCE}", title()).as_str())
    );
    assert!(visible(cx, "update-dot"), "a dot until it is opened");
    // Nothing opened by itself: no dialog, and the daemon still says it was not seen.
    assert!(!visible(cx, DIALOG));
    assert!(!visible(cx, "update-popover-menu"));
    assert_eq!(
        user.call("whatsnew.show", json!({})).unwrap()["seen"],
        false
    );
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn what_is_new_from_the_popover_opens_it_and_clears_its_dot(cx: &mut TestAppContext) {
    let user = User::new();
    kept(&user, Some(SINCE), false, betas());
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the button appears", |cx| visible(cx, "update"));
    // Unfolded: a click on a button still folding in lands on nothing.
    settle(cx);
    click(cx, "update");
    assert_eq!(
        label(cx, "update-whats-new").as_deref(),
        Some(format!("{} · since {SINCE}", title()).as_str())
    );
    assert!(
        visible(cx, "update-whats-new-dot"),
        "a dot in the panel while it is unread"
    );

    click(cx, "update-whats-new");

    until(&shell, cx, "What's new opens", |cx| visible(cx, DIALOG));
    until(&shell, cx, "the dot clears", |cx| {
        !visible(cx, "update-dot")
    });
    settle(cx);
    assert_eq!(
        label(cx, "whats-new-dialog-title").as_deref(),
        Some(title().as_str())
    );
    // Under the title, one line: since when, and this build's version, channel and commit.
    assert!(
        label(cx, "whats-new-range")
            .is_some_and(|said| said
                .starts_with(&format!("since {SINCE} · this build {} · ", this_version()))),
        "{:?}",
        label(cx, "whats-new-range")
    );
    assert!(!visible(cx, "update-popover-menu"), "the panel closed");
    // Opened once, for good: the daemon keeps it.
    assert_eq!(user.call("whatsnew.show", json!({})).unwrap()["seen"], true);
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn the_button_folds_away_once_what_is_new_is_read_and_nothing_waits(cx: &mut TestAppContext) {
    let user = User::new();
    kept(&user, Some(SINCE), false, betas());
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the button appears", |cx| visible(cx, "update"));
    settle(cx);
    click(cx, "update");
    click(cx, "update-whats-new");
    until(&shell, cx, "What's new opens", |cx| visible(cx, DIALOG));

    until(&shell, cx, "the button folds away", |cx| {
        !visible(cx, "update")
    });
    settle(cx);

    assert!(!visible(cx, "update-slot") || width_of(cx, "update-slot") == 0.0);
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn what_is_new_spans_every_beta_since_the_version_last_run(cx: &mut TestAppContext) {
    let user = User::new();
    kept(&user, Some(SINCE), false, betas());
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the button appears", |cx| visible(cx, "update"));
    // Unfolded: a click on a button still folding in lands on nothing.
    settle(cx);
    let opened = opened_links(&shell, cx);
    click(cx, "update");
    click(cx, "update-whats-new");
    until(&shell, cx, "the changes are listed", |cx| {
        visible(cx, "whats-new-change-0")
    });
    settle(cx);

    // One section per area, in the order of the areas, each with its count; the fixes last. A
    // note two betas share is one row, and an area with nothing is not drawn.
    assert_eq!(
        [
            "remote", "window", "agents", "tools", "projects", "other", "fixed"
        ]
        .map(|key| visible(cx, &format!("whats-new-area-{key}-title"))),
        [true, true, false, false, false, true, true]
    );
    assert_eq!(
        label(cx, "whats-new-area-window-title").as_deref(),
        Some("Window")
    );
    assert_eq!(
        ["remote", "window", "other", "fixed"].map(|key| label(
            cx,
            &format!("whats-new-area-{key}-count")
        )
        .unwrap()),
        ["1", "2", "1", "2"]
    );
    assert_eq!(changes(cx), NOTES);
    assert_eq!(label(cx, "whats-new-change-0-pr").as_deref(), Some("#1105"));

    // A pull request opens with the system's handler.
    click(cx, "whats-new-change-1-pr");
    assert_eq!(
        *opened.lock().unwrap(),
        [PathBuf::from(
            "https://github.com/KristenJestin/flottille/pull/1101"
        )]
    );
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn what_is_new_is_found_again_in_settings(cx: &mut TestAppContext) {
    let user = User::new();
    // Opened before: no mark, and the page is still there.
    kept(&user, Some(SINCE), true, betas());
    let (shell, cx) = window(&user, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_settings_at(flottille_window::settings::Reveal::Version, window, cx)
    });
    until(&shell, cx, "Settings says what is new", |cx| {
        visible(cx, "version-whats-new-open")
    });
    assert!(!visible(cx, "update"), "no button once it was opened");
    assert!(
        label(cx, "version-whats-new-open").is_some_and(|said| said.contains(SINCE)),
        "{:?}",
        label(cx, "version-whats-new-open")
    );

    // Unfolded: a click on a button still folding in lands on nothing.
    settle(cx);

    click(cx, "version-whats-new-open");

    until(&shell, cx, "What's new opens", |cx| {
        visible(cx, "whats-new-change-0")
    });
    assert_eq!(changes(cx).len(), NOTES.len());
    // It says the build it is of: version, channel and commit.
    assert!(
        label(cx, "whats-new-range")
            .is_some_and(|said| said.contains(&format!(" · this build {} · ", this_version()))),
        "{:?}",
        label(cx, "whats-new-range")
    );
}

#[gpui_kit::test]
fn the_same_version_shows_nothing_new(cx: &mut TestAppContext) {
    let user = User::new();
    // This build is the one last run: nothing is newer.
    kept(&user, None, true, Value::Null);
    let (shell, cx) = window(&user, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_settings_at(flottille_window::settings::Reveal::Version, window, cx)
    });
    until(&shell, cx, "the Version section is read", |cx| {
        visible(cx, "version-check-now")
    });
    settle(cx);

    assert!(!visible(cx, "update"), "nothing new, no button");
    assert!(!visible(cx, "version-whats-new-open"));
    let shown = user.call("whatsnew.show", json!({})).unwrap();
    assert_eq!(shown["since"], Value::Null);
    assert_eq!(shown["groups"], Value::Null);
}

#[gpui_kit::test]
fn notes_that_cannot_be_fetched_are_said(cx: &mut TestAppContext) {
    // The notes were not kept (a build installed by hand) and nothing answers where the releases
    // are read: the page says so, and offers to read them again.
    let user = User::new().with_update_check();
    kept(&user, Some(SINCE), false, Value::Null);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the button appears", |cx| visible(cx, "update"));
    // Unfolded: a click on a button still folding in lands on nothing.
    settle(cx);

    click(cx, "update");
    // The panel's row comes with the notes' state, which may come once the panel is open: the row
    // then unfolds, and a click at the middle of one still folded is the button's under it
    // (Version settings, which closes the panel).
    until(&shell, cx, "the panel has What's new", |cx| {
        visible(cx, "update-whats-new")
    });
    settle(cx);
    click(cx, "update-whats-new");

    // The line and its button are one block that unfolds: the line is seen a frame or two before
    // the button, so the test waits for both.
    until(
        &shell,
        cx,
        "the page says it and offers to read again",
        |cx| visible(cx, "whats-new-failed") && visible(cx, "whats-new-again"),
    );
    assert!(
        label(cx, "whats-new-failed").is_some_and(|said| said.contains("could not be read")),
        "{:?}",
        label(cx, "whats-new-failed")
    );
    assert!(!visible(cx, "whats-new-change-0"));
    assert!(visible(cx, "whats-new-again"));
}

/// Stands between the window and its daemon, and keeps the answer to `method` until it is let go.
pub(crate) struct Kept {
    method: &'static str,
    /// The answer came, and waits.
    pub(crate) came: AtomicBool,
    pub(crate) let_go: AtomicBool,
    /// The window has it.
    pub(crate) given: AtomicBool,
}

impl Kept {
    pub(crate) fn of(method: &'static str) -> Arc<Kept> {
        Arc::new(Kept {
            method,
            came: AtomicBool::new(false),
            let_go: AtomicBool::new(false),
            given: AtomicBool::new(false),
        })
    }

    /// A connection to `daemon` that goes through this.
    pub(crate) fn through(self: &Arc<Self>, daemon: UnixStream) -> std::io::Result<UnixStream> {
        let (window, ours) = UnixStream::pair()?;
        let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
        let (asks, mut to_daemon) = (BufReader::new(ours.try_clone()?), daemon.try_clone()?);
        let (asked, method) = (seen.clone(), self.method);
        std::thread::spawn(move || {
            for line in asks.lines().map_while(Result::ok) {
                let said: Value = serde_json::from_str(&line).unwrap_or_default();
                if said["method"] == method {
                    asked.lock().unwrap().push(said["id"].clone());
                }
                if writeln!(to_daemon, "{line}").is_err() {
                    break;
                }
            }
            to_daemon.shutdown(Shutdown::Both).ok();
        });
        let (this, mut to_window) = (self.clone(), ours);
        std::thread::spawn(move || {
            for line in BufReader::new(daemon).lines().map_while(Result::ok) {
                let said: Value = serde_json::from_str(&line).unwrap_or_default();
                let held = !said["id"].is_null() && seen.lock().unwrap().contains(&said["id"]);
                if held {
                    this.came.store(true, Ordering::SeqCst);
                    while !this.let_go.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
                if writeln!(to_window, "{line}").is_err() {
                    break;
                }
                if held {
                    this.given.store(true, Ordering::SeqCst);
                }
            }
            to_window.shutdown(Shutdown::Both).ok();
        });
        Ok(window)
    }
}

/// The releases as a server that says nothing, then hangs up once the flag says so: their address.
pub(crate) fn silent_releases() -> (String, Arc<AtomicBool>) {
    let releases = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = releases.local_addr().unwrap();
    let hang_up = Arc::new(AtomicBool::new(false));
    let hung = hang_up.clone();
    std::thread::spawn(move || {
        for asked in releases.incoming() {
            while !hung.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            drop(asked);
        }
    });
    (format!("http://{address}/repos/o/r"), hang_up)
}

/// #2346: What's new opened while its notes are read. The answer to its opening was made before
/// the reading failed and comes after: the page still says that it failed.
#[gpui_kit::test]
fn an_answer_older_than_the_failure_does_not_take_it_back(cx: &mut TestAppContext) {
    let (releases, hang_up) = silent_releases();
    let user = User::new()
        .with_update_check()
        .with_env("FLOTTILLE_RELEASES", &releases);
    kept(&user, Some(SINCE), false, Value::Null);
    let answer = Kept::of("whatsnew.seen");
    let (between, connector) = (answer.clone(), user.connector());
    let (shell, cx) = window_through(&user, Arc::new(move || between.through(connector()?)), cx);
    until(&shell, cx, "the button appears", |cx| visible(cx, "update"));
    settle(cx);
    click(cx, "update");
    until(&shell, cx, "the panel has What's new", |cx| {
        visible(cx, "update-whats-new")
    });
    settle(cx);
    click(cx, "update-whats-new");
    until(&shell, cx, "it is told as seen", |_| {
        answer.came.load(Ordering::SeqCst)
    });
    assert!(!visible(cx, "whats-new-failed"), "still reading");

    hang_up.store(true, Ordering::SeqCst);
    until(&shell, cx, "the page says it failed", |cx| {
        visible(cx, "whats-new-failed") && visible(cx, "whats-new-again")
    });
    answer.let_go.store(true, Ordering::SeqCst);
    until(&shell, cx, "the answer comes", |_| {
        answer.given.load(Ordering::SeqCst)
    });
    // Taken by the window, and what it would fold away gone.
    let rounds = std::cell::Cell::new(0);
    until(&shell, cx, "the window took it", |_| {
        rounds.set(rounds.get() + 1);
        rounds.get() > 40
    });
    assert!(
        visible(cx, "whats-new-failed") && visible(cx, "whats-new-again"),
        "it still says so"
    );
}

/// What's new opened on `notes`, settled.
fn opened_on<'a>(
    user: &User,
    notes: Value,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    kept(user, Some(SINCE), false, notes);
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the button appears", |cx| visible(cx, "update"));
    settle(cx);
    click(cx, "update");
    click(cx, "update-whats-new");
    until(&shell, cx, "What's new opens", |cx| visible(cx, DIALOG));
    until(&shell, cx, "the notes are drawn", |cx| {
        visible(cx, "whats-new-change-0")
    });
    settle(cx);
    (shell, cx)
}

#[gpui_kit::test]
fn a_pull_request_without_a_note_is_not_on_the_page(cx: &mut TestAppContext) {
    let user = User::new();
    let (_, cx) = opened_on(&user, betas(), cx);

    // "one line with no scope" and "tidy" have no note: they are not rows of an area...
    let said = changes(cx);
    assert!(
        !said
            .iter()
            .any(|row| row.contains("tidy") || row.contains("no scope")),
        "{said:?}"
    );
    // ... and no section is made for them: their commits only exist in the raw list.
    assert!(!visible(cx, "whats-new-area-agents-title"));
    assert_eq!(said.len(), NOTES.len());
    assert!(!visible(cx, "whats-new-raw-0"), "the raw list is folded");
}

#[gpui_kit::test]
fn the_raw_list_is_in_a_closed_fold(cx: &mut TestAppContext) {
    let user = User::new();
    let (_, cx) = opened_on(&user, betas(), cx);

    // Closed by default, at the foot, with how many lines it holds.
    assert!(visible(cx, "whats-new-all"));
    assert_eq!(label(cx, "whats-new-all").as_deref(), Some("All changes"));
    assert!(!visible(cx, "whats-new-raw-0"));
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);

    click(cx, "whats-new-all");

    // The raw subjects, as the release bodies list them: by type, then scope, each once.
    assert!(visible(cx, "whats-new-raw-0"));
    let raw: Vec<String> = (0..)
        .map(|n| label(cx, &format!("whats-new-raw-{n}")))
        .take_while(Option::is_some)
        .flatten()
        .collect();
    assert!(
        raw.iter().any(|line| line == "update.show says more"),
        "{raw:?}"
    );
    assert!(raw.iter().any(|line| line == "tidy"), "{raw:?}");
    assert!(
        raw.iter().any(|line| line == "one line with no scope"),
        "{raw:?}"
    );
    assert_eq!(
        raw.iter().filter(|line| *line == "a link opens").count(),
        1,
        "{raw:?}"
    );

    click(cx, "whats-new-all");
    assert!(!visible(cx, "whats-new-raw-0"), "it folds again");
}

#[gpui_kit::test]
fn highlights_are_shown_when_the_release_has_some(cx: &mut TestAppContext) {
    let user = User::new();
    let mut notes = betas();
    notes[2]["body"] = json!(format!(
        "### Highlights\n\n- Drive another machine from the window.\n- Read what changed in your own words.\n\n{}",
        notes[2]["body"].as_str().unwrap()
    ));
    let (_, cx) = opened_on(&user, notes, cx);

    assert!(visible(cx, "whats-new-highlights-title"));
    assert_eq!(
        [0, 1].map(|n| label(cx, &format!("whats-new-highlight-{n}")).unwrap()),
        [
            "Drive another machine from the window.",
            "Read what changed in your own words."
        ]
    );
    // They are not counted among the notes.
    assert_eq!(changes(cx), NOTES);
}

#[gpui_kit::test]
fn a_release_without_highlights_draws_no_block_for_them(cx: &mut TestAppContext) {
    let user = User::new();
    let (_, cx) = opened_on(&user, betas(), cx);

    assert!(!visible(cx, "whats-new-highlights-title"));
}

/// A project `name` of the user: a throwaway repository with one commit.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

fn open(shell: &Entity<Shell>, cx: &mut VisualTestContext, selection: Selection) {
    shell.update_in(cx, |shell, window, cx| shell.open(selection, window, cx));
    settle(cx);
}

fn page_name(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| shell.read(cx).page_name(cx))
}

/// A click on the scrim, in the window's corner, far from the dialog.
fn click_outside(cx: &mut VisualTestContext) {
    let corner = point(px(8.), px(8.));
    cx.simulate_mouse_down(corner, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(corner, MouseButton::Left, Modifiers::none());
    settle(cx);
}

#[gpui_kit::test]
fn what_is_new_opens_over_the_session_and_closes_back_to_it(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": []}));
    kept(&user, Some(SINCE), false, betas());
    project(&user, "app");
    let id = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "Fix the login bug"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = window(&user, cx);
    let row = session_id(&id);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(row.clone()).is_some())
    });
    open(&shell, cx, Selection::Session(id.clone()));
    until(&shell, cx, "the session's page is shown", |cx| {
        visible(cx, "session-title")
    });
    until(&shell, cx, "the button appears", |cx| visible(cx, "update"));
    settle(cx);

    click(cx, "update");
    click(cx, "update-whats-new");
    until(&shell, cx, "What's new opens", |cx| {
        visible(cx, DIALOG) && visible(cx, "whats-new-change-0")
    });

    // Over the session: its page stays under the dialog, and stays the page shown.
    let session = Some(format!("session:{id}"));
    assert_eq!(page_name(&shell, cx), session);
    assert!(visible(cx, "session-title"));

    click(cx, "whats-new-dialog-close");
    until(&shell, cx, "What's new closes", |cx| !visible(cx, DIALOG));
    settle(cx);

    // Where the user was: the same session, and no place of the history was made for it.
    assert_eq!(page_name(&shell, cx), session);
    assert!(visible(cx, "session-title"));
    assert_eq!(
        shell.read_with(cx, |shell, _| shell
            .visit_shown()
            .map(|visit| visit.selection.clone())),
        Some(Selection::Session(id))
    );
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn escape_a_click_outside_and_close_close_what_is_new(cx: &mut TestAppContext) {
    let user = User::new();
    kept(&user, Some(SINCE), false, betas());
    project(&user, "app");
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is read", |cx| {
        cx.update(|_, cx| shell.read(cx).composer_of("app").is_some())
    });
    open(&shell, cx, Selection::Project("app".into()));
    shell.update_in(cx, |shell, window, cx| {
        shell.new_session_in("app", window, cx)
    });
    settle(cx);
    let composer = shell
        .read_with(cx, |shell, _| shell.composer_of("app").cloned())
        .expect("the project's dialog has its composer");
    let field = composer.read_with(cx, |composer, _| composer.field().clone());
    let focus = cx.update(|_, cx| field.read(cx).focus_handle(cx));
    cx.update(|window, cx| window.focus(&focus, cx));
    settle(cx);

    // Escape.
    open(&shell, cx, Selection::WhatsNew);
    until(&shell, cx, "What's new opens", |cx| visible(cx, DIALOG));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!visible(cx, DIALOG), "Escape closes it");
    assert!(
        cx.update(|window, _| focus.is_focused(window)),
        "the composer has the focus again"
    );
    assert_eq!(page_name(&shell, cx).as_deref(), Some("project:app"));

    // A click outside.
    open(&shell, cx, Selection::WhatsNew);
    assert!(visible(cx, DIALOG));
    click_outside(cx);
    assert!(!visible(cx, DIALOG), "a click outside closes it");

    // Its close button.
    open(&shell, cx, Selection::WhatsNew);
    assert!(visible(cx, DIALOG));
    click(cx, "whats-new-dialog-close");
    assert!(!visible(cx, DIALOG), "the close button closes it");
    assert_eq!(page_name(&shell, cx).as_deref(), Some("project:app"));
    assert!(
        cx.update(|window, _| focus.is_focused(window)),
        "the composer has the focus again"
    );
}

#[gpui_kit::test]
fn opening_what_is_new_records_it_read(cx: &mut TestAppContext) {
    let user = User::new();
    kept(&user, Some(SINCE), false, betas());
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the button appears", |cx| {
        visible(cx, "update-dot")
    });

    open(&shell, cx, Selection::WhatsNew);
    until(&shell, cx, "What's new opens", |cx| visible(cx, DIALOG));

    until(&shell, cx, "the dot clears", |cx| {
        !visible(cx, "update-dot")
    });
    assert_eq!(user.call("whatsnew.show", json!({})).unwrap()["seen"], true);
}

#[gpui_kit::test]
fn what_is_new_from_settings_stacks_over_it(cx: &mut TestAppContext) {
    let user = User::new();
    kept(&user, Some(SINCE), true, betas());
    let (shell, cx) = window(&user, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_settings_at(flottille_window::settings::Reveal::Version, window, cx)
    });
    until(&shell, cx, "Settings says what is new", |cx| {
        visible(cx, "version-whats-new-open")
    });
    settle(cx);
    let settings = page_name(&shell, cx);
    assert!(
        settings
            .as_deref()
            .is_some_and(|page| page.starts_with("settings:")),
        "{settings:?}"
    );

    click(cx, "version-whats-new-open");
    until(&shell, cx, "What's new opens", |cx| {
        visible(cx, DIALOG) && visible(cx, "whats-new-change-0")
    });

    // Stacked over Settings, which stays open under it.
    assert!(visible(cx, "settings-dialog"));
    assert_eq!(page_name(&shell, cx), settings);
    // In front of it: a click on Settings beside What's new lands on What's new's scrim.
    let (over, under) = cx.update(|window, _| {
        (
            window.find(DIALOG.to_owned()).bounds(),
            window.find("settings-dialog".to_owned()).bounds(),
        )
    });
    assert!(under.left() + px(16.) < over.left(), "{over:?} {under:?}");
    let beside = point(under.left() + px(8.), under.center().y);
    cx.simulate_mouse_down(beside, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(beside, MouseButton::Left, Modifiers::none());
    settle(cx);
    assert!(!visible(cx, DIALOG));
    assert!(visible(cx, "settings-dialog"), "Settings is still open");

    click(cx, "version-whats-new-open");
    until(&shell, cx, "What's new opens again", |cx| {
        visible(cx, DIALOG)
    });
    // Escape closes What's new first, then Settings.
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!visible(cx, DIALOG));
    assert!(visible(cx, "settings-dialog"), "Settings is still open");
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!visible(cx, "settings-dialog"));
}

#[gpui_kit::test]
fn what_is_new_scrolls_within_the_window(cx: &mut TestAppContext) {
    let user = User::new();
    kept(&user, Some(SINCE), false, betas());
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(1024.), px(480.)));
    until(&shell, cx, "the button appears", |cx| visible(cx, "update"));
    settle(cx);
    open(&shell, cx, Selection::WhatsNew);
    until(&shell, cx, "the notes are drawn", |cx| {
        visible(cx, "whats-new-change-0")
    });

    // 640 px wide, within the window whatever the notes' length.
    let dialog = cx.update(|window, _| window.find(DIALOG.to_owned()).bounds());
    assert_eq!(f32::from(dialog.size.width), 640.);
    assert!(
        dialog.top() >= px(0.) && dialog.bottom() <= px(480.),
        "{dialog:?}"
    );
    // The notes go on below the dialog's edge, out of sight until they are scrolled to; the title
    // stays where it is.
    assert!(
        !visible(cx, "whats-new-all"),
        "the fold at the foot is out of sight"
    );
    let title = cx.update(|window, _| window.find("whats-new-dialog-title".to_owned()).bounds());
    let scroll = |cx: &mut VisualTestContext| {
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: dialog.center(),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-4000.))),
            ..Default::default()
        });
        settle(cx);
    };
    scroll(cx);
    assert!(visible(cx, "whats-new-all"), "scrolled to the foot");
    click(cx, "whats-new-all");
    scroll(cx);
    let last = cx.update(|window, _| {
        let mut n = 0;
        while window
            .try_find(format!("whats-new-raw-{}", n + 1))
            .is_some()
        {
            n += 1;
        }
        window.find(format!("whats-new-raw-{n}")).bounds()
    });
    assert!(last.bottom() <= dialog.bottom(), "{last:?} {dialog:?}");
    assert_eq!(
        cx.update(|window, _| window.find("whats-new-dialog-title".to_owned()).bounds()),
        title
    );
}

#[gpui_kit::test]
fn the_switchers_action_opens_what_is_new(cx: &mut TestAppContext) {
    let user = User::new();
    kept(&user, Some(SINCE), true, betas());
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the daemon is read", |cx| {
        cx.update(|_, cx| shell.read(cx).whats_new().read(cx).notes().is_some())
    });
    let switcher = shell.read_with(cx, |shell, _| shell.switcher().clone());
    cx.update(|window, cx| switcher.update(cx, |switcher, cx| switcher.open(window, cx)));
    settle(cx);
    cx.update(|window, cx| {
        switcher.update(cx, |switcher, cx| {
            switcher.choose(&action_key("What's new"), window, cx)
        })
    });
    until(&shell, cx, "What's new opens", |cx| {
        visible(cx, DIALOG) && visible(cx, "whats-new-change-0")
    });
}

#[gpui_kit::test]
fn the_link_whats_new_opens_the_dialog(cx: &mut TestAppContext) {
    let user = User::new();
    kept(&user, Some(SINCE), true, betas());
    let (shell, cx) = window(&user, cx);
    shell.update(cx, |shell, _| shell.reopen("whats-new"));
    until(&shell, cx, "What's new opens", |cx| {
        visible(cx, DIALOG) && visible(cx, "whats-new-change-0")
    });
    // A dialog over the page, never the page itself.
    assert_ne!(page_name(&shell, cx).as_deref(), Some("whats-new"));
}

#[gpui_kit::test]
fn the_build_line_fades_in_when_it_is_read_after_opening(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = opened_on(&user, betas(), cx);
    assert!(label(cx, "whats-new-range").is_some());

    // The update's state answers once the dialog is open: the line says the build, fading in.
    let whats_new = shell.read_with(cx, |shell, _| shell.whats_new().clone());
    whats_new.update(cx, |dialog, cx| {
        dialog.set_build(Some("9.9.9-beta.1 · beta · 0a1b2c3".into()), cx)
    });
    let mut faded = false;
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        faded |= gpui_design_system::seen::seen("whats-new-range-line")
            .is_some_and(|v| 0.0 < v && v < 1.0);
    }
    assert!(faded, "the line moved, not a jump");
    assert_eq!(
        gpui_design_system::seen::seen("whats-new-range-line"),
        Some(1.0)
    );
    assert!(
        label(cx, "whats-new-range")
            .is_some_and(|said| said.ends_with(" · this build 9.9.9-beta.1 · beta · 0a1b2c3")),
        "{:?}",
        label(cx, "whats-new-range")
    );
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn what_is_new_fits_a_narrow_window(cx: &mut TestAppContext) {
    let user = User::new();
    kept(&user, Some(SINCE), false, betas());
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(560.), px(700.)));
    until(&shell, cx, "the notes are read", |cx| {
        cx.update(|_, cx| shell.read(cx).whats_new().read(cx).notes().is_some())
    });
    open(&shell, cx, Selection::WhatsNew);
    until(&shell, cx, "the notes are drawn", |cx| {
        visible(cx, "whats-new-change-0")
    });
    settle(cx);

    // The dialog is the window less the modal's margin, and the notes keep its padding and
    // border on their right: nothing goes past its edge.
    let (dialog, body) = cx.update(|window, _| {
        (
            window.find(DIALOG.to_owned()).bounds(),
            window.find("whats-new-body".to_owned()).bounds(),
        )
    });
    assert!(
        dialog.left() >= px(0.) && dialog.right() <= px(560.),
        "{dialog:?}"
    );
    assert!(
        body.right() + px(25.) <= dialog.right(),
        "{body:?} in {dialog:?}"
    );
}

#[gpui_kit::test]
fn closing_what_is_new_after_its_opener_folded_away_gives_the_focus_to_the_window(
    cx: &mut TestAppContext,
) {
    let user = User::new();
    kept(&user, Some(SINCE), false, betas());
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the button appears", |cx| visible(cx, "update"));
    settle(cx);
    click(cx, "update");
    until(&shell, cx, "the panel has What's new", |cx| {
        visible(cx, "update-whats-new")
    });
    click(cx, "update-whats-new");
    until(&shell, cx, "What's new opens", |cx| visible(cx, DIALOG));
    // Read and nothing waits: the button that opened it folds away under the dialog.
    until(&shell, cx, "the button folds away", |cx| {
        !visible(cx, "update")
    });
    settle(cx);

    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!visible(cx, DIALOG));
    let window_focus = shell.read_with(cx, |shell, _| shell.focus_handle());
    assert!(
        cx.update(|window, _| window_focus.is_focused(window)),
        "the window has the focus, not the button nothing draws"
    );
    // Keys still reach the window: What's new opens again by the switcher's keys and Escape
    // closes it.
    cx.simulate_keystrokes("ctrl-k");
    settle(cx);
    let switcher = shell.read_with(cx, |shell, _| shell.switcher().clone());
    assert!(switcher.read_with(cx, |switcher, _| switcher.is_open()));
    cx.update(|window, cx| {
        switcher.update(cx, |switcher, cx| {
            switcher.choose(&action_key("What's new"), window, cx)
        })
    });
    settle(cx);
    assert!(visible(cx, DIALOG));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!visible(cx, DIALOG), "Escape still closes it");
}

#[gpui_kit::test]
fn what_is_new_left_open_does_not_hold_the_update_back(cx: &mut TestAppContext) {
    let user = User::new();
    kept(&user, Some(SINCE), false, betas());
    let (shell, cx) = window(&user, cx);

    open(&shell, cx, Selection::WhatsNew);
    until(&shell, cx, "What's new opens", |cx| visible(cx, DIALOG));

    // It holds no input, and it is opened from the update's button: it would hold back the
    // install it describes. A hold is taken on a thread of its own: time for one to arrive.
    std::thread::sleep(Duration::from_millis(500));
    settle(cx);
    let holds = user.call("update.show", serde_json::json!({})).unwrap()["holds"].clone();
    assert_eq!(holds, 0);
}

/// The popover open on an unread What's new, its line unfolded.
fn popover_with_news<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    kept(user, Some(SINCE), false, betas());
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the button appears", |cx| visible(cx, "update"));
    // Unfolded: a click on a button still folding in lands on nothing.
    settle(cx);
    click(cx, "update");
    (shell, cx)
}

#[gpui_kit::test]
fn the_popover_dismisses_what_is_new_without_opening_it(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = popover_with_news(&user, cx);
    assert!(visible(cx, "update-whats-new-dot"));
    assert!(
        visible(cx, "update-whats-new-dismiss"),
        "beside the unread line"
    );
    assert_eq!(
        label(cx, "update-whats-new-dismiss").as_deref(),
        Some("Dismiss")
    );

    click(cx, "update-whats-new-dismiss");

    until(&shell, cx, "the dots clear", |cx| {
        !visible(cx, "update-dot") && !visible(cx, "update-whats-new-dot")
    });
    settle(cx);
    assert!(
        !visible(cx, "update-whats-new-dismiss"),
        "nothing left to dismiss"
    );
    assert!(!visible(cx, DIALOG), "the page was not opened");
    assert!(visible(cx, "update-popover-menu"), "the panel stays open");
    assert!(visible(cx, "update-whats-new"), "the page is still offered");
    // Recorded for good, as opening it is.
    assert_eq!(user.call("whatsnew.show", json!({})).unwrap()["seen"], true);
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn a_dismissed_what_is_new_is_still_reached_from_settings(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = popover_with_news(&user, cx);
    click(cx, "update-whats-new-dismiss");
    until(&shell, cx, "the dot clears", |cx| {
        !visible(cx, "update-dot")
    });

    // The panel's way to Settings, which closes it.
    click(cx, "update-settings");
    until(&shell, cx, "Settings says what is new", |cx| {
        visible(cx, "version-whats-new-open")
    });
    settle(cx);
    click(cx, "version-whats-new-open");

    until(&shell, cx, "What's new opens", |cx| {
        visible(cx, "whats-new-change-0")
    });
    assert_eq!(changes(cx).len(), NOTES.len());
}

#[gpui_kit::test]
fn the_dismissed_mark_folds_away_and_fades(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = popover_with_news(&user, cx);
    let full = width_of(cx, "update-whats-new-mark");
    assert!(full > 0.0);

    cx.update(|window, cx| window.click("update-whats-new-dismiss".to_owned(), cx));
    // The daemon's answer, without letting the fold run to its end.
    let deadline = Instant::now() + Duration::from_secs(25);
    while user.call("whatsnew.show", json!({})).unwrap()["seen"] != true {
        assert!(Instant::now() < deadline, "never recorded");
        std::thread::sleep(Duration::from_millis(25));
    }
    let mut halfway = false;
    for _ in 0..200 {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if !visible(cx, "update-whats-new-mark") {
            break;
        }
        let now = width_of(cx, "update-whats-new-mark");
        halfway |= now > 0.0 && now < full;
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(halfway, "it folds over time, not at once");
    settle(cx);
    assert!(!visible(cx, "update-whats-new-mark"));
}

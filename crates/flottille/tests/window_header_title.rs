//! The scenarios of #1661: a session's page header says the title its sidebar row says, from the
//! same source, at once when the row is clicked (while its conversation is still read), and after
//! a rename. On GPUI's test platform in front of a real daemon whose agents are the fake ACP agent
//! and whose forge is the fake `gh`. No window opens on a screen.

use crate::common;

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent()
        .with_fake_gh()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// A project `app` of one repository on GitHub `acme/api`, its issues the tracker, its ready
/// workspace `login` linked to the ticket #5 `The login fails`.
fn fixture(user: &User) {
    let folder = user.path("work/app");
    let dir = folder.join("api");
    user.git_init(&dir);
    std::fs::write(dir.join("README.md"), "api\n").unwrap();
    user.git(&dir, &["add", "."]);
    user.git(&dir, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/api.git");
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    user.git(&dir, &["remote", "add", "origin", remote.to_str().unwrap()]);
    user.git(&dir, &["push", "--quiet", "origin", "main"]);
    user.git(
        &dir,
        &["remote", "set-url", "origin", "git@github.com:acme/api.git"],
    );
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login", "offline": true}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [{"path": "api", "forge": {"kind": "github", "repository": "acme/api"}}],
            "tracker": {"kind": "github", "repository": "api"}}),
    )
    .unwrap();
    let issue = |number: u64, title: &str| {
        json!({
            "number": number,
            "title": title,
            "state": "OPEN",
            "body": "What it is.",
            "url": format!("https://github.com/acme/api/issues/{number}"),
            "createdAt": "2026-10-01T10:00:00Z",
            "updatedAt": "2999-01-01T00:00:00Z",
            "comments": []
        })
    };
    user.gh_script(json!({"issues": {"acme/api": {
        "5": issue(5, "The login fails"),
    }}, "pulls": {}}));
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    user.call(
        "workspace.link_ticket",
        json!({"project": "app", "name": "login", "ticket": "#5"}),
    )
    .unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A session started with `message`, in the workspace `workspace` or in `main`, its first turn
/// over.
fn start(user: &User, workspace: Option<&str>, message: &str) -> String {
    let mut asked = json!({"project": "app", "message": message});
    if let Some(workspace) = workspace {
        asked["workspace"] = json!(workspace);
    }
    let id = user.call("agent.run", asked).unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the turn's end", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    id
}

/// Stands between the window and the daemon, and holds its reads of a conversation's history
/// while told to: the daemon answers them late.
#[derive(Clone, Default)]
struct Late {
    held: Arc<(Mutex<bool>, Condvar)>,
    /// How many reads of a history the window asked.
    asked: Arc<AtomicUsize>,
}

impl Late {
    fn hold(&self, held: bool) {
        *self.held.0.lock().unwrap() = held;
        self.held.1.notify_all();
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    fn connect(&self, user: &User) -> Connect {
        let (real, late) = (user.connector(), self.clone());
        Arc::new(move || {
            let daemon = real()?;
            let (window, relay) = UnixStream::pair()?;
            let mut to_window = relay.try_clone()?;
            let (mut from_daemon, mut to_daemon) = (daemon.try_clone()?, daemon);
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut from_daemon, &mut to_window);
                let _ = to_window.shutdown(Shutdown::Write);
            });
            let late = late.clone();
            std::thread::spawn(move || {
                let mut lines = BufReader::new(relay);
                let mut line = Vec::new();
                while matches!(lines.read_until(b'\n', &mut line), Ok(n) if n > 0) {
                    let asked: Value = serde_json::from_slice(&line).unwrap_or_default();
                    if asked["method"] == "agent.show" && !asked["params"]["before"].is_null() {
                        late.asked.fetch_add(1, Ordering::SeqCst);
                        let (held, changed) = &*late.held;
                        let mut held = held.lock().unwrap();
                        while *held {
                            held = changed.wait(held).unwrap();
                        }
                    }
                    if to_daemon.write_all(&line).is_err() {
                        break;
                    }
                    line.clear();
                }
                let _ = to_daemon.shutdown(Shutdown::Write);
            });
            Ok(window)
        })
    }
}

fn window_through<'a>(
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
    cx.simulate_resize(size(px(1280.), px(800.)));
    (shell, cx)
}

/// One turn of the window: what the links sent, then a frame.
fn turn(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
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
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        turn(shell, cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn label(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..30 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
    }
    cx.run_until_parked();
}

fn header(cx: &mut VisualTestContext) -> Option<String> {
    label(cx, "session-title")
}

/// The window, its connections through `late`, once the rows of `sessions` say their titles.
fn shown<'a>(
    user: &User,
    late: &Late,
    sessions: &[(&str, &str)],
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window_through(user, late.connect(user), cx);
    for (id, said) in sessions {
        until(&shell, cx, "the row says its title", |cx| {
            label(cx, session_id(id)).as_deref() == Some(*said)
        });
    }
    settle(cx);
    (shell, cx)
}

#[gpui_kit::test]
fn the_page_header_says_the_selected_row_s_title_while_its_session_loads(cx: &mut TestAppContext) {
    let user = user();
    fixture(&user);
    // One session about the ticket #5, whose row says the ticket's title, and one of its own.
    let login = start(&user, Some("login"), "fix the login form");
    let docs = start(&user, None, "tidy the docs");
    let late = Late::default();
    let (shell, cx) = shown(
        &user,
        &late,
        &[(&login, "The login fails"), (&docs, "tidy the docs")],
        cx,
    );
    cx.update(|window, cx| window.click(session_id(&docs), cx));
    until(&shell, cx, "the first page", |cx| {
        header(cx).as_deref() == Some("tidy the docs")
    });
    settle(cx);

    // The daemon is slow: the next conversation is read late.
    late.hold(true);
    let asked = late.asked();
    cx.update(|window, cx| window.click(session_id(&login), cx));
    turn(&shell, cx);
    assert_eq!(
        header(cx).as_deref(),
        Some("The login fails"),
        "the header says the row clicked, at once, never the page before's"
    );
    until(&shell, cx, "its conversation is asked", |_| {
        late.asked() > asked
    });
    settle(cx);
    assert!(
        present(cx, &format!("conversation-skeleton-{login}")),
        "the page loads"
    );
    assert_eq!(
        header(cx).as_deref(),
        Some("The login fails"),
        "and keeps saying it while it loads"
    );
    late.hold(false);
}

#[gpui_kit::test]
fn the_page_header_and_the_sidebar_read_the_same_title(cx: &mut TestAppContext) {
    let user = user();
    fixture(&user);
    let login = start(&user, Some("login"), "fix the login form");
    let docs = start(&user, None, "tidy the docs");
    let late = Late::default();
    let (shell, cx) = shown(
        &user,
        &late,
        &[(&login, "The login fails"), (&docs, "tidy the docs")],
        cx,
    );

    for id in [&login, &docs, &login] {
        cx.update(|window, cx| window.click(session_id(id), cx));
        turn(&shell, cx);
        settle(cx);
        assert_eq!(
            header(cx),
            label(cx, session_id(id)),
            "the header says what the row says"
        );
    }
}

#[gpui_kit::test]
fn a_rename_shows_in_the_header_and_the_sidebar_at_once(cx: &mut TestAppContext) {
    let user = user();
    fixture(&user);
    let login = start(&user, Some("login"), "fix the login form");
    let late = Late::default();
    let (shell, cx) = shown(&user, &late, &[(&login, "The login fails")], cx);
    cx.update(|window, cx| window.click(session_id(&login), cx));
    turn(&shell, cx);
    settle(cx);
    assert_eq!(header(cx).as_deref(), Some("The login fails"));

    user.call(
        "agent.rename",
        json!({"agent": login, "title": "Login work"}),
    )
    .unwrap();
    until(&shell, cx, "a title says the rename", |cx| {
        header(cx).as_deref() == Some("Login work")
            || label(cx, session_id(&login)).as_deref() == Some("Login work")
    });
    assert_eq!(
        (header(cx), label(cx, session_id(&login))),
        (Some("Login work".into()), Some("Login work".into())),
        "both say it in the same frame"
    );
}

/// The ticket #5 is closed: the session about it holds nothing any more.
fn close_five(user: &User, agent: &str) {
    user.gh_script(json!({"issues": {"acme/api": {"5": {
        "number": 5,
        "title": "The login fails",
        "state": "CLOSED",
        "body": "What it is.",
        "url": "https://github.com/acme/api/issues/5",
        "createdAt": "2026-10-01T10:00:00Z",
        "updatedAt": "2999-01-02T00:00:00Z",
        "comments": []
    }}}, "pulls": {}}));
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    eventually("free", || {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == agent && a["subject"]["kind"] == "free")
    });
}

#[gpui_kit::test]
fn the_header_reads_the_session_not_its_row(cx: &mut TestAppContext) {
    let user = user();
    fixture(&user);
    let login = start(&user, Some("login"), "fix the login form");
    let docs = start(&user, None, "tidy the docs");
    let late = Late::default();
    let (shell, cx) = shown(
        &user,
        &late,
        &[(&login, "The login fails"), (&docs, "tidy the docs")],
        cx,
    );
    cx.update(|window, cx| window.click(session_id(&login), cx));
    turn(&shell, cx);
    settle(cx);
    assert_eq!(header(cx).as_deref(), Some("The login fails"));

    // The row says something else for a while (as a row that goes, or is not made yet, says
    // nothing): the header keeps the session's line, by the rule the row follows, not the row.
    let row = shell.read_with(cx, |s, _| s.session(&login).unwrap().clone());
    row.update(cx, |row, cx| row.set_subject(None, false, cx));
    cx.update(|window, cx| window.click(session_id(&docs), cx));
    settle(cx);
    cx.update(|window, cx| window.click(session_id(&login), cx));
    settle(cx);
    assert_eq!(
        label(cx, session_id(&login)).as_deref(),
        Some("fix the login form")
    );
    assert_eq!(
        header(cx).as_deref(),
        Some("The login fails"),
        "the header follows the session, not its row entity"
    );
}

#[gpui_kit::test]
fn a_free_session_s_header_says_its_own_title(cx: &mut TestAppContext) {
    let user = user();
    fixture(&user);
    let login = start(&user, Some("login"), "fix the login form");
    close_five(&user, &login);
    let late = Late::default();
    let (shell, cx) = shown(&user, &late, &[(&login, "Free · nothing in hand")], cx);
    cx.update(|window, cx| window.click(session_id(&login), cx));
    turn(&shell, cx);
    settle(cx);
    assert_eq!(
        header(cx).as_deref(),
        Some("fix the login form"),
        "a header never says the placeholder words"
    );
}

/// The rename dialog of `session`, opened as its header's pencil opens it, and its field.
fn rename_dialog(
    shell: &Entity<Shell>,
    session: &str,
    cx: &mut VisualTestContext,
) -> Entity<gpui_kit::base::input::InputState> {
    let session = session.to_owned();
    shell.update_in(cx, |s, window, cx| s.rename_of(&session, window, cx));
    settle(cx);
    shell.read_with(cx, |s, cx| s.rename_form().read(cx).field().clone())
}

#[gpui_kit::test]
fn rename_pre_fills_the_words_the_header_shows(cx: &mut TestAppContext) {
    let user = user();
    fixture(&user);
    let login = start(&user, Some("login"), "fix the login form");
    let late = Late::default();
    let (shell, cx) = shown(&user, &late, &[(&login, "The login fails")], cx);
    cx.update(|window, cx| window.click(session_id(&login), cx));
    turn(&shell, cx);
    settle(cx);

    let field = rename_dialog(&shell, &login, cx);
    assert_eq!(
        cx.update(|_, cx| field.read(cx).value().to_string()),
        "The login fails"
    );
}

#[gpui_kit::test]
fn a_rename_saved_unchanged_changes_nothing(cx: &mut TestAppContext) {
    let user = user();
    fixture(&user);
    let login = start(&user, Some("login"), "fix the login form");
    let late = Late::default();
    let (shell, cx) = shown(&user, &late, &[(&login, "The login fails")], cx);
    cx.update(|window, cx| window.click(session_id(&login), cx));
    turn(&shell, cx);
    settle(cx);

    rename_dialog(&shell, &login, cx);
    cx.update(|window, cx| window.click("rename-save", cx));
    settle(cx);
    assert!(
        !shell.read_with(cx, |s, cx| s.rename_form().read(cx).is_open()),
        "the dialog closes"
    );
    // Whatever the daemon was asked has had the time to be kept.
    for _ in 0..10 {
        turn(&shell, cx);
        std::thread::sleep(Duration::from_millis(50));
    }
    let shown = user.call("agent.show", json!({"agent": login})).unwrap();
    assert_ne!(
        shown["agent"]["title"], "The login fails",
        "no title was given"
    );
    assert_ne!(shown["agent"]["titled_by"], "user", "not named by the user");
    assert_eq!(
        label(cx, session_id(&login)).as_deref(),
        Some("The login fails")
    );
    assert_eq!(header(cx).as_deref(), Some("The login fails"));
}

#[gpui_kit::test]
fn only_the_header_says_the_row_s_title(cx: &mut TestAppContext) {
    let user = user();
    fixture(&user);
    let login = start(&user, Some("login"), "fix the login form");
    let late = Late::default();
    let (shell, cx) = shown(&user, &late, &[(&login, "The login fails")], cx);
    cx.update(|window, cx| window.click(session_id(&login), cx));
    turn(&shell, cx);
    settle(cx);

    assert_eq!(header(cx).as_deref(), Some("The login fails"));
    // What names the session elsewhere on its page (the command panel, the asks' dock, who asks
    // on a question's card) keeps the session's own title.
    let own = shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .session_page()
            .map(|page| page.read(cx).title().to_owned())
    });
    assert_eq!(own.as_deref(), Some("fix the login form"));
}

/// The agent of a session titles it `Rework the login form` in its first turn, "fix the login
/// form", as it is told to, and `Repair the login page` when the user asks it, "rename yourself",
/// in a later turn (#1788).
fn agent_titles(user: &User) {
    user.fake_script(json!({"turns": [
        {"when": "fix the login form", "do": [
            {"mcp": {"tool": "session_title", "arguments": {"title": "Rework the login form"}}}
        ]},
        {"when": "rename yourself", "do": [
            {"mcp": {"tool": "session_title", "arguments": {"title": "Repair the login page"}}}
        ]}
    ]}));
}

/// Sends `message` to `agent` and waits until its turn has ended.
fn say(user: &User, agent: &str, message: &str) {
    let turns = user.received_requests("session/prompt").len();
    user.call("agent.send", json!({"agent": agent, "message": message}))
        .unwrap();
    eventually("the turn ends", || {
        user.received_requests("session/prompt").len() > turns
            && user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] == "idle"
    });
}

#[gpui_kit::test]
fn a_title_the_agent_gives_in_its_first_turn_leaves_the_ticket_s_title_on_the_row(
    cx: &mut TestAppContext,
) {
    let user = user();
    agent_titles(&user);
    fixture(&user);
    let login = start(&user, Some("login"), "fix the login form");
    let late = Late::default();
    let (shell, cx) = shown(&user, &late, &[(&login, "The login fails")], cx);
    cx.update(|window, cx| window.click(session_id(&login), cx));
    turn(&shell, cx);
    settle(cx);

    let shown = user.call("agent.show", json!({"agent": login})).unwrap();
    assert_eq!(shown["agent"]["title"], "Rework the login form");
    assert_eq!(shown["agent"]["titled_by"], "agent");
    assert_eq!(header(cx).as_deref(), Some("The login fails"));
    assert_eq!(
        label(cx, session_id(&login)).as_deref(),
        Some("The login fails")
    );
}

#[gpui_kit::test]
fn a_title_the_agent_gives_in_a_later_turn_replaces_the_ticket_s_title_on_the_row_and_in_the_header(
    cx: &mut TestAppContext,
) {
    let user = user();
    agent_titles(&user);
    fixture(&user);
    let login = start(&user, Some("login"), "fix the login form");
    let late = Late::default();
    let (shell, cx) = shown(&user, &late, &[(&login, "The login fails")], cx);
    cx.update(|window, cx| window.click(session_id(&login), cx));
    turn(&shell, cx);
    settle(cx);
    assert_eq!(header(cx).as_deref(), Some("The login fails"));

    say(&user, &login, "rename yourself");

    until(&shell, cx, "a title says the new one", |cx| {
        header(cx).as_deref() == Some("Repair the login page")
            || label(cx, session_id(&login)).as_deref() == Some("Repair the login page")
    });
    assert_eq!(
        (header(cx), label(cx, session_id(&login))),
        (
            Some("Repair the login page".into()),
            Some("Repair the login page".into())
        ),
        "both say it in the same frame, as a rename does"
    );
}

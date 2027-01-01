//! The scenarios of #1579, a new session opens its page at once: from the first message sent, the
//! window shows the session's page with its place, the message and a loading state where the
//! answer will come, and the session the daemon started takes that page's place; no page change
//! says "No project yet." while there are projects. On GPUI's test platform in front of a real
//! daemon whose agent is the fake ACP agent, through a relay that holds or refuses the answers the
//! test names, with a throwaway user. No window opens on a screen.

use crate::common;

use std::collections::{HashMap, HashSet};
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::actions::{Command, Pick, Target};
use flottille_window::conversation::Block;
use flottille_window::link::Connect;
use flottille_window::page::Page;
use flottille_window::session::SessionPage;
use flottille_window::shell::{Selection, Starting};
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    ElementId, Entity, Focusable as _, SharedString, TestAppContext, VisualTestContext, px, size,
};
use serde_json::{Value, json};

/// What the empty page's button is: never drawn while projects are listed.
const EMPTY_PAGE: &str = "add-first-project";

fn user() -> User {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn project(user: &User, name: &str) -> PathBuf {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
    folder
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A session the user started from the command line, its first turn ended.
fn started(user: &User, project: &str, message: &str) -> String {
    let answer = user
        .call(
            "agent.start",
            json!({"project": project, "message": message}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    id
}

/// The roots the daemon has, by id.
fn roots(user: &User) -> Vec<String> {
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["parent"].is_null())
        .filter_map(|a| a["id"].as_str().map(str::to_owned))
        .collect()
}

/// Stands between the window and the daemon: the answers to what it holds wait until it lets
/// them through, those to what it refuses are a refusal. What is held is named by its method, a
/// history's read (an `agent.show` with `before`) by `agent.show:before`, and one start by
/// `agent.start:<its message>`.
#[derive(Clone, Default)]
struct Relay {
    held: Arc<Mutex<HashSet<String>>>,
    refused: Arc<Mutex<HashMap<String, String>>>,
}

impl Relay {
    fn hold(&self, what: &str) {
        self.held.lock().unwrap().insert(what.to_owned());
    }

    fn release(&self, what: &str) {
        self.held.lock().unwrap().remove(what);
    }

    fn refuse(&self, what: &str, why: Option<&str>) {
        let mut refused = self.refused.lock().unwrap();
        match why {
            Some(why) => refused.insert(what.to_owned(), why.to_owned()),
            None => refused.remove(what),
        };
    }

    fn connect(&self, user: &User) -> Connect {
        let (real, relay) = (user.connector(), self.clone());
        Arc::new(move || {
            let daemon = real()?;
            let (window_side, relay_side) = UnixStream::pair()?;
            let asked: Arc<Mutex<HashMap<String, Vec<String>>>> = Arc::default();
            let (mut to_daemon, from_window) = (daemon.try_clone()?, relay_side.try_clone()?);
            let marks = asked.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(from_window).lines() {
                    let Ok(line) = line else { return };
                    let request: Value = serde_json::from_str(&line).unwrap_or_default();
                    // A request for another machine is signed: its method is in what is signed.
                    let id = request["id"].to_string();
                    let request = match request["signed"].is_object() {
                        true => request["signed"].clone(),
                        false => request,
                    };
                    if let Some(method) = request["method"].as_str() {
                        let what = match method == "agent.show"
                            && !request["params"]["before"].is_null()
                        {
                            true => "agent.show:before".to_owned(),
                            false => method.to_owned(),
                        };
                        let mut names = vec![what];
                        if let Some(message) = request["params"]["message"].as_str()
                            && method == "agent.start"
                        {
                            names.push(format!("agent.start:{message}"));
                        }
                        marks.lock().unwrap().insert(id, names);
                    }
                    if writeln!(to_daemon, "{line}").is_err() {
                        return;
                    }
                }
            });
            let (mut to_window, relay) = (relay_side, relay.clone());
            std::thread::spawn(move || {
                for line in BufReader::new(daemon).lines() {
                    let Ok(mut line) = line else { return };
                    let answer: Value = serde_json::from_str(&line).unwrap_or_default();
                    let what = asked.lock().unwrap().remove(&answer["id"].to_string());
                    if let Some(names) = &what {
                        let deadline = Instant::now() + Duration::from_secs(60);
                        let held = || {
                            let held = relay.held.lock().unwrap();
                            names.iter().any(|name| held.contains(name))
                        };
                        while held() && Instant::now() < deadline {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        let refused = relay.refused.lock().unwrap();
                        if let Some(why) = names.iter().find_map(|name| refused.get(name)) {
                            line = json!({"id": answer["id"],
                                "error": {"code": "refused", "message": why}})
                            .to_string();
                        }
                    }
                    if writeln!(to_window, "{line}").is_err() {
                        return;
                    }
                }
            });
            Ok(window_side)
        })
    }
}

fn window<'a>(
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
    cx.simulate_resize(size(px(1440.), px(800.)));
    (shell, cx)
}

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label(cx: &mut VisualTestContext, id: &'static str) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// One frame of the window, as the platform draws them, time passing: what the links sent, then
/// a frame. No frame of it ever says there is no project.
fn frame(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert!(
        !present(cx, EMPTY_PAGE),
        "a frame says there is no project while there are, on {:?}",
        shell.read_with(cx, |s, cx| s.main().read(cx).page().clone())
    );
}

/// Frames until `check` holds, the clock moving as real time does.
fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    const STEP: Duration = Duration::from_millis(25);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        frame(shell, cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(STEP);
        cx.executor().advance_clock(STEP);
    }
}

/// A few frames, a little time passing between them.
fn frames(shell: &Entity<Shell>, cx: &mut VisualTestContext, count: usize) {
    for _ in 0..count {
        frame(shell, cx);
        cx.executor().advance_clock(Duration::from_millis(16));
    }
}

/// Opens the dialog of a new session with the button of the project's page, when it is not open.
fn ask_a_session(cx: &mut VisualTestContext) {
    if !present(cx, "composer-field") {
        cx.update(|window, cx| window.click("project-new-session", cx));
        for _ in 0..30 {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
    }
}

fn type_task(text: &str, cx: &mut VisualTestContext) {
    ask_a_session(cx);
    cx.update(|window, cx| window.click("composer-field", cx));
    cx.simulate_input(text);
}

fn open_project(shell: &Entity<Shell>, project: &str, cx: &mut VisualTestContext) {
    until(shell, cx, "the project is listed", |cx| {
        present(cx, flottille_window::tree::project_id(project))
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project(project.into()), window, cx)
    });
    until(shell, cx, "the project's page is shown", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_page()
                .is_some_and(|page| page.read(cx).name() == project)
        })
    });
    frames(shell, cx, 30);
}

fn session_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<SessionPage>> {
    shell.read_with(cx, |s, cx| {
        matches!(s.main().read(cx).page(), Page::Session { .. })
            .then(|| s.main().read(cx).session_page().cloned())
            .flatten()
    })
}

fn page_id(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    session_page(shell, cx).map(|page| page.read_with(cx, |page, _| page.id().to_owned()))
}

/// The user's messages the page's conversation holds.
fn messages(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<String> {
    page.read_with(cx, |page, cx| {
        page.conversation()
            .read(cx)
            .blocks()
            .iter()
            .filter_map(|block| match block {
                Block::Message { from, text, .. } if from == "you" => Some(text.clone()),
                _ => None,
            })
            .collect()
    })
}

fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|toast| toast.title().to_owned())
            .collect()
    })
}

/// The page of the session being started, as the user sees it before the daemon answers: its
/// place in the header, the message, and the answer's loading state.
fn says_it_starts(cx: &mut VisualTestContext, message: &str) {
    assert_eq!(label(cx, "session-title").as_deref(), Some(message));
    assert_eq!(label(cx, "session-place").as_deref(), Some("main"));
    assert_eq!(
        label(cx, "session-starting-message").as_deref(),
        Some(message)
    );
    assert!(
        present(cx, "session-starting-answer"),
        "the answer's loading state is where the answer will come"
    );
}

#[gpui_kit::test]
fn a_new_session_opens_its_page_before_the_daemon_answers(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let relay = Relay::default();
    relay.hold("agent.start");
    let (shell, cx) = window(&user, relay.connect(&user), cx);
    open_project(&shell, "atlas", cx);

    type_task("Fix the login", cx);
    cx.update(|window, cx| window.click("send", cx));
    frames(&shell, cx, 2);
    assert!(
        session_page(&shell, cx).is_some(),
        "the session's page is shown the moment the message is sent: {:?}",
        shell.read_with(cx, |s, cx| s.main().read(cx).page().clone())
    );
    says_it_starts(cx, "Fix the login");

    // However long the daemon takes, the page stays, and says it waits.
    frames(&shell, cx, 60);
    assert!(session_page(&shell, cx).is_some());
    says_it_starts(cx, "Fix the login");
    // The daemon started it, the window was not told yet.
    eventually("the daemon started it", || roots(&user).len() == 1);
    frames(&shell, cx, 2);
    says_it_starts(cx, "Fix the login");
    relay.release("agent.start");
}

#[gpui_kit::test]
fn a_started_session_takes_the_place_of_its_placeholder(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let relay = Relay::default();
    relay.hold("agent.start");
    let (shell, cx) = window(&user, relay.connect(&user), cx);
    open_project(&shell, "atlas", cx);
    type_task("Fix the login", cx);
    cx.update(|window, cx| window.click("send", cx));
    until(&shell, cx, "the page of the session being started", |cx| {
        session_page(&shell, cx).is_some()
    });
    let placeholder = session_page(&shell, cx).unwrap();
    eventually("the daemon started it", || roots(&user).len() == 1);
    let agent = roots(&user).remove(0);

    relay.release("agent.start");
    until(&shell, cx, "the started session is the page's", |cx| {
        page_id(&shell, cx).as_deref() == Some(agent.as_str())
    });
    assert_eq!(
        session_page(&shell, cx).unwrap(),
        placeholder,
        "the same page carries on: no second page"
    );
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Session(agent.clone()))
    );
    until(&shell, cx, "its conversation shows the message", |cx| {
        !messages(&placeholder, cx).is_empty() && !present(cx, "session-starting-message")
    });
    assert_eq!(
        messages(&placeholder, cx),
        vec!["Fix the login".to_owned()],
        "the message once"
    );
    // The page stays the session's while the list catches up, and once it has.
    frames(&shell, cx, 40);
    assert_eq!(session_page(&shell, cx).unwrap(), placeholder);
    assert!(!present(cx, "session-starting-answer"));
    assert_eq!(label(cx, "session-title").as_deref(), Some("Fix the login"));
}

#[gpui_kit::test]
fn a_session_that_fails_to_start_says_so_on_its_page(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let relay = Relay::default();
    relay.refuse("agent.start", Some("made-up failure"));
    let (shell, cx) = window(&user, relay.connect(&user), cx);
    open_project(&shell, "atlas", cx);
    type_task("Try the broken start", cx);
    cx.update(|window, cx| window.click("send", cx));

    until(
        &shell,
        cx,
        "the page says the session did not start",
        |cx| present(cx, "session-not-started"),
    );
    let said = label(cx, "session-not-started").unwrap();
    assert!(said.contains("made-up failure"), "{said}");
    assert!(session_page(&shell, cx).is_some(), "the page stays");
    assert_eq!(
        label(cx, "session-starting-message").as_deref(),
        Some("Try the broken start"),
        "the message stays"
    );
    assert!(
        toasts(&shell, cx).contains(&"The session did not start".to_owned()),
        "{:?}",
        toasts(&shell, cx)
    );
    let composer = shell.read_with(cx, |s, _| s.composer_of("atlas").cloned().unwrap());
    assert_eq!(
        composer.read_with(cx, |c, cx| c.field().read(cx).value().to_string()),
        "Try the broken start",
        "kept to send again"
    );

    // Sent again from the page, it starts, there: its dialog has folded away.
    frames(&shell, cx, 30);
    relay.refuse("agent.start", None);
    let placeholder = session_page(&shell, cx).unwrap();
    cx.update(|window, cx| window.click("session-start-again", cx));
    until(&shell, cx, "the session started", |cx| {
        page_id(&shell, cx).is_some_and(|id| roots(&user).contains(&id))
    });
    assert_eq!(session_page(&shell, cx).unwrap(), placeholder);
    until(&shell, cx, "the failure folded away", |cx| {
        !present(cx, "session-not-started")
    });
}

#[gpui_kit::test]
fn a_refused_start_is_edited_in_its_dialog(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let relay = Relay::default();
    relay.refuse("agent.start", Some("made-up failure"));
    let (shell, cx) = window(&user, relay.connect(&user), cx);
    open_project(&shell, "atlas", cx);
    type_task("Try the broken start", cx);
    cx.update(|window, cx| window.click("send", cx));
    until(&shell, cx, "the page says it did not start", |cx| {
        present(cx, "session-not-started")
    });
    frames(&shell, cx, 30);

    cx.update(|window, cx| window.click("session-start-edit", cx));
    frames(&shell, cx, 30);
    let (open, written) = shell.read_with(cx, |s, cx| {
        let form = s.new_session_form().read(cx);
        let composer = form.composer().expect("its composer").read(cx);
        (
            form.is_open(),
            composer.field().read(cx).value().to_string(),
        )
    });
    assert!(open, "the dialog is open again");
    assert_eq!(written, "Try the broken start");
}

#[gpui_kit::test]
fn the_empty_page_is_only_said_when_there_is_no_project(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let first = started(&user, "atlas", "Read the code");
    let relay = Relay::default();
    let (shell, cx) = window(&user, relay.connect(&user), cx);

    // Opening a session.
    until(&shell, cx, "the session is listed", |cx| {
        present(cx, session_id(&first))
    });
    cx.update(|window, cx| window.click(session_id(&first), cx));
    until(&shell, cx, "the session's page", |cx| {
        page_id(&shell, cx).as_deref() == Some(first.as_str())
    });
    frames(&shell, cx, 20);

    // Opening a project.
    open_project(&shell, "atlas", cx);

    // A new session, its answer in before the list has it.
    relay.hold("agent.list");
    type_task("Fix the login", cx);
    cx.update(|window, cx| window.click("send", cx));
    eventually("the daemon started it", || roots(&user).len() == 2);
    let second = roots(&user).into_iter().find(|id| *id != first).unwrap();
    until(&shell, cx, "the started session's page", |cx| {
        page_id(&shell, cx).as_deref() == Some(second.as_str())
    });
    frames(&shell, cx, 40);
    relay.release("agent.list");
    until(&shell, cx, "the list has it", |cx| {
        present(cx, session_id(&second))
    });
    frames(&shell, cx, 20);
    assert_eq!(page_id(&shell, cx).as_deref(), Some(second.as_str()));

    // And back to the first session, through the project.
    open_project(&shell, "atlas", cx);
    cx.update(|window, cx| window.click(session_id(&first), cx));
    until(&shell, cx, "the first session's page again", |cx| {
        page_id(&shell, cx).as_deref() == Some(first.as_str())
    });
    frames(&shell, cx, 20);
}

#[gpui_kit::test]
fn opening_a_session_shows_its_page_while_it_loads(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let session = started(&user, "atlas", "Read the code");
    let relay = Relay::default();
    let (shell, cx) = window(&user, relay.connect(&user), cx);
    until(&shell, cx, "the session is listed", |cx| {
        present(cx, session_id(&session))
    });
    open_project(&shell, "atlas", cx);

    relay.hold("agent.show:before");
    cx.update(|window, cx| window.click(session_id(&session), cx));
    frames(&shell, cx, 1);
    assert_eq!(
        page_id(&shell, cx).as_deref(),
        Some(session.as_str()),
        "the session's page is shown at once"
    );
    assert_eq!(label(cx, "session-title").as_deref(), Some("Read the code"));
    // Past the delay of a fast open, its conversation says it is being read.
    until(&shell, cx, "the conversation's loading state", |cx| {
        present(
            cx,
            SharedString::from(format!("conversation-skeleton-{session}")),
        )
    });
    assert!(!present(
        cx,
        SharedString::from(format!("conversation-empty-{session}"))
    ));

    relay.release("agent.show:before");
    let page = session_page(&shell, cx).unwrap();
    until(&shell, cx, "its conversation is read", |cx| {
        !messages(&page, cx).is_empty()
    });
    until(&shell, cx, "the loading state faded out", |cx| {
        !present(
            cx,
            SharedString::from(format!("conversation-skeleton-{session}")),
        )
    });
}

#[gpui_kit::test]
fn text_typed_while_the_session_starts_follows_it(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let relay = Relay::default();
    relay.hold("agent.start");
    let (shell, cx) = window(&user, relay.connect(&user), cx);
    open_project(&shell, "atlas", cx);
    type_task("Fix the login", cx);
    cx.update(|window, cx| window.click("send", cx));
    until(&shell, cx, "the page of the session being started", |cx| {
        session_page(&shell, cx).is_some()
    });
    frames(&shell, cx, 20);

    // The user goes on writing on the page while the daemon has not answered.
    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("And the logout");
    frames(&shell, cx, 2);
    eventually("the daemon started it", || roots(&user).len() == 1);
    let agent = roots(&user).remove(0);
    relay.release("agent.start");
    until(&shell, cx, "the started session is the page's", |cx| {
        page_id(&shell, cx).as_deref() == Some(agent.as_str())
    });
    frames(&shell, cx, 20);
    let page = session_page(&shell, cx).unwrap();
    let field = page.read_with(cx, |page, cx| {
        page.reply()
            .map(|reply| reply.read(cx).field().read(cx).value().to_string())
    });
    assert_eq!(
        field.as_deref(),
        Some("And the logout"),
        "what was typed is the session's draft now"
    );
}

#[gpui_kit::test]
fn a_first_message_of_pictures_only_shows_its_pictures(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    project(&user, "atlas");
    started(&user, "atlas", "Read the code");
    let relay = Relay::default();
    relay.hold("agent.start");
    let (shell, cx) = window(&user, relay.connect(&user), cx);
    open_project(&shell, "atlas", cx);
    let composer = shell.read_with(cx, |s, _| s.composer_of("atlas").cloned().unwrap());
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_fn(8, 8, |x, y| image::Rgb([(x * 7) as u8, (y * 9) as u8, 3]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    composer.update(cx, |composer, cx| {
        composer.attach(
            gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, png.into_inner()),
            cx,
        )
    });
    until(&shell, cx, "the picture is attached", |cx| {
        composer.read_with(cx, |c, _| c.attachments().len() == 1)
    });
    ask_a_session(cx);
    cx.update(|window, cx| window.click("send", cx));
    until(&shell, cx, "the page of the session being started", |cx| {
        session_page(&shell, cx).is_some()
    });
    frames(&shell, cx, 20);
    assert!(
        present(cx, "session-starting-message-image-0"),
        "its picture is in the bubble"
    );
    assert!(
        !present(cx, "session-starting-message-text"),
        "no empty line of text"
    );
    relay.release("agent.start");
}

/// The window's frames until `check` holds, with no frame asked to say anything of the projects.
fn until_any(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    const STEP: Duration = Duration::from_millis(25);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(STEP);
        cx.executor().advance_clock(STEP);
    }
}

/// The main area's loading veil, faded out: the page is known.
const VEIL: &str = "main-skeleton";

#[gpui_kit::test]
fn hiding_every_project_ends_on_the_empty_page_not_a_loading_one(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let relay = Relay::default();
    let (shell, cx) = window(&user, relay.connect(&user), cx);
    open_project(&shell, "atlas", cx);

    cx.update(|window, cx| window.hover(flottille_window::tree::project_id("atlas"), cx));
    frames(&shell, cx, 20);
    cx.update(|window, cx| window.right_click(flottille_window::tree::project_id("atlas"), cx));
    frames(&shell, cx, 20);
    cx.update(|window, cx| window.click("project-hide-atlas", cx));
    until_any(&shell, cx, "no project is shown", |cx| {
        shell.read_with(cx, |s, _| s.selected().is_none())
    });
    until_any(
        &shell,
        cx,
        "the page says there is none, not loading",
        |cx| present(cx, "first-bot") && !present(cx, VEIL),
    );
}

#[gpui_kit::test]
fn a_project_removed_while_its_page_is_open_lands_on_another(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "borealis");
    let relay = Relay::default();
    let (shell, cx) = window(&user, relay.connect(&user), cx);
    open_project(&shell, "borealis", cx);

    user.call("project.remove", json!({"name": "borealis"}))
        .unwrap();
    until(&shell, cx, "the page of the project left", |cx| {
        shell.read_with(cx, |s, _| {
            s.selected() == Some(&Selection::Project("atlas".into()))
        }) && !present(cx, VEIL)
    });
}

// Another machine's project: a hub, `pc` and `server`, the window on `pc` behind the relay.

fn machine_user() -> User {
    let user = User::with_fake_providers();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// `pc` and `server`, `app` on `pc` and `site` on `server` only, the window on `pc` that knows
/// both, behind `relay`.
fn on_two_machines<'a>(
    relay: &Relay,
    cx: &'a mut TestAppContext,
) -> (
    (
        crate::remote::TestHub,
        crate::remote::Machine,
        crate::remote::Machine,
    ),
    Entity<Shell>,
    &'a mut VisualTestContext,
) {
    let (hub, pc, server) =
        crate::remote::pc_and_server_on(crate::remote::Machine::of(machine_user()), machine_user());
    project(&pc.user, "app");
    project(&server.user, "site");
    eventually("pc is told the server's projects", || {
        let lists = pc.user.call("remote.sessions", json!({})).unwrap();
        lists["machines"][0]["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|p| p["name"] == "site")
    });
    let env = Environment {
        os_release: pc.user.path("os-release"),
        state_home: pc.user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let device = Some(flottille_window::device::Device::in_folder(
        pc.user.path("state/flottille/remote"),
    ));
    let connect = relay.connect(&pc.user);
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1440.), px(800.)));
    // The shell's read and the providers' are two reads that end in any order (#1744): the
    // server's project is in the sidebar too.
    until(&shell, cx, "the server is known and online", |cx| {
        shell.read_with(cx, |s, cx| {
            s.providers().offered().next().is_some()
                && !s.project_homes("site").is_empty()
                && s.machines()
                    .read(cx)
                    .machines()
                    .is_some_and(|read| read.machine("server").is_some_and(|m| m.online()))
        })
    });
    ((hub, pc, server), shell, cx)
}

fn shown(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    shell.read_with(cx, |s, _| s.machine_shown())
}

/// The server's roots.
fn roots_on(machine: &crate::remote::Machine) -> Vec<String> {
    roots(&machine.user)
}

/// A session asked from the server's `site`, its answer held, then this machine's `app` shown.
fn start_on_the_server_then_leave(
    relay: &Relay,
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) {
    relay.hold("agent.start");
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("site".into()), window, cx)
    });
    until(shell, cx, "the server's page of site", |cx| {
        shown(shell, cx).as_deref() == Some("server") && present(cx, "project-new-session")
    });
    frames(shell, cx, 30);
    type_task("Ship the site", cx);
    cx.update(|window, cx| window.click("send", cx));
    until(shell, cx, "the page of the session being started", |cx| {
        session_page(shell, cx).is_some()
    });
    says_it_starts(cx, "Ship the site");
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    until(shell, cx, "this machine's page of app", |cx| {
        shown(shell, cx).is_none()
            && shell.read_with(cx, |s, _| {
                s.selected() == Some(&Selection::Project("app".into()))
            })
    });
    frames(shell, cx, 20);
}

fn back(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |s, window, cx| {
        s.go(flottille_window::history::Way::Back, window, cx)
    });
}

#[gpui_kit::test]
fn a_start_that_ends_while_another_machine_s_page_is_shown_is_its_page_again(
    cx: &mut TestAppContext,
) {
    let relay = Relay::default();
    let (machines, shell, cx) = on_two_machines(&relay, cx);
    let server = &machines.2;
    start_on_the_server_then_leave(&relay, &shell, cx);

    eventually("the server started it", || roots_on(server).len() == 1);
    let agent = roots_on(server).remove(0);
    relay.release("agent.start");
    frames(&shell, cx, 40);

    // Back where it was asked, the page is the session's, its start over.
    back(&shell, cx);
    until(&shell, cx, "the started session's page", |cx| {
        page_id(&shell, cx).as_deref() == Some(agent.as_str())
    });
    assert_eq!(shown(&shell, cx).as_deref(), Some("server"));
    until(&shell, cx, "its conversation shows the message", |cx| {
        !present(cx, "session-starting-message") && !present(cx, "session-starting-answer")
    });
}

#[gpui_kit::test]
fn a_refusal_while_another_machine_s_page_is_shown_is_said_on_its_page(cx: &mut TestAppContext) {
    let relay = Relay::default();
    let (_machines, shell, cx) = on_two_machines(&relay, cx);
    relay.refuse("agent.start", Some("made-up failure"));
    start_on_the_server_then_leave(&relay, &shell, cx);
    relay.release("agent.start");
    frames(&shell, cx, 40);

    back(&shell, cx);
    until(&shell, cx, "the page says it did not start", |cx| {
        present(cx, "session-not-started")
    });
    let said = label(cx, "session-not-started").unwrap();
    assert!(said.contains("made-up failure"), "{said}");
    assert_eq!(
        label(cx, "session-starting-message").as_deref(),
        Some("Ship the site"),
        "the message stays"
    );
}

#[gpui_kit::test]
fn a_machine_that_loses_its_last_project_lands_on_this_machine_s(cx: &mut TestAppContext) {
    let relay = Relay::default();
    let (machines, shell, cx) = on_two_machines(&relay, cx);
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("site".into()), window, cx)
    });
    until(&shell, cx, "the server's page of site", |cx| {
        shown(&shell, cx).as_deref() == Some("server") && present(cx, "project-new-session")
    });
    frames(&shell, cx, 20);

    machines
        .2
        .user
        .call("project.remove", json!({"name": "site"}))
        .unwrap();
    until(&shell, cx, "this machine's first project", |cx| {
        shown(&shell, cx).is_none()
            && shell.read_with(cx, |s, _| {
                s.selected() == Some(&Selection::Project("app".into()))
            })
            && !present(cx, VEIL)
    });
}

/// What the page's own composer holds.
fn reply_text(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Option<String> {
    page.read_with(cx, |page, cx| {
        page.reply()
            .map(|reply| reply.read(cx).field().read(cx).value().to_string())
    })
}

#[gpui_kit::test]
fn a_start_asked_again_from_the_project_page_opens_a_new_page_at_once(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let relay = Relay::default();
    relay.refuse("agent.start", Some("made-up failure"));
    let (shell, cx) = window(&user, relay.connect(&user), cx);
    open_project(&shell, "atlas", cx);
    type_task("Try the broken start", cx);
    cx.update(|window, cx| window.click("send", cx));
    until(&shell, cx, "the page says it did not start", |cx| {
        present(cx, "session-not-started")
    });
    let refused = session_page(&shell, cx).unwrap();
    eventually("the daemon has the first one", || roots(&user).len() == 1);
    let before = roots(&user).remove(0);

    // Back on the project's page, the message edited and sent again: a page of its own, at once.
    relay.refuse("agent.start", None);
    relay.hold("agent.start");
    back(&shell, cx);
    until(&shell, cx, "the project's page", |cx| {
        shell.read_with(cx, |s, _| {
            s.selected() == Some(&Selection::Project("atlas".into()))
        })
    });
    frames(&shell, cx, 30);
    type_task(" now", cx);
    let composer = shell.read_with(cx, |s, _| s.composer_of("atlas").cloned().unwrap());
    let message = composer.read_with(cx, |c, cx| c.field().read(cx).value().trim().to_owned());
    cx.update(|window, cx| window.click("send", cx));
    frames(&shell, cx, 2);
    let page = session_page(&shell, cx).expect("the new session's page is shown at once");
    assert_ne!(page, refused, "a new page, not the refused one");
    says_it_starts(cx, &message);

    // The refused start's answer only was refused: the daemon has that session too.
    eventually("the daemon started it", || roots(&user).len() == 2);
    let agent = roots(&user)
        .into_iter()
        .find(|id| id.as_str() != before)
        .unwrap();
    relay.release("agent.start");
    until(&shell, cx, "the started session is the new page's", |cx| {
        page_id(&shell, cx).as_deref() == Some(agent.as_str())
    });
    assert_eq!(session_page(&shell, cx).unwrap(), page);
}

#[gpui_kit::test]
fn two_sessions_starting_at_once_each_become_their_page(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "borealis");
    let relay = Relay::default();
    relay.hold("agent.start");
    let (shell, cx) = window(&user, relay.connect(&user), cx);

    // A start in atlas, the user writing on its page, then a start in borealis.
    open_project(&shell, "atlas", cx);
    type_task("Fix the login", cx);
    cx.update(|window, cx| window.click("send", cx));
    until(
        &shell,
        cx,
        "atlas's page of the session being started",
        |cx| session_page(&shell, cx).is_some(),
    );
    frames(&shell, cx, 20);
    let first = session_page(&shell, cx).unwrap();
    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("And the logout");
    frames(&shell, cx, 2);
    eventually("the daemon started atlas's", || roots(&user).len() == 1);
    let atlas = roots(&user).remove(0);

    open_project(&shell, "borealis", cx);
    type_task("Draw the map", cx);
    cx.update(|window, cx| window.click("send", cx));
    until(
        &shell,
        cx,
        "borealis's page of the session being started",
        |cx| session_page(&shell, cx).is_some_and(|page| page != first),
    );
    let second = session_page(&shell, cx).unwrap();
    frames(&shell, cx, 20);
    eventually("the daemon started borealis's", || roots(&user).len() == 2);
    let borealis = roots(&user).into_iter().find(|id| *id != atlas).unwrap();

    relay.release("agent.start");
    until(&shell, cx, "borealis's session is its page's", |cx| {
        page_id(&shell, cx).as_deref() == Some(borealis.as_str())
    });
    assert_eq!(session_page(&shell, cx).unwrap(), second);
    until(&shell, cx, "atlas's session is its page's", |cx| {
        first.read_with(cx, |page, _| page.id() == atlas)
    });
    assert_eq!(
        reply_text(&first, cx).as_deref(),
        Some("And the logout"),
        "what was typed on atlas's page follows its session"
    );

    // Back goes through borealis's page to atlas's session, never an empty page.
    back(&shell, cx);
    until(&shell, cx, "borealis's page", |cx| {
        shell.read_with(cx, |s, _| {
            s.selected() == Some(&Selection::Project("borealis".into()))
        })
    });
    back(&shell, cx);
    until(&shell, cx, "atlas's session's page", |cx| {
        page_id(&shell, cx).as_deref() == Some(atlas.as_str())
    });
    assert_eq!(session_page(&shell, cx).unwrap(), first);
}

#[gpui_kit::test]
fn back_from_a_started_session_goes_to_its_project_once(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let relay = Relay::default();
    relay.hold("agent.start");
    let (shell, cx) = window(&user, relay.connect(&user), cx);
    open_project(&shell, "atlas", cx);
    type_task("Fix the login", cx);
    cx.update(|window, cx| window.click("send", cx));
    until(&shell, cx, "the page of the session being started", |cx| {
        session_page(&shell, cx).is_some()
    });
    eventually("the daemon started it", || roots(&user).len() == 1);
    let agent = roots(&user).remove(0);
    relay.release("agent.start");
    until(&shell, cx, "the started session is the page's", |cx| {
        page_id(&shell, cx).as_deref() == Some(agent.as_str())
    });
    frames(&shell, cx, 20);

    back(&shell, cx);
    until(&shell, cx, "the project's page", |cx| {
        shell.read_with(cx, |s, _| {
            s.selected() == Some(&Selection::Project("atlas".into()))
        })
    });
}

#[gpui_kit::test]
fn the_focus_follows_the_session_from_its_page_while_it_starts(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let relay = Relay::default();
    relay.hold("agent.start");
    let (shell, cx) = window(&user, relay.connect(&user), cx);
    open_project(&shell, "atlas", cx);
    type_task("Fix the login", cx);
    cx.update(|window, cx| window.click("send", cx));
    until(&shell, cx, "the page of the session being started", |cx| {
        session_page(&shell, cx).is_some()
    });
    frames(&shell, cx, 20);
    // The user put the caret in the page's field and typed nothing.
    cx.update(|window, cx| window.click("reply-field", cx));
    frames(&shell, cx, 2);
    let standing = session_page(&shell, cx).unwrap();
    assert!(
        reply_focused(&standing, cx),
        "the caret is in the page's field"
    );
    eventually("the daemon started it", || roots(&user).len() == 1);
    let agent = roots(&user).remove(0);
    relay.release("agent.start");
    until(&shell, cx, "the started session is the page's", |cx| {
        page_id(&shell, cx).as_deref() == Some(agent.as_str())
    });
    frames(&shell, cx, 10);
    let page = session_page(&shell, cx).unwrap();
    assert!(
        reply_focused(&page, cx),
        "the session's own field has the caret"
    );
}

fn reply_focused(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> bool {
    page.update_in(cx, |page, window, cx| {
        page.reply().is_some_and(|reply| {
            reply
                .read(cx)
                .field()
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        })
    })
}

#[gpui_kit::test]
fn the_rail_stays_as_it_was_when_the_session_starts(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let relay = Relay::default();
    relay.hold("agent.start");
    let (shell, cx) = window(&user, relay.connect(&user), cx);
    open_project(&shell, "atlas", cx);
    type_task("Fix the login", cx);
    cx.update(|window, cx| window.click("send", cx));
    until(&shell, cx, "the page of the session being started", |cx| {
        session_page(&shell, cx).is_some()
    });
    let page = session_page(&shell, cx).unwrap();
    // The user opened the rail's drawer while the session started.
    let drawer = page.read_with(cx, |page, _| page.drawer().clone());
    drawer.update(cx, |drawer, cx| drawer.open(cx));
    frames(&shell, cx, 30);
    eventually("the daemon started it", || roots(&user).len() == 1);
    let agent = roots(&user).remove(0);
    relay.release("agent.start");
    until(&shell, cx, "the started session is the page's", |cx| {
        page_id(&shell, cx).as_deref() == Some(agent.as_str())
    });
    assert_eq!(
        page.read_with(cx, |page, _| page.drawer().clone()),
        drawer,
        "the same drawer: nothing is drawn anew"
    );
    assert!(drawer.read_with(cx, |d, _| d.is_open()), "it stays open");
}

#[gpui_kit::test]
fn two_starts_in_one_project_answered_out_of_order_each_land_on_their_page(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    let relay = Relay::default();
    relay.hold("agent.start:Fix the login");
    relay.refuse("agent.start:Fix the login now", Some("made-up failure"));
    let (shell, cx) = window(&user, relay.connect(&user), cx);

    // A first start in atlas, still asked; back on the project, a second one, refused at once.
    open_project(&shell, "atlas", cx);
    type_task("Fix the login", cx);
    cx.update(|window, cx| window.click("send", cx));
    until(&shell, cx, "the first start's page", |cx| {
        session_page(&shell, cx).is_some()
    });
    frames(&shell, cx, 20);
    let first = session_page(&shell, cx).unwrap();
    eventually("the daemon started the first", || roots(&user).len() == 1);
    let atlas = roots(&user).remove(0);

    back(&shell, cx);
    until(&shell, cx, "the project's page", |cx| {
        shell.read_with(cx, |s, _| {
            s.selected() == Some(&Selection::Project("atlas".into()))
        })
    });
    frames(&shell, cx, 30);
    // The project's composer waits for its own start: the second is asked as another asker would.
    shell.update_in(cx, |s, window, cx| {
        let id = s.stand_in("atlas", None, cx).expect("a page of its own");
        s.perform(Command::Start {
            project: "atlas".into(),
            target: Target::Main,
            pick: Pick::default(),
            account: None,
            message: "Fix the login now".into(),
            images: Vec::new(),
            texts: Vec::new(),
            files: Vec::new(),
            mode: None,
            stand_in: Some(id.clone()),
        });
        let starting = Starting {
            project: "atlas".into(),
            place: None,
            message: "Fix the login now".into(),
            pictures: Vec::new(),
            machine: None,
            id,
        };
        s.starting(starting, window, cx);
    });
    until(&shell, cx, "the second start's page", |cx| {
        session_page(&shell, cx).is_some_and(|page| page != first)
    });
    let second = session_page(&shell, cx).unwrap();
    until(&shell, cx, "the second page says it did not start", |cx| {
        present(cx, "session-not-started")
    });
    assert!(
        first.read_with(cx, |page, cx| page.start(cx)
            == Some(flottille_window::loading::Start::Asked)),
        "the refusal of the second is not the first's"
    );

    // The first's answer lands on its own page, never on the refused one.
    relay.release("agent.start:Fix the login");
    until(&shell, cx, "the first session is its page's", |cx| {
        first.read_with(cx, |page, _| page.id() == atlas)
    });
    until(&shell, cx, "the first page shows its own message", |cx| {
        messages(&first, cx) == ["Fix the login"]
    });
    assert!(
        second.read_with(cx, |page, cx| matches!(
            page.start(cx),
            Some(flottille_window::loading::Start::Refused(_))
        )),
        "the second still says it did not start"
    );
    assert_ne!(second.read_with(cx, |page, _| page.id().to_owned()), atlas);
}

#[gpui_kit::test]
fn a_refused_start_sent_anew_from_its_project_is_left_for_good(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let relay = Relay::default();
    relay.refuse("agent.start", Some("made-up failure"));
    let (shell, cx) = window(&user, relay.connect(&user), cx);
    open_project(&shell, "atlas", cx);
    type_task("Try the broken start", cx);
    cx.update(|window, cx| window.click("send", cx));
    until(&shell, cx, "the page says it did not start", |cx| {
        present(cx, "session-not-started")
    });
    let refused = session_page(&shell, cx).unwrap();

    relay.refuse("agent.start", None);
    relay.hold("agent.start");
    back(&shell, cx);
    until(&shell, cx, "the project's page", |cx| {
        shell.read_with(cx, |s, _| {
            s.selected() == Some(&Selection::Project("atlas".into()))
        })
    });
    frames(&shell, cx, 30);
    ask_a_session(cx);
    cx.update(|window, cx| window.click("send", cx));
    frames(&shell, cx, 2);
    let page = session_page(&shell, cx).expect("the new start's page");
    assert_eq!(
        shell.read_with(cx, |s, _| s.standing().to_vec()),
        vec![page],
        "the refused page is not kept once its message was sent anew"
    );
    assert!(shell.read_with(cx, |s, _| !s.standing().contains(&refused)));
    relay.release("agent.start");
}

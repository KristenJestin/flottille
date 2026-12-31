//! Who has a frame of the window drawn while it is in front (#2479): a page where nothing moves but
//! the faces is drawn at their pace, whatever turns beside them; what an agent writes is shown on
//! the window's ticks, never in a frame for each piece; a hover and a fold keep the screen's own
//! rate; a project's page being read is drawn at the pace of its skeletons, then rests. On GPUI's
//! test platform, in front of a real daemon whose agents are the fake ACP agent. No window opens
//! on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_core::protocol::Event;
use flottille_window::Shell;
use flottille_window::session::SessionPage;
use flottille_window::session_link::SessionUpdate;
use flottille_window::shell::Selection;
use flottille_window::state::{AgentState, icon_id};
use flottille_window::tree::{PROJECTS_HEADING, heading_fold_id, project_id, session_id};
use gpui_design_system::motion::{HOVER, PANEL};
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

/// One refresh of a screen at 165 Hz.
const REFRESH: Duration = Duration::from_nanos(6_060_606);
const TEN_SECONDS: Duration = Duration::from_secs(10);

/// A user with the project `app`, a repository on GitHub's `acme/app` whose `gh` is a fake.
fn user() -> User {
    let user = User::with_fake_agent().with_fake_gh();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user.fake_script(json!({"turns": [
        {"when": "work", "do": [{"say": "Reading."}, {"hold": "release"}]}
    ]}));
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

/// A bot with a face, at rest.
fn bot(user: &User) {
    let look = json!({"face": {"head": "dome", "colour": "teal", "mouth": true}});
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": look, "default": true}),
    )
    .unwrap();
}

/// A session whose turn goes on until the end of the test: its id.
fn at_work(user: &User) -> String {
    let started = user.call("agent.start", json!({"project": "app", "message": "work"}));
    started.unwrap()["agent"]["id"].as_str().unwrap().to_owned()
}

/// The window, in front.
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
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (shell, cx)
}

/// One refresh of the screen `by` after the last: what the link sent, and the frame it shows, if
/// one was asked. Whether one was.
fn refresh(shell: &Entity<Shell>, by: Duration, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.reset_layout_stats());
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(by);
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    cx.update(|window, _| window.layout_stats().frames) > 0
}

/// How many refreshes of a screen at 165 Hz showed a new frame over `span`.
fn frames_over(span: Duration, shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    let refreshes = (span.as_nanos() / REFRESH.as_nanos()) as usize;
    (0..refreshes)
        .filter(|_| refresh(shell, REFRESH, cx))
        .count()
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        refresh(shell, Duration::from_millis(16), cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn has(id: impl Into<gpui_kit::ElementId>, cx: &mut VisualTestContext) -> bool {
    let id = id.into();
    cx.update(|window, _| !window.find_all(id).is_empty())
}

/// Lets what the opening asked of the daemon come and every entrance end: two seconds of real time
/// and of the window's clock.
fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(2) {
        refresh(shell, Duration::from_millis(16), cx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The project's page in front, a bot at rest and a session at work in the sidebar.
fn page_with_a_session_at_work<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    bot(user);
    let id = at_work(user);
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the session at work", |cx| {
        has(session_id(&id), cx) && has(icon_id(AgentState::Running), cx)
    });
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Project("app".into()), window, cx)
    });
    settle(&shell, cx);
    (shell, cx)
}

#[gpui_kit::test]
fn a_page_in_front_at_rest_is_drawn_at_the_pace_of_the_faces(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = page_with_a_session_at_work(&user, cx);

    let in_front = frames_over(TEN_SECONDS, &shell, cx);
    assert!(has(icon_id(AgentState::Running), cx), "it still works");
    cx.deactivate_window();
    let behind = frames_over(TEN_SECONDS, &shell, cx);

    println!("{in_front} frames in ten seconds in front, {behind} behind");
    // Fifteen a second for the acts of a face at rest, a few more for its blinks.
    assert!(in_front <= 160, "{in_front} frames in ten seconds");
    assert!(behind <= 160, "{behind} frames in ten seconds, behind");
}

fn piece(seq: u64, text: &str) -> SessionUpdate {
    SessionUpdate::Live(Event {
        seq,
        at: 1_000 + seq,
        name: "agent.message".into(),
        data: json!({"text": text}),
    })
}

fn page_of(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |shell, cx| {
            shell.main().read(cx).session_page().cloned()
        })
        .expect("the session's page")
}

#[gpui_kit::test]
fn an_agent_at_work_does_not_ask_for_a_frame_at_each_event(cx: &mut TestAppContext) {
    let user = user();
    let id = at_work(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| has(session_id(&id), cx));
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "its page", |cx| {
        shell.read_with(cx, |shell, cx| {
            shell.main().read(cx).session_page().is_some()
        })
    });
    // The pointer leaves its row: a hover that fades is not what is counted here.
    cx.simulate_mouse_move(
        gpui_kit::point(px(1279.), px(799.)),
        None,
        Default::default(),
    );
    settle(&shell, cx);
    let page = page_of(&shell, cx);

    // A piece at each refresh of the screen, for ten seconds.
    let pieces = (TEN_SECONDS.as_nanos() / REFRESH.as_nanos()) as u64;
    let writes = |first: u64, cx: &mut VisualTestContext| {
        let mut drawn = 0;
        for n in 0..pieces {
            cx.update(|window, _| window.reset_layout_stats());
            page.update(cx, |page, cx| {
                let token = page.token().unwrap();
                page.apply(token, piece(first + n, "word "), cx)
            });
            cx.executor().advance_clock(REFRESH);
            cx.run_until_parked();
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
            drawn += u64::from(cx.update(|window, _| window.layout_stats().frames) > 0);
        }
        drawn
    };
    // Its first piece brings its row in, at the screen's own rate.
    page.update(cx, |page, cx| {
        let token = page.token().unwrap();
        page.apply(token, piece(900_000, "word "), cx)
    });
    frames_over(Duration::from_secs(1), &shell, cx);

    let in_front = writes(1_000_000, cx);
    cx.deactivate_window();
    let behind = writes(2_000_000, cx);

    println!("{pieces} pieces: {in_front} frames in front, {behind} behind");
    assert!((250..=305).contains(&in_front), "{in_front} frames");
    assert!((125..=155).contains(&behind), "{behind} frames, behind");
    // Everything written is there, a tick later.
    refresh(&shell, Duration::from_millis(100), cx);
    let words = page.read_with(cx, |page, cx| {
        let conversation = page.conversation().read(cx);
        let text = conversation.blocks().iter().rev().find_map(|b| match b {
            flottille_window::conversation::Block::Text { text } => Some(text.clone()),
            _ => None,
        });
        text.unwrap_or_default().matches("word ").count() as u64
    });
    assert_eq!(words, 1 + 2 * pieces);
}

#[gpui_kit::test]
fn a_hover_and_a_fold_keep_their_frames(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = page_with_a_session_at_work(&user, cx);
    let refreshes = |span: Duration| (span.as_nanos() / REFRESH.as_nanos()) as usize;

    cx.update(|window, cx| window.hover(project_id("app"), cx));
    let hover = frames_over(HOVER, &shell, cx);
    cx.update(|window, cx| window.click(heading_fold_id(PROJECTS_HEADING), cx));
    let fold = frames_over(PANEL, &shell, cx);

    println!("a hover in {hover} frames, a fold in {fold}");
    assert!(hover + 2 >= refreshes(HOVER), "a hover in {hover} frames");
    assert!(fold + 2 >= refreshes(PANEL), "a fold in {fold} frames");
}

#[gpui_kit::test]
fn a_project_s_page_settles_once_it_is_read(cx: &mut TestAppContext) {
    let user = user();
    let folder = user.path("work/app");
    let forge = "git@github.com:acme/app.git";
    user.git(&folder, &["remote", "add", "origin", forge]);
    let settings = json!({"name": "app", "repositories": [
        {"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}
    ]});
    user.call("project.set_settings", settings).unwrap();
    for name in ["login", "search", "billing"] {
        let made = json!({"project": "app", "name": name, "offline": true});
        let made = user.call("workspace.create", made).unwrap();
        assert_eq!(made["state"], "ready", "{made}");
    }
    // As long as the window is watched while it waits.
    user.gh_script(json!({"pulls": {}, "read_delay_ms": 5000}));
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project", |cx| has(project_id("app"), cx));
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Project("app".into()), window, cx)
    });
    let waits = |cx: &mut VisualTestContext| {
        ["login", "search", "billing"]
            .iter()
            .any(|name| has(format!("place-pull-skeleton-{name}"), cx))
    };
    until(&shell, cx, "its skeletons", waits);
    // Past the page's entrance.
    frames_over(Duration::from_secs(1), &shell, cx);
    let three = Duration::from_secs(3);
    let reading = frames_over(three, &shell, cx);
    assert!(waits(cx), "the forge has not answered yet");
    until(&shell, cx, "the forge's answers", |cx| !waits(cx));
    settle(&shell, cx);
    let read = frames_over(TEN_SECONDS, &shell, cx);

    println!("{reading} frames in three seconds while it is read, {read} in ten once it is");
    assert!(reading <= 40, "{reading} frames in three seconds");
    assert_eq!(read, 0, "it rests once it is read");
}

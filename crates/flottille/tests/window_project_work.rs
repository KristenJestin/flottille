//! A project's page as its work (#2711): what waits for the user, what is under way, what is to do and
//! what was done lately, each piece on one line; who works here and what comes at the side; a piece
//! opens in the panel over the page, and what is asked for it is answered there; a ticket is handed to
//! a bot or to a new session. On GPUI's test platform in front of a real daemon whose agents are the
//! fake ACP agent and whose forge is the fake `gh`, with throwaway users. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::project::piece::{self, PiecePanel};
use flottille_window::project::work::{
    self, NOTHING, ProjectAsPage, SIDE, TO_DO, coming_id, group_id, hand_id, piece_id, piece_part,
    worker_id,
};
use flottille_window::shell::Selection;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Bounds, ElementId, Entity, Modifiers, MouseButton, NavigationDirection, Pixels, TestAppContext,
    VisualTestContext, point, px, size,
};
use serde_json::{Value, json};

/// The panel a piece is in.
const PANEL: &str = "piece-panel";

/// The project `app` of the repository `api`, on GitHub, its issues the tracker.
fn user() -> User {
    let user = User::with_fake_agent()
        .with_fake_gh()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({"turns": [
        {"when": "Hello there.", "do": [{"say": "Hello."}]},
        {"when": "Fix the login.", "do": [{"say": "On it."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let dir = user.path("work/app/api");
    user.git_init(&dir);
    std::fs::write(dir.join("README.md"), "app\n").unwrap();
    user.git(&dir, &["add", "."]);
    user.git(&dir, &["commit", "--quiet", "-m", "start"]);
    let page = "git@github.com:acme/api.git";
    user.git(&dir, &["remote", "add", "origin", page]);
    user.call(
        "project.add",
        json!({"folder": user.path("work/app"), "name": "app"}),
    )
    .unwrap();
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [{"path": "api",
                "forge": {"kind": "github", "repository": "acme/api"}}],
            "tracker": {"kind": "github", "repository": "api"}}),
    )
    .unwrap();
    user
}

fn issue(number: u64, title: &str) -> Value {
    json!({"number": number, "title": title, "state": "OPEN",
        "body": "People lose the page they asked for.\n\n## Steps\n1. Sign in",
        "url": format!("https://github.com/acme/api/issues/{number}"),
        "createdAt": "2026-10-01T10:00:00Z", "updatedAt": "2026-10-01T10:00:00Z", "comments": []})
}

/// The pull request `number` that closes the issue `closes`, one of its two checks under way.
fn pull(number: u64, closes: u64) -> Value {
    let check = |name: &str, status: &str, conclusion: &str| {
        json!({"__typename": "CheckRun", "name": name, "status": status,
            "conclusion": conclusion,
            "detailsUrl": format!("https://github.com/acme/api/actions/runs/9/job/{name}")})
    };
    json!({"number": number, "title": format!("Change {number}"), "state": "OPEN",
        "isDraft": false, "headRefName": format!("change-{number}"), "headRefOid": "aaaaaaa1",
        "baseRefName": "main", "url": format!("https://github.com/acme/api/pull/{number}"),
        "body": format!("Closes #{closes}"),
        "statusCheckRollup": [check("build", "COMPLETED", "SUCCESS"), check("test", "IN_PROGRESS", "")],
        "comments": [], "reviews": [], "updatedAt": "2026-10-01T10:00:00Z"})
}

/// The forge has `issues` and `pulls`: a round reads them.
fn forge_has(user: &User, issues: &[Value], pulls: &[Value]) {
    let by = |field: &str, all: &[Value]| -> Value {
        let named = all.iter().map(|one| {
            let name = one[field].as_str().map(str::to_owned);
            (name.unwrap_or(one[field].to_string()), one.clone())
        });
        Value::Object(named.collect())
    };
    user.gh_script(json!({
        "issues": {"acme/api": by("number", issues)},
        "pulls": {"acme/api": by("headRefName", pulls)},
    }));
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn at_rest(user: &User, id: &str) -> bool {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
}

/// The bot Ada, in Full, once it answered its first message: its id and its MCP session.
fn ada(user: &User) -> (String, Mcp) {
    let look = json!({"face": {"head": "dome", "colour": "teal"}});
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": look, "mode": "full", "scope": ["app"]}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "Hello there."}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || at_rest(user, &id));
    (id, Mcp::initialize(&url, &authorization))
}

fn called(mcp: &Mcp, tool: &str, arguments: Value) -> String {
    let answer = mcp.call(tool, arguments);
    assert!(!answer.error, "{}", answer.text);
    answer.text
}

/// The bot's task for the issue `#5`, in `state`: its number.
fn task(mcp: &Mcp, state: &str) -> u64 {
    let added = called(
        mcp,
        "bot_task",
        json!({"action": "add", "title": "Sign in again", "state": state,
            "ticket": "https://github.com/acme/api/issues/5"}),
    );
    let number = added["Task ".len()..].split_whitespace().next();
    number.unwrap().parse().unwrap()
}

/// The numbers of the questions of `agent` that wait for the user.
fn questions(user: &User, agent: &str) -> Vec<u64> {
    let tree = user.call("agent.tree", json!({"agent": agent})).unwrap();
    let asked = tree["agents"][0]["questions"].as_array();
    let asked = asked.into_iter().flatten();
    asked.filter_map(|one| one["seq"].as_u64()).collect()
}

fn window<'a>(
    user: &User,
    (width, height): (f32, f32),
    as_page: bool,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| {
        flottille_window::init_with(env, cx);
        cx.set_global(ProjectAsPage(as_page));
    });
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(width), px(height)));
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

fn bounds(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Bounds<Pixels> {
    let id = id.into();
    cx.update(|window, _| window.find(id).bounds())
}

fn label(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

/// The page of `app`, its work read.
fn its_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    until(shell, cx, "the project is listed", |cx| {
        shell.read_with(cx, |shell, _| !shell.snapshot().projects.is_empty())
    });
    settle(shell, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Project("app".into()), window, cx)
    });
    until(shell, cx, "the work of the project", |cx| {
        present(cx, group_id("in_progress"))
    });
    settle(shell, cx);
}

/// The piece of the issue `#5`.
const PIECE: &str = "ticket #5";

/// The piece open, when one is.
fn open(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<PiecePanel>> {
    shell.read_with(cx, |shell, cx| shell.main().read(cx).piece().cloned())
}

fn opened(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    click(shell, cx, piece_id(PIECE));
    until(shell, cx, "the piece over the page", |cx| {
        present(cx, piece::CLOSE) && present(cx, piece::ABOUT)
    });
    settle(shell, cx);
}

/// The page alone, as it was under the panel.
fn alone(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    settle(shell, cx);
    assert!(open(shell, cx).is_none());
    assert!(!present(cx, PANEL), "the panel is gone");
    assert!(present(cx, work::PAGE));
}

// ── How to verify, of the issue ───────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn an_empty_project_says_that_nothing_runs(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, (1440., 900.), true, cx);
    its_page(&shell, cx);

    assert_eq!(label(cx, NOTHING).as_deref(), Some("Nothing runs here."));
    assert_eq!(label(cx, "project-no-bot").as_deref(), Some("No bot yet."));
    for group in ["waiting_for_you", "to_do", "done"] {
        assert!(!present(cx, group_id(group)), "{group} is not there");
    }
    // What starts something in it, and its settings.
    assert!(present(cx, "project-new-session"));
    assert!(present(cx, "project-settings"));
}

#[gpui_kit::test]
fn a_project_of_a_hundred_pieces_shows_the_first_to_do_and_says_how_many(cx: &mut TestAppContext) {
    let user = user();
    let issues: Vec<Value> = (1..=100)
        .map(|n| issue(n, &format!("Ticket {n}")))
        .collect();
    let pulls: Vec<Value> = (1..=40).map(|n| pull(200 + n, n)).collect();
    forge_has(&user, &issues, &pulls);
    let (shell, cx) = window(&user, (1440., 900.), true, cx);
    its_page(&shell, cx);

    assert_eq!(label(cx, "work-in_progress-count").as_deref(), Some("40"));
    assert_eq!(label(cx, "work-to_do-count").as_deref(), Some("60"));
    // The newest first; the rest is found elsewhere.
    let drawn = (41..=100)
        .filter(|n| present(cx, piece_id(&format!("ticket #{n}"))))
        .count();
    assert!(drawn <= TO_DO, "{drawn} to do");
    // Under way, those out of sight are not built.
    let built = (1..=40)
        .filter(|n| present(cx, piece_id(&format!("ticket #{n}"))))
        .count();
    assert!((8..40).contains(&built), "{built} under way");
}

#[gpui_kit::test]
fn a_bot_s_question_is_answered_from_its_piece(cx: &mut TestAppContext) {
    let user = user();
    forge_has(&user, &[issue(5, "The login fails")], &[]);
    let (bot, mcp) = ada(&user);
    task(&mcp, "waiting_for_you");
    called(
        &mcp,
        "ask",
        json!({"questions": [{"question": "Keep the old sign-in?",
            "options": [{"label": "Keep it"}, {"label": "Remove it"}]}]}),
    );
    let asked = questions(&user, &bot);
    let [seq] = asked[..] else {
        panic!("one question: {asked:?}");
    };
    let (shell, cx) = window(&user, (1440., 900.), true, cx);
    its_page(&shell, cx);

    until(&shell, cx, "the piece that waits", |cx| {
        present(cx, piece_part(PIECE, "act"))
    });
    assert_eq!(
        label(cx, "work-waiting_for_you-count").as_deref(),
        Some("1")
    );
    // The question itself is on its line.
    assert_eq!(
        label(cx, piece_part(PIECE, "says")).as_deref(),
        Some("Keep the old sign-in?")
    );
    click(&shell, cx, piece_part(PIECE, "act"));
    let option = format!("ask-{seq}-question-0-option-1");
    until(&shell, cx, "the card of the question", |cx| {
        present(cx, option.clone())
    });
    settle(&shell, cx);
    let (card, panel) = (bounds(cx, piece::ASKS), bounds(cx, PANEL));
    assert!(
        card.left() >= panel.left() && card.right() <= panel.right() && card.size.height > px(80.),
        "{card:?} in {panel:?}"
    );

    click(&shell, cx, option);
    click(&shell, cx, format!("ask-{seq}-answer-send"));
    until(&shell, cx, "the answer given", |_| {
        questions(&user, &bot).is_empty()
    });
    // The card folds away, and nothing is asked on its line any more.
    until(&shell, cx, "nothing to answer", |cx| {
        !present(cx, format!("ask-{seq}-answer-send")) && !present(cx, piece_part(PIECE, "act"))
    });
    assert!(open(&shell, cx).is_some(), "the piece stays open");
}

#[gpui_kit::test]
fn the_page_with_tabs_is_the_user_s_until_everything_here_is_there(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, (1440., 900.), false, cx);
    until(&shell, cx, "the project is listed", |cx| {
        shell.read_with(cx, |shell, _| !shell.snapshot().projects.is_empty())
    });
    settle(&shell, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Project("app".into()), window, cx)
    });
    until(&shell, cx, "the page of today", |cx| {
        present(cx, "project-tabs")
    });
    assert!(!present(cx, work::PAGE));
}

// ── What else it does ─────────────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn a_piece_opens_over_its_page_and_is_left_by_each_way(cx: &mut TestAppContext) {
    let user = user();
    forge_has(&user, &[issue(5, "The login fails")], &[pull(12, 5)]);
    let (shell, cx) = window(&user, (1440., 900.), true, cx);
    its_page(&shell, cx);
    assert_eq!(
        label(cx, piece_part(PIECE, "says")).as_deref(),
        Some("Waits for the checks, 1 of 2")
    );

    opened(&shell, cx);
    // What its ticket is about: its first paragraph alone.
    assert_eq!(
        label(cx, piece::ABOUT).as_deref(),
        Some("People lose the page they asked for.")
    );
    assert_eq!(
        label(cx, "piece-panel-ticket-#5").as_deref(),
        Some("Ticket #5")
    );
    assert_eq!(
        label(cx, "piece-panel-pull-api-#12").as_deref(),
        Some("Pull request #12")
    );
    if !present(cx, piece::check_id("#12", "build")) {
        let began = Instant::now();
        until(&shell, cx, "DIAG its checks", |cx| {
            present(cx, piece::check_id("#12", "build"))
        });
        panic!("DIAG its checks came {:?} later", began.elapsed());
    }
    for check in ["build", "test"] {
        assert!(present(cx, piece::check_id("#12", check)), "{check}");
    }
    let (page, panel) = (bounds(cx, "piece-under"), bounds(cx, PANEL));
    assert_eq!(panel.size.width, px(720.));
    assert!(page.left() < panel.left(), "its page is in sight under it");

    click(&shell, cx, piece::CLOSE);
    alone(&shell, cx);
    opened(&shell, cx);
    cx.simulate_keystrokes("escape");
    alone(&shell, cx);
    opened(&shell, cx);
    let at = bounds(cx, PANEL).origin + point(px(200.), px(500.));
    let back = MouseButton::Navigate(NavigationDirection::Back);
    cx.simulate_mouse_down(at, back, Modifiers::default());
    cx.simulate_mouse_up(at, back, Modifiers::default());
    alone(&shell, cx);
    // Forward opens it again.
    let forward = MouseButton::Navigate(NavigationDirection::Forward);
    cx.simulate_mouse_down(at, forward, Modifiers::default());
    cx.simulate_mouse_up(at, forward, Modifiers::default());
    settle(&shell, cx);
    assert!(open(&shell, cx).is_some());
    // Another page has none of it.
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Services, window, cx)
    });
    settle(&shell, cx);
    assert!(!present(cx, PANEL));
}

#[gpui_kit::test]
fn a_session_of_a_piece_opens_over_its_bot_s_page(cx: &mut TestAppContext) {
    let user = user();
    forge_has(&user, &[issue(5, "The login fails")], &[]);
    let (bot, mcp) = ada(&user);
    let task = task(&mcp, "in_progress");
    called(
        &mcp,
        "agent_launch",
        json!({"kind": "led", "task": task, "project": "app", "title": "Login",
            "brief": "Fix the login."}),
    );
    let listed = user.call("agent.list", json!({})).unwrap();
    let agents = listed["agents"].as_array().unwrap();
    let session = agents.iter().find(|one| one["title"] == "Login").unwrap();
    let session = session["id"].as_str().unwrap().to_owned();
    eventually("its first turn", || at_rest(&user, &session));
    let (shell, cx) = window(&user, (1440., 900.), true, cx);
    its_page(&shell, cx);

    // Its bot has it, and is said at the side with what it has.
    assert!(present(cx, piece_part(PIECE, "lead")));
    until(&shell, cx, "what its bot has", |cx| {
        label(cx, format!("project-worker-{bot}-open")).as_deref() == Some("1 open")
    });
    opened(&shell, cx);
    assert_eq!(label(cx, "piece-panel-who").as_deref(), Some("By Ada"));
    assert!(present(cx, piece::TALK));
    click(&shell, cx, piece::session_id(&session));
    until(&shell, cx, "the session over its bot's page", |cx| {
        present(cx, "session-panel")
    });
    let under = shell.read_with(cx, |shell, cx| {
        let under = shell.main().read(cx).under_page().cloned();
        under.map(|page| page.read(cx).id().to_owned())
    });
    assert_eq!(under, Some(bot));
}

#[gpui_kit::test]
fn a_ticket_is_handed_to_a_bot_or_to_a_new_session(cx: &mut TestAppContext) {
    let user = user();
    forge_has(&user, &[issue(5, "The login fails")], &[]);
    let (bot, _mcp) = ada(&user);
    let (shell, cx) = window(&user, (1440., 900.), true, cx);
    its_page(&shell, cx);

    click(&shell, cx, piece_part(PIECE, "give"));
    assert!(present(cx, hand_id(&bot)), "the bot of the project");
    click(&shell, cx, hand_id("session"));
    until(&shell, cx, "the dialog of a new session", |cx| {
        shell.read_with(cx, |shell, cx| shell.new_session_form().read(cx).is_open())
    });
    let written = shell.read_with(cx, |shell, cx| {
        let composer = shell.new_session_form().read(cx).composer().cloned();
        let field = composer.unwrap().read(cx).field().clone();
        field.read(cx).value().to_string()
    });
    let asked = "Take the ticket #5 of app: The login fails\nhttps://github.com/acme/api/issues/5";
    assert_eq!(written, asked);
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);

    // From its panel, to the bot: it is told in its own talk.
    opened(&shell, cx);
    click(&shell, cx, "piece-panel-give");
    click(&shell, cx, hand_id(&bot));
    until(&shell, cx, "the bot is asked", |_| {
        let shown = user.call("agent.show", json!({"agent": bot})).unwrap();
        let events = shown["events"].as_array().unwrap();
        events
            .iter()
            .any(|event| event.to_string().contains("Take the ticket #5 of app"))
    });
}

#[gpui_kit::test]
fn who_works_here_and_what_comes_are_at_the_side(cx: &mut TestAppContext) {
    let user = user();
    let (bot, _mcp) = ada(&user);
    let routine = user
        .call(
            "routine.add",
            json!({"name": "Reviews", "project": "app", "prompt": "List the reviews.",
                "schedule": "every day 07:00"}),
        )
        .unwrap();
    let routine = routine["routine"]["id"].as_str().unwrap().to_owned();
    let (shell, cx) = window(&user, (1440., 900.), true, cx);
    its_page(&shell, cx);

    until(&shell, cx, "the next run", |cx| {
        present(cx, coming_id(&routine))
    });
    let (side, groups) = (bounds(cx, SIDE), bounds(cx, group_id("in_progress")));
    assert!(side.left() > groups.right(), "{side:?} beside {groups:?}");
    // A narrow page has one column.
    cx.simulate_resize(size(px(1000.), px(900.)));
    settle(&shell, cx);
    let (side, groups) = (bounds(cx, SIDE), bounds(cx, group_id("in_progress")));
    assert!(side.top() > groups.bottom(), "{side:?} under {groups:?}");

    // The routine has its page; the tabs lead back to the work.
    click(&shell, cx, coming_id(&routine));
    until(&shell, cx, "the routines", |cx| present(cx, "project-tabs"));
    click(&shell, cx, "project-tabs-work");
    assert!(present(cx, work::PAGE));
    click(&shell, cx, worker_id(&bot));
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
}

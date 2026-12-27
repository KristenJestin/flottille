//! A usage limit in the window (`docs/design.md` §5.9), on GPUI's test platform in front of a real
//! daemon whose agent is the fake ACP agent answering with Claude's words: the bar over the
//! composer with its whole date and the user's choice, a session's and a bot's; the row, short; one
//! line for the account once several wait; the moment kept in the conversation; the line of a limit
//! near, closed once; and the setting of Settings, Agents. Each unfolds and folds away, and the
//! page rests. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::session::SessionPage;
use flottille_window::settings::SettingsPage;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// The step in which the provider reports a spent limit, as the bridge does at the end of a turn.
fn limit(message: &str) -> Value {
    json!({"update": {"sessionUpdate": "session_info_update", "_meta": {"jetbrains": {"air":
        {"sessionFailure": {"severity": "error", "category": "limit", "message": message}}}}}})
}

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [
            limit("You've hit your weekly limit · resets 1pm (Europe/Paris)")]},
        {"when": "unreadable", "do": [limit("You've hit your limit · resets whenever")]},
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// The reset as the window says it: `at 13:00`, `tomorrow 13:00`.
fn when(reset: u64) -> String {
    flottille_core::provider::reset_said(reset, flottille_window::shell::now_ms()).unwrap()
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A project `app` and a root agent whose first turn spent its quota: its id and its reset.
fn spent(user: &User) -> (String, u64) {
    let id = start(user, "hello");
    let reset = quota(user, &id)["reset_at"].as_u64().unwrap();
    (id, reset)
}

/// The same, whose first message is `message`: the id, once the wait is stored.
fn start(user: &User, message: &str) -> String {
    let id = start_only(user, message);
    eventually("the wait", || quota(user, &id).is_object());
    id
}

fn start_only(user: &User, message: &str) -> String {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": message}))
        .unwrap();
    answer["agent"]["id"].as_str().unwrap().to_owned()
}

fn quota(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["quota"].clone()
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(3000.)));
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

fn one_frame(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..60 {
        one_frame(cx);
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn visible(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some_and(|f| f.visible()))
}

fn session_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .expect("a session's page is open")
}

fn open_session(
    shell: &Entity<Shell>,
    id: &str,
    cx: &mut VisualTestContext,
) -> Entity<SessionPage> {
    until(shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(id)).is_some())
    });
    // Settings is a modal over the sidebar: closed first, as the user would.
    if shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some()) {
        shell.update_in(cx, |s, window, cx| s.close_modal(window, cx));
        // Its scrim takes the clicks until it has faded out.
        for _ in 0..30 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(16));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
    }
    cx.update(|window, cx| window.click(session_id(id), cx));
    until(shell, cx, "the session's page shows", |cx| {
        session_page(shell, cx).read_with(cx, |page, cx| {
            !page.conversation().read(cx).rows().is_empty() && !page.tree().is_empty()
        })
    });
    session_page(shell, cx)
}

fn mark_said(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |s, _| {
        s.snapshot().session(id).unwrap().mark_said.clone()
    })
}

/// What the bar over the composer says; `None` while there is none.
fn bar(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Option<String> {
    page.read_with(cx, |page, cx| {
        let limit = page.reply()?.read(cx).limit().read(cx);
        limit.said(cx)
    })
}

/// The choice the bar offers for the reset, as shown.
fn offer(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Option<bool> {
    page.read_with(cx, |page, cx| {
        page.reply()?.read(cx).limit().read(cx).choice()
    })
}

#[gpui_kit::test]
fn a_usage_limit_is_said_by_a_bar_with_its_whole_date(cx: &mut TestAppContext) {
    let user = user();
    let (id, reset) = spent(&user);
    let (shell, cx) = window(&user, cx);
    let page = open_session(&shell, &id, cx);
    let words = format!("Usage limit reached · Weekly · resumes {}", when(reset));

    until(&shell, cx, "the bar says it", |cx| {
        bar(&page, cx).as_ref() == Some(&words)
    });
    one_frame(cx);
    settle(cx);
    assert_eq!(label(cx, "limit-said").as_deref(), Some(words.as_str()));
    // It stands on the composer, narrower than it, its buttons at its end.
    let (bar, composer, button, more) = cx.update(|window, _| {
        (
            window.find("limit-bar").bounds(),
            window.find("reply").bounds(),
            window.find("limit-dont-resume").bounds(),
            window.find("limit-more").bounds(),
        )
    });
    assert!((bar.bottom() - composer.top()).abs() <= px(1.), "joined");
    assert!(bar.left() > composer.left() && bar.right() < composer.right());
    assert!(button.right() <= more.left() && more.right() <= bar.right());
    assert!(!present(cx, "reply-quota"), "one place: no chip");
    // The sidebar and the rail say it too, the state waiting, not idle.
    assert_eq!(mark_said(&shell, &id, cx), words);
    assert_eq!(
        shell.read_with(cx, |s, _| s.snapshot().session(&id).unwrap().mark),
        Some(flottille_window::state::AgentState::Waiting),
    );
    assert_eq!(
        label(cx, &format!("rail-waiting-{id}")),
        Some(format!("resumes {}", when(reset)))
    );
    // The conversation keeps the moment, once, and none of the provider's words.
    let kept = |cx: &mut VisualTestContext, what: &str| {
        page.read_with(cx, |page, cx| {
            let conversation = page.conversation().read(cx);
            let blocks = conversation.blocks().iter();
            blocks.filter(|b| format!("{b:?}").contains(what)).count()
        })
    };
    assert_eq!(kept(cx, "Limit {"), 1);
    assert_eq!(kept(cx, "hit your weekly limit"), 0);
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn a_limit_lifted_says_so_and_the_bar_folds_away(cx: &mut TestAppContext) {
    let user = user();
    let (id, _) = spent(&user);
    let (shell, cx) = window(&user, cx);
    let page = open_session(&shell, &id, cx);
    until(&shell, cx, "the bar shows", |cx| bar(&page, cx).is_some());
    settle(cx);

    // The user's message is tried at once, and answered.
    user.call("agent.send", json!({"agent": id, "message": "go on"}))
        .unwrap();
    until(&shell, cx, "the bar says it is lifted", |cx| {
        bar(&page, cx).as_deref() == Some("Limit lifted early")
    });
    cx.executor().advance_clock(Duration::from_secs(2));
    until(&shell, cx, "nothing is left to say", |cx| {
        bar(&page, cx).is_none()
    });
    // It folds away with its words, then is gone.
    until(&shell, cx, "the bar folds away", |cx| {
        one_frame(cx);
        !present(cx, "limit-bar") && !present(cx, &format!("rail-waiting-{id}"))
    });
}

#[gpui_kit::test]
fn a_session_alone_says_on_its_row_when_it_goes_on(cx: &mut TestAppContext) {
    let user = user();
    let (id, reset) = spent(&user);
    let (shell, cx) = window(&user, cx);
    let _page = open_session(&shell, &id, cx);
    // Its limit is an hour away at least: today or tomorrow, said the same short.
    let words = format!("resumes {}", when(reset));

    until(&shell, cx, "the row says it", |cx| {
        label(cx, &format!("session-waits-{id}")).as_deref() == Some(words.as_str())
    });
    assert!(shell.read_with(cx, |s, _| s.snapshot().limits.is_empty()));
}

#[gpui_kit::test]
fn several_limited_on_one_account_have_one_line(cx: &mut TestAppContext) {
    let user = user();
    let (id, reset) = spent(&user);
    let other = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the second wait", || quota(&user, &other).is_object());
    let (shell, cx) = window(&user, cx);

    until(&shell, cx, "the account's line", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().limits.len() == 1)
    });
    settle(cx);
    let line = shell.read_with(cx, |s, _| s.snapshot().limits[0].clone());
    assert_eq!(line.title, "Claude · weekly limit");
    assert_eq!(line.who, "2 sessions resume");
    assert_eq!(line.when, when(reset));
    let said = format!("{}: {}, {}", line.title, line.who, line.when);
    assert_eq!(
        label(cx, &format!("limit-line-card-{}", line.key)),
        Some(said)
    );
    // Each row keeps its mark alone.
    for id in [&id, &other] {
        assert!(shell.read_with(cx, |s, _| {
            s.snapshot().session(id).unwrap().waits.is_empty()
        }));
        assert!(!present(cx, &format!("session-waits-{id}")));
    }

    // One that is answered lifts it for both.
    user.call("agent.send", json!({"agent": other, "message": "go on"}))
        .unwrap();
    until(&shell, cx, "the line folds away", |cx| {
        one_frame(cx);
        !present(cx, &format!("limit-line-card-{}", line.key))
    });
}

#[gpui_kit::test]
fn the_bar_s_choice_is_for_this_session_alone(cx: &mut TestAppContext) {
    let user = user();
    let (id, reset) = spent(&user);
    let (shell, cx) = window(&user, cx);
    let page = open_session(&shell, &id, cx);

    until(&shell, cx, "the choice is offered", |cx| {
        offer(&page, cx).is_some()
    });
    assert_eq!(offer(&page, cx), Some(true), "on, as the setting is");
    settle(cx);

    cx.update(|window, cx| window.click("limit-dont-resume", cx));
    assert_eq!(offer(&page, cx), Some(false), "off at once");
    until(&shell, cx, "the daemon takes it", |_| {
        quota(&user, &id)["resume"] == false
    });
    assert_eq!(
        user.call("sessions.show", json!({})).unwrap()["resume"],
        true,
        "the setting stays on"
    );
    settle(cx);
    assert_eq!(
        bar(&page, cx),
        Some(format!(
            "Usage limit reached · Weekly · resets {}",
            when(reset)
        ))
    );
    assert!(visible(cx, "limit-resume"));
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn a_limit_with_no_known_reset_offers_to_try_now(cx: &mut TestAppContext) {
    let user = user();
    let id = start(&user, "unreadable");
    let (shell, cx) = window(&user, cx);
    let page = open_session(&shell, &id, cx);
    until(&shell, cx, "the bar says it", |cx| {
        bar(&page, cx).as_deref() == Some("Usage limit reached · reset time unknown")
    });
    settle(cx);
    assert_eq!(offer(&page, cx), None, "nothing to choose");

    // The fake agent answers what it is told then: the limit was lifted.
    cx.update(|window, cx| window.click("limit-try", cx));
    assert_eq!(
        bar(&page, cx).as_deref(),
        Some("Usage limit reached · trying…")
    );
    until(&shell, cx, "the wait is over", |_| {
        quota(&user, &id).is_null()
    });
    cx.executor().advance_clock(Duration::from_secs(2));
    until(&shell, cx, "the bar is gone", |cx| {
        one_frame(cx);
        !present(cx, "limit-bar")
    });
}

#[gpui_kit::test]
fn a_limit_near_is_one_line_closed_once(cx: &mut TestAppContext) {
    let user = user();
    user.fake_script(json!({"turns": [{"when": "busy", "do": [
        {"update": {"sessionUpdate": "session_info_update", "_meta": {"flottille": {"limits": [
            {"minutes": 10_080, "used_percent": 92, "resets_at": 4_000_000_000_000_u64}]}}}}
    ]}]}));
    let id = start_only(&user, "busy");
    eventually("the limit is near", || {
        let tree = user.call("agent.tree", json!({"agent": id})).unwrap();
        tree["agents"][0]["agent"]["limit_near"].is_object()
    });
    let (shell, cx) = window(&user, cx);
    let page = open_session(&shell, &id, cx);
    until(&shell, cx, "the line shows", |cx| {
        bar(&page, cx).is_some_and(|said| said.starts_with("92% of the weekly limit used · resets"))
    });
    settle(cx);

    cx.update(|window, cx| window.click("limit-close", cx));
    assert_eq!(bar(&page, cx), None);
    until(&shell, cx, "it folds away, and is kept closed", |cx| {
        one_frame(cx);
        let state = user.call("window.get", json!({})).unwrap();
        !present(cx, "limit-bar") && state["state"]["limit-near:Claude:Weekly"].is_u64()
    });
}

fn open_sessions_tab(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SettingsPage> {
    cx.update(|window, cx| window.click("settings", cx));
    until(shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(cx);
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned())
        .unwrap();
    until(shell, cx, "the page knows the setting", |cx| {
        page.read_with(cx, |p, _| p.resume_said().is_some())
    });
    settle(cx);
    page
}

#[gpui_kit::test]
fn the_app_setting_is_on_by_default_and_the_bar_follows_it(cx: &mut TestAppContext) {
    let user = user();
    let (id, _) = spent(&user);
    let (shell, cx) = window(&user, cx);
    let settings = open_sessions_tab(&shell, cx);

    assert_eq!(settings.read_with(cx, |p, _| p.resume_said()), Some(true));
    assert_eq!(
        label(cx, "sessions-resume-switch").as_deref(),
        Some("Resume when a usage limit resets")
    );
    cx.update(|window, cx| window.click("sessions-resume-switch", cx));
    until(&shell, cx, "the daemon says off", |cx| {
        settings.read_with(cx, |p, _| p.resume_said() == Some(false))
    });
    assert_eq!(
        user.call("sessions.show", json!({})).unwrap()["resume"],
        false
    );
    settle(cx);
    // GPUI Fast may ask for one frame after the last draw, to check what it kept under the pointer:
    // none follows it.
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);

    // The session follows the setting.
    let page = open_session(&shell, &id, cx);
    until(&shell, cx, "the bar follows it", |cx| {
        offer(&page, cx) == Some(false)
    });
}

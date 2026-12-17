//! A bot's tasks in the window (`docs/bots.md`, "Its tasks"): the light list of its open tasks at
//! the top of its page, each with its sessions folded under it and nothing at all when there is
//! none; the task's card in its conversation, posted when work starts and updated in place; the
//! drop said in one line; the task history in its "⋯". On GPUI's test platform in front of a real
//! daemon whose agents are the fake ACP agent, with a throwaway user. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::bot_tasks::{
    card_id, card_session_id, card_sessions_id, card_state_id, history_entry_id, history_row_id,
    list_id, task_line_id, task_session_id, task_state_id,
};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The bot Ada, the default one, at home in `app`, in Full, once it answered its first message:
/// its id and its MCP session.
fn bot(user: &User) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "home": "app", "mode": "full",
                "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization))
}

/// The bot's task `title`: its id.
fn add(mcp: &Mcp, title: &str) -> u64 {
    let added = mcp.call("bot_task", json!({"action": "add", "title": title}));
    assert!(!added.error, "{}", added.text);
    added.text["Task ".len()..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

fn update(mcp: &Mcp, task: u64, change: serde_json::Value) {
    let mut call = json!({"action": "update", "task": task});
    for (key, value) in change.as_object().unwrap() {
        call[key] = value.clone();
    }
    let answer = mcp.call("bot_task", call);
    assert!(!answer.error, "{}", answer.text);
}

/// The session "Login" the bot launches for `task`, its first turn ended: its id.
fn launched(user: &User, mcp: &Mcp, task: u64) -> String {
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task, "title": "Login", "brief": "Fix the login."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let id = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == "Login")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its first turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    id
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(1600.)));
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

fn present(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn height(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .map_or(0., |found| f32::from(found.bounds().size.height))
    })
}

fn label(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

/// The page of the bot, open at start as the default one.
fn on_its_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    until(shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(shell, cx);
}

#[gpui_kit::test]
fn the_list_shows_nothing_when_there_is_no_open_task(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);

    // No frame, no empty state.
    assert!(!present(cx, list_id()));
    assert_eq!(height(cx, "bot-tasks-shown"), 0.0);

    let id = add(&mcp, "Fix the login");

    until(&shell, cx, "the task's line", |cx| {
        present(cx, task_line_id(id))
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, task_line_id(id)).as_deref(),
        Some("Fix the login · To do")
    );
    assert_eq!(label(cx, task_state_id(id)).as_deref(), Some("To do"));
}

#[gpui_kit::test]
fn a_task_s_line_unfolds_as_it_comes_and_its_state_cross_fades(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);

    let id = add(&mcp, "Fix the login");

    until(&shell, cx, "the line starts to come", |cx| {
        present(cx, task_line_id(id))
    });
    let mut heights = Vec::new();
    for _ in 0..30 {
        heights.push(height(cx, list_id()));
        step(&shell, cx);
    }
    let full = *heights.last().unwrap();
    assert!(full > 0.0, "{heights:?}");
    assert!(
        heights.iter().any(|h| *h > 0.0 && *h < full),
        "the list unfolds with its first task: {heights:?}"
    );

    update(&mcp, id, json!({"state": "in_progress"}));

    until(&shell, cx, "the new state", |cx| {
        label(cx, task_state_id(id)).as_deref() == Some("In progress")
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, task_line_id(id)).as_deref(),
        Some("Fix the login · In progress")
    );
}

#[gpui_kit::test]
fn a_task_s_sessions_unfold_under_it_and_fold_again(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let session = launched(&user, &mcp, id);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    until(&shell, cx, "the task's line", |cx| {
        present(cx, task_line_id(id))
    });
    settle(&shell, cx);
    // Folded under it at first.
    assert!(!present(cx, task_session_id(id, &session)));

    click(&shell, cx, task_line_id(id));

    until(&shell, cx, "its session", |cx| {
        present(cx, task_session_id(id, &session))
    });
    settle(&shell, cx);
    let said = label(cx, task_session_id(id, &session)).unwrap();
    assert!(said.starts_with("Login · "), "{said}");

    click(&shell, cx, task_line_id(id));
    until(&shell, cx, "its session folded away", |cx| {
        !present(cx, task_session_id(id, &session))
    });
}

#[gpui_kit::test]
fn a_task_done_folds_away_and_the_list_leaves_with_its_last(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    until(&shell, cx, "the task's line", |cx| {
        present(cx, task_line_id(id))
    });
    settle(&shell, cx);
    let full = height(cx, list_id());

    update(
        &mcp,
        id,
        json!({"state": "done", "proof": "https://forge.example/app/pull/7"}),
    );

    until(&shell, cx, "the list starts to go", |cx| {
        height(cx, "bot-tasks-shown") < full
    });
    let mut heights = Vec::new();
    for _ in 0..40 {
        heights.push(height(cx, "bot-tasks-shown"));
        step(&shell, cx);
    }
    assert!(
        heights.iter().any(|h| *h > 0.0 && *h < full),
        "it folds away: {heights:?}"
    );
    assert!(!present(cx, task_line_id(id)));
    assert_eq!(height(cx, "bot-tasks-shown"), 0.0);
}

#[gpui_kit::test]
fn the_task_s_card_is_posted_when_work_starts_and_updates_in_place(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    let id = add(&mcp, "Fix the login");
    settle(&shell, cx);
    // To do: no work started, no card.
    assert!(!present(cx, card_id(id)));

    let session = launched(&user, &mcp, id);

    until(&shell, cx, "the card with its session", |cx| {
        present(cx, card_session_id(id, &session))
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, card_sessions_id(id)).as_deref(),
        Some("Sessions · 1 launched · 1 running")
    );
    assert_eq!(label(cx, card_state_id(id)).as_deref(), Some("To do"));

    update(&mcp, id, json!({"state": "in_progress"}));
    until(&shell, cx, "the card's state", |cx| {
        label(cx, card_state_id(id)).as_deref() == Some("In progress")
    });

    // The session attached ends: its line says it, the task's state does not change.
    user.call("agent.stop", json!({"agent": session})).unwrap();
    until(&shell, cx, "the session ended on the card", |cx| {
        label(cx, card_sessions_id(id)).as_deref()
            == Some("Sessions · 1 launched · 0 running · 1 ended")
    });
    let said = label(cx, card_session_id(id, &session)).unwrap();
    assert!(said.contains("ended"), "{said}");
    assert_eq!(label(cx, card_state_id(id)).as_deref(), Some("In progress"));
    // One card, in place.
    let cards = user
        .call("agent.show", json!({"agent": user_bot(&user)}))
        .unwrap()["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "bot.task_card")
        .count();
    assert_eq!(cards, 1);
}

fn user_bot(user: &User) -> String {
    user.call("bot.list", json!({})).unwrap()["bots"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[gpui_kit::test]
fn a_task_dropped_is_said_in_one_line_and_the_history_keeps_its_reason(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let done = add(&mcp, "Fix the login");
    update(
        &mcp,
        done,
        json!({"state": "done", "proof": "https://forge.example/app/pull/7"}),
    );
    let dropped = add(&mcp, "Add the export");
    update(
        &mcp,
        dropped,
        json!({"state": "dropped", "reason": "the ticket was closed as a duplicate"}),
    );
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    until(&shell, cx, "the line saying the drop", |cx| {
        cx.update(|window, _| {
            window
                .try_find_by_label(
                    "Dropped \"Add the export\": the ticket was closed as a duplicate",
                )
                .is_some()
        })
    });
    // Neither is in the list of open tasks.
    assert!(!present(cx, task_line_id(done)));
    assert!(!present(cx, task_line_id(dropped)));

    click(&shell, cx, flottille_window::bots::bot_menu_id());
    click(&shell, cx, history_entry_id());

    until(&shell, cx, "the history", |cx| {
        present(cx, history_row_id(dropped))
    });
    assert_eq!(
        label(cx, history_row_id(dropped)).as_deref(),
        Some("Add the export · Dropped: the ticket was closed as a duplicate")
    );
    assert_eq!(
        label(cx, history_row_id(done)).as_deref(),
        Some("Fix the login · Done: https://forge.example/app/pull/7")
    );
    assert!(shell.read_with(cx, |shell, cx| {
        shell.bot_task_history_dialog().read(cx).is_open()
    }));
}

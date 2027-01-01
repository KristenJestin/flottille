//! A bot's tasks in the window (`docs/bots.md`, "Its tasks"): its open tasks in the Tasks section
//! of its rail (#2124), each with its sessions folded under it; the task's card in its
//! conversation, posted when work starts and updated in place; the drop said in one line. On
//! GPUI's test platform in front of a real daemon whose agents are the fake ACP agent, with a
//! throwaway user. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::bot_tasks::{
    card_handoff_id, card_handoff_text_id, card_held_id, card_id, card_launched_by_id,
    card_proof_id, card_pull_id, card_session_id, card_session_link_id, card_session_mark_id,
    card_session_pill_id, card_session_runs_id, card_sessions_id, card_state_id,
    card_state_pending_id, card_ticket_id, card_title_fade_id, card_title_id, card_watch_id,
    task_line_id, task_proof_id, task_session_id, task_state_fade_id, task_state_id,
    task_title_fade_id,
};
use flottille_window::session_link::SessionUpdate;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({"turns": [
        {"when": "Write your handoff", "do": [{"say": "Done: the form. Left: the message."}]},
        {"when": "Fix the login.", "do": [{"say": "On it."}]},
        {"when": "Say how it went.", "do": [
            {"mcp": {"tool": "report", "arguments": {"text": "The login works."}}},
            {"say": "Reported."}
        ]}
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

/// The bot Ada, the default one, in Full, once it answered its first message:
/// its id and its MCP session.
fn bot(user: &User) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full",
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
    // What is to do is folded at first (#2622): unfolded here, as a user keeps it.
    user.call(
        "window.set",
        json!({"key": format!("rail-section:{id}:tasks-to-do"), "value": true}),
    )
    .unwrap();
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
    cx.simulate_resize(size(px(1400.), px(1600.)));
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

fn bounds(
    cx: &mut VisualTestContext,
    id: impl Into<gpui_kit::ElementId>,
) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    let id = id.into();
    cx.update(|window, _| window.find(id).bounds())
}

/// Whether `inner` is drawn inside `outer`, to the half pixel.
fn inside(
    inner: gpui_kit::Bounds<gpui_kit::Pixels>,
    outer: gpui_kit::Bounds<gpui_kit::Pixels>,
) -> bool {
    let (i, o) = (inner, outer);
    f32::from(i.origin.x) >= f32::from(o.origin.x) - 0.5
        && f32::from(i.origin.y) >= f32::from(o.origin.y) - 0.5
        && f32::from(i.origin.x + i.size.width) <= f32::from(o.origin.x + o.size.width) + 0.5
        && f32::from(i.origin.y + i.size.height) <= f32::from(o.origin.y + o.size.height) + 0.5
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

/// The page of the bot, open at start as the default one, the sections of its rail unfolded.
fn on_its_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    until(shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(shell, cx);
}

#[gpui_kit::test]
fn a_task_s_line_unfolds_as_it_comes_and_its_state_cross_fades(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);

    let id = add(&mcp, "Fix the login");

    let item = format!("bot-task-{id}-item");
    until(&shell, cx, "the line starts to come", |cx| {
        present(cx, item.clone())
    });
    let mut heights = Vec::new();
    for _ in 0..30 {
        heights.push(height(cx, item.clone()));
        step(&shell, cx);
    }
    let full = *heights.last().unwrap();
    assert!(full > 0.0, "{heights:?}");
    assert!(
        heights.iter().any(|h| *h > 0.0 && *h < full),
        "the line unfolds into the rail: {heights:?}"
    );

    // To another group and back is `window_bot_work.rs`'s: here it changes in its own.
    let whom = |name: &str| json!({"waits_for": [name], "why": "review of #12"});
    update(&mcp, id, whom("Maya"));
    let said = |cx: &mut VisualTestContext, name: &str| {
        let whole = format!("Fix the login · Waits for {name} · review of #12");
        label(cx, task_line_id(id)) == Some(whole)
    };
    until(&shell, cx, "whom it waits for", |cx| said(cx, "Maya"));
    settle(&shell, cx);
    update(&mcp, id, whom("Noor"));
    until(&shell, cx, "the new state", |cx| said(cx, "Noor"));
    // Its mark fades in from part of the way: drawn halfway between, then whole.
    let mark = gpui_kit::ElementId::Name(format!("bot-task-{id}-mark").into());
    let mut fades = vec![gpui_design_system::seen::seen(mark.clone())];
    for _ in 0..30 {
        step(&shell, cx);
        fades.push(gpui_design_system::seen::seen(mark.clone()));
    }
    assert!(
        fades.iter().any(|f| f.is_some_and(|f| 0.0 < f && f < 1.0)),
        "the state cross-fades: {fades:?}"
    );
    assert_eq!(fades.last(), Some(&Some(1.0)), "{fades:?}");
    assert!(said(cx, "Noor"));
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
        Some("Sessions · 1 launched")
    );
    assert_eq!(label(cx, card_state_id(id)).as_deref(), Some("To do"));

    update(&mcp, id, json!({"state": "in_progress"}));
    until(&shell, cx, "the card's state", |cx| {
        label(cx, card_state_id(id)).as_deref() == Some("In progress")
    });

    // The session attached ends: its line says it, the task's state does not change.
    user.call("agent.stop", json!({"agent": session})).unwrap();
    until(&shell, cx, "the session ended on the card", |cx| {
        label(cx, card_sessions_id(id)).as_deref() == Some("Sessions · 1 launched · 1 ended")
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

#[gpui_kit::test]
fn a_task_s_card_says_whom_it_waits_for_and_not_in_progress(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(360.), px(1000.)));
    on_its_page(&shell, cx);
    let id = add(&mcp, LONG_TITLE);
    update(
        &mcp,
        id,
        json!({"waits_for": ["Maya", "Noor"], "why": "review of #12"}),
    );
    let waits = format!("task-card-{id}-waits");
    until(&shell, cx, "whom it waits for", |cx| {
        label(cx, waits.clone()).as_deref() == Some("Waits for Maya and Noor · review of #12")
    });
    settle(&shell, cx);
    assert!(!present(cx, card_state_id(id)), "no state beside it");
    let card = bounds(cx, card_id(id));
    let names = bounds(cx, format!("{waits}-names"));
    assert!(inside(names, card), "{names:?} outside {card:?}");

    // It waits for the user too: they are said first, in the place of a state.
    update(&mcp, id, json!({"state": "waiting_for_you"}));
    until(&shell, cx, "the user first", |cx| {
        label(cx, card_state_id(id)).as_deref() == Some("Waiting for you")
    });
    assert!(present(cx, waits.clone()));

    update(&mcp, id, json!({"state": "in_progress"}));
    until(&shell, cx, "it goes on", |cx| {
        label(cx, card_state_id(id)).as_deref() == Some("In progress")
            && !present(cx, waits.clone())
    });
}

fn user_bot(user: &User) -> String {
    user.call("bot.list", json!({})).unwrap()["bots"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[gpui_kit::test]
fn a_task_dropped_is_said_in_one_line_and_leaves_the_rail(cx: &mut TestAppContext) {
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
                .try_find_by_label("Removed from the tasks: Add the export")
                .is_some()
        })
    });
    // Neither is in the rail's open tasks: the conversation is their history.
    assert!(!present(cx, task_line_id(done)));
    assert!(!present(cx, task_line_id(dropped)));
}

/// The number of the row that holds the line of a dropped task, once it is drawn.
fn dropped_row(cx: &mut VisualTestContext) -> Option<usize> {
    (0..80).find(|at| present(cx, format!("row-{at}-dropped-toggle")))
}

/// The id of a part of the line of a dropped task.
fn dropped(cx: &mut VisualTestContext, part: &str) -> String {
    let at = dropped_row(cx).expect("the line of a dropped task");
    format!("row-{at}-dropped-{part}")
}

/// A bot with its task "SHOP-179 – Alert when the API is down" dropped, the reason `On hold until
/// March, asked by Noor`: the task's number.
fn dropped_ticket_task(mcp: &Mcp) -> u64 {
    let id = add(mcp, "SHOP-179 – Alert when the API is down");
    update(mcp, id, json!({"ticket": "SHOP-179"}));
    update(
        mcp,
        id,
        json!({"state": "dropped", "reason": "On hold until March, asked by Noor"}),
    );
    id
}

fn prompts_saying(user: &User, bot: &str, said: &str) -> usize {
    user.call("agent.show", json!({"agent": bot})).unwrap()["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|event| event["name"] == "agent.prompted")
        .filter(|event| {
            event["data"]["text"]
                .as_str()
                .is_some_and(|text| text.contains(said))
        })
        .count()
}

const PUT_BACK: &str = "Put the task \"SHOP-179 – Alert when the API is down\" back in your tasks.";

#[gpui_kit::test]
fn a_dropped_task_is_one_line_with_its_short_title_folded_at_first(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    dropped_ticket_task(&mcp);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    until(&shell, cx, "the line saying the drop", |cx| {
        dropped_row(cx).is_some()
    });
    settle(&shell, cx);
    let line = dropped(cx, "toggle");
    assert_eq!(
        label(cx, line).as_deref(),
        Some("Removed from the tasks: Alert when the API is down")
    );
    // Folded: neither its reason nor its button, and nothing of the line it was.
    let (why, button) = (dropped(cx, "why"), dropped(cx, "put-back"));
    assert!(!present(cx, why));
    assert!(!present(cx, button));
    assert!(cx.update(|window, _| window.try_find_by_label("Dropped \"SHOP-179").is_none()));
}

#[gpui_kit::test]
fn a_click_unfolds_the_reason_and_the_references_of_a_dropped_task_and_a_second_folds_them(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (_, mcp) = bot(&user);
    let task = dropped_ticket_task(&mcp);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    until(&shell, cx, "the line saying the drop", |cx| {
        dropped_row(cx).is_some()
    });
    settle(&shell, cx);
    let toggle = dropped(cx, "toggle");
    click(&shell, cx, toggle.clone());
    let why = dropped(cx, "why");
    until(&shell, cx, "its reason", |cx| present(cx, why.clone()));
    settle(&shell, cx);
    assert_eq!(
        label(cx, why.clone()).as_deref(),
        Some("On hold until March, asked by Noor · SHOP-179")
    );
    assert!(present(
        cx,
        flottille_window::bot_tasks::dropped_ref_id(task, "SHOP-179")
    ));
    let button = dropped(cx, "put-back");
    assert_eq!(label(cx, button.clone()).as_deref(), Some("Put it back"));

    click(&shell, cx, toggle);
    until(&shell, cx, "it folds away", |cx| !present(cx, why.clone()));
    assert!(!present(cx, button));
}

#[gpui_kit::test]
fn put_it_back_sends_the_bot_the_message_once_a_double_click_included(cx: &mut TestAppContext) {
    let user = user();
    let (id, mcp) = bot(&user);
    let task = dropped_ticket_task(&mcp);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    until(&shell, cx, "the line saying the drop", |cx| {
        dropped_row(cx).is_some()
    });
    let toggle = dropped(cx, "toggle");
    click(&shell, cx, toggle);
    let button = dropped(cx, "put-back");
    until(&shell, cx, "its button", |cx| present(cx, button.clone()));
    cx.update(|window, cx| {
        window.double_click(button.clone(), cx);
    });
    settle(&shell, cx);
    eventually("the message reaches the bot", || {
        prompts_saying(&user, &id, PUT_BACK) > 0
    });
    settle(&shell, cx);
    assert_eq!(prompts_saying(&user, &id, PUT_BACK), 1);

    // The bot reopens it (`bot_task reopen`): the line says so.
    let reopened = mcp.call("bot_task", json!({"action": "reopen", "task": task}));
    assert!(!reopened.error, "{}", reopened.text);
    until(&shell, cx, "the task back", |cx| {
        cx.update(|window, _| {
            window
                .try_find_by_label("Back in the tasks: Alert when the API is down")
                .is_some()
        })
    });
}

#[gpui_kit::test]
fn a_task_open_again_says_back_in_the_tasks_with_no_button_and_done_since_once_done(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (_, mcp) = bot(&user);
    let task = dropped_ticket_task(&mcp);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    until(&shell, cx, "the line saying the drop", |cx| {
        dropped_row(cx).is_some()
    });
    let toggle = dropped(cx, "toggle");
    click(&shell, cx, toggle);
    let button = dropped(cx, "put-back");
    let fold = dropped(cx, "put-back-fold");
    until(&shell, cx, "its button", |cx| present(cx, button.clone()));
    settle(&shell, cx);
    let full = height(cx, fold.clone());
    assert!(full > 0., "the button is drawn: {full}");

    let reopened = mcp.call("bot_task", json!({"action": "reopen", "task": task}));
    assert!(!reopened.error, "{}", reopened.text);
    let line = dropped(cx, "toggle");
    until(&shell, cx, "it says it is back, with no reload", |cx| {
        label(cx, line.clone()).as_deref() == Some("Back in the tasks: Alert when the API is down")
    });
    // The button folds away with its gap, drawn part of the way.
    let mut heights = Vec::new();
    for _ in 0..40 {
        heights.push(height(cx, fold.clone()));
        step(&shell, cx);
    }
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it folds away: {heights:?}"
    );
    assert!(!present(cx, button.clone()), "and leaves");
    // Its reason and its references stay under the click.
    let why = dropped(cx, "why");
    assert!(present(cx, why));

    update(
        &mcp,
        task,
        json!({"state": "done", "proof": "https://forge.example/app/pull/7"}),
    );
    until(&shell, cx, "it says it is done since", |cx| {
        label(cx, line.clone()).as_deref() == Some("Done since: Alert when the API is down")
    });
    assert!(!present(cx, button.clone()));
}

#[gpui_kit::test]
fn a_dropped_task_of_a_bot_on_another_machine_is_the_same_line_and_the_message_goes_there(
    cx: &mut TestAppContext,
) {
    use crate::remote::{Machine, pc_and_server_on};
    let server_user = User::with_fake_agent();
    server_user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]}
    ]}));
    let (_hub, pc, server) = pc_and_server_on(Machine::of(User::with_fake_agent()), server_user);
    std::fs::write(pc.user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = server.user.path("work/app");
    server.user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    server.user.git(&folder, &["add", "README.md"]);
    server
        .user
        .git(&folder, &["commit", "--quiet", "-m", "start"]);
    server
        .user
        .call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let (id, mcp) = bot(&server.user);
    let (shell, cx) = crate::window_bot_conversation::window_signing(&pc, cx);
    until(&shell, cx, "the server's bot", |cx| {
        shell.read_with(cx, |shell, _| {
            shell
                .snapshot()
                .bots
                .iter()
                .any(|bot| bot.id == id && bot.machine.as_deref() == Some("server"))
        })
    });
    shell.update_in(cx, |shell, window, cx| shell.open_bot(&id, window, cx));
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    dropped_ticket_task(&mcp);
    until(&shell, cx, "the line saying the drop", |cx| {
        dropped_row(cx).is_some()
    });
    let line = dropped(cx, "toggle");
    // Its task is read a moment after the line is drawn: the short title follows.
    until(&shell, cx, "its short title", |cx| {
        label(cx, line.clone()).as_deref()
            == Some("Removed from the tasks: Alert when the API is down")
    });
    click(&shell, cx, line);
    let button = dropped(cx, "put-back");
    until(&shell, cx, "its button", |cx| present(cx, button.clone()));
    click(&shell, cx, button);
    // The message reaches the bot where it runs, once.
    eventually("the message reaches the bot of the other machine", || {
        prompts_saying(&server.user, &id, PUT_BACK) > 0
    });
    assert_eq!(prompts_saying(&server.user, &id, PUT_BACK), 1);
}

/// The fades of `ids` over the frames from now, each frame's.
fn fades(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    ids: &[gpui_kit::ElementId],
) -> Vec<Vec<Option<f32>>> {
    let mut seen = Vec::new();
    for _ in 0..30 {
        seen.push(
            ids.iter()
                .map(|id| gpui_design_system::seen::seen(id.clone()))
                .collect(),
        );
        step(shell, cx);
    }
    seen
}

#[gpui_kit::test]
fn a_task_s_title_cross_fades_on_its_line_and_on_its_card(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    update(&mcp, id, json!({"state": "in_progress"}));
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    until(&shell, cx, "the line and the card", |cx| {
        present(cx, task_line_id(id)) && present(cx, card_id(id))
    });
    settle(&shell, cx);

    update(&mcp, id, json!({"title": "Fix the login page"}));

    until(&shell, cx, "the new title", |cx| {
        label(cx, task_line_id(id)).as_deref() == Some("Fix the login page · In progress")
    });
    let seen = fades(
        &shell,
        cx,
        &[task_title_fade_id(id), card_title_fade_id(id)],
    );
    for (at, what) in ["its line", "its card"].into_iter().enumerate() {
        assert!(
            seen.iter()
                .any(|frame| frame[at].is_some_and(|f| 0.0 < f && f < 1.0)),
            "the title cross-fades on {what}: {seen:?}"
        );
    }
}

#[gpui_kit::test]
fn a_card_says_its_state_as_a_skeleton_until_its_task_is_read(cx: &mut TestAppContext) {
    let user = user();
    let (bot, _) = bot(&user);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    // Its conversation read first: what the link reads would replace what is shown before it.
    until(&shell, cx, "its conversation", |cx| {
        page.read_with(cx, |page, cx| {
            !page.conversation().read(cx).rows().is_empty()
        })
    });
    // A card whose task its page has not read yet.
    let card = flottille_core::protocol::Event {
        seq: 900_000,
        at: 900_000,
        name: "bot.task_card".into(),
        data: json!({"agent": bot, "task": 77, "title": "Add the export"}),
    };
    page.update(cx, |p, cx| {
        let token = p.token().unwrap();
        p.apply(token, SessionUpdate::Live(card), cx)
    });
    until(&shell, cx, "the card", |cx| present(cx, card_id(77)));
    settle(&shell, cx);

    assert!(
        present(cx, card_state_pending_id(77)),
        "a skeleton, not a state"
    );
    assert_ne!(label(cx, card_state_id(77)).as_deref(), Some("To do"));

    page.update(cx, |p, cx| {
        let token = p.token().unwrap();
        let tasks = flottille_window::bot_tasks::Tasks::of(&json!({"open": [{
            "id": 77, "title": "Add the export", "state": "in_progress", "sessions": []
        }], "history": []}));
        p.apply(token, SessionUpdate::BotTasks(tasks), cx)
    });
    until(&shell, cx, "its state", |cx| {
        label(cx, card_state_id(77)).as_deref() == Some("In progress")
    });
}

/// [`user`] with the fake `gh` and the project `app` of one repository `api` on GitHub
/// `acme/api`, its workspace `login` on `app/login`: what a round of the items reads is scripted
/// later.
fn with_a_forge() -> User {
    let user = User::with_fake_agent().with_fake_gh();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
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
    user.gh_script(json!({"issues": {"acme/api": {}}, "pulls": {}}));
    user
}

/// The issue #5 of `acme/api` and its pull request #12 on `app/login`, open; the workspace
/// `login` linked to the issue; a round of the items reads them.
fn a_pull_request_opens(user: &User) {
    user.gh_script(json!({
        "issues": {"acme/api": {"5": {
            "number": 5, "title": "The login fails", "state": "OPEN", "body": "What it is.",
            "url": "https://github.com/acme/api/issues/5",
            "createdAt": "2026-10-01T10:00:00Z", "updatedAt": "2999-01-01T00:00:00Z",
            "comments": []
        }}},
        "pulls": {"acme/api": {"app/login": {
            "number": 12, "title": "Add the login page", "state": "OPEN", "isDraft": false,
            "headRefName": "app/login", "headRefOid": "aaaaaaa1", "baseRefName": "main",
            "url": "https://github.com/acme/api/pull/12", "statusCheckRollup": [],
            "comments": [], "reviews": [], "updatedAt": "2999-01-01T00:00:01Z"
        }}}
    }));
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    user.call(
        "workspace.link_ticket",
        json!({"project": "app", "name": "login", "ticket": "#5"}),
    )
    .unwrap();
}

#[gpui_kit::test]
fn a_session_s_pull_request_opened_later_is_said_on_its_line_and_its_card(cx: &mut TestAppContext) {
    let user = with_a_forge();
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": id, "title": "Login", "brief": "Fix the login.",
            "workspace": "login"}),
    );
    assert!(!answer.error, "{}", answer.text);
    let session = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == "Login")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    until(&shell, cx, "the task's line", |cx| {
        present(cx, task_line_id(id))
    });
    settle(&shell, cx);
    click(&shell, cx, task_line_id(id));
    until(&shell, cx, "its session on its line and its card", |cx| {
        present(cx, task_session_id(id, &session)) && present(cx, card_session_id(id, &session))
    });
    settle(&shell, cx);
    let said = label(cx, task_session_id(id, &session)).unwrap();
    assert!(!said.contains("pull request"), "{said}");

    // Its pull request opens: the page hears it, though the task itself did not change.
    a_pull_request_opens(&user);

    until(
        &shell,
        cx,
        "its pull request on its line and its card",
        |cx| {
            [task_session_id(id, &session), card_session_id(id, &session)]
                .into_iter()
                .all(|line| {
                    label(cx, line).is_some_and(|said| said.contains(" · pull request #12 open"))
                })
        },
    );
}

// Tasks that do not move (`docs/bots.md`, "Tasks that do not move").

const DAY: u64 = 24 * 60 * 60 * 1000;

#[gpui_kit::test]
fn a_task_that_has_not_moved_says_stuck_n_days_cross_fades_and_says_its_state_when_it_moves(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Add the export");
    update(&mcp, id, json!({"state": "in_progress"}));
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    until(&shell, cx, "the task's line", |cx| {
        present(cx, task_line_id(id))
    });
    settle(&shell, cx);
    // Its group says that it is in progress.
    assert!(!present(cx, task_state_id(id)));

    user.call("test.advance", json!({"ms": 3 * DAY})).unwrap();

    until(&shell, cx, "its state says it", |cx| {
        label(cx, task_state_id(id)).as_deref() == Some("Stuck 3 days")
    });
    user.call("test.advance", json!({"ms": 3 * DAY})).unwrap();

    until(&shell, cx, "the new count", |cx| {
        label(cx, task_state_id(id)).as_deref() == Some("Stuck 6 days")
    });
    let mut fades = vec![gpui_design_system::seen::seen(task_state_fade_id(id))];
    for _ in 0..30 {
        step(&shell, cx);
        fades.push(gpui_design_system::seen::seen(task_state_fade_id(id)));
    }
    assert!(
        fades.iter().any(|f| f.is_some_and(|f| 0.0 < f && f < 1.0)),
        "the count cross-fades: {fades:?}"
    );

    // The bot carries it on: it is in progress again.
    update(&mcp, id, json!({"ticket": "APP-12"}));
    until(&shell, cx, "no days said", |cx| {
        !present(cx, task_state_id(id))
    });
    assert_eq!(
        label(cx, task_line_id(id)).as_deref(),
        Some("Add the export · In progress")
    );
}

#[gpui_kit::test]
fn the_bot_s_settings_set_after_how_many_days_a_task_counts_as_not_moving(cx: &mut TestAppContext) {
    let user = user();
    let (bot, _) = bot(&user);
    let (shell, cx) = window(&user, cx);
    // The settings whole in the window: their body does not have to scroll to the setting.
    cx.simulate_resize(size(px(1400.), px(2400.)));
    on_its_page(&shell, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(&bot, window, cx)
    });
    until(&shell, cx, "the setting", |cx| {
        present(cx, "bot-settings-stale-days")
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, "bot-settings-stale-days-field-label").as_deref(),
        Some("A task counts as not moving after")
    );

    click(&shell, cx, "bot-settings-stale-days");
    click(&shell, cx, "bot-settings-stale-days-5");
    click(&shell, cx, "bot-settings-save");

    eventually("the setting kept", || {
        user.call("bot.show", json!({"bot": bot})).unwrap()["bot"]["stale_days"] == 5
    });
}

// The card shows each session whole (#2044).

/// The session `title` the bot launches for `task`, its first turn ended: its id.
fn launched_titled(user: &User, mcp: &Mcp, task: u64, title: &str) -> String {
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task, "title": title, "brief": "Fix the login."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let id = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == title)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its first turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    id
}

const LONG_TITLE: &str = "Rewrite the published history of the export so that no commit names \
    the tool that wrote it, then check every tag";

#[gpui_kit::test]
fn a_long_title_wraps_on_words_at_the_card_s_width(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    // Its talk as wide as it gets, its work at the right.
    cx.simulate_resize(size(px(1600.), px(1600.)));
    on_its_page(&shell, cx);
    let long = add(&mcp, LONG_TITLE);
    let short = add(&mcp, "Fix the login");
    update(&mcp, long, json!({"state": "in_progress"}));
    update(&mcp, short, json!({"state": "in_progress"}));
    until(&shell, cx, "both cards", |cx| {
        present(cx, card_state_id(long)) && present(cx, card_state_id(short))
    });
    settle(&shell, cx);

    let card = bounds(cx, card_id(long));
    let title = bounds(cx, card_title_id(long));
    // The title has the card's width but for its state: it wraps on words, never a letter a line.
    assert!(
        f32::from(title.size.width) > f32::from(card.size.width) * 0.6,
        "the title is {:?} wide in a card of {:?}",
        title.size.width,
        card.size.width
    );
    assert!(
        f32::from(title.size.height) < 60.,
        "the title is {:?} high",
        title.size.height
    );
    assert!(inside(title, card));
    // A short one holds on one line.
    assert!(f32::from(bounds(cx, card_title_id(short)).size.height) < 25.);
}

#[gpui_kit::test]
fn a_narrow_card_keeps_room_for_its_title_and_its_state(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(360.), px(1000.)));
    on_its_page(&shell, cx);
    let id = add(&mcp, LONG_TITLE);
    update(&mcp, id, json!({"state": "waiting_for_you"}));
    until(&shell, cx, "its card", |cx| present(cx, card_state_id(id)));
    settle(&shell, cx);

    let card = bounds(cx, card_id(id));
    let title = bounds(cx, card_title_id(id));
    let state = bounds(cx, card_state_id(id));
    assert!(f32::from(title.size.width) > 0., "{title:?}");
    assert!(f32::from(state.size.width) > 0., "{state:?}");
    assert!(inside(title, card), "{title:?} outside {card:?}");
    assert!(inside(state, card), "{state:?} outside {card:?}");
}

#[gpui_kit::test]
fn each_session_shows_its_project_and_model_its_mark_and_its_pill(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    let id = add(&mcp, "Fix the login");
    let session = launched(&user, &mcp, id);
    // The model by name, as its line in `agent.list` says it.
    let model = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["id"] == session.as_str())
        .unwrap()["runs_on"]["model"]
        .as_str()
        .unwrap()
        .to_owned();
    until(&shell, cx, "its row", |cx| {
        present(cx, card_session_runs_id(id, &session))
    });
    settle(&shell, cx);

    assert_eq!(
        label(cx, card_session_runs_id(id, &session)),
        Some(format!("app · {model}"))
    );
    // At rest: its quiet mark, no pill.
    assert_eq!(
        label(cx, card_session_mark_id(id, &session)).as_deref(),
        Some("idle")
    );
    assert!(!present(cx, card_session_pill_id(id, &session)));
    // The header says who launched it.
    assert_eq!(
        label(cx, card_launched_by_id(id)).as_deref(),
        Some("launched by Ada")
    );

    // A long title gives way: what it runs on keeps its room beside it.
    let long = launched_titled(&user, &mcp, id, LONG_TITLE);
    until(&shell, cx, "the long row", |cx| {
        present(cx, card_session_runs_id(id, &long))
    });
    settle(&shell, cx);
    let runs = bounds(cx, card_session_runs_id(id, &long));
    assert!(f32::from(runs.size.width) > 0., "{runs:?}");
    assert_eq!(
        label(cx, card_session_runs_id(id, &long)),
        Some(format!("app · {model}"))
    );
    assert!(inside(runs, bounds(cx, card_session_id(id, &long))));

    // It ends: its check and its pill.
    user.call("agent.stop", json!({"agent": session})).unwrap();
    until(&shell, cx, "its pill", |cx| {
        label(cx, card_session_pill_id(id, &session)).as_deref() == Some("completed")
    });
    assert_eq!(
        label(cx, card_session_mark_id(id, &session)).as_deref(),
        Some("completed")
    );
}

/// What the window gave the system's default handler.
fn opener(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Arc<std::sync::Mutex<Vec<String>>> {
    let opened = Arc::new(std::sync::Mutex::new(Vec::new()));
    let given = opened.clone();
    shell.update(cx, |shell, _| {
        shell.set_opener(Arc::new(move |path: &std::path::Path| {
            given
                .lock()
                .unwrap()
                .push(path.to_string_lossy().into_owned())
        }))
    });
    opened
}

/// The session "Login" the bot launches for `task` in the workspace `login`: its id.
fn launched_in_login(user: &User, mcp: &Mcp, task: u64) -> String {
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task, "title": "Login", "brief": "Fix the login.",
            "workspace": "login"}),
    );
    assert!(!answer.error, "{}", answer.text);
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == "Login")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[gpui_kit::test]
fn a_session_s_pull_request_and_the_card_s_are_links_that_open_it(cx: &mut TestAppContext) {
    let user = with_a_forge();
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let session = launched_in_login(&user, &mcp, id);
    a_pull_request_opens(&user);
    update(&mcp, id, json!({"pull": "#12"}));
    let (shell, cx) = window(&user, cx);
    let opened = opener(&shell, cx);
    on_its_page(&shell, cx);
    until(&shell, cx, "its pull request on its row", |cx| {
        label(cx, card_session_link_id(id, &session)).as_deref() == Some("#12")
    });
    settle(&shell, cx);

    click(&shell, cx, card_session_link_id(id, &session));
    assert_eq!(
        opened.lock().unwrap().as_slice(),
        ["https://github.com/acme/api/pull/12"]
    );
    click(&shell, cx, card_pull_id(id, "#12"));
    assert_eq!(opened.lock().unwrap().len(), 2);
    assert_eq!(
        opened.lock().unwrap()[1],
        "https://github.com/acme/api/pull/12"
    );
}

#[gpui_kit::test]
fn a_session_without_a_pull_request_shows_its_ticket(cx: &mut TestAppContext) {
    let user = with_a_forge();
    user.gh_script(json!({
        "issues": {"acme/api": {"5": {
            "number": 5, "title": "The login fails", "state": "OPEN", "body": "What it is.",
            "url": "https://github.com/acme/api/issues/5",
            "createdAt": "2026-10-01T10:00:00Z", "updatedAt": "2999-01-01T00:00:00Z",
            "comments": []
        }}},
        "pulls": {}
    }));
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    user.call(
        "workspace.link_ticket",
        json!({"project": "app", "name": "login", "ticket": "#5"}),
    )
    .unwrap();
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let session = launched_in_login(&user, &mcp, id);
    let (shell, cx) = window(&user, cx);
    let opened = opener(&shell, cx);
    on_its_page(&shell, cx);
    until(&shell, cx, "its ticket on its row", |cx| {
        label(cx, card_session_link_id(id, &session)).as_deref() == Some("#5")
    });
    settle(&shell, cx);

    click(&shell, cx, card_session_link_id(id, &session));
    assert_eq!(
        opened.lock().unwrap().as_slice(),
        ["https://github.com/acme/api/issues/5"]
    );
}

#[gpui_kit::test]
fn a_long_task_text_unfolds_whole_inside_its_box(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    let id = add(&mcp, "Fix the login");
    let title = format!("{LONG_TITLE}, and say which ones moved");
    let session = launched_titled(&user, &mcp, id, &title);
    until(&shell, cx, "the task's line", |cx| {
        present(cx, task_line_id(id))
    });
    settle(&shell, cx);

    click(&shell, cx, task_line_id(id));
    until(&shell, cx, "its session unfolded", |cx| {
        present(cx, task_session_id(id, &session))
    });
    settle(&shell, cx);

    let row = bounds(cx, task_session_id(id, &session));
    let text = bounds(
        cx,
        gpui_kit::ElementId::NamedChild(Arc::new(task_session_id(id, &session)), "title".into()),
    );
    // The whole title, wrapped: more than one line, every line inside the row.
    assert!(f32::from(text.size.height) > 25., "{:?}", text.size.height);
    assert!(inside(text, row), "{text:?} outside {row:?}");
    // The row inside the rail.
    let rail = bounds(cx, "session-rail");
    assert!(inside(row, rail), "{row:?} outside {rail:?}");
}

#[gpui_kit::test]
fn a_stopped_session_s_handoff_unfolds_on_the_card_its_text_only_with_show_its_work(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (_, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    let id = add(&mcp, "Fix the login");
    let session = launched(&user, &mcp, id);
    until(&shell, cx, "the card", |cx| present(cx, card_id(id)));
    settle(&shell, cx);
    assert!(!present(cx, card_handoff_id(id)));

    let stop = mcp.call("agent_stop", json!({"agent_id": session}));
    assert!(!stop.error, "{}", stop.text);

    until(&shell, cx, "the handoff written", |cx| {
        label(cx, card_handoff_id(id)).as_deref() == Some("Handoff from «Login»")
    });
    settle(&shell, cx);
    // Its text waits for Show its work.
    assert!(!present(cx, card_handoff_text_id(id)));

    click(&shell, cx, flottille_window::bots::bot_menu_id());
    cx.update(|window, cx| window.click(flottille_window::bots::bot_work_entry_id(), cx));
    let mut heights = Vec::new();
    for _ in 0..30 {
        step(&shell, cx);
        heights.push(height(cx, card_handoff_text_id(id)));
    }
    let full = *heights.last().unwrap();
    assert!(full > 0., "{heights:?}");
    assert_eq!(
        label(cx, card_handoff_text_id(id)).as_deref(),
        Some("Done: the form. Left: the message.")
    );

    // And folds away with it.
    click(&shell, cx, flottille_window::bots::bot_menu_id());
    cx.update(|window, cx| window.click(flottille_window::bots::bot_work_entry_id(), cx));
    settle(&shell, cx);
    assert!(!present(cx, card_handoff_text_id(id)));
    assert!(present(cx, card_handoff_id(id)));
}

#[gpui_kit::test]
fn a_task_s_card_shows_its_tickets_pull_requests_and_watches(cx: &mut TestAppContext) {
    let user = with_a_forge();
    a_pull_request_opens(&user);
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Admin dashboards");
    update(
        &mcp,
        id,
        json!({"state": "in_progress", "ticket": "#5", "pull": "#12"}),
    );
    update(
        &mcp,
        id,
        json!({"ticket": "#6", "pull": "https://github.com/acme/api/pull/13"}),
    );
    let (shell, cx) = window(&user, cx);
    let opened = opener(&shell, cx);
    on_its_page(&shell, cx);
    until(&shell, cx, "the card's tickets and pull request", |cx| {
        present(cx, card_ticket_id(id, "#6")) && present(cx, card_pull_id(id, "#12"))
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, card_ticket_id(id, "#5")).as_deref(),
        Some("Ticket #5")
    );
    assert_eq!(
        label(cx, card_ticket_id(id, "#6")).as_deref(),
        Some("Ticket #6")
    );
    assert_eq!(label(cx, card_pull_id(id, "#12")).as_deref(), Some("#12"));

    // A watch of the task's comes onto its card, unfolding.
    let watched = mcp.call(
        "tickets",
        json!({"action": "subscribe", "ticket": "#5", "events": ["commented"], "task": id}),
    );
    assert!(!watched.error, "{}", watched.text);
    let watch = user
        .call("bot.tasks", json!({"bot": user_bot(&user)}))
        .unwrap()["open"][0]["watches"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let seen = std::cell::RefCell::new(Vec::new());
    until(&shell, cx, "the watch on the card", |cx| {
        let drawn = height(cx, card_held_id(id, &format!("watch:{watch}")));
        seen.borrow_mut().push(drawn);
        drawn > 0.0
            && label(cx, card_watch_id(id, &watch))
                .is_some_and(|said| said.starts_with("Watching "))
    });
    let mut heights = seen.into_inner();
    for _ in 0..20 {
        heights.push(height(cx, card_held_id(id, &format!("watch:{watch}"))));
        step(&shell, cx);
    }
    let full = height(cx, card_held_id(id, &format!("watch:{watch}")));
    assert!(
        heights.iter().any(|h| *h > 0.0 && *h < full),
        "it unfolds: {heights:?}"
    );
    let said = label(cx, card_watch_id(id, &watch)).unwrap();
    assert!(said.contains("#5"), "{said}");

    // A pull request given by its link opens it.
    click(&shell, cx, card_pull_id(id, "#13"));
    assert_eq!(
        opened.lock().unwrap().as_slice(),
        ["https://github.com/acme/api/pull/13"]
    );

    // A ticket taken off folds away.
    let full = height(cx, card_held_id(id, "ticket:#6"));
    update(&mcp, id, json!({"remove": "#6"}));
    until(&shell, cx, "the ticket starts to go", |cx| {
        height(cx, card_held_id(id, "ticket:#6")) < full
    });
    let mut heights = Vec::new();
    for _ in 0..40 {
        heights.push(height(cx, card_held_id(id, "ticket:#6")));
        step(&shell, cx);
    }
    assert!(
        heights.iter().any(|h| *h > 0.0 && *h < full),
        "it folds away: {heights:?}"
    );
    assert!(!present(cx, card_ticket_id(id, "#6")));
    assert!(present(cx, card_ticket_id(id, "#5")));

    // The task ends: its watch ends with it and leaves its card.
    update(
        &mcp,
        id,
        json!({"state": "done", "proof": "https://github.com/acme/api/pull/12"}),
    );
    until(&shell, cx, "the watch gone from the card", |cx| {
        !present(cx, card_watch_id(id, &watch))
    });
    assert!(present(cx, card_ticket_id(id, "#5")));
}

#[gpui_kit::test]
fn a_task_in_the_rail_says_its_tickets_and_unfolds_to_what_it_watches(cx: &mut TestAppContext) {
    let user = with_a_forge();
    a_pull_request_opens(&user);
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Admin dashboards");
    update(&mcp, id, json!({"ticket": "#5", "pull": "#12"}));
    let watched = mcp.call(
        "tickets",
        json!({"action": "subscribe", "ticket": "#5", "events": ["commented"], "task": id}),
    );
    assert!(!watched.error, "{}", watched.text);
    let watch = user
        .call("bot.tasks", json!({"bot": user_bot(&user)}))
        .unwrap()["open"][0]["watches"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    until(
        &shell,
        cx,
        "its line with its ticket and pull request",
        |cx| label(cx, flottille_window::bot_tasks::task_refs_id(id)).as_deref() == Some("#5, #12"),
    );
    // The line done unfolding into the rail before it is clicked.
    settle(&shell, cx);
    let row = flottille_window::bot_tasks::task_watch_id(id, &watch);
    assert!(!present(cx, row.clone()), "folded under its line");

    click(&shell, cx, task_line_id(id));
    let deadline = Instant::now() + Duration::from_secs(20);
    while !present(cx, row.clone()) {
        step(&shell, cx);
        let expanded = cx.update(|window, _| {
            window
                .try_find(task_line_id(id))
                .and_then(|found| found.expanded())
        });
        assert!(
            Instant::now() < deadline,
            "what it watches never came: expanded {expanded:?}, body {}, read {:?}",
            present(cx, flottille_window::bot_tasks::task_body_id(id)),
            shell.read_with(cx, |s, cx| s
                .main()
                .read(cx)
                .session_page()
                .and_then(|page| page.read(cx).bot_task(id, cx)))
        );
    }
    let said = label(cx, row.clone()).unwrap();
    assert!(
        said.starts_with("Watching ") && said.contains("#5"),
        "{said}"
    );

    // A click on it opens what it follows, in its project's lists, once they are read.
    click(&shell, cx, row);
    until(&shell, cx, "its ticket open in its project", |cx| {
        item_open(&shell, cx)
    });
}

/// Whether the project's page shows the detail of an item of its lists.
fn item_open(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .project_page()
            .is_some_and(|page| page.read(cx).items().read(cx).detail().is_some())
    })
}

#[gpui_kit::test]
fn a_task_s_ticket_in_the_rail_opens_it_in_its_project(cx: &mut TestAppContext) {
    let user = with_a_forge();
    a_pull_request_opens(&user);
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Admin dashboards");
    update(&mcp, id, json!({"ticket": "#5", "pull": "#12"}));
    let watched = mcp.call(
        "tickets",
        json!({"action": "subscribe", "ticket": "#5", "events": ["commented"], "task": id}),
    );
    assert!(!watched.error, "{}", watched.text);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    let ticket = flottille_window::bot_tasks::task_ref_id(id, "#5");
    until(&shell, cx, "its ticket", |cx| present(cx, ticket.clone()));
    settle(&shell, cx);
    click(&shell, cx, ticket);
    until(&shell, cx, "its ticket open in its project", |cx| {
        item_open(&shell, cx)
    });

    // Its pull request without a session's page opens the same way, in the pull requests.
    shell.update_in(cx, |shell, window, cx| shell.open_bot(&bot, window, cx));
    on_its_page(&shell, cx);
    let pull = flottille_window::bot_tasks::task_ref_id(id, "#12");
    until(&shell, cx, "its pull request", |cx| {
        present(cx, pull.clone())
    });
    settle(&shell, cx);
    click(&shell, cx, pull);
    until(&shell, cx, "its pull request open in its project", |cx| {
        item_open(&shell, cx)
    });
}

/// Gives task `id` its project, as a watch of its ticket #5 does: a ticket or a pull request of a
/// task is a link into the project its watches or its sessions are in.
fn watching_its_ticket(mcp: &Mcp, id: u64) {
    update(mcp, id, json!({"ticket": "#5"}));
    let watched = mcp.call(
        "tickets",
        json!({"action": "subscribe", "ticket": "#5", "events": ["commented"], "task": id}),
    );
    assert!(!watched.error, "{}", watched.text);
}

/// What the fake `gh` answers of a pull request `number` of `acme/api` by `author`, on the branch
/// `feature-<number>`.
fn a_colleague_s_pull(number: u64, state: &str, author: &str) -> serde_json::Value {
    json!({
        "number": number, "title": "Their work", "state": state, "isDraft": false,
        "headRefName": format!("feature-{number}"), "headRefOid": "aaaaaaa2", "baseRefName": "main",
        "url": format!("https://github.com/acme/api/pull/{number}"), "statusCheckRollup": [],
        "author": {"login": author}, "assignees": [], "labels": [],
        "comments": [], "reviews": [], "updatedAt": "2999-01-01T00:00:02Z"
    })
}

/// What the fake `gh` answers of the issue #5 of `acme/api`, open.
fn a_ticket() -> serde_json::Value {
    json!({
        "number": 5, "title": "The login fails", "state": "OPEN", "body": "What it is.",
        "url": "https://github.com/acme/api/issues/5", "author": {"login": "other"},
        "assignees": [], "labels": [],
        "createdAt": "2026-10-01T10:00:00Z", "updatedAt": "2999-01-01T00:00:00Z",
        "comments": []
    })
}

/// The key of the item whose detail the project's page shows.
fn item_shown(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    shell.read_with(cx, |s, cx| {
        s.main().read(cx).project_page().and_then(|page| {
            page.read(cx)
                .items()
                .read(cx)
                .detail()
                .map(|detail| detail.row.key.clone())
        })
    })
}

#[gpui_kit::test]
fn a_colleague_s_merged_pull_request_opens_whatever_the_filters(cx: &mut TestAppContext) {
    let user = with_a_forge();
    // Merged and someone else's: "Open" and "Mine only", the list's defaults, both hide it.
    user.gh_script(json!({
        "user": {"login": "someone"},
        "issues": {"acme/api": {"5": a_ticket()}},
        "pulls": {"acme/api": {"feature-30": a_colleague_s_pull(30, "MERGED", "other")}}
    }));
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Review their work");
    watching_its_ticket(&mcp, id);
    update(&mcp, id, json!({"pull": "#30"}));
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    let pull = flottille_window::bot_tasks::task_ref_id(id, "#30");
    until(&shell, cx, "its pull request", |cx| {
        present(cx, pull.clone())
    });
    settle(&shell, cx);
    click(&shell, cx, pull);
    until(&shell, cx, "their pull request open in its project", |cx| {
        item_shown(&shell, cx).as_deref() == Some("30")
    });
}

#[gpui_kit::test]
fn an_item_not_read_yet_is_no_longer_opened_once_the_user_clicked_elsewhere(
    cx: &mut TestAppContext,
) {
    let user = with_a_forge();
    user.gh_script(json!({
        "user": {"login": "someone"},
        "issues": {"acme/api": {"5": a_ticket()}},
        "pulls": {}
    }));
    // The first round of a source tells no event: without this one, the refresh below may be it,
    // and the window would not hear of the pull request.
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Open the export");
    watching_its_ticket(&mcp, id);
    update(&mcp, id, json!({"pull": "#31"}));
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    let pull = flottille_window::bot_tasks::task_ref_id(id, "#31");
    until(&shell, cx, "its pull request", |cx| {
        present(cx, pull.clone())
    });
    settle(&shell, cx);
    // Asked, not listed yet: it waits for its project's lists.
    click(&shell, cx, pull);
    until(&shell, cx, "its project's page", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).project_page().is_some())
    });
    settle(&shell, cx);
    assert_eq!(item_shown(&shell, cx), None);
    // The user goes to the tickets: the pull request is no longer asked for.
    click(&shell, cx, "project-tabs-tickets");
    settle(&shell, cx);

    user.gh_script(json!({
        "user": {"login": "someone"},
        "issues": {"acme/api": {"5": a_ticket()}},
        "pulls": {"acme/api": {"feature-31": a_colleague_s_pull(31, "OPEN", "someone")}}
    }));
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    until(&shell, cx, "the pull request read in its list", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_page()
                .is_some_and(|page| page.read(cx).items().read(cx).counts()[0] == 1)
        })
    });
    settle(&shell, cx);
    assert_eq!(
        item_shown(&shell, cx),
        None,
        "it opened after the user left it"
    );
}

#[gpui_kit::test]
fn a_done_task_s_card_opens_its_last_session(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let session = launched(&user, &mcp, id);
    update(
        &mcp,
        id,
        json!({"state": "done", "proof": "https://forge.example/app/pull/7"}),
    );
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    until(&shell, cx, "its card", |cx| present(cx, card_id(id)));
    settle(&shell, cx);
    // Done, it is no longer in the rail: its card does not say so.
    assert!(!present(cx, flottille_window::bot_tasks::card_rail_id(id)));
    click(&shell, cx, card_title_id(id));
    until(&shell, cx, "its session's page", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .session_page()
                .is_some_and(|page| page.read(cx).id() == session)
        })
    });
}

/// A task per kind of proof, each with it given: the proof's words, and what is read in the file
/// it opens (`None` for a link, which opens its page).
fn proved(user: &User, mcp: &Mcp, state: &str) -> Vec<(u64, &'static str, Option<&'static str>)> {
    std::fs::write(user.path("work/app/logo.svg"), "<svg/>").unwrap();
    let ran = mcp.call("run", json!({"line": "echo every row is there"}));
    let run = ran
        .text
        .strip_prefix("run ")
        .and_then(|rest| rest.split(':').next())
        .unwrap_or_else(|| panic!("no run in {}", ran.text))
        .to_owned();
    let asked = add(mcp, "Fix the login");
    let session = launched(user, mcp, asked);
    let told = json!({"agent": session, "message": "Say how it went."});
    user.call("agent.send", told).unwrap();
    eventually("its report", || {
        user.call("agent.show", json!({"agent": session})).unwrap()["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["name"] == "agent.reported")
    });
    let link = "https://forge.example/app/pull/7";
    let logo = user.path("work/app/logo.svg");
    [
        ("Merge the form", link.to_owned(), link, None),
        (
            "Draw the logo",
            logo.to_str().unwrap().to_owned(),
            "logo.svg",
            Some("<svg/>"),
        ),
        (
            "Check the login",
            session,
            "Report of «Login»",
            Some("The login works."),
        ),
        (
            "Check the export",
            run,
            "Run of «echo every row is there», exit code 0",
            Some("every row is there"),
        ),
    ]
    .into_iter()
    .map(|(title, proof, said, holds)| {
        let id = add(mcp, title);
        update(mcp, id, json!({"state": state, "proof": proof}));
        (id, said, holds)
    })
    .collect()
}

/// A click on `row` gives the system's handler what the proof opens.
fn opens(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    opened: &Arc<std::sync::Mutex<Vec<String>>>,
    row: gpui_kit::ElementId,
    (said, holds): (&str, Option<&str>),
) {
    until(shell, cx, said, |cx| {
        label(cx, row.clone()).as_deref() == Some(said)
    });
    settle(shell, cx);
    opened.lock().unwrap().clear();
    click(shell, cx, row);
    until(shell, cx, "what it opens", |_| {
        !opened.lock().unwrap().is_empty()
    });
    let given = opened.lock().unwrap().remove(0);
    match holds {
        None => assert_eq!(given, said),
        Some(text) => {
            let read = std::fs::read_to_string(&given).unwrap();
            assert!(read.contains(text), "{given}: {read}");
        }
    }
}

#[gpui_kit::test]
fn each_kind_of_proof_opens_from_the_card_of_a_task_done(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let proved = proved(&user, &mcp, "done");
    let (shell, cx) = window(&user, cx);
    let opened = opener(&shell, cx);
    on_its_page(&shell, cx);

    for (id, said, holds) in &proved {
        opens(&shell, cx, &opened, card_proof_id(*id), (said, *holds));
        assert!(!present(cx, task_line_id(*id)), "done, out of the rail");
    }

    // In a narrow window each stays in its card.
    cx.simulate_resize(size(px(360.), px(1600.)));
    settle(&shell, cx);
    for (id, said, _) in &proved {
        if present(cx, card_proof_id(*id)) {
            let (proof, card) = (bounds(cx, card_proof_id(*id)), bounds(cx, card_id(*id)));
            assert!(inside(proof, card), "{said}: {proof:?} outside {card:?}");
        }
    }
}

#[gpui_kit::test]
fn each_kind_of_proof_opens_from_the_rail_once_its_task_is_unfolded(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    // Given while the user is asked: the task is still open, so in the rail.
    let proved = proved(&user, &mcp, "waiting_for_you");
    let (shell, cx) = window(&user, cx);
    let opened = opener(&shell, cx);
    on_its_page(&shell, cx);

    for (id, said, holds) in &proved {
        until(&shell, cx, "its line", |cx| present(cx, task_line_id(*id)));
        settle(&shell, cx);
        assert!(!present(cx, task_proof_id(*id)), "folded under its line");
        click(&shell, cx, task_line_id(*id));
        let before = height(cx, flottille_window::bot_tasks::task_body_id(*id));
        assert!(before > 0.);
        opens(&shell, cx, &opened, task_proof_id(*id), (said, *holds));
        click(&shell, cx, task_line_id(*id));
    }
}

#[gpui_kit::test]
fn a_proof_given_unfolds_on_the_card(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Merge the form");
    update(&mcp, id, json!({"state": "in_progress"}));
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, cx);
    until(&shell, cx, "its card", |cx| present(cx, card_id(id)));
    settle(&shell, cx);
    let before = height(cx, card_id(id));

    update(
        &mcp,
        id,
        json!({"proof": "https://forge.example/app/pull/7"}),
    );
    let heights = std::cell::RefCell::new(Vec::new());
    until(&shell, cx, "its proof", |cx| {
        heights.borrow_mut().push(height(cx, card_id(id)));
        present(cx, card_proof_id(id))
    });
    let mut heights = heights.into_inner();
    for _ in 0..40 {
        step(&shell, cx);
        heights.push(height(cx, card_id(id)));
    }
    let after = height(cx, card_id(id));
    assert!(after > before, "{before} then {after}");
    assert!(
        heights
            .iter()
            .any(|h| *h > before + 0.5 && *h < after - 0.5),
        "it jumped: {heights:?}"
    );
}

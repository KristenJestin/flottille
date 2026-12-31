//! A bot's page has the session's rail (#2124): its open tasks, then its agents, each section unfolded
//! under its heading and its count, all in sight at once, what the user folds kept for the bot
//! (#2251); a task unfolds to its sessions and what it watches, a click on a
//! session opens it, a task done leaves; the rail opens and closes as a column, remembered per bot,
//! and is the session's drawer in a narrower window. Nothing of its tasks is at the top of its
//! conversation, and its "⋯" has no Tasks. On GPUI's test platform in front of a real daemon whose
//! agents are the fake ACP agent, with a throwaway user. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::bot_tasks::{
    AGENTS_AREA, AGENTS_HEADING, TASKS_AREA, TASKS_HEADING, group_heading, task_changed_id,
    task_line_id, task_refs_id, task_session_id, task_state_id, task_title_id,
};
use flottille_window::bots::{rail_toggle_counts_id, rail_toggle_id};
use flottille_window::session::SessionPage;
use flottille_window::session_link::SessionUpdate;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// What the bot tells first, and the text it ends that turn with.
const TOLD: &str = "Here is where things stand.";
const WORK: &str = "Told the user where things stand.";

fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({"turns": [
        {"when": "status", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": TOLD}}},
            {"say": WORK}]},
        {"when": "Fix the login.", "do": [{"say": "On it."}]},
        // A session it leads starts an agent of its own, which the bot's rail does not list.
        {"when": "Check the login tests.", "do": [
            {"mcp": {"tool": "agent_launch", "arguments": {"kind": "child",
                "title": "Its tests", "brief": "Run the login tests now."}}}]},
        {"when": "Run the login tests now", "times": 1, "do": [{"hold": "release"}]},
        // Its agent reads as long as the test needs it.
        {"when": "Read the export code", "times": 1, "do": [{"hold": "release"}]},
        // A run of its routine asks to read what only the user allows.
        {"when": "Check that the signing key is there", "times": 1, "do": [
            {"mcp": {"tool": "fs_read", "arguments": {"path": ".env"}}},
            {"say": "I asked to read it."}]},
        // So do these, as many as a test starts.
        {"when": "Read a part of the code", "do": [{"hold": "release"}]}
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

/// The bot Ada, the default one, in Full, once it told the user where things stand: its id and
/// its MCP session.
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
    user.call("bot.send", json!({"bot": id, "message": "status"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        shown["agent"]["state"] == "idle"
            && shown["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|event| event["name"] == "agent.told")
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

fn update(mcp: &Mcp, task: u64, change: Value) {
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

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn height(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .map_or(0., |found| f32::from(found.bounds().size.height))
    })
}

fn width(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .map_or(0., |found| f32::from(found.bounds().size.width))
    })
}

fn top(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| f32::from(window.find(id).bounds().origin.y))
}

fn label(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn expanded(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<bool> {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).and_then(|found| found.expanded()))
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

/// The bot's page, open at start as the default one.
fn its_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    until(shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(shell, cx);
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap()
}

/// A section is unfolded, as each is at first, what it holds at its place.
fn opened(shell: &Entity<Shell>, cx: &mut VisualTestContext, heading: &str) {
    settle(shell, cx);
    assert_eq!(expanded(cx, heading.to_owned()), Some(true), "{heading}");
}

/// The Agents section says that no agent runs, once the bot's tree is read: until then its heading
/// stands alone, since nothing says yet that none does.
fn no_agent_said(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    until(shell, cx, "the line that says no agent runs", |cx| {
        present(cx, "rail-agents-none")
    });
}

/// A click on the heading of a section, and the heights of the areas of Tasks and of Agents over
/// the frames that follow.
fn toggled(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    heading: &'static str,
) -> Vec<(f32, f32)> {
    let areas = |cx: &mut VisualTestContext| (height(cx, TASKS_AREA), height(cx, AGENTS_AREA));
    let mut heights = vec![areas(cx)];
    cx.update(|window, cx| window.click(heading, cx));
    for _ in 0..40 {
        step(shell, cx);
        heights.push(areas(cx));
    }
    heights
}

/// The bot starts `count` agents that work for as long as the test needs them.
fn agents(mcp: &Mcp, count: usize) {
    for n in 1..=count {
        let asked = mcp.call(
            "agent_launch",
            json!({"kind": "child", "title": format!("Reader {n}"),
                "brief": format!("Read a part of the code: number {n}.")}),
        );
        assert!(!asked.error, "{}", asked.text);
    }
}

/// Both sections say how many they hold.
fn counted(shell: &Entity<Shell>, cx: &mut VisualTestContext, tasks: &str, agents: &str) {
    until(shell, cx, "the tasks and the agents counted", |cx| {
        label(cx, format!("{TASKS_HEADING}-count")).as_deref() == Some(tasks)
            && label(cx, format!("{AGENTS_HEADING}-count")).as_deref() == Some(agents)
    });
    settle(shell, cx);
}

/// What the daemon keeps of the sections Tasks and Agents of the rail of the bot `id`, null for one
/// never folded.
fn kept_sections(user: &User, id: &str) -> Value {
    let state = user.call("window.get", json!({})).unwrap()["state"].clone();
    json!([
        state[format!("rail-section:{id}:tasks")],
        state[format!("rail-section:{id}:agents")]
    ])
}

#[gpui_kit::test]
fn the_sections_are_open_and_their_elements_folded(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let first = add(&mcp, "Fix the login");
    let second = add(&mcp, "Ship the export");
    let session = launched(&user, &mcp, first);
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);

    // The session's column, on the bot's page.
    assert!(present(cx, "session-rail"));
    counted(&shell, cx, "2", "");
    assert_eq!(
        label(cx, format!("{TASKS_HEADING}-title")).as_deref(),
        Some("Tasks")
    );
    assert_eq!(
        label(cx, format!("{AGENTS_HEADING}-title")).as_deref(),
        Some("Agents")
    );
    // Tasks first, then Agents, both unfolded with no click.
    assert!(top(cx, TASKS_HEADING) < top(cx, AGENTS_HEADING));
    assert_eq!(expanded(cx, TASKS_HEADING), Some(true));
    assert_eq!(expanded(cx, AGENTS_HEADING), Some(true));
    let line = label(cx, task_line_id(first)).unwrap();
    assert!(line.starts_with("Fix the login · "), "{line}");
    assert_eq!(
        label(cx, task_line_id(second)).as_deref(),
        Some("Ship the export · To do")
    );
    // An empty section says so in one line.
    no_agent_said(&shell, cx);
    // Each task is folded: its line alone.
    assert_eq!(expanded(cx, task_line_id(first)), Some(false));
    assert!(!present(cx, task_session_id(first, &session)));
    // No section of a session's beside them.
    for heading in [
        "rail-workspace-heading",
        "rail-runs-heading",
        "rail-subscriptions-heading",
        "rail-waiting-heading",
    ] {
        assert!(!present(cx, heading), "{heading}");
    }
}

#[gpui_kit::test]
fn every_heading_is_in_sight_with_twenty_tasks_and_ten_agents(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let ids: Vec<u64> = (1..=20)
        .map(|n| add(&mcp, &format!("Task number {n}")))
        .collect();
    agents(&mcp, 10);
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    counted(&shell, cx, "20", "10");
    for tall in [480., 600., 720., 900., 1100.] {
        cx.simulate_resize(size(px(1280.), px(tall)));
        settle(&shell, cx);
        let rail = bounds_of(cx, "session-rail");
        let mut last = rail.top();
        for id in [TASKS_HEADING, TASKS_AREA, AGENTS_HEADING, AGENTS_AREA] {
            let at = bounds_of(cx, id);
            assert!(at.top() >= last, "{tall}: {id} {at:?} after {last:?}");
            assert!(at.bottom() <= rail.bottom(), "{tall}: {id} {at:?}");
            last = at.bottom();
        }
        // Both are taller than their share: they have the same, and fade at the bottom. The highest
        // window shows the agents whole, and the tasks have the rest.
        let (tasks, agents) = (height(cx, TASKS_AREA), height(cx, AGENTS_AREA));
        let own = height(cx, flottille_window::session::AGENTS_LIST);
        let cut = agents < own;
        assert_eq!(cut, tall < 1100., "{tall}: {agents} of {own}");
        match cut {
            true => assert!((tasks - agents).abs() <= 1., "{tall}: {tasks} {agents}"),
            false => assert!(tasks > agents, "{tall}: {tasks} {agents}"),
        }
        assert!(agents > 100., "{tall}: {agents}");
        assert!(present(cx, format!("{TASKS_AREA}-edge-bottom")), "{tall}");
        assert_eq!(
            present(cx, format!("{AGENTS_AREA}-edge-bottom")),
            cut,
            "{tall}"
        );
    }
    // Its tasks scroll under their heading, which stays.
    let heading = top(cx, TASKS_HEADING);
    let area = bounds_of(cx, TASKS_AREA);
    let before = top(cx, task_line_id(ids[0]));
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: area.center(),
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-120.))),
        ..Default::default()
    });
    settle(&shell, cx);
    assert!(top(cx, task_line_id(ids[0])) < before - 100.);
    assert_eq!(top(cx, TASKS_HEADING), heading);
    assert!(present(cx, format!("{TASKS_AREA}-edge-top")));
    std::fs::write(user.path("fake/release"), "").unwrap();
}

#[gpui_kit::test]
fn a_short_section_leaves_its_room(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    for n in 1..=20 {
        add(&mcp, &format!("Task number {n}"));
    }
    agents(&mcp, 1);
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(1280.), px(700.)));
    its_page(&shell, cx);
    counted(&shell, cx, "20", "1");

    // The one agent takes its own height, with nothing to scroll; the tasks have the rest.
    let own = height(cx, flottille_window::session::AGENTS_LIST);
    let (tasks, agents) = (height(cx, TASKS_AREA), height(cx, AGENTS_AREA));
    assert!((agents - own).abs() < 0.5, "{agents} for {own}");
    assert!(!present(cx, format!("{AGENTS_AREA}-scrollbar")));
    assert!(tasks > 2. * agents, "{tasks} {agents}");
    let under = |cx: &mut VisualTestContext| {
        f32::from(bounds_of(cx, "session-rail").bottom() - bounds_of(cx, AGENTS_AREA).bottom())
    };
    assert!(under(cx) < 26., "{} left under them", under(cx));

    // Agents fold: the tasks take their room in the same movement, neither ever going back.
    let heights = toggled(&shell, cx, AGENTS_HEADING);
    assert!(
        heights
            .windows(2)
            .all(|w| w[1].0 >= w[0].0 - 1. && w[1].1 <= w[0].1),
        "{heights:?}"
    );
    assert!(
        heights.iter().any(|(_, h)| *h > 0. && *h < agents),
        "{heights:?}"
    );
    let (whole, none) = *heights.last().unwrap();
    assert_eq!(none, 0., "{heights:?}");
    assert!((whole - tasks - agents).abs() <= 2., "{heights:?}");
    assert!(!present(cx, "rail-agents-rows"));
    // Its heading keeps its count.
    assert_eq!(
        label(cx, format!("{AGENTS_HEADING}-count")).as_deref(),
        Some("1")
    );
    // And gives it back.
    let heights = toggled(&shell, cx, AGENTS_HEADING);
    assert_eq!(heights.last(), Some(&(tasks, agents)), "{heights:?}");
    std::fs::write(user.path("fake/release"), "").unwrap();
}

#[gpui_kit::test]
fn a_section_folded_stays_so_for_its_bot_after_a_restart(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    let user = user();
    let (id, mcp) = bot(&user);
    add(&mcp, "Fix the login");
    add(&mcp, "Ship the export");
    let (shell, cx) = window(&user, first);
    its_page(&shell, cx);
    counted(&shell, cx, "2", "");
    let heights = toggled(&shell, cx, TASKS_HEADING);
    let full = heights[0].0;
    assert!(
        heights.iter().any(|(h, _)| *h > 0. && *h < full),
        "it folds over frames: {heights:?}"
    );
    assert_eq!(expanded(cx, TASKS_HEADING), Some(false));
    eventually("the fold kept", || {
        kept_sections(&user, &id) == json!([false, null])
    });
    // The rail's own choice is untouched.
    let state = user.call("window.get", json!({})).unwrap()["state"].clone();
    assert!(state.get(format!("rail:{id}")).is_none(), "{state}");

    // Flottille starts again: its daemon and a new window.
    assert!(user.run(&["daemon", "stop"]).status.success());
    let (shell, cx) = window(&user, second);
    let deadline = Instant::now() + Duration::from_secs(30);
    while label(cx, format!("{TASKS_HEADING}-count")).as_deref() != Some("2") {
        assert!(Instant::now() < deadline, "its tasks never came");
        step(&shell, cx);
        assert!(!present(cx, TASKS_AREA), "never drawn unfolded first");
        std::thread::sleep(Duration::from_millis(5));
    }
    settle(&shell, cx);
    assert_eq!(expanded(cx, TASKS_HEADING), Some(false));
    assert!(!present(cx, TASKS_AREA));
    assert_eq!(expanded(cx, AGENTS_HEADING), Some(true));

    // Unfolded, it is given back.
    toggled(&shell, cx, TASKS_HEADING);
    assert_eq!(height(cx, TASKS_AREA), full);
    eventually("the unfold kept", || {
        kept_sections(&user, &id) == json!([true, null])
    });
}

#[gpui_kit::test]
fn two_windows_that_fold_a_section_each_keep_both(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    let user = user();
    let (id, mcp) = bot(&user);
    add(&mcp, "Fix the login");
    let (one, cx_one) = window(&user, first);
    its_page(&one, cx_one);
    let (two, cx_two) = window(&user, second);
    its_page(&two, cx_two);
    // Neither knows of the other's fold.
    toggled(&one, cx_one, TASKS_HEADING);
    eventually("the first's fold kept", || {
        kept_sections(&user, &id) == json!([false, null])
    });
    toggled(&two, cx_two, AGENTS_HEADING);
    eventually("both kept", || {
        kept_sections(&user, &id) == json!([false, false])
    });

    // The bot removed takes them with it.
    user.call("bot.remove", json!({"bot": id})).unwrap();
    assert_eq!(kept_sections(&user, &id), json!([null, null]));
}

#[gpui_kit::test]
fn a_drawer_opened_at_once_never_shows_a_folded_section_unfolded(cx: &mut TestAppContext) {
    let user = user();
    let (id, mcp) = bot(&user);
    add(&mcp, "Fix the login");
    user.call(
        "window.set",
        json!({"key": format!("rail-section:{id}:tasks"), "value": false}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(1000.), px(900.)));
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut clicked = false;
    while label(cx, format!("{TASKS_HEADING}-count")).as_deref() != Some("1") {
        assert!(Instant::now() < deadline, "its tasks never came");
        step(&shell, cx);
        // The drawer opens with the first frame that has its toggle.
        if !clicked && present(cx, rail_toggle_id()) {
            cx.update(|window, cx| window.click(rail_toggle_id(), cx));
            clicked = true;
        }
        assert!(!present(cx, TASKS_AREA));
    }
    settle(&shell, cx);
    assert_eq!(expanded(cx, TASKS_HEADING), Some(false));
    assert!(!present(cx, TASKS_AREA));
    assert!(height(cx, AGENTS_AREA) > 0.);
}

#[gpui_kit::test]
fn a_task_shown_from_its_card_stops_clear_of_the_fades(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let ids: Vec<u64> = (1..=20)
        .map(|n| add(&mcp, &format!("Task number {n}")))
        .collect();
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(1280.), px(600.)));
    let page = its_page(&shell, cx);
    counted(&shell, cx, "20", "");
    // From the top down, then back up: one in the middle each time, whichever edge it comes from.
    for id in [ids[9], ids[19], ids[8]] {
        page.update(cx, |page, cx| page.reveal_task(id, cx));
        for _ in 0..120 {
            step(&shell, cx);
        }
        let (area, line) = (bounds_of(cx, TASKS_AREA), bounds_of(cx, task_line_id(id)));
        let faded = |edge: &str, cx: &mut VisualTestContext| match present(
            cx,
            format!("{TASKS_AREA}-edge-{edge}"),
        ) {
            true => px(16.),
            false => px(0.),
        };
        let (above, below) = (faded("top", cx), faded("bottom", cx));
        assert!(
            line.top() >= area.top() + above && line.bottom() <= area.bottom() - below,
            "{line:?} in {area:?}, {above:?} and {below:?} of it faded"
        );
    }
}

#[gpui_kit::test]
fn another_bot_keeps_its_own(cx: &mut TestAppContext) {
    let user = user();
    let (ada, mcp) = bot(&user);
    add(&mcp, "Fix the login");
    let bo = user
        .call(
            "bot.create",
            json!({"name": "Bo", "look": {"colour": "#f74f8c"}}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    counted(&shell, cx, "1", "");
    toggled(&shell, cx, TASKS_HEADING);
    let folds = |cx: &mut VisualTestContext| {
        (
            expanded(cx, TASKS_HEADING).unwrap(),
            expanded(cx, AGENTS_HEADING).unwrap(),
        )
    };
    assert_eq!(folds(cx), (false, true));

    let show = |cx: &mut VisualTestContext, id: &str| {
        click(&shell, cx, flottille_window::bots::bot_row_id(id));
        until(&shell, cx, "the bot's page", |cx| {
            present(cx, flottille_window::bots::bot_page_avatar_id(id))
        });
        settle(&shell, cx);
    };
    show(cx, &bo);
    assert_eq!(folds(cx), (true, true));
    toggled(&shell, cx, AGENTS_HEADING);
    assert_eq!(folds(cx), (true, false));
    show(cx, &ada);
    assert_eq!(folds(cx), (false, true));
    // A key each: no write of one erases the other.
    eventually("both kept", || {
        kept_sections(&user, &ada) == json!([false, null])
            && kept_sections(&user, &bo) == json!([null, false])
    });
}

#[gpui_kit::test]
fn a_task_unfolds_to_its_sessions_and_a_click_on_one_opens_it(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let session = launched(&user, &mcp, id);
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    until(&shell, cx, "the task counted", |cx| {
        label(cx, format!("{TASKS_HEADING}-count")).as_deref() == Some("1")
    });
    opened(&shell, cx, TASKS_HEADING);
    assert!(!present(cx, task_session_id(id, &session)));

    click(&shell, cx, task_line_id(id));
    until(&shell, cx, "its session", |cx| {
        present(cx, task_session_id(id, &session))
    });
    assert_eq!(expanded(cx, task_line_id(id)), Some(true));
    let said = label(cx, task_session_id(id, &session)).unwrap();
    assert!(said.starts_with("Login · "), "{said}");

    click(&shell, cx, task_session_id(id, &session));
    until(&shell, cx, "the session's page", |cx| {
        !present(cx, "bot-header")
            && shell.read_with(cx, |s, cx| {
                s.main()
                    .read(cx)
                    .session_page()
                    .is_some_and(|page| page.read(cx).id() == session)
            })
    });
}

#[gpui_kit::test]
fn the_tasks_are_in_their_groups_each_with_its_count(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let to_do = add(&mcp, "Write the docs");
    let in_progress = add(&mcp, "Ship the export");
    update(&mcp, in_progress, json!({"state": "in_progress"}));
    let waiting = add(&mcp, "Pick the colours");
    update(&mcp, waiting, json!({"state": "waiting_for_you"}));
    let docs = add(&mcp, "Tidy the docs");
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    until(&shell, cx, "the tasks counted", |cx| {
        label(cx, format!("{TASKS_HEADING}-count")).as_deref() == Some("4")
    });
    opened(&shell, cx, TASKS_HEADING);
    // 3 days on, nothing moved: all are stuck but the one waiting for the user.
    user.call("test.advance", json!({"ms": 3 * 24 * 60 * 60 * 1000}))
        .unwrap();
    until(&shell, cx, "the stuck tasks", |cx| {
        label(cx, task_state_id(to_do)).as_deref() == Some("Stuck 3 days")
            && label(cx, task_state_id(in_progress)).as_deref() == Some("Stuck 3 days")
    });
    // The one in progress moves again.
    update(&mcp, in_progress, json!({"ticket": "APP-7"}));
    until(&shell, cx, "the moving task", |cx| {
        label(cx, task_line_id(in_progress)).as_deref() == Some("Ship the export · In progress")
    });
    settle(&shell, cx);
    // Its group says the state: no words of it beside.
    assert!(!present(cx, task_state_id(in_progress)));
    assert!(!present(cx, task_state_id(waiting)));
    assert_eq!(
        label(cx, task_state_id(to_do)).as_deref(),
        Some("Stuck 3 days")
    );
    // Each group under its name and its count, the oldest first in it; an empty one is not there.
    let order: [ElementId; 7] = [
        group_heading(0).into(),
        task_line_id(waiting),
        group_heading(2).into(),
        task_line_id(in_progress),
        group_heading(3).into(),
        task_line_id(to_do),
        task_line_id(docs),
    ];
    let tops: Vec<f32> = order.into_iter().map(|id| top(cx, id)).collect();
    assert!(tops.windows(2).all(|w| w[0] < w[1]), "{tops:?}");
    assert!(!present(cx, group_heading(1)));
    for (group, name, count) in [
        (0, "Waiting for you", "1"),
        (2, "In progress", "1"),
        (3, "To do", "2"),
    ] {
        let said = |cx: &mut VisualTestContext, part: &str| {
            label(cx, format!("{}-{part}", group_heading(group)))
        };
        assert_eq!(said(cx, "title").as_deref(), Some(name));
        assert_eq!(said(cx, "count").as_deref(), Some(count));
    }
}

#[gpui_kit::test]
fn what_is_to_do_is_folded_at_first_and_a_fold_is_kept_for_the_bot(cx: &mut TestAppContext) {
    let user = user();
    let (bot, mcp) = bot(&user);
    let kept = |group: &str| {
        let state = user.call("window.get", json!({})).unwrap()["state"].clone();
        state[format!("rail-section:{bot}:{group}")].clone()
    };
    // As a bot never touched.
    user.call(
        "window.set",
        json!({"key": format!("rail-section:{bot}:tasks-to-do"), "value": null}),
    )
    .unwrap();
    let to_do = add(&mcp, "Write the docs");
    let in_progress = add(&mcp, "Ship the export");
    update(&mcp, in_progress, json!({"state": "in_progress"}));
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    counted(&shell, cx, "2", "");
    assert_eq!(expanded(cx, group_heading(3)), Some(false));
    assert!(!present(cx, task_line_id(to_do)));
    assert!(present(cx, task_line_id(in_progress)));

    // A click unfolds it, over frames, and it is kept.
    let item = |id: u64| format!("bot-task-{id}-item");
    cx.update(|window, cx| window.click(group_heading(3), cx));
    let mut heights = Vec::new();
    for _ in 0..40 {
        step(&shell, cx);
        heights.push(height(cx, item(to_do)));
    }
    let full = *heights.last().unwrap();
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it unfolds: {heights:?}"
    );
    eventually("the unfolded group kept", || kept("tasks-to-do") == true);
    // And folds the others the same.
    click(&shell, cx, group_heading(2));
    assert!(!present(cx, task_line_id(in_progress)));
    assert_eq!(expanded(cx, group_heading(2)), Some(false));
    eventually("the folded group kept", || {
        kept("tasks-in-progress") == false
    });

    // Its card shows a task of a folded group: the group unfolds.
    shell.update_in(cx, |shell, window, cx| {
        shell.reveal_bot_task(in_progress, window, cx)
    });
    settle(&shell, cx);
    assert!(present(cx, task_line_id(in_progress)));
    assert!(page.read_with(cx, |p, cx| {
        p.bot_task_list().read(cx).is_unfolded(in_progress)
    }));
}

#[gpui_kit::test]
fn a_task_that_changes_state_slides_to_its_group(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let first = add(&mcp, "Ship the export");
    update(&mcp, first, json!({"state": "in_progress"}));
    let moves = add(&mcp, "Write the docs");
    let stays = add(&mcp, "Fix the login");
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    counted(&shell, cx, "3", "");
    let from = top(cx, task_line_id(moves));
    update(&mcp, moves, json!({"state": "in_progress"}));
    let mut tops = Vec::new();
    until(&shell, cx, "its group", |cx| {
        label(cx, format!("{}-count", group_heading(2))).as_deref() == Some("2")
    });
    for _ in 0..40 {
        tops.push(top(cx, task_line_id(moves)));
        step(&shell, cx);
    }
    let to = *tops.last().unwrap();
    assert!(to < from, "{tops:?} from {from}");
    assert!(tops.iter().any(|t| *t > to + 0.5), "it slides: {tops:?}");
    assert!(to < top(cx, group_heading(3)));
    assert!(top(cx, task_line_id(stays)) > top(cx, group_heading(3)));
}

#[gpui_kit::test]
fn a_task_s_line_says_its_title_whole_and_its_references_short(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let title = "SHOP-333 – Check the vault in the pipeline before each deployment of the shop";
    let id = add(&mcp, title);
    let page = "https://github.com/acme/orders-monitoring/pull/41";
    update(
        &mcp,
        id,
        json!({"state": "waiting_for_you", "ticket": "SHOP-333", "pull": page}),
    );
    let short = add(&mcp, "Pick it");
    update(&mcp, short, json!({"state": "waiting_for_you"}));
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    until(&shell, cx, "its references", |cx| {
        label(cx, task_refs_id(id)).as_deref() == Some("SHOP-333, #41")
    });
    settle(&shell, cx);
    // The key it holds is said once, under it; the title takes the lines it needs.
    assert_eq!(
        label(cx, task_title_id(id)).as_deref(),
        Some("Check the vault in the pipeline before each deployment of the shop")
    );
    let one = height(cx, task_title_id(short));
    assert!(height(cx, task_title_id(id)) > one * 1.5);
    // When it changed, at the right.
    assert_eq!(label(cx, task_changed_id(id)).as_deref(), Some("now"));
    assert!(left(cx, task_changed_id(id)) > left(cx, task_title_id(id)));
    // The bot still has its title as it gave it.
    let line = label(cx, task_line_id(id)).unwrap();
    assert!(line.starts_with(title), "{line}");
}

#[gpui_kit::test]
fn a_task_that_waits_for_someone_says_whom_and_not_in_progress(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let to_do = add(&mcp, "Write the docs");
    let waits = add(&mcp, "Ship the export");
    let whom = json!({"waits_for": ["Maya"], "why": "review of #12"});
    update(&mcp, waits, whom.clone());
    let in_progress = add(&mcp, "Fix the login");
    update(&mcp, in_progress, json!({"state": "in_progress"}));
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    opened(&shell, cx, TASKS_HEADING);
    let said = |id: u64| format!("bot-task-{id}-waits");
    until(&shell, cx, "whom it waits for", |cx| {
        label(cx, said(waits)).as_deref() == Some("Waits for Maya · review of #12")
    });
    settle(&shell, cx);
    assert!(!present(cx, task_state_id(waits)), "no state beside it");
    assert_eq!(
        label(cx, task_line_id(waits)).as_deref(),
        Some("Ship the export · Waits for Maya · review of #12")
    );
    // The mark of a session that waits for someone.
    let mark = page.read_with(cx, |p, cx| p.bot_task_list().read(cx).task_mark(waits, cx));
    assert_eq!(mark, Some(flottille_window::state::AgentState::Blocked));
    // Before what is in progress, and what is to do.
    let tops = [waits, in_progress, to_do].map(|id| top(cx, task_line_id(id)));
    assert!(tops[0] < tops[1] && tops[1] < tops[2], "{tops:?}");

    // It goes on: the line folds away.
    let under = format!("bot-task-{waits}-under-shown");
    let full = height(cx, under.clone());
    update(&mcp, waits, json!({"state": "in_progress"}));
    until(&shell, cx, "its state", |cx| {
        label(cx, task_line_id(waits)).as_deref() == Some("Ship the export · In progress")
    });
    let mut heights = Vec::new();
    for _ in 0..40 {
        heights.push(height(cx, under.clone()));
        step(&shell, cx);
    }
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it folds away: {heights:?}"
    );
    assert!(!present(cx, said(waits)));

    // It waits for the user too: they come first.
    update(&mcp, waits, whom);
    update(&mcp, waits, json!({"state": "waiting_for_you"}));
    until(&shell, cx, "the user first", |cx| {
        label(cx, task_line_id(waits)).as_deref() == Some("Ship the export · Waiting for you")
    });
    settle(&shell, cx);
    assert!(!present(cx, said(waits)));
    assert!(top(cx, task_line_id(waits)) < top(cx, task_line_id(in_progress)));
}

#[gpui_kit::test]
fn the_names_a_task_waits_for_stay_whole_and_what_for_is_cut(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let why = "review of the export of the invoices, its tests and the docs that go with it";
    let short = add(&mcp, "Ship the export");
    update(&mcp, short, json!({"waits_for": ["Maya"], "why": why}));
    let long = add(&mcp, "Fix the login");
    let names = ["Maya Lindqvist", "Noor El Amrani", "Sam Oyelaran", "Ines"];
    update(&mcp, long, json!({"waits_for": names, "why": why}));
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    opened(&shell, cx, TASKS_HEADING);
    let part = |id: u64, part: &str| format!("bot-task-{id}-waits{part}");
    until(&shell, cx, "whom they wait for", |cx| {
        present(cx, part(short, "")) && present(cx, part(long, ""))
    });
    settle(&shell, cx);
    for id in [short, long] {
        let line = bounds_of(cx, task_line_id(id));
        for (held, least) in [("-names", 30.), ("-why", 60.)] {
            let drawn = bounds_of(cx, part(id, held));
            assert!(
                f32::from(drawn.right()) <= f32::from(line.right()) + 0.5,
                "{held} of {id}: {drawn:?} outside {line:?}"
            );
            assert!(f32::from(drawn.size.width) >= least, "{held}: {drawn:?}");
        }
    }
    // One line for one name, the words beside it; several names wrap, never cut.
    let beside = bounds_of(cx, part(short, "-why"));
    let name = bounds_of(cx, part(short, "-names"));
    assert_eq!(beside.origin.y, name.origin.y);
    let one = height(cx, part(short, "-names"));
    assert!(height(cx, part(long, "-names")) > one * 1.5);
    assert!((height(cx, part(long, "-why")) - one).abs() < 1.);
}

#[gpui_kit::test]
fn a_task_done_is_not_in_the_rail(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let done = add(&mcp, "Fix the login");
    let open = add(&mcp, "Ship the export");
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    until(&shell, cx, "the tasks counted", |cx| {
        label(cx, format!("{TASKS_HEADING}-count")).as_deref() == Some("2")
    });
    opened(&shell, cx, TASKS_HEADING);
    let full = height(cx, task_line_id(done));

    update(
        &mcp,
        done,
        json!({"state": "done", "proof": "https://forge.example/app/pull/7"}),
    );
    // It folds away, then is gone, and the count follows.
    until(&shell, cx, "it starts to go", |cx| {
        height(cx, format!("bot-task-{done}-item")) < full
    });
    let mut heights = Vec::new();
    for _ in 0..40 {
        heights.push(height(cx, format!("bot-task-{done}-item")));
        step(&shell, cx);
    }
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it folds away: {heights:?}"
    );
    assert!(!present(cx, task_line_id(done)));
    assert!(present(cx, task_line_id(open)));
    assert_eq!(
        label(cx, format!("{TASKS_HEADING}-count")).as_deref(),
        Some("1")
    );
}

#[gpui_kit::test]
fn nothing_of_the_tasks_is_at_the_top_of_the_conversation_and_no_tasks_entry(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    until(&shell, cx, "the task counted", |cx| {
        label(cx, format!("{TASKS_HEADING}-count")).as_deref() == Some("1")
    });
    // No list above the messages: the task is in the rail alone.
    assert!(!present(cx, "bot-tasks"));
    assert!(!present(cx, "bot-tasks-shown"));
    opened(&shell, cx, TASKS_HEADING);
    let line = cx.update(|window, _| window.find(task_line_id(id)).bounds());
    let rail = cx.update(|window, _| window.find("session-rail").bounds());
    assert!(line.origin.x >= rail.origin.x, "the line is in the rail");

    // The "⋯" has no Tasks.
    click(&shell, cx, flottille_window::bots::bot_menu_id());
    assert!(present(cx, flottille_window::bots::bot_work_entry_id()));
    assert!(!present(cx, "bot-menu-tasks"));
}

#[gpui_kit::test]
fn the_rail_closes_and_opens_and_is_remembered_for_the_bot(cx: &mut TestAppContext) {
    let user = user();
    let (id, mcp) = bot(&user);
    add(&mcp, "Fix the login");
    add(&mcp, "Ship the export");
    let other = user
        .call(
            "bot.create",
            json!({"name": "Bo", "look": {"colour": "#f74f8c"}}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    until(&shell, cx, "the tasks counted", |cx| {
        label(cx, format!("{TASKS_HEADING}-count")).as_deref() == Some("2")
    });
    let open = width(cx, "session-rail");
    assert!(open > 200., "{open}");
    assert_eq!(
        label(cx, rail_toggle_id()).as_deref(),
        Some("Hide the rail")
    );
    assert_eq!(expanded(cx, rail_toggle_id()), Some(true));
    assert_eq!(
        width(cx, rail_toggle_counts_id()),
        0.,
        "no count while it is open"
    );

    // It closes over frames, its column narrowing to nothing, and the toggle says what it holds.
    cx.update(|window, cx| window.click(rail_toggle_id(), cx));
    let mut widths = Vec::new();
    for _ in 0..30 {
        step(&shell, cx);
        widths.push(width(cx, "session-rail"));
    }
    assert!(
        widths.iter().any(|w| *w > 0. && *w < open),
        "it closes over frames: {widths:?}"
    );
    assert_eq!(widths.last(), Some(&0.), "{widths:?}");
    // Closed, nothing of it is drawn: no frame is asked for what no one sees.
    assert!(!present(cx, TASKS_HEADING));
    assert_eq!(
        label(cx, rail_toggle_id()).as_deref(),
        Some("Show the rail")
    );
    assert_eq!(expanded(cx, rail_toggle_id()), Some(false));
    assert_eq!(
        label(cx, rail_toggle_counts_id()).as_deref(),
        Some("2 tasks")
    );
    assert!(width(cx, rail_toggle_counts_id()) > 0.);
    // Kept for this bot by the daemon, beside the sidebar's folds.
    eventually("the rail kept closed", || {
        user.call("window.get", json!({})).unwrap()["state"][format!("rail:{id}")] == false
    });

    // Another bot's rail is open; this one's is still closed when its page comes back.
    click(&shell, cx, flottille_window::bots::bot_row_id(&other));
    until(&shell, cx, "the other bot's page", |cx| {
        present(cx, flottille_window::bots::bot_page_avatar_id(&other))
    });
    settle(&shell, cx);
    assert_eq!(width(cx, "session-rail"), open);
    click(&shell, cx, flottille_window::bots::bot_row_id(&id));
    until(&shell, cx, "the bot's page again", |cx| {
        present(cx, flottille_window::bots::bot_page_avatar_id(&id))
    });
    settle(&shell, cx);
    assert_eq!(width(cx, "session-rail"), 0.);

    // And opens again.
    cx.update(|window, cx| window.click(rail_toggle_id(), cx));
    settle(&shell, cx);
    assert_eq!(width(cx, "session-rail"), open);
    assert_eq!(width(cx, rail_toggle_counts_id()), 0.);
    eventually("the rail kept open", || {
        user.call("window.get", json!({})).unwrap()["state"][format!("rail:{id}")] == true
    });
}

#[gpui_kit::test]
fn a_narrower_window_has_the_rail_as_the_session_s_drawer(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    add(&mcp, "Fix the login");
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(1000.), px(1200.)));
    let page = its_page(&shell, cx);
    assert!(!present(cx, "session-rail"), "no column");
    assert!(!page.read_with(cx, |page, cx| page.drawer().read(cx).is_open()));

    click(&shell, cx, rail_toggle_id());
    assert!(page.read_with(cx, |page, cx| page.drawer().read(cx).is_open()));
    until(&shell, cx, "the tasks in the drawer", |cx| {
        label(cx, format!("{TASKS_HEADING}-count")).as_deref() == Some("1")
    });
    settle(&shell, cx);
    // The same rule there: both unfolded, inside the drawer.
    assert_eq!(expanded(cx, TASKS_HEADING), Some(true));
    assert_eq!(expanded(cx, AGENTS_HEADING), Some(true));
    assert!(height(cx, TASKS_AREA) > 0.);
    no_agent_said(&shell, cx);
}

#[gpui_kit::test]
fn the_bot_s_agent_is_in_its_rail_by_its_name_and_leaves_when_it_ends(cx: &mut TestAppContext) {
    let user = user();
    let (id, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    opened(&shell, cx, AGENTS_HEADING);
    no_agent_said(&shell, cx);

    let asked = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Find the CSV writer",
            "brief": "Read the export code and say where the CSV is written."}),
    );
    assert!(!asked.error, "{}", asked.text);
    let child = user.call("agent.tree", json!({"agent": id})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["agent"]["id"].as_str().unwrap().to_owned())
        .find(|agent| *agent != id)
        .expect("its agent in its tree");
    let row = format!("rail-agent-{child}");
    until(&shell, cx, "its row", |cx| present(cx, row.clone()));
    settle(&shell, cx);
    assert_eq!(
        label(cx, format!("rail-name-{child}")).as_deref(),
        Some("Find the CSV writer")
    );
    assert_eq!(
        label(cx, format!("{AGENTS_HEADING}-count")).as_deref(),
        Some("1")
    );
    // The bot's own row is not there.
    assert!(!present(cx, format!("rail-agent-{id}")));
    // Its "⋯": open its conversation, stop it. A click on it opens its menu, never the agent.
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    let more = format!("rail-agent-more-{child}");
    assert!(present(cx, more.clone()));
    click(&shell, cx, more);
    assert_eq!(page.read_with(cx, |p, _| p.shown().to_owned()), id);

    // It ends: its row folds away and the count follows.
    std::fs::write(user.path("fake/release"), "").unwrap();
    let item = format!("rail-agent-item-{child}");
    let full = height(cx, item.clone());
    until(&shell, cx, "its row starts to go", |cx| {
        height(cx, item.clone()) < full
    });
    let mut heights = Vec::new();
    for _ in 0..40 {
        heights.push(height(cx, item.clone()));
        step(&shell, cx);
    }
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it folds away: {heights:?}"
    );
    assert!(!present(cx, row));
    assert_eq!(
        label(cx, format!("{AGENTS_HEADING}-count")).as_deref(),
        Some("")
    );
}

fn left(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| f32::from(window.find(id).bounds().origin.x))
}

fn bounds_of(
    cx: &mut VisualTestContext,
    id: impl Into<ElementId>,
) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    let id = id.into();
    cx.update(|window, _| window.find(id).bounds())
}

#[gpui_kit::test]
fn a_rail_kept_closed_is_never_drawn_open_at_the_start(cx: &mut TestAppContext) {
    let user = user();
    let (id, mcp) = bot(&user);
    add(&mcp, "Fix the login");
    user.call(
        "window.set",
        json!({"key": format!("rail:{id}"), "value": false}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    // From its first frame on, its column has no width.
    let mut widths = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !present(cx, "bot-header") {
        assert!(Instant::now() < deadline, "the bot's page never came");
        step(&shell, cx);
        widths.push(width(cx, "session-rail"));
    }
    for _ in 0..60 {
        step(&shell, cx);
        widths.push(width(cx, "session-rail"));
    }
    assert!(widths.iter().all(|w| *w == 0.), "{widths:?}");
    assert_eq!(
        label(cx, rail_toggle_id()).as_deref(),
        Some("Show the rail")
    );
}

#[gpui_kit::test]
fn another_window_s_write_never_erases_the_bot_s_rail(cx: &mut TestAppContext) {
    let user = user();
    let (id, _) = bot(&user);
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    click(&shell, cx, rail_toggle_id());
    eventually("the rail kept closed", || {
        user.call("window.get", json!({})).unwrap()["state"][format!("rail:{id}")] == false
    });
    // Another window writes the sidebar's folds, as it does at each fold: the rail stays closed.
    user.call(
        "window.set",
        json!({"key": "sidebar", "value": {"projects": {"app": false}}}),
    )
    .unwrap();
    let state = user.call("window.get", json!({})).unwrap()["state"].clone();
    assert_eq!(state[format!("rail:{id}")], false, "{state}");
    // And this window's sidebar write carries no rail of a bot.
    assert!(state["sidebar"].get("rails").is_none(), "{state}");
}

#[gpui_kit::test]
fn a_session_the_bot_leads_and_its_agent_are_none_of_the_bot_s_agents(cx: &mut TestAppContext) {
    let user = user();
    let (id, mcp) = bot(&user);
    let task = add(&mcp, "Fix the login");
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task, "title": "Login tests",
            "brief": "Check the login tests."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let at = answer.text.find("(agent ").unwrap();
    let led = answer.text[at + 7..at + 19].to_owned();
    // The session it leads started an agent of its own.
    eventually("the session's agent", || {
        user.call("agent.tree", json!({"agent": led})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["agent"]["title"] == "Its tests")
    });
    let _ = id;
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    opened(&shell, cx, AGENTS_HEADING);
    settle(&shell, cx);
    no_agent_said(&shell, cx);
    assert_eq!(
        label(cx, format!("{AGENTS_HEADING}-count")).as_deref(),
        Some("")
    );
    // Once its tasks are read: the toggle counts the same.
    until(&shell, cx, "the toggle counting its task alone", |cx| {
        label(cx, rail_toggle_counts_id()).as_deref() == Some("1 task")
    });
    let found = cx.update(|window, _| {
        window.try_find_by_label("Its tests").is_some()
            || window.try_find_by_label("Login tests").is_some()
    });
    assert!(
        !found,
        "neither the session it leads nor its agent is listed"
    );
    std::fs::write(user.path("fake/release"), "").unwrap();
}

#[gpui_kit::test]
fn a_task_s_session_row_says_two_lines_whole_inside_the_rail(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let task = add(&mcp, "Fix the login");
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task,
            "title": "Fix the login redirect that sends users to the home page: they asked for another",
            "brief": "Fix the login."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let session = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| {
            agent["title"]
                .as_str()
                .is_some_and(|t| t.starts_with("Fix the login redirect"))
        })
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    opened(&shell, cx, TASKS_HEADING);
    until(&shell, cx, "its line", |cx| present(cx, task_line_id(task)));
    settle(&shell, cx);
    click(&shell, cx, task_line_id(task));
    let row = task_session_id(task, &session);
    until(&shell, cx, "its session's row", |cx| {
        present(cx, row.clone())
    });
    settle(&shell, cx);
    // At rest, no mark, as the prototype's.
    let mark = ElementId::NamedChild(Arc::new(row.clone()), "mark-shown".into());
    until(&shell, cx, "its session at rest", |cx| {
        height(cx, mark.clone()) == 0.
    });
    let title = ElementId::NamedChild(Arc::new(row.clone()), "title".into());
    let facts = ElementId::NamedChild(Arc::new(row.clone()), "facts".into());
    // Its short title, then what it runs on and its state, below it.
    let said = label(cx, facts.clone()).unwrap();
    assert!(said.starts_with("app · "), "{said}");
    assert!(top(cx, title.clone()) < top(cx, facts.clone()));
    assert_eq!(
        label(cx, title.clone()).as_deref(),
        Some("Fix the login redirect that sends users to the home page")
    );
    // Nothing of it clipped: both lines inside the rail.
    let rail = bounds_of(cx, "session-rail");
    for part in [title, facts] {
        let b = bounds_of(cx, part.clone());
        assert!(
            f32::from(b.origin.x + b.size.width)
                <= f32::from(rail.origin.x + rail.size.width) + 0.5,
            "{part:?}: {b:?} outside {rail:?}"
        );
    }
}

#[gpui_kit::test]
fn a_long_project_name_gives_way_before_the_pull_request(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let task = add(&mcp, "Fix the login");
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    opened(&shell, cx, TASKS_HEADING);
    until(&shell, cx, "its line", |cx| present(cx, task_line_id(task)));
    settle(&shell, cx);
    // Its session, in a project whose name is longer than the rail, has a pull request.
    page.update(cx, |p, cx| {
        let token = p.token().unwrap();
        let tasks = flottille_window::bot_tasks::Tasks::of(&json!({"open": [{
            "id": task, "title": "Fix the login", "state": "in_progress", "sessions": [{
                "id": "s9", "title": "Fix the login", "state": "idle",
                "project": "the-project-whose-name-is-far-longer-than-any-rail-is-wide",
                "model": "a-model-with-a-long-name",
                "pull_request": {"key": "#7", "state": "open",
                    "url": "https://forge.example/app/pull/7"}
            }]
        }], "history": []}));
        p.apply(token, SessionUpdate::BotTasks(tasks), cx)
    });
    settle(&shell, cx);
    click(&shell, cx, task_line_id(task));
    let row = task_session_id(task, "s9");
    until(&shell, cx, "its session's row", |cx| {
        present(cx, row.clone())
    });
    settle(&shell, cx);
    let pull = ElementId::NamedChild(Arc::new(row.clone()), "pull".into());
    until(&shell, cx, "its pull request", |cx| {
        present(cx, pull.clone())
    });
    settle(&shell, cx);
    let rail = bounds_of(cx, "session-rail");
    let b = bounds_of(cx, pull);
    let parts: Vec<String> = ["facts", "project"]
        .into_iter()
        .map(|part| {
            let id = ElementId::NamedChild(Arc::new(row.clone()), part.into());
            format!("{part}: {:?}", bounds_of(cx, id))
        })
        .collect();
    assert!(
        f32::from(b.size.width) > 0.
            && f32::from(b.origin.x + b.size.width)
                <= f32::from(rail.origin.x + rail.size.width) + 0.5,
        "the pull request {b:?} outside {rail:?}: {parts:?}"
    );
}

#[gpui_kit::test]
fn a_task_s_session_detached_folds_away_and_attached_again_unfolds(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let task = add(&mcp, "Fix the login");
    let session = launched(&user, &mcp, task);
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    opened(&shell, cx, TASKS_HEADING);
    until(&shell, cx, "its line", |cx| present(cx, task_line_id(task)));
    settle(&shell, cx);
    click(&shell, cx, task_line_id(task));
    let item = format!("bot-task-{task}-item-{session}");
    until(&shell, cx, "its session", |cx| {
        height(cx, item.clone()) > 0.
    });
    settle(&shell, cx);
    let full = height(cx, item.clone());

    let detached = mcp.call(
        "bot_task",
        json!({"action": "detach", "task": task, "sessions": [session]}),
    );
    assert!(!detached.error, "{}", detached.text);
    until(&shell, cx, "it starts to go", |cx| {
        height(cx, item.clone()) < full
    });
    let mut heights = Vec::new();
    for _ in 0..40 {
        heights.push(height(cx, item.clone()));
        step(&shell, cx);
    }
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it folds away: {heights:?}"
    );
    assert!(!present(cx, task_session_id(task, &session)));

    let attached = mcp.call(
        "bot_task",
        json!({"action": "attach", "task": task, "sessions": [session]}),
    );
    assert!(!attached.error, "{}", attached.text);
    until(&shell, cx, "it comes back", |cx| present(cx, item.clone()));
    let mut heights = Vec::new();
    for _ in 0..40 {
        heights.push(height(cx, item.clone()));
        step(&shell, cx);
    }
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it unfolds: {heights:?}"
    );
    assert!(present(cx, task_session_id(task, &session)));
}

#[gpui_kit::test]
fn a_task_done_while_unfolded_folds_away_with_its_sessions(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let task = add(&mcp, "Fix the login");
    let session = launched(&user, &mcp, task);
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    opened(&shell, cx, TASKS_HEADING);
    until(&shell, cx, "its line", |cx| present(cx, task_line_id(task)));
    settle(&shell, cx);
    click(&shell, cx, task_line_id(task));
    until(&shell, cx, "its session", |cx| {
        present(cx, task_session_id(task, &session))
    });
    settle(&shell, cx);
    let item = format!("bot-task-{task}-item");
    let full = height(cx, item.clone());

    update(
        &mcp,
        task,
        json!({"state": "done", "proof": "https://forge.example/app/pull/7"}),
    );
    until(&shell, cx, "it starts to go", |cx| {
        height(cx, item.clone()) < full
    });
    let mut heights = Vec::new();
    for _ in 0..40 {
        heights.push(height(cx, item.clone()));
        step(&shell, cx);
    }
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it folds away: {heights:?}"
    );
    assert!(!present(cx, task_line_id(task)));
    assert!(!present(cx, task_session_id(task, &session)));
    assert!(present(cx, flottille_window::bot_tasks::no_task_id()));
}

#[gpui_kit::test]
fn a_click_on_a_task_s_card_opens_the_rail_unfolds_and_rings_its_task(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let task = add(&mcp, "Fix the login");
    launched(&user, &mcp, task);
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    let card = flottille_window::bot_tasks::card_id(task);
    until(&shell, cx, "its card", |cx| present(cx, card.clone()));
    settle(&shell, cx);
    assert_eq!(
        label(cx, flottille_window::bot_tasks::card_rail_id(task)).as_deref(),
        Some("in the rail")
    );
    // Its Tasks folded, the rail closed.
    click(&shell, cx, TASKS_HEADING);
    assert_eq!(expanded(cx, TASKS_HEADING), Some(false));
    click(&shell, cx, rail_toggle_id());
    assert_eq!(width(cx, "session-rail"), 0.);

    // A click on the card, away from its sessions' rows, which open their pages.
    click(&shell, cx, flottille_window::bot_tasks::card_rail_id(task));
    assert!(width(cx, "session-rail") > 200.);
    assert_eq!(expanded(cx, TASKS_HEADING), Some(true));
    assert_eq!(expanded(cx, task_line_id(task)), Some(true));
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    let ringing = |cx: &mut VisualTestContext| {
        page.read_with(cx, |p, cx| p.bot_task_list().read(cx).is_ringing(task))
    };
    // It rings for a while, then rests.
    cx.update(|window, cx| window.click(flottille_window::bot_tasks::card_rail_id(task), cx));
    step(&shell, cx);
    assert!(ringing(cx));
    for _ in 0..120 {
        step(&shell, cx);
    }
    assert!(!ringing(cx));
}

#[gpui_kit::test]
fn what_a_task_s_line_says_under_its_title_starts_at_the_title_s_edge(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let waits = add(&mcp, "Write the docs");
    let whom = json!({"waits_for": ["Maya"], "why": "an answer", "ticket": "APP-13"});
    update(&mcp, waits, whom);
    let held = add(&mcp, "Fix the login");
    update(&mcp, held, json!({"ticket": "APP-12"}));
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    opened(&shell, cx, TASKS_HEADING);
    until(&shell, cx, "its ticket", |cx| {
        label(cx, task_refs_id(held)).as_deref() == Some("APP-12")
            && label(cx, task_refs_id(waits)).as_deref() == Some("APP-13")
    });
    settle(&shell, cx);
    let edge = left(cx, task_title_id(held));
    let whom = left(cx, format!("bot-task-{waits}-waits"));
    for said in [whom, left(cx, task_refs_id(held))] {
        assert!((said - edge).abs() < 0.5, "{said} vs {edge}");
    }
    // One line under the title: whom it waits for, then its ticket.
    let names = bounds_of(cx, format!("bot-task-{waits}-waits"));
    let ticket = bounds_of(cx, task_refs_id(waits));
    assert!(ticket.left() >= names.right(), "{names:?} {ticket:?}");
    assert!(ticket.top() < names.bottom(), "{names:?} {ticket:?}");
}

#[gpui_kit::test]
fn a_task_in_progress_turns_its_spinner(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let task = add(&mcp, "Fix the login");
    update(&mcp, task, json!({"state": "in_progress"}));
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    opened(&shell, cx, TASKS_HEADING);
    until(&shell, cx, "its state", |cx| {
        label(cx, task_line_id(task)).as_deref() == Some("Fix the login · In progress")
    });
    settle(&shell, cx);
    let mark = page.read_with(cx, |p, cx| p.bot_task_list().read(cx).task_mark(task, cx));
    assert_eq!(mark, Some(flottille_window::state::AgentState::Running));
}

#[gpui_kit::test]
fn the_counts_stand_beside_the_toggle_of_a_narrower_window(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    add(&mcp, "Fix the login");
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(1000.), px(1200.)));
    its_page(&shell, cx);
    until(&shell, cx, "the counts", |cx| {
        label(cx, rail_toggle_counts_id()).as_deref() == Some("1 task")
    });
    settle(&shell, cx);
    assert!(width(cx, rail_toggle_counts_id()) > 0.);
}

#[gpui_kit::test]
fn every_task_s_title_starts_on_one_line_whatever_its_state(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let stuck = add(&mcp, "Write the docs");
    let waiting = add(&mcp, "Pick the colours");
    update(&mcp, waiting, json!({"state": "waiting_for_you"}));
    user.call("test.advance", json!({"ms": 3 * 24 * 60 * 60 * 1000}))
        .unwrap();
    let in_progress = add(&mcp, "Ship the export");
    update(&mcp, in_progress, json!({"state": "in_progress"}));
    let to_do = add(&mcp, "Tidy the logs");
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    opened(&shell, cx, TASKS_HEADING);
    until(&shell, cx, "the four states", |cx| {
        label(cx, task_state_id(stuck)).as_deref() == Some("Stuck 3 days")
            && present(cx, task_line_id(in_progress))
            && present(cx, task_line_id(to_do))
    });
    settle(&shell, cx);
    let lefts: Vec<f32> = [waiting, stuck, in_progress, to_do]
        .iter()
        .map(|id| left(cx, flottille_window::bot_tasks::task_title_id(*id)))
        .collect();
    assert!(
        lefts.windows(2).all(|w| (w[0] - w[1]).abs() < 0.5),
        "{lefts:?}"
    );
}

#[gpui_kit::test]
fn a_task_shown_from_its_card_is_scrolled_into_sight_once_its_fold_ended(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    // Many tasks: they are taller than their section.
    let ids: Vec<u64> = (1..=14)
        .map(|n| add(&mcp, &format!("Task number {n}")))
        .collect();
    let last = *ids.last().unwrap();
    launched(&user, &mcp, last);
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(1280.), px(500.)));
    its_page(&shell, cx);
    let card = flottille_window::bot_tasks::card_rail_id(last);
    until(&shell, cx, "its card", |cx| present(cx, card.clone()));
    settle(&shell, cx);
    // Tasks folded: the click unfolds them, then they scroll to the task.
    click(&shell, cx, TASKS_HEADING);
    assert_eq!(expanded(cx, TASKS_HEADING), Some(false));
    cx.update(|window, cx| window.click(card.clone(), cx));
    // The rows unfold one after another, then the rail moves, over two seconds at most.
    let mut tops = Vec::new();
    for _ in 0..120 {
        step(&shell, cx);
        if present(cx, task_line_id(last)) {
            tops.push(top(cx, task_line_id(last)));
        }
    }
    let rail = bounds_of(cx, TASKS_AREA);
    let line = bounds_of(cx, task_line_id(last));
    assert!(
        f32::from(line.origin.y) >= f32::from(rail.origin.y)
            && f32::from(line.origin.y + line.size.height)
                <= f32::from(rail.origin.y + rail.size.height),
        "{line:?} outside {rail:?}"
    );
    // It moved there over frames, not at once.
    let distinct: std::collections::BTreeSet<i64> =
        tops.iter().map(|t| (*t * 10.) as i64).collect();
    assert!(distinct.len() > 2, "{tops:?}");
}

/// Holds for the user the request `number` of the bot `id` (to read `path`), as its gate does, with
/// the notification that lights the dot of the bot's row.
fn holds(user: &User, id: &str, number: u64, path: &str) {
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(5)).unwrap();
    store
        .execute(
            "INSERT INTO approval_requests (number, agent, call_key, tool, arguments, shown, \
             reasons, sensitive, identity, held_by, forwards, state, created_at, kind, says) \
             VALUES (?1, ?2, ?3, 'fs_read', ?4, ?4, '[]', 1, ?3, 'user', '[]', 'pending', \
             1790000000000, 'call', '[]')",
            rusqlite::params![
                number,
                id,
                format!("held-{number}"),
                json!({"path": path}).to_string()
            ],
        )
        .unwrap();
    store
        .execute(
            "INSERT INTO notifications (source, at, kind, session, title, excerpt) \
             VALUES (?1, 1797940000000, 'request', ?2, ?3, ?4)",
            rusqlite::params![
                format!("request:{number}"),
                id,
                format!("Request #{number} waits for you"),
                format!("Read {path}")
            ],
        )
        .unwrap();
}

/// `id` is drawn whole inside the bot's rail.
fn in_the_rail(cx: &mut VisualTestContext, id: &str) {
    let (rail, at) = (bounds_of(cx, "session-rail"), bounds_of(cx, id.to_owned()));
    assert!(
        at.left() >= rail.left() && at.right() <= rail.right(),
        "{id} {at:?} beside {rail:?}"
    );
    assert!(
        at.top() >= rail.top() && at.bottom() <= rail.bottom(),
        "{id} {at:?} out of {rail:?}"
    );
}

/// Another page than the bot's, once its row says that it needs the user.
fn away_once_it_waits(shell: &Entity<Shell>, cx: &mut VisualTestContext, said: &str) {
    until(shell, cx, "its notification is read", |cx| {
        shell.read_with(cx, |shell, _| {
            (shell.bell_items().iter()).any(|(_, item)| item.label.contains(said))
        })
    });
    shell.update_in(cx, |shell, window, cx| {
        shell.open(
            flottille_window::shell::Selection::Project("app".into()),
            window,
            cx,
        )
    });
    settle(shell, cx);
    assert!(!present(cx, "bot-header"));
}

#[gpui_kit::test]
fn a_bot_s_requests_wait_in_its_rail(cx: &mut TestAppContext) {
    let user = user();
    let (id, mcp) = bot(&user);
    add(&mcp, "Fix the login");
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    counted(&shell, cx, "1", "");
    assert!(!present(cx, "rail-waiting"), "nothing waits");

    // It unfolds over frames as the first comes.
    holds(&user, &id, 1, ".env");
    page.update(cx, |page, cx| page.read_again(cx));
    until(&shell, cx, "the section", |cx| {
        height(cx, "rail-waiting-presence") > 0.
    });
    let mut heights = Vec::new();
    for _ in 0..40 {
        heights.push(height(cx, "rail-waiting-presence"));
        step(&shell, cx);
    }
    let full = height(cx, "rail-waiting-presence");
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it unfolds: {heights:?}"
    );
    // The session's section, its card and its buttons, under Tasks and Agents, at the rail's bottom.
    assert_eq!(
        label(cx, "rail-waiting-heading-title").as_deref(),
        Some("Waiting for you")
    );
    for part in ["rail-waiting", "deny-1", "allow-1"] {
        in_the_rail(cx, part);
    }
    assert!(top(cx, "rail-waiting") > top(cx, AGENTS_HEADING));
    let rail = bounds_of(cx, "session-rail");
    let under = f32::from(rail.bottom() - bounds_of(cx, "rail-waiting").bottom());
    assert!((0. ..=16.).contains(&under), "{under} under it");
    // None above the composer.
    assert!(!present(cx, "bot-waiting"));
    assert!(bounds_of(cx, "session-column").right() <= bounds_of(cx, "rail-waiting").left());

    // A second one, in a low window: every heading stays in sight, what waits scrolls.
    holds(&user, &id, 2, "secrets.toml");
    page.update(cx, |page, cx| page.read_again(cx));
    until(&shell, cx, "the second card", |cx| present(cx, "allow-2"));
    settle(&shell, cx);
    for tall in [480., 720.] {
        cx.simulate_resize(size(px(1280.), px(tall)));
        settle(&shell, cx);
        for part in [
            TASKS_HEADING,
            AGENTS_HEADING,
            "rail-waiting-heading",
            "rail-waiting",
        ] {
            in_the_rail(cx, part);
        }
        assert!(
            bounds_of(cx, AGENTS_HEADING).bottom() <= bounds_of(cx, "rail-waiting").top(),
            "{tall}"
        );
    }
    cx.simulate_resize(size(px(1280.), px(1600.)));
    settle(&shell, cx);

    // Answered there, each folds away, and the section with the last.
    for number in [1, 2] {
        click(&shell, cx, format!("deny-{number}"));
        until(&shell, cx, "the card gone", |cx| {
            !present(cx, format!("deny-{number}"))
        });
    }
    until(&shell, cx, "the section folded away", |cx| {
        !present(cx, "rail-waiting")
    });
    let listed = user.call("approval.list", json!({})).unwrap();
    assert_eq!(listed["requests"], json!([]), "{listed}");
}

/// #2767: what a run of the bot's routine asks leave for is on the bot's page, whatever the bot
/// does, naming the routine; the run has no line of the sidebar.
#[gpui_kit::test]
fn what_a_run_asks_is_in_its_bot_s_rail_naming_its_routine(cx: &mut TestAppContext) {
    let user = user();
    std::fs::write(user.path("work/app/.env"), "KEY=1\n").unwrap();
    let (id, mcp) = bot(&user);
    let made = mcp.call(
        "routine",
        json!({"action": "create", "name": "The key", "schedule": "every day 07:00",
            "prompt": "Check that the signing key is there"}),
    );
    assert!(!made.error, "{}", made.text);
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);

    let run = user
        .call("routine.run", json!({"routine": "The key"}))
        .unwrap();
    let session = run["run"]["session"].as_str().unwrap().to_owned();

    eventually("its request", || {
        let listed = user.call("approval.list", json!({"tree": id})).unwrap();
        listed["requests"].as_array().unwrap().len() == 1
    });
    let listed = user.call("approval.list", json!({"tree": id})).unwrap();
    let number = listed["requests"][0]["number"].as_u64().unwrap();
    until(&shell, cx, "the card", |cx| {
        present(cx, format!("allow-{number}"))
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, format!("approval-routine-{number}")).as_deref(),
        Some("For its routine “The key”")
    );
    in_the_rail(cx, &format!("approval-routine-{number}"));
    until(&shell, cx, "the run known to need the user", |cx| {
        shell.read_with(cx, |shell, _| {
            shell
                .snapshot()
                .session(&session)
                .is_some_and(|row| row.mark == Some(flottille_window::state::AgentState::NeedsYou))
        })
    });
    settle(&shell, cx);
    shell.read_with(cx, |shell, _| {
        let live = shell.snapshot().live_sessions_of("app");
        assert!(live.iter().all(|row| row.id != session), "{live:?}");
    });
    // Its notification is the bot's: its row needs the user, and opens the bot's page.
    until(&shell, cx, "its notification", |cx| {
        shell.read_with(cx, |shell, _| {
            (shell.bell_items().iter())
                .any(|(_, item)| item.kind == "request" && item.session.as_deref() == Some(&id))
        })
    });

    // What the bot asks the user for it names the routine over the bot's own words.
    let asked = mcp.call(
        "ask",
        json!({"question": "Make a new key?", "run": session}),
    );
    assert!(!asked.error, "{}", asked.text);
    let tree = user.call("agent.tree", json!({"agent": id})).unwrap();
    let seq = tree["agents"][0]["questions"][0]["seq"].as_u64().unwrap();
    until(&shell, cx, "the question's card", |cx| {
        present(cx, format!("ask-{seq}-question-routine"))
    });
    assert_eq!(
        label(cx, format!("ask-{seq}-question-routine")).as_deref(),
        Some("For its routine “The key”")
    );
}

#[gpui_kit::test]
fn a_closed_rail_says_that_something_waits(cx: &mut TestAppContext) {
    use flottille_window::bots::rail_toggle_waiting_id as mark;
    let user = user();
    let (id, mcp) = bot(&user);
    add(&mcp, "Fix the login");
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    click(&shell, cx, rail_toggle_id());
    assert!(!present(cx, mark()), "nothing waits");

    holds(&user, &id, 1, ".env");
    page.update(cx, |page, cx| page.read_again(cx));
    until(&shell, cx, "the mark of the closed rail", |cx| {
        present(cx, mark())
    });
    settle(&shell, cx);
    assert_eq!(label(cx, mark()).as_deref(), Some("Waiting for you"));
    assert_eq!(width(cx, "session-rail"), 0., "it stays closed");

    // Open, the section says it, once.
    click(&shell, cx, rail_toggle_id());
    assert!(!present(cx, mark()));
    in_the_rail(cx, "allow-1");

    // As a drawer in a narrower window: the same.
    cx.simulate_resize(size(px(1000.), px(1200.)));
    settle(&shell, cx);
    assert!(present(cx, mark()));
    assert!(!present(cx, "allow-1"));
    click(&shell, cx, rail_toggle_id());
    assert!(page.read_with(cx, |page, cx| page.drawer().read(cx).is_open()));
    assert!(!present(cx, mark()));
    assert!(present(cx, "allow-1"));
    click(&shell, cx, "deny-1");
    until(&shell, cx, "nothing waits", |cx| {
        !present(cx, "rail-waiting")
    });
    page.update(cx, |page, cx| {
        page.drawer().clone().update(cx, |d, cx| d.close(cx))
    });
    settle(&shell, cx);
    assert!(!present(cx, mark()));
}

#[gpui_kit::test]
fn the_row_s_click_brings_the_card_in_sight_in_the_rail(cx: &mut TestAppContext) {
    let user = user();
    let (id, mcp) = bot(&user);
    add(&mcp, "Fix the login");
    // Kept before the window reads its notifications: written beside the daemon, it tells no one.
    holds(&user, &id, 1, ".env");
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    // Its rail closed by the user, another page in front.
    click(&shell, cx, rail_toggle_id());
    assert_eq!(width(cx, "session-rail"), 0.);
    away_once_it_waits(&shell, cx, "Request #1");

    let row = flottille_window::bots::bot_row_id(&id);
    let lit = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        let page = shell.read_with(cx, |s, cx| s.main().read(cx).session_page().cloned());
        page.is_some_and(|page| {
            let waiting = page.read_with(cx, |page, cx| page.waiting(cx));
            waiting.read_with(cx, |waiting, _| waiting.pointed() == Some(1))
        })
    };
    cx.update(|window, cx| window.click(row.clone(), cx));
    until(&shell, cx, "its card, lit", |cx| lit(&shell, cx));
    settle(&shell, cx);
    in_the_rail(cx, "allow-1");
    // The rail is open for the bot, as if the user had opened it.
    eventually("the rail kept open", || {
        user.call("window.get", json!({})).unwrap()["state"][format!("rail:{id}")] == true
    });

    // In a narrower window, its drawer opens.
    cx.simulate_resize(size(px(1000.), px(1200.)));
    settle(&shell, cx);
    assert!(!present(cx, "allow-1"));
    cx.update(|window, cx| window.click(row.clone(), cx));
    until(&shell, cx, "the drawer", |cx| present(cx, "allow-1"));
}

#[gpui_kit::test]
fn the_row_s_click_opens_the_rail_on_a_vault_entry_asked(cx: &mut TestAppContext) {
    let user = user();
    // An entry its project sees gives it the `vault` tool.
    user.call(
        "vault.set",
        json!({"name": "zone-login", "secret": "an-invented-secret", "project": "app"}),
    )
    .unwrap();
    let (id, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    click(&shell, cx, rail_toggle_id());
    assert_eq!(width(cx, "session-rail"), 0.);
    let asked = mcp.call(
        "vault",
        json!({"action": "ask", "in_project": "app", "name": "staging-login",
            "why": "to sign in to staging"}),
    );
    assert!(!asked.error, "{}", asked.text);
    away_once_it_waits(&shell, cx, "vault entry");

    cx.update(|window, cx| window.click(flottille_window::bots::bot_row_id(&id), cx));
    until(&shell, cx, "the entry asked, in the rail", |cx| {
        width(cx, "session-rail") > 200. && present(cx, "rail-waiting")
    });
    settle(&shell, cx);
    in_the_rail(cx, "rail-waiting");
    assert_eq!(expanded(cx, "rail-waiting-heading"), Some(true));
}

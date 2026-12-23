//! The memory in a session's conversation and rail (`docs/memory.md`, "In the window", #1906), on
//! GPUI's test platform in front of a real daemon whose agents and memory writer are the fake ACP
//! agent: a note is a step `Noted: <its first line>` that says, once the memory writer filed it,
//! `filed as M-1` (a link to the entry); a recall says how many entries it read and unfolds to
//! them; the rail's line says how many notes the session took and opens the project's Memory tab
//! on them. No window opens on a screen, no real agent runs.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::{Block, MemoryCall};
use flottille_window::session::SessionPage;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// What the memory writer's prompt starts with.
const BATCH: &str = "File the notes of this batch";

fn user(turns: Value) -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({ "turns": turns }));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let config = user.path("config/flottille");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("memory.toml"),
        "[writer]\nprovider = \"claude\"\n",
    )
    .unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A root of `app` told `message`, once its first turn ended: its id.
fn root(user: &User, message: &str) -> String {
    let answer = user
        .call("agent.run", json!({"project": "app", "message": message}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its first turn", || {
        let state = user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"]
            .as_str()
            .unwrap()
            .to_owned();
        matches!(state.as_str(), "idle" | "failed")
    });
    id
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
    cx.simulate_resize(size(px(1440.), px(1200.)));
    (shell, cx)
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(Duration::from_millis(50));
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

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    until(shell, cx, &format!("{id} is drawn"), |cx| present(cx, id));
    settle(cx);
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

fn shows(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, text: &str) {
    until(shell, cx, &format!("{id} says {text}"), |cx| {
        label(cx, id).is_some_and(|said| said.contains(text))
    });
}

fn session_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .expect("a session's page is open")
}

/// The window on the session `agent`'s page.
fn open_session<'a>(
    user: &User,
    agent: &str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    Entity<SessionPage>,
    &'a mut VisualTestContext,
) {
    let (shell, cx) = window(user, cx);
    let row = session_id(agent);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(row.clone()).is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click(session_id(agent), cx));
    until(&shell, cx, "its conversation shows", |cx| {
        session_page(&shell, cx).read_with(cx, |page, cx| {
            !page.conversation().read(cx).rows().is_empty()
        })
    });
    let page = session_page(&shell, cx);
    (shell, page, cx)
}

/// The row and the place of the step of `memory` that matches, once it ended.
fn memory_step(
    page: &Entity<SessionPage>,
    cx: &mut VisualTestContext,
    matches: impl Fn(&MemoryCall) -> bool,
) -> Option<(usize, usize)> {
    page.read_with(cx, |page, cx| {
        page.conversation()
            .read(cx)
            .blocks()
            .iter()
            .enumerate()
            .find_map(|(at, block)| match block {
                Block::Steps { calls } => calls
                    .iter()
                    .position(|call| {
                        call.until.is_some() && call.memory.as_ref().is_some_and(&matches)
                    })
                    .map(|n| (at, n)),
                _ => None,
            })
    })
}

/// What the line of the step `n` of the row `at` says.
fn args(page: &Entity<SessionPage>, at: usize, n: usize, cx: &mut VisualTestContext) -> String {
    page.read_with(cx, |page, cx| {
        match &page.conversation().read(cx).blocks()[at] {
            Block::Steps { calls } => calls[n].args.clone(),
            _ => String::new(),
        }
    })
}

/// Shows the steps of the row `at`, its group unfolded.
fn open_steps(
    shell: &Entity<Shell>,
    page: &Entity<SessionPage>,
    at: usize,
    cx: &mut VisualTestContext,
) {
    let groups = page.read_with(cx, |page, cx| page.conversation().read(cx).groups());
    if let Some(group) = groups.into_iter().find(|group| group.contains(&at)) {
        let line = page
            .read_with(cx, |page, cx| page.conversation().read(cx).group_id(&group))
            .expect("a group's line");
        if cx.update(|window, _| window.find(line.clone()).expanded()) == Some(false) {
            cx.update(|window, cx| window.click(line, cx));
            settle(cx);
        }
    }
    click(shell, cx, &format!("row-{at}-steps-toggle"));
}

fn note_and_file() -> Value {
    json!([
        {"when": BATCH, "do": [{"mcp": {"tool": "memory", "arguments": {"action": "write",
            "type": "lesson", "scope": "project",
            "title": "The upload tests need the fake storage server built first",
            "notes": ["N-1"]}}}]},
        {"when": "NOTE", "do": [
            {"mcp": {"tool": "memory", "keyed": true, "arguments": {"action": "note",
                "text": "Build the fake storage server before the upload tests\nseen twice"}}},
            {"say": "noted"}]}
    ])
}

#[gpui_kit::test]
fn a_note_is_a_step_that_says_where_it_was_filed(cx: &mut TestAppContext) {
    let user = user(note_and_file());
    let id = root(&user, "NOTE");
    eventually("the note is filed", || {
        user.call("memory.notes", json!({})).unwrap()["notes"]
            .as_array()
            .is_some_and(Vec::is_empty)
            && !user
                .call("memory.list", json!({"project": "app", "type": "lesson"}))
                .unwrap()["entries"]
                .as_array()
                .unwrap()
                .is_empty()
    });
    let entry = user
        .call("memory.list", json!({"project": "app", "type": "lesson"}))
        .unwrap()["entries"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, page, cx) = open_session(&user, &id, cx);
    until(&shell, cx, "the note's step", |cx| {
        memory_step(&page, cx, |call| matches!(call, MemoryCall::Note { .. })).is_some()
    });
    settle(cx);
    let blocks = page.read_with(cx, |page, cx| {
        format!("{:?}", page.conversation().read(cx).blocks())
    });
    until(&shell, cx, &format!("the note's id, in {blocks}"), |cx| {
        memory_step(&page, cx, |call| {
            matches!(call, MemoryCall::Note { note: Some(_) })
        })
        .is_some()
    });
    let (at, n) = memory_step(&page, cx, |call| matches!(call, MemoryCall::Note { .. })).unwrap();
    open_steps(&shell, &page, at, cx);
    assert_eq!(
        args(&page, at, n, cx),
        "Noted: Build the fake storage server before the upload tests"
    );
    let filed = format!("step-{at}-{n}-memory");
    shows(&shell, cx, &filed, &format!("filed as {entry}"));

    // The link leads to the entry, unfolded in the project's Memory tab.
    click(&shell, cx, &filed);
    until(&shell, cx, "the tab shows the entry", |cx| {
        present(cx, &format!("memory-entry-{entry}-pin"))
    });
}

#[gpui_kit::test]
fn a_recall_says_how_many_entries_it_read_and_unfolds_to_them(cx: &mut TestAppContext) {
    let user = user(json!([
        {"when": "RECALL", "do": [
            {"mcp": {"tool": "memory", "keyed": true, "arguments": {"action": "recall", "words": "staging"}}},
            {"say": "recalled"}]}
    ]));
    for title in [
        "The staging database is reset on Mondays",
        "Staging deploys wait for the nightly run",
    ] {
        user.call(
            "memory.write",
            json!({"scope": "project", "project": "app", "type": "memo", "title": title}),
        )
        .unwrap();
    }
    let id = root(&user, "RECALL");
    let (shell, page, cx) = open_session(&user, &id, cx);
    until(&shell, cx, "the recall's step", |cx| {
        memory_step(&page, cx, |call| {
            matches!(call, MemoryCall::Read { read: Some(_) })
        })
        .is_some()
    });
    let (at, n) = memory_step(&page, cx, |call| matches!(call, MemoryCall::Read { .. })).unwrap();
    open_steps(&shell, &page, at, cx);
    assert_eq!(args(&page, at, n, cx), "Recalled 2 entries");
    assert!(
        !present(cx, &format!("step-{at}-{n}-read")),
        "folded at first"
    );
    click(&shell, cx, &format!("step-{at}-{n}-read-toggle"));
    shows(
        &shell,
        cx,
        &format!("step-{at}-{n}-read"),
        "The staging database is reset on Mondays",
    );
}

#[gpui_kit::test]
fn the_rail_says_what_the_session_noted_and_opens_the_tab_on_it(cx: &mut TestAppContext) {
    let user = user(note_and_file());
    let id = root(&user, "NOTE");
    eventually("the note is filed", || {
        !user
            .call("memory.list", json!({"project": "app", "type": "lesson"}))
            .unwrap()["entries"]
            .as_array()
            .unwrap()
            .is_empty()
    });
    // An entry of the project that no note of the session made.
    let other = user
        .call(
            "memory.write",
            json!({"scope": "project", "project": "app", "type": "memo",
                "title": "Releases go out on Thursdays"}),
        )
        .unwrap()["entry"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let entry = user
        .call("memory.list", json!({"project": "app", "type": "lesson"}))
        .unwrap()["entries"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, _page, cx) = open_session(&user, &id, cx);
    shows(&shell, cx, "rail-line-memory", "Memory 1 noted");
    click(&shell, cx, "rail-memory");
    until(&shell, cx, "the tab shows what it noted", |cx| {
        present(cx, &format!("memory-entry-{entry}"))
    });
    shows(&shell, cx, "memory-session-filter", "Noted in");
    until(&shell, cx, "only what it noted", |cx| {
        settle(cx);
        !present(cx, &format!("memory-entry-{other}"))
    });
}

#[gpui_kit::test]
fn the_digest_is_one_folded_line_that_unfolds_to_what_the_agent_was_given(cx: &mut TestAppContext) {
    let user = user(json!([{"when": "HELLO", "do": [{"say": "hi"}]}]));
    // An entry of the user's own: solid, so the next session is given it.
    user.call(
        "memory.write",
        json!({"scope": "project", "project": "app", "type": "memo",
            "title": "Releases go out on Thursdays"}),
    )
    .unwrap();
    let id = root(&user, "HELLO");
    let (shell, page, cx) = open_session(&user, &id, cx);
    let digest =
        |cx: &mut VisualTestContext| {
            page.read_with(cx, |page, cx| {
                page.conversation().read(cx).blocks().iter().position(
                    |block| matches!(block, Block::Notice { kind, .. } if kind == "memory"),
                )
            })
        };
    until(&shell, cx, "the digest's line", |cx| digest(cx).is_some());
    let at = digest(cx).unwrap();
    let summary = format!("row-{at}-notice-summary");
    until(&shell, cx, "the digest's summary", |cx| {
        present(cx, &summary)
    });
    assert_eq!(
        label(cx, &summary).as_deref(),
        Some("Memory: 1 line"),
        "the block: {:?}",
        page.read_with(cx, |page, cx| page.conversation().read(cx).blocks()[at]
            .clone())
    );
    assert!(
        !present(cx, &format!("row-{at}-notice-text")),
        "folded at first"
    );
    click(&shell, cx, &format!("row-{at}-notice-toggle"));
    shows(
        &shell,
        cx,
        &format!("row-{at}-notice-text"),
        "- Releases go out on Thursdays · memo · ",
    );
    // A list without the sentences written for the model, and no link of a bot's.
    let said = label(cx, &format!("row-{at}-notice-text")).unwrap();
    assert!(!said.contains("From Flottille's memory"), "{said}");
    assert!(!present(cx, &format!("row-{at}-notice-memory")));
}

#[gpui_kit::test]
fn a_note_s_step_fades_from_waiting_to_filed(cx: &mut TestAppContext) {
    let user = user(json!([
        {"when": BATCH, "times": 1, "do": [], "error": "the model is overloaded"},
        {"when": BATCH, "do": [{"mcp": {"tool": "memory", "arguments": {"action": "write",
            "type": "lesson", "scope": "project",
            "title": "The upload tests need the fake storage server built first",
            "notes": ["N-1"]}}}]},
        {"when": "NOTE", "do": [
            {"mcp": {"tool": "memory", "keyed": true, "arguments": {"action": "note",
                "text": "Build the fake storage server before the upload tests"}}},
            {"say": "noted"}]}
    ]));
    let id = root(&user, "NOTE");
    eventually("the batch failed", || {
        user.call("memory.notes", json!({})).unwrap()["projects"]["app"]["why"]
            .as_str()
            .is_some_and(|why| why.contains("overloaded"))
    });
    let (shell, page, cx) = open_session(&user, &id, cx);
    until(&shell, cx, "the note's step", |cx| {
        memory_step(&page, cx, |call| matches!(call, MemoryCall::Note { .. })).is_some()
    });
    settle(cx);
    let blocks = page.read_with(cx, |page, cx| {
        format!("{:?}", page.conversation().read(cx).blocks())
    });
    until(&shell, cx, &format!("the note's id, in {blocks}"), |cx| {
        memory_step(&page, cx, |call| {
            matches!(call, MemoryCall::Note { note: Some(_) })
        })
        .is_some()
    });
    let (at, n) = memory_step(&page, cx, |call| matches!(call, MemoryCall::Note { .. })).unwrap();
    open_steps(&shell, &page, at, cx);
    let line = format!("step-{at}-{n}-memory");
    shows(&shell, cx, &line, "waits for the memory writer");

    user.call("memory.file_now", json!({})).unwrap();
    until(&shell, cx, "the step says it was filed", |cx| {
        label(cx, &line).is_some_and(|said| said.starts_with("filed as"))
    });
    // The words fade into the new ones: the window still draws their motion.
    assert!(
        cx.update(|window, cx| window.simulate_next_frame(cx)) > 0,
        "it fades, never jumps"
    );
}

#[gpui_kit::test]
fn the_steps_of_an_agent_that_sends_no_call_key_say_their_note_and_count(cx: &mut TestAppContext) {
    // Only Claude Code gives a call's key: any other agent's step reads the answer.
    let user = user(json!([
        {"when": BATCH, "times": 1, "do": [], "error": "the model is overloaded"},
        {"when": "NOTE", "do": [
            {"mcp": {"tool": "memory", "arguments": {"action": "note",
                "text": "Build the fake storage server before the upload tests"}}},
            {"mcp": {"tool": "memory", "arguments": {"action": "recall", "words": "staging"}}},
            {"say": "noted"}]}
    ]));
    for title in [
        "The staging database is reset on Mondays",
        "Staging deploys wait for the nightly run",
    ] {
        user.call(
            "memory.write",
            json!({"scope": "project", "project": "app", "type": "memo", "title": title}),
        )
        .unwrap();
    }
    let id = root(&user, "NOTE");
    let (shell, page, cx) = open_session(&user, &id, cx);
    until(&shell, cx, "the recall's count", |cx| {
        memory_step(&page, cx, |call| {
            matches!(call, MemoryCall::Read { read: Some(_) })
        })
        .is_some()
    });
    let (at, n) = memory_step(&page, cx, |call| matches!(call, MemoryCall::Read { .. })).unwrap();
    assert_eq!(args(&page, at, n, cx), "Recalled 2 entries");
    until(&shell, cx, "the note's id", |cx| {
        memory_step(&page, cx, |call| {
            matches!(call, MemoryCall::Note { note: Some(_) })
        })
        .is_some()
    });
    let (at, n) = memory_step(&page, cx, |call| matches!(call, MemoryCall::Note { .. })).unwrap();
    open_steps(&shell, &page, at, cx);
    shows(
        &shell,
        cx,
        &format!("step-{at}-{n}-memory"),
        "waits for the memory writer",
    );
}

#[gpui_kit::test]
fn a_dropped_note_s_step_says_why_in_a_window_opened_later(cx: &mut TestAppContext) {
    let user = user(json!([
        {"when": BATCH, "do": [{"mcp": {"tool": "memory", "arguments": {"action": "drop",
            "notes": ["N-1"], "why": "a plan, not a why"}}}]},
        {"when": "NOTE", "do": [
            {"mcp": {"tool": "memory", "keyed": true, "arguments": {"action": "note",
                "text": "Next I will write the tests"}}},
            {"say": "noted"}]}
    ]));
    let id = root(&user, "NOTE");
    eventually("the note is dropped", || {
        user.call("memory.notes", json!({})).unwrap()["notes"]
            .as_array()
            .is_some_and(Vec::is_empty)
    });
    let (shell, page, cx) = open_session(&user, &id, cx);
    until(&shell, cx, "the note's id", |cx| {
        memory_step(&page, cx, |call| {
            matches!(call, MemoryCall::Note { note: Some(_) })
        })
        .is_some()
    });
    settle(cx);
    let (at, n) = memory_step(&page, cx, |call| matches!(call, MemoryCall::Note { .. })).unwrap();
    open_steps(&shell, &page, at, cx);
    shows(
        &shell,
        cx,
        &format!("step-{at}-{n}-memory"),
        "dropped: a plan, not a why",
    );
}

//! What a session did (#2686): its steps, a line each, opened one by one; the change of a file, one
//! or all, beside the talk; a long edit, a long session. On GPUI's test platform in front of a real
//! daemon whose agent is the fake ACP agent, with a throwaway user; the rows are events made up for
//! the page. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_core::protocol::Event;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::link::Connect;
use flottille_window::session::SessionPage;
use flottille_window::session_link::SessionUpdate;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// Events made up for the page start here, above the ones the daemon gave.
const FIRST: u64 = 10_000;

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": []}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A session of the project `app`, idle after its first turn.
fn session(user: &User) -> String {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its first turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    id
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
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

/// The page of a session, in a window `width` wide, and the shell that holds it.
fn page_of<'a>(
    user: &User,
    width: f32,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    Entity<SessionPage>,
    &'a mut VisualTestContext,
) {
    let id = session(user);
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1440.), px(900.)));
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "the session's page", |cx| {
        shell
            .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
            .is_some_and(|page| {
                page.read_with(cx, |page, cx| {
                    !page.conversation().read(cx).rows().is_empty()
                })
            })
    });
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    cx.simulate_resize(size(px(width), px(900.)));
    settle(cx);
    (shell, page, cx)
}

/// The events, numbered after the ones already given, as the page's link would give them.
fn show(page: &Entity<SessionPage>, events: Vec<(&str, Value)>, cx: &mut VisualTestContext) {
    let events: Vec<Event> = events
        .into_iter()
        .zip(FIRST..)
        .map(|((name, data), seq)| Event {
            seq,
            at: seq,
            name: name.into(),
            data,
        })
        .collect();
    page.update(cx, |p, cx| {
        let token = p.token().unwrap();
        p.apply(
            token,
            SessionUpdate::History {
                events,
                earlier: false,
            },
            cx,
        )
    });
    settle(cx);
}

fn blocks(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<Block> {
    page.read_with(cx, |page, cx| {
        page.conversation().read(cx).blocks().to_vec()
    })
}

/// Unfolds the group that holds the row `at`, when it is folded: its rows are drawn.
fn unfold(page: &Entity<SessionPage>, at: usize, cx: &mut VisualTestContext) {
    let groups = page.read_with(cx, |page, cx| page.conversation().read(cx).groups());
    let Some(group) = groups.into_iter().find(|group| group.contains(&at)) else {
        return;
    };
    let line = page
        .read_with(cx, |page, cx| page.conversation().read(cx).group_id(&group))
        .expect("a group's line");
    if cx.update(|window, _| window.find(line.clone()).expanded()) == Some(false) {
        cx.update(|window, cx| window.click(line, cx));
        settle(cx);
    }
}

/// The row of the first block `of` picks, drawn: its group is unfolded.
fn row(
    page: &Entity<SessionPage>,
    of: impl Fn(&Block) -> bool,
    cx: &mut VisualTestContext,
) -> usize {
    let at = blocks(page, cx)
        .iter()
        .position(of)
        .expect("the row is in the conversation");
    unfold(page, at, cx);
    at
}

/// A call that ended, with what it was asked and what it answered.
fn call(id: &str, tool: &str, input: Value, answer: &str) -> Vec<(&'static str, Value)> {
    vec![
        (
            "agent.tool_call",
            json!({"id": id, "title": format!("mcp__flottille__{tool}"), "status": "in_progress",
                "raw_input": input}),
        ),
        (
            "agent.tool_call",
            json!({"id": id, "update": true, "status": "completed",
                "raw_output": {"content": [{"type": "text", "text": answer}]}}),
        ),
    ]
}

fn edit(id: &str, path: &str, old: &str, new: &str) -> Vec<(&'static str, Value)> {
    call(
        id,
        "fs_edit",
        json!({"path": path, "edits": [{"old": old, "new": new}]}),
        &format!("edited {path}: 1 change(s)"),
    )
}

fn has(cx: &mut VisualTestContext, id: impl Into<String>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label(cx: &mut VisualTestContext, id: impl Into<String>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn width(cx: &mut VisualTestContext, id: &str) -> f32 {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .map_or(0., |found| f32::from(found.bounds().size.width))
    })
}

fn click(cx: &mut VisualTestContext, id: impl Into<String>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

/// Shows the change of the edit at the row `at` beside the talk, by its button.
fn beside(at: usize, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.hover(format!("row-{at}-diff-toggle"), cx));
    settle(cx);
    click(cx, format!("row-{at}-diff-beside"));
}

#[gpui_kit::test]
fn each_step_is_one_line_and_opens_alone(cx: &mut TestAppContext) {
    let user = user();
    let (_shell, page, cx) = page_of(&user, 1440., cx);
    let events = [
        call(
            "a",
            "fs_read",
            json!({"path": "src/a.rs"}),
            "     1\tfn a() {}",
        ),
        call(
            "b",
            "fs_read",
            json!({"path": "src/b.rs"}),
            "     1\tfn b() {}",
        ),
        call(
            "c",
            "tickets",
            json!({"action": "show", "key": "#3"}),
            "#3 The export fails",
        ),
        edit("d", "src/a.rs", "fn a() {}", "fn a() {\n    b();\n}"),
        call("e", "search", json!({"pattern": "fn b"}), "src/b.rs:1"),
    ];
    show(&page, events.concat(), cx);
    let at = row(&page, |b| matches!(b, Block::Steps { .. }), cx);

    // Two files read one after the other are one line, which opens on a line for each.
    assert!(has(cx, format!("steps-{at}-0-toggle")), "the files read");
    assert_eq!(
        label(cx, format!("steps-{at}-0-toggle")).as_deref(),
        Some("Read 2 files")
    );
    assert!(!has(cx, format!("step-{at}-0")), "folded");
    assert!(has(cx, format!("step-{at}-2")), "the ticket read");
    // The edit has one line, its own: not that of its call too.
    assert!(!has(cx, format!("step-{at}-3")));
    let change = at + 1;
    assert_eq!(
        label(cx, format!("row-{change}-diff-count")).as_deref(),
        Some("+3 −1")
    );
    let found = at + 2;
    assert_eq!(
        label(cx, format!("step-{found}-0")).as_deref(),
        Some("Searched for fn b")
    );

    click(cx, format!("steps-{at}-0-toggle"));
    assert!(has(cx, format!("step-{at}-0")) && has(cx, format!("step-{at}-1")));
    assert!(!has(cx, format!("step-{at}-0-answer")), "each on its own");
    click(cx, format!("step-{at}-0-toggle"));
    assert_eq!(
        label(cx, format!("step-{at}-0-answer")).as_deref(),
        Some("1\tfn a() {}")
    );
    assert!(!has(cx, format!("step-{at}-1-answer")), "it alone");
    assert!(!has(cx, format!("step-{found}-0-answer")), "it alone");
    click(cx, format!("step-{found}-0-toggle"));
    assert_eq!(
        label(cx, format!("step-{found}-0-answer")).as_deref(),
        Some("src/b.rs:1")
    );
    click(cx, format!("step-{found}-0-toggle"));
    assert!(!has(cx, format!("step-{found}-0-answer")), "folded again");
    assert!(has(cx, format!("step-{at}-0-answer")), "it stays");
}

#[gpui_kit::test]
fn the_change_of_a_file_or_of_all_stands_beside_the_talk(cx: &mut TestAppContext) {
    let user = user();
    let (_shell, page, cx) = page_of(&user, 1440., cx);
    let events = [
        edit("a", "src/a.rs", "one", "two"),
        edit("b", "src/b.rs", "three", "four\nfive"),
        edit("c", "src/a.rs", "six", "seven"),
        call(
            "d",
            "fs_write",
            json!({"path": "src/new.rs", "content": "a\nb\n"}),
            "made src/new.rs (4 bytes)",
        ),
    ];
    show(&page, events.concat(), cx);
    let at = row(
        &page,
        |b| matches!(b, Block::Diff { path, .. } if path == "src/b.rs"),
        cx,
    );
    assert!(width(cx, "session-rail") > 0.);

    // One: the file it was asked from, the others folded beside it.
    beside(at, cx);
    assert_eq!(width(cx, "session-change"), 520.);
    assert_eq!(width(cx, "session-rail"), 0., "the rail gives its room");
    assert!(
        width(cx, "session-column") >= 560.,
        "the talk keeps its own"
    );
    assert_eq!(label(cx, "change-files").as_deref(), Some("3 files"));
    assert_eq!(label(cx, "change-lines").as_deref(), Some("+6 −3"));
    assert!(has(cx, "change-src/b.rs-lines"));
    assert!(!has(cx, "change-src/a.rs-lines"));

    // All: the two edits of one file are both in it.
    click(cx, "change-all");
    for id in [
        "change-src/a.rs-lines",
        "change-src/a.rs-1-lines",
        "change-src/b.rs-lines",
        "change-src/new.rs-lines",
    ] {
        assert!(has(cx, id), "{id}");
    }
    click(cx, "change-all");
    assert!(!has(cx, "change-src/b.rs-lines"), "all folded");

    // It follows what the session changes while it is shown.
    let more = edit("e", "src/c.rs", "x", "y");
    for (n, (name, data)) in more.into_iter().enumerate() {
        page.update(cx, |p, cx| {
            let token = p.token().unwrap();
            let seq = FIRST + 100 + n as u64;
            let event = Event {
                seq,
                at: seq,
                name: name.into(),
                data,
            };
            p.apply(token, SessionUpdate::Live(event), cx)
        });
    }
    settle(cx);
    assert_eq!(label(cx, "change-files").as_deref(), Some("4 files"));

    click(cx, "change-close");
    assert_eq!(width(cx, "session-change"), 0.);
    assert!(width(cx, "session-rail") > 0., "the rail is back");
}

#[gpui_kit::test]
fn the_change_stands_over_the_talk_where_there_is_no_room_beside_it(cx: &mut TestAppContext) {
    let user = user();
    let (_shell, page, cx) = page_of(&user, 1000., cx);
    show(&page, edit("a", "src/a.rs", "one", "two"), cx);
    let at = row(&page, |b| matches!(b, Block::Diff { .. }), cx);
    let talk = width(cx, "session-column");
    beside(at, cx);
    assert!(has(cx, "change-drawer-panel"));
    assert!(has(cx, "change-src/a.rs-lines"));
    assert_eq!(width(cx, "session-change"), 0.);
    assert_eq!(
        width(cx, "session-column"),
        talk,
        "the talk keeps its width"
    );

    // Wider, it goes beside the talk, still open.
    cx.simulate_resize(size(px(1440.), px(900.)));
    settle(cx);
    assert!(!has(cx, "change-drawer-panel"));
    assert_eq!(width(cx, "session-change"), 520.);

    // Narrow again, it is over it, and its cross closes it.
    cx.simulate_resize(size(px(1000.), px(900.)));
    settle(cx);
    assert!(has(cx, "change-drawer-panel"));
    click(cx, "change-close");
    assert!(!has(cx, "change-drawer-panel"));
}

/// How many lines of the edit `id` are built.
fn built(cx: &mut VisualTestContext, id: &str, lines: usize) -> usize {
    cx.update(|window, _| {
        (0..lines)
            .filter(|n| window.try_find(format!("{id}-line-{n}")).is_some())
            .count()
    })
}

#[gpui_kit::test]
fn a_diff_of_a_thousand_lines_builds_only_what_is_in_sight(cx: &mut TestAppContext) {
    const LINES: usize = 1_000;
    let user = user();
    let (_shell, page, cx) = page_of(&user, 1440., cx);
    let new: Vec<String> = (0..LINES).map(|n| format!("let line_{n} = {n};")).collect();
    show(&page, edit("a", "src/long.rs", "", &new.join("\n")), cx);
    let at = row(&page, |b| matches!(b, Block::Diff { .. }), cx);
    let began = Instant::now();
    click(cx, format!("row-{at}-diff-toggle"));
    let id = format!("row-{at}-diff");
    let count = built(cx, &id, LINES);
    println!(
        "{LINES} lines in the talk: {count} built, opened in {:?}",
        began.elapsed()
    );
    assert!(count > 0, "what is in sight is built");
    assert!(count < 300, "{count} lines are built");
    let whole = cx.update(|window, _| window.find(format!("{id}-lines")).bounds().size.height);
    assert!(
        f32::from(whole) >= 21. * LINES as f32,
        "it is whole: {whole:?}"
    );

    // The talk follows its end: the line is far above.
    let talk = cx.update(|window, _| window.find("session-column").bounds());
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: talk.center(),
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(40_000.))),
        ..Default::default()
    });
    settle(cx);
    let count = built(cx, &id, LINES);
    assert!(
        count > 0 && count < 300,
        "{count} lines are built at its start"
    );

    let began = Instant::now();
    beside(at, cx);
    let count = built(cx, "change-src/long.rs", LINES);
    println!(
        "beside the talk: {count} built, opened in {:?}",
        began.elapsed()
    );
    assert!(count > 0 && count < 300, "{count} lines are built");
}

#[gpui_kit::test]
fn a_long_recorded_session_is_scrolled_within_its_budget(cx: &mut TestAppContext) {
    const TURNS: usize = 150;
    let user = user();
    let (shell, page, cx) = page_of(&user, 1440., cx);
    let mut events: Vec<(&str, Value)> = Vec::new();
    for turn in 0..TURNS {
        events.push((
            "agent.prompted",
            json!({"text": format!("[flottille:user]\nturn {turn}")}),
        ));
        for n in 0..6 {
            events.extend(call(
                &format!("r{turn}-{n}"),
                "search",
                json!({"pattern": format!("word {n}")}),
                "src/a.rs:1\nsrc/b.rs:2",
            ));
        }
        let old: Vec<String> = (0..20).map(|n| format!("old {n}")).collect();
        events.extend(edit(
            &format!("e{turn}"),
            &format!("src/file_{turn}.rs"),
            &old.join("\n"),
            "new",
        ));
        events.push(("agent.message", json!({"text": format!("Done {turn}.\n\n```rust\nfn main() {{}}\n```"), "message_id": format!("m{turn}")})));
        events.push(("agent.turn_ended", json!({"stop_reason": "end_turn"})));
    }
    show(&page, events, cx);
    // Every group of steps open: the longest talk there is to scroll.
    let groups = page.read_with(cx, |page, cx| page.conversation().read(cx).groups());
    assert_eq!(groups.len(), TURNS);
    let renders = |cx: &mut VisualTestContext| -> usize {
        page.read_with(cx, |page, cx| {
            let rows = page.conversation().read(cx).rows();
            rows.iter().map(|row| row.read(cx).renders()).sum()
        })
    };
    for group in groups.iter().rev().take(20) {
        let line = page
            .read_with(cx, |page, cx| page.conversation().read(cx).group_id(group))
            .unwrap();
        if has(cx, line.clone()) {
            click(cx, line);
        }
    }
    let talk = cx.update(|window, _| window.find("session-column").bounds());
    let (mut most, mut spent, mut worst) = (0, Duration::ZERO, Duration::ZERO);
    const SCROLLS: u32 = 120;
    for _ in 0..SCROLLS {
        let before = renders(cx);
        let began = Instant::now();
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: talk.center(),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(300.))),
            ..Default::default()
        });
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        let took = began.elapsed();
        spent += took;
        worst = worst.max(took);
        most = most.max(renders(cx) - before);
    }
    shell.read_with(cx, |_, _| ());
    println!(
        "{SCROLLS} scrolls of a talk of {TURNS} turns: {:?} each, {worst:?} at most; {most} rows drawn at most",
        spent / SCROLLS
    );
    assert!(most <= 60, "{most} rows are drawn in one scroll");
}

#[gpui_kit::test]
fn the_user_s_run_is_the_only_thing_that_runs_a_block(cx: &mut TestAppContext) {
    let user = user();
    let (_shell, page, cx) = page_of(&user, 1440., cx);
    let block = "```sh\necho hello\n```";
    let events = [
        call(
            "a",
            "tickets",
            json!({"action": "show", "text": block}),
            block,
        ),
        edit("b", "README.md", "old", block),
        vec![(
            "agent.message",
            json!({"text": format!("Run this:\n\n{block}\n"), "message_id": "m"}),
        )],
    ];
    show(&page, events.concat(), cx);
    let at = row(&page, |b| matches!(b, Block::Steps { .. }), cx);
    let change = row(&page, |b| matches!(b, Block::Diff { .. }), cx);
    let runs = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            (0..200)
                .filter(|at| window.try_find(format!("run-code-{at}")).is_some())
                .count()
        })
    };
    assert_eq!(runs(cx), 1, "the block of its message");
    // What a step holds, an agent's words too, has nothing to run.
    click(cx, format!("step-{at}-0-toggle"));
    click(cx, format!("row-{change}-diff-toggle"));
    beside(change, cx);
    assert!(has(cx, format!("step-{at}-0-answer")) && has(cx, "change-README.md-lines"));
    assert_eq!(runs(cx), 1);
    // And nothing ran by being drawn or opened.
    let commands = user.call("run.list", json!({"project": "app"})).unwrap();
    assert_eq!(
        commands["commands"].as_array().map_or(0, Vec::len),
        0,
        "{commands}"
    );
}

//! A bot speaks to the user only through `tell` (#2048): its page shows what it told, Markdown
//! whole, and the user's messages; its work (its steps, the text it ends a turn with, what woke it)
//! is hidden until "Show its work" in its ⋯ is on, which unfolds it, folds it away again, and is
//! remembered for the bot. A bot of another machine, its long conversation read there, shows the
//! same on the user's machine: what it tells, live and once opened again, its notification, its
//! work (#2105). On GPUI's test platform in front of real daemons whose agent is the fake ACP agent,
//! with throwaway users and, for two machines, a hub served in the test. No window opens on a
//! screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::session::SessionPage;
use flottille_window::session_link::SessionUpdate;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// What the bot tells: a heading, a table and a Mermaid diagram.
const TOLD: &str = "## Where things stand\n\n| Task | State |\n|---|---|\n| Export | merged |\n\n\
    ```mermaid\nflowchart LR\n  Login --> Export\n```";

/// The text it ends that turn with: its work.
const WORK: &str = "Told the user where things stand.";

pub(crate) fn user() -> User {
    let user = telling();
    add_app(&user);
    user
}

/// A user whose fake bot answers `status` with `tell`, its daemon not started yet.
fn telling() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "status", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": TOLD}}},
            {"say": WORK}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn add_app(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

pub(crate) fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The bot Ada, the default one, once it told the user where things stand: its id.
fn told(user: &User) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full",
                "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    user.call("bot.send", json!({"bot": id, "message": "status"}))
        .unwrap();
    eventually("its turn", || {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        shown["agent"]["state"] == "idle"
            && shown["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|event| event["name"] == "agent.told")
    });
    id
}

pub(crate) fn window<'a>(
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

pub(crate) fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

pub(crate) fn until(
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

pub(crate) fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        step(shell, cx);
    }
}

pub(crate) fn present(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

pub(crate) fn height(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .map_or(0., |found| f32::from(found.bounds().size.height))
    })
}

pub(crate) fn label(
    cx: &mut VisualTestContext,
    id: impl Into<gpui_kit::ElementId>,
) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

pub(crate) fn click(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    id: impl Into<gpui_kit::ElementId>,
) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

/// The bot's page, open at start as the default one, its conversation read.
fn its_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    until(shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    until(shell, cx, "what it told", |cx| told_at(&page, cx).is_some());
    settle(shell, cx);
    page
}

pub(crate) fn blocks(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<Block> {
    page.read_with(cx, |page, cx| {
        page.conversation().read(cx).blocks().to_vec()
    })
}

/// The row of what it told.
fn told_at(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Option<usize> {
    blocks(page, cx)
        .iter()
        .position(|b| matches!(b, Block::Text { text } if text == TOLD))
}

/// The row of the text it ended its turn with.
fn work_at(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> usize {
    blocks(page, cx)
        .iter()
        .position(|b| matches!(b, Block::Text { text } if text == WORK))
        .expect("its work is kept in the conversation")
}

/// The row of the `tell` call it made, among its steps.
fn steps_at(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> usize {
    blocks(page, cx)
        .iter()
        .position(|b| matches!(b, Block::Steps { .. }))
        .expect("its steps are kept in the conversation")
}

#[gpui_kit::test]
fn a_tell_shows_as_a_message_with_markdown_table_and_mermaid_rendered(cx: &mut TestAppContext) {
    let user = user();
    told(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);

    let at = told_at(&page, cx).unwrap();
    assert!(present(cx, format!("row-{at}-text")), "its message");
    // Drawn as an agent's reply: the Mermaid fence is a diagram, after the table.
    let fence = TOLD.find("```mermaid").unwrap();
    until(&shell, cx, "its diagram", |cx| {
        present(cx, format!("diagram-{fence}-drawing"))
    });
    assert_eq!(
        label(cx, format!("diagram-{fence}-meta")).as_deref(),
        Some("mermaid · flowchart")
    );
}

#[gpui_kit::test]
fn a_wake_turn_with_no_tell_adds_only_its_quiet_work_line(cx: &mut TestAppContext) {
    let user = user();
    told(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    let before = blocks(&page, cx).len();

    // A helper's failure wakes the bot, which ends its turn with text and no `tell`.
    let events = [
        (
            "agent.prompted",
            json!({"text": "[flottille:child-failed]\nYour helper \"Read the export\" \
                (agent 0123456789ab) failed: the agent stopped."}),
        ),
        (
            "agent.message",
            json!({"text": "The helper failed; I start another."}),
        ),
        ("agent.turn_ended", json!({"stop_reason": "end_turn"})),
    ];
    for (n, (name, data)) in events.into_iter().enumerate() {
        let event = flottille_core::protocol::Event {
            seq: 900_000 + n as u64,
            at: 900_000 + n as u64,
            name: name.into(),
            data,
        };
        page.update(cx, |p, cx| {
            let token = p.token().unwrap();
            p.apply(token, SessionUpdate::Live(event), cx)
        });
    }
    until(&shell, cx, "the wake kept", |cx| {
        blocks(&page, cx).len() >= before + 2
    });
    settle(&shell, cx);

    let shown = blocks(&page, cx);
    for (at, block) in shown.iter().enumerate().skip(before) {
        assert!(
            !present(cx, format!("row-{at}-text"))
                && !present(cx, format!("row-{at}-notice-summary")),
            "row {at} is in sight: {block:?}"
        );
    }
    // One quiet line says it worked, what woke it, and keeps its work a click away (#2124).
    let line = page
        .read_with(cx, |page, cx| {
            page.conversation().read(cx).work_line_of(before)
        })
        .expect("the wake's line");
    let said = label(cx, line).unwrap();
    assert!(
        said.starts_with("Worked ") && said.ends_with("woken by «Read the export», which failed"),
        "{said}"
    );
    // Its earlier work too, and what it told stays.
    let work = work_at(&page, cx);
    assert!(!present(cx, format!("row-{work}-text")));
    let at = told_at(&page, cx).unwrap();
    assert!(present(cx, format!("row-{at}-text")));
}

#[gpui_kit::test]
fn show_its_work_reveals_the_hidden_steps_and_text_folded_and_is_remembered(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = told(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    let work = work_at(&page, cx);
    assert!(!present(cx, format!("row-{work}-text")));

    click(&shell, cx, flottille_window::bots::bot_menu_id());
    assert_eq!(
        label(cx, "bot-menu-work-label").as_deref(),
        Some("Show its work")
    );
    cx.update(|window, cx| window.click(flottille_window::bots::bot_work_entry_id(), cx));
    // Its work unfolds over the panel's duration, not at once.
    let mut heights = Vec::new();
    for _ in 0..30 {
        step(&shell, cx);
        heights.push(height(cx, format!("work-{id}-row-{work}-0")));
    }
    let full = *heights.last().unwrap();
    assert!(full > 0., "{heights:?}");
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it unfolds: {heights:?}"
    );
    assert!(present(cx, format!("row-{work}-text")));
    // Its steps come back folded under their quiet line, as a session's do.
    let steps = steps_at(&page, cx);
    let line = page
        .read_with(cx, |page, cx| {
            page.conversation().read(cx).group_line_of(steps)
        })
        .expect("its steps fold under a line");
    assert!(present(cx, line), "its line");

    // Remembered for the bot, on its machine.
    eventually("the choice kept", || {
        user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["show_work"] == true
    });
    settle(&shell, cx);
    assert!(present(cx, format!("row-{work}-text")), "it stays shown");

    // And folds away again.
    click(&shell, cx, flottille_window::bots::bot_menu_id());
    cx.update(|window, cx| window.click(flottille_window::bots::bot_work_entry_id(), cx));
    settle(&shell, cx);
    assert!(!present(cx, format!("row-{work}-text")));
    until(&shell, cx, "the choice kept", |_| {
        user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["show_work"] == false
    });
    settle(&shell, cx);
    assert!(!present(cx, format!("row-{work}-text")), "it stays folded");
}

/// Gives the bot's page an event of its, as its link would.
fn live(page: &Entity<SessionPage>, cx: &mut VisualTestContext, seq: u64, name: &str, data: Value) {
    let event = flottille_core::protocol::Event {
        seq,
        at: seq,
        name: name.into(),
        data,
    };
    page.update(cx, |p, cx| {
        let token = p.token().unwrap();
        p.apply(token, SessionUpdate::Live(event), cx)
    });
}

#[gpui_kit::test]
fn its_messages_to_sessions_and_the_reports_it_reads_are_hidden_by_default_and_shown_with_its_work(
    cx: &mut TestAppContext,
) {
    let user = user();
    told(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);

    // A session's report wakes it, and it writes to that session (`session_send`).
    live(
        &page,
        cx,
        900_000,
        "agent.prompted",
        json!({"text": "[flottille:child-report]\nYour child \"Login\" (agent 0123456789ab) \
            reported:\n\nThe redirect keeps the page you came from; its checks pass."}),
    );
    let send = |seq: u64, status: &str, output: Value| {
        json!({"id": "s1", "title": "mcp__flottille__session_send", "update": seq > 900_001,
            "status": status,
            "raw_input": {"session": "0123456789ab", "text": "Merge it once the review is in."},
            "raw_output": output})
    };
    live(
        &page,
        cx,
        900_001,
        "agent.tool_call",
        send(900_001, "in_progress", Value::Null),
    );
    live(
        &page,
        cx,
        900_002,
        "agent.tool_call",
        send(
            900_002,
            "completed",
            json!({"result": {"content": [{"type": "text", "text":
                "Sent to \"Login\" (agent 0123456789ab): it reaches it on its next tool result, \
                 or as a new turn."}]}}),
        ),
    );
    live(
        &page,
        cx,
        900_003,
        "agent.turn_ended",
        json!({"stop_reason": "end_turn"}),
    );
    let rows = |cx: &mut VisualTestContext| {
        let shown = blocks(&page, cx);
        let relayed = shown
            .iter()
            .position(|b| matches!(b, Block::Relayed { sent: true, .. }));
        let report = shown.iter().position(|b| matches!(b, Block::Report { .. }));
        (relayed, report)
    };
    until(&shell, cx, "its message and the report kept", |cx| {
        matches!(rows(cx), (Some(_), Some(_)))
    });
    settle(&shell, cx);
    let (Some(relayed), Some(report)) = rows(cx) else {
        unreachable!()
    };

    // Hidden by default.
    assert!(
        !present(cx, format!("row-{relayed}-relayed")),
        "its message to the session"
    );
    assert!(!present(cx, format!("row-{report}-report")), "the report");

    // Shown with its work.
    click(&shell, cx, flottille_window::bots::bot_menu_id());
    cx.update(|window, cx| window.click(flottille_window::bots::bot_work_entry_id(), cx));
    settle(&shell, cx);
    assert!(
        present(cx, format!("row-{relayed}-relayed")),
        "its message to the session"
    );
    assert!(present(cx, format!("row-{report}-report")), "the report");
}

/// A server where the bot Ada, the default one, answers `status` with `tell`, and the pc paired
/// with it, each with the project `app`: the bot's id.
fn a_bot_on_the_server() -> (
    crate::remote::TestHub,
    crate::remote::Machine,
    crate::remote::Machine,
    String,
) {
    use crate::remote::{Machine, pc_and_server_on};
    let (hub, pc, server) = pc_and_server_on(Machine::of(telling()), telling());
    add_app(&pc.user);
    add_app(&server.user);
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full",
                "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    (hub, pc, server, id)
}

/// Gives the bot `id` of `machine` the long conversation of a bot that has worked for weeks (a
/// bot never ends): its last page is a megabyte of what it read, as long tool outputs make it.
fn a_long_conversation(machine: &crate::remote::Machine, id: &str) {
    let store =
        rusqlite::Connection::open(machine.user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(5)).unwrap();
    let read =
        "a line of what it read, long enough to weigh what a real output weighs. ".repeat(14);
    for n in 0..990u64 {
        let data = json!({"agent": id, "text": read, "message_id": format!("read-{n}")});
        store
            .execute(
                "INSERT INTO events (at, name, data) VALUES (?1, 'agent.message', ?2)",
                rusqlite::params![1_790_000_000_000u64 + n, data.to_string()],
            )
            .unwrap();
        store
            .execute(
                "INSERT INTO agent_events (seq, agent, name) VALUES (last_insert_rowid(), ?1, \
                 'agent.message')",
                rusqlite::params![id],
            )
            .unwrap();
    }
}

/// Whether `machine` has what the bot `id` told the user.
fn told_on(machine: &crate::remote::Machine, id: &str) -> bool {
    // Its newest page: a long conversation does not fit in one.
    let shown = machine
        .user
        .call("agent.show", json!({"agent": id, "before": u64::MAX / 2}))
        .unwrap();
    shown["agent"]["state"] == "idle"
        && shown["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["name"] == "agent.told")
}

/// The window of the pc, signing as its device, with the server's bot `id` open.
fn its_page_on_the_pc<'a>(
    pc: &crate::remote::Machine,
    id: &str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    &'a mut VisualTestContext,
    Entity<SessionPage>,
) {
    let (shell, cx) = window_signing(pc, cx);
    until(&shell, cx, "the server's bot", |cx| {
        shell.read_with(cx, |shell, _| {
            shell
                .snapshot()
                .bots
                .iter()
                .any(|bot| bot.id == id && bot.machine.as_deref() == Some("server"))
        })
    });
    shell.update_in(cx, |shell, window, cx| shell.open_bot(id, window, cx));
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    until(&shell, cx, "its conversation, on the pc", |cx| {
        !blocks(&page, cx).is_empty()
    });
    settle(&shell, cx);
    (shell, cx, page)
}

#[gpui_kit::test]
fn a_bot_of_another_machine_shows_what_it_tells_live_and_rings(cx: &mut TestAppContext) {
    let (_hub, pc, server, id) = a_bot_on_the_server();
    a_long_conversation(&server, &id);
    let (shell, cx, page) = its_page_on_the_pc(&pc, &id, cx);

    // Written from the pc's window: it reaches the bot there, which answers with `tell`.
    let row = flottille_window::model::elsewhere_id("server", &id);
    let reply = shell
        .read_with(cx, |shell, _| shell.reply_of(&row).cloned())
        .expect("the page's composer");
    let field = reply.read_with(cx, |reply, _| reply.field().clone());
    field.update_in(cx, |field, window, cx| {
        field.set_value("status", window, cx)
    });
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
    eventually("its answer on the server", || told_on(&server, &id));

    // On the pc, as on its own machine: its message in place, live, its work hidden.
    until(&shell, cx, "what it told, on the pc", |cx| {
        told_at(&page, cx).is_some()
    });
    settle(&shell, cx);
    let at = told_at(&page, cx).unwrap();
    assert!(present(cx, format!("row-{at}-text")), "its message");
    let work = work_at(&page, cx);
    assert!(!present(cx, format!("row-{work}-text")), "its work hidden");

    // And its notification, in the pc's bell as every machine's is.
    until(&shell, cx, "its notification, on the pc", |cx| {
        shell.read_with(cx, |shell, cx| {
            shell
                .bell_list()
                .read(cx)
                .said()
                .iter()
                .any(|(_, detail, _)| detail.contains("Where things stand"))
        })
    });
}

#[gpui_kit::test]
fn a_bot_of_another_machine_whose_page_is_in_front_tells_nothing_unread(cx: &mut TestAppContext) {
    let (_hub, pc, server, id) = a_bot_on_the_server();
    let (shell, cx) = window_signing(&pc, cx);
    until(&shell, cx, "the server's bot", |cx| {
        shell.read_with(cx, |shell, _| shell.snapshot().bot(&id).is_some())
    });
    cx.update(|window, _| window.activate_window());
    shell.update_in(cx, |shell, window, cx| shell.open_bot(&id, window, cx));
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    // The user is at it: any input says so.
    let middle = cx.update(|window, _| window.find("sidebar").bounds().center());
    cx.simulate_event(gpui_kit::ScrollWheelEvent {
        position: middle,
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-20.))),
        ..Default::default()
    });
    until(&shell, cx, "the server knows its page is in front", |_| {
        let status = server.user.call("notifications.status", json!({})).unwrap();
        status["elsewhere"] == json!([{"machine": "pc", "session": id}])
    });

    server
        .user
        .call("bot.send", json!({"bot": id, "message": "status"}))
        .unwrap();
    let told = || {
        let kept = server.user.call("notifications.list", json!({})).unwrap();
        let rows = kept["notifications"].as_array().unwrap().clone();
        rows.into_iter().find(|row| row["kind"] == "told")
    };
    eventually("its message in the centre", || told().is_some());
    let row = told().unwrap();
    assert!(row["read_at"].is_number(), "{row}");
}

#[gpui_kit::test]
fn a_bot_of_another_machine_shows_what_it_told_when_its_page_is_opened_again(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server, id) = a_bot_on_the_server();
    a_long_conversation(&server, &id);
    server
        .user
        .call("bot.send", json!({"bot": id, "message": "status"}))
        .unwrap();
    eventually("its answer on the server", || told_on(&server, &id));

    // Its page opened on the pc after: read from its history.
    let (shell, cx, page) = its_page_on_the_pc(&pc, &id, cx);
    until(&shell, cx, "what it told, on the pc", |cx| {
        told_at(&page, cx).is_some()
    });
    settle(&shell, cx);
    let at = told_at(&page, cx).unwrap();
    assert!(present(cx, format!("row-{at}-text")), "its message");
    let work = work_at(&page, cx);
    assert!(!present(cx, format!("row-{work}-text")), "its work hidden");

    // Show its work, on the pc: the same work as on the server.
    click(&shell, cx, flottille_window::bots::bot_menu_id());
    cx.update(|window, cx| window.click(flottille_window::bots::bot_work_entry_id(), cx));
    settle(&shell, cx);
    assert!(present(cx, format!("row-{work}-text")), "its work shown");
}

#[gpui_kit::test]
fn a_bot_of_another_machine_opens_the_same(cx: &mut TestAppContext) {
    let (_hub, pc, server, id) = a_bot_on_the_server();
    server
        .user
        .call("bot.send", json!({"bot": id, "message": "status"}))
        .unwrap();
    eventually("its answer on the server", || told_on(&server, &id));
    // More than a page of work since.
    a_long_conversation(&server, &id);

    let (shell, cx, page) = its_page_on_the_pc(&pc, &id, cx);
    until(&shell, cx, "what it told, on the pc, in sight", |cx| {
        told_at(&page, cx).is_some_and(|at| present(cx, format!("row-{at}-text")))
    });
}

/// The window of the machine `machine`, signing as its device, for what it asks another machine.
fn window_signing<'a>(
    machine: &crate::remote::Machine,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let user = &machine.user;
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let device = Some(flottille_window::device::Device::in_folder(
        user.path("state/flottille/remote"),
    ));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1280.), px(1600.)));
    let folder = machine.folder();
    let sign: flottille_window::link::Sign = Arc::new(move |target, request| {
        let key = flottille_link::DeviceKey::load(&crate::remote::NoKeyring, &folder)
            .map_err(|error| std::io::Error::other(error.to_string()))?
            .ok_or_else(|| std::io::Error::other("no device key"))?;
        let signed = flottille_link::Request::sign(
            &key,
            &request.id,
            target,
            &request.method,
            &request.params,
            std::time::SystemTime::now(),
        )
        .map_err(|error| std::io::Error::other(error.to_string()))?;
        serde_json::to_value(signed).map_err(std::io::Error::other)
    });
    shell.update(cx, |shell, _| shell.sign_with(sign));
    (shell, cx)
}

/// The store of `machine`, written beside its daemon.
fn store_of(machine: &crate::remote::Machine) -> rusqlite::Connection {
    let store =
        rusqlite::Connection::open(machine.user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(5)).unwrap();
    store
}

fn page_label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.label().map(str::to_owned))
    })
}

#[gpui_kit::test]
fn the_page_of_a_bot_opens_with_a_decided_request_larger_than_a_frame(cx: &mut TestAppContext) {
    let (_hub, pc, server, id) = a_bot_on_the_server();
    a_long_conversation(&server, &id);
    // What a store of before holds: a removal already decided, a sentence per file it would lose.
    let says: Vec<String> = (0..14_285)
        .map(|n| {
            format!(
                "target-x/debug/deps/some/long/enough/folder/of/a/build/object-{n:05}-with-a-hash \
                 holds work that is not committed"
            )
        })
        .collect();
    let says = json!(says).to_string();
    assert!(says.len() > 1_048_576, "{} bytes", says.len());
    let store = store_of(&server);
    for (key, says, state) in [
        ("old", says.as_str(), "allowed"),
        ("new", "[\"Remove the workspace spare\"]", "pending"),
    ] {
        store
            .execute(
                "INSERT INTO approval_requests (agent, call_key, tool, arguments, shown, reasons, \
                 sensitive, identity, held_by, forwards, state, decision, created_at, kind, says) \
                 VALUES (?1, ?2, 'workspace', '{\"action\":\"remove\"}', \
                 '{\"action\":\"remove\"}', '[]', 1, ?2, 'user', '[]', ?3, \
                 CASE ?3 WHEN 'allowed' THEN 'once' END, 1790000000000, 'action', ?4)",
                rusqlite::params![id, key, state, says],
            )
            .unwrap();
    }

    let (shell, cx, page) = its_page_on_the_pc(&pc, &id, cx);
    assert!(!present(cx, "session-unread"), "everything was read");
    // The one that waits is on the page, and is answered from here.
    until(&shell, cx, "the card of the one that waits", |cx| {
        page.read_with(cx, |page, _| page.shown_card(2).is_some())
    });
    let old = page.read_with(cx, |page, _| page.shown_card(1)).unwrap();
    assert_eq!(old.says.last().unwrap(), "‹+14185 more›");
    until(&shell, cx, "its Deny", |cx| present(cx, "deny-2"));
    click(&shell, cx, "deny-2");
    eventually("the answer there", || {
        server.user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .is_empty()
    });
}

#[gpui_kit::test]
fn an_event_larger_than_a_frame_is_shown_cut(cx: &mut TestAppContext) {
    let (_hub, pc, server, id) = a_bot_on_the_server();
    let store = store_of(&server);
    let data = json!({"agent": id, "text": "x".repeat(3_000_000), "message_id": "large"});
    store
        .execute(
            "INSERT INTO events (at, name, data) VALUES (1790000000000, 'agent.message', ?1)",
            rusqlite::params![data.to_string()],
        )
        .unwrap();
    store
        .execute(
            "INSERT INTO agent_events (seq, agent, name) VALUES (last_insert_rowid(), ?1, \
             'agent.message')",
            rusqlite::params![id],
        )
        .unwrap();

    let (_shell, cx, page) = its_page_on_the_pc(&pc, &id, cx);
    assert_eq!(page_label(cx, "session-unread"), None);
    let shown = blocks(&page, cx)
        .into_iter()
        .find_map(|block| match block {
            Block::Text { text } if text.contains("xxx") => Some(text),
            _ => None,
        })
        .expect("the large message");
    assert!(shown.len() < 1_048_576, "{} bytes", shown.len());
    assert!(shown.ends_with(" chars›"), "it says how much is missing");
}

/// Holds for the user a request of the bot `id` of `machine`: its number.
fn holds(
    machine: &crate::remote::Machine,
    id: &str,
    tool: &str,
    call: &Value,
    says: &Value,
) -> i64 {
    let store = store_of(machine);
    store
        .execute(
            "INSERT INTO approval_requests (agent, call_key, tool, arguments, shown, reasons, \
             sensitive, identity, held_by, forwards, state, created_at, kind, says) \
             VALUES (?1, ?2, ?3, ?4, ?4, '[]', 1, ?2, 'user', '[]', 'pending', 1790000000000, \
             ?5, ?6)",
            rusqlite::params![
                id,
                format!("{tool}-held"),
                tool,
                call.to_string(),
                if says == &json!([]) { "call" } else { "action" },
                says.to_string()
            ],
        )
        .unwrap();
    store.last_insert_rowid()
}

#[gpui_kit::test]
fn show_all_gives_a_request_whole_and_the_allow_of_a_removal_says_what_it_does(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server, id) = a_bot_on_the_server();
    a_long_conversation(&server, &id);
    let content = format!("first\n{}\nthe last line", "x".repeat(3_000_000));
    holds(
        &server,
        &id,
        "fs_write",
        &json!({"path": ".env", "content": content}),
        &json!([]),
    );
    let mut says = vec![
        "Remove the workspace spare: its folder".to_owned(),
        flottille_protocol::words::LOSES.to_owned(),
        ". has commits on no remote, kept on its branch spare (1 commit): 1a2b3c4 the work"
            .to_owned(),
        "target-x/: 14,264 files hold work that is not committed".to_owned(),
    ];
    says.extend((1..=12).map(|n| format!("folder-{n}/: 2 files hold work that is not committed")));
    holds(
        &server,
        &id,
        "workspace",
        &json!({"action": "remove", "name": "spare"}),
        &json!(says),
    );
    let (shell, cx, page) = its_page_on_the_pc(&pc, &id, cx);

    until(&shell, cx, "the card says it is cut", |cx| {
        page_label(cx, "show-all-1")
            .is_some_and(|said| said.starts_with("Show ") && said.ends_with(" more characters"))
    });
    click(&shell, cx, "show-all-1");
    until(&shell, cx, "the request, whole", |cx| {
        page.read_with(cx, |page, cx| page.text_viewer().read(cx).is_open())
    });
    page.read_with(cx, |page, cx| {
        assert!(page.text_viewer().read(cx).holds("the last line"));
    });
    page.update(cx, |page, cx| {
        page.text_viewer()
            .clone()
            .update(cx, |viewer, cx| viewer.close(cx))
    });
    settle(&shell, cx);

    // What the removal would lose is on its card, its first lines, and no Allow is.
    let lost = page_label(cx, "approval-losses-2").unwrap();
    assert!(
        lost.starts_with("Lost for good\n  Not committed\n    target-x/ · 14,264 files"),
        "{lost}"
    );
    assert!(
        !lost.contains("folder-11/"),
        "the first lines alone: {lost}"
    );
    assert_eq!(page_label(cx, "show-all-2").as_deref(), Some("Show 6 more"));
    assert!(present(cx, "allow-1") && !present(cx, "allow-2"));

    // Its title says what it does, and the raw call is in the details.
    assert_eq!(
        page_label(cx, "approval-title-2").as_deref(),
        Some("Remove the workspace spare")
    );
    assert!(!present(cx, "approval-says-2-0"));

    // Its confirmation says them all, the commits kept apart from what is lost.
    // Its button is below the part of the section in sight: pressed as the card's own.
    assert_eq!(page_label(cx, "remove-2").as_deref(), Some("Remove…"));
    page.update(cx, |page, cx| {
        page.ask_removal(flottille_window::session::RequestKey::page(2), cx)
    });
    settle(&shell, cx);
    let lines = page_label(cx, "request-removal-lines").unwrap();
    assert!(
        lines.contains("folder-11/ · 2 files")
            && lines.contains("Kept on this machine\n    the project · 1 commit on its branch"),
        "{lines}"
    );

    // Reworded meanwhile, it stays open and answers nothing until the new words are shown.
    let store = store_of(&server);
    let says = json!([
        "Remove the workspace spare: its folder",
        flottille_protocol::words::LOSES,
        "late.txt holds work that is not committed"
    ]);
    store
        .execute(
            "UPDATE approval_requests SET says = ?1 WHERE number = 2",
            [says.to_string()],
        )
        .unwrap();
    // The page reads the list again as another request comes.
    page.update(cx, |page, cx| page.read_again(cx));
    until(&shell, cx, "the confirmation says it changed", |cx| {
        page_label(cx, "request-removal-refused").is_some()
    });
    settle(&shell, cx);
    let waits = |server: &crate::remote::Machine| {
        let listed = server.user.call("approval.list", json!({})).unwrap();
        listed["requests"]
            .as_array()
            .unwrap()
            .iter()
            .any(|request| request["number"] == 2)
    };
    click(&shell, cx, "request-removal-action");
    assert!(waits(&server), "nothing was answered");
    click(&shell, cx, "request-removal-again");
    until(&shell, cx, "the new words", |cx| {
        page_label(cx, "request-removal-lines").is_some_and(|said| said.contains("late.txt"))
    });
    settle(&shell, cx);
    click(&shell, cx, "request-removal-action");
    eventually("allowed there", || {
        let requests = server
            .user
            .call("approval.list", json!({"tree": id}))
            .unwrap();
        requests["requests"]
            .as_array()
            .unwrap()
            .iter()
            .any(|request| request["number"] == 2 && request["decision"] == "once")
    });
}

#[gpui_kit::test]
fn a_click_on_a_bot_that_waits_brings_its_card_in_sight(cx: &mut TestAppContext) {
    let (_hub, pc, server, id) = a_bot_on_the_server();
    a_long_conversation(&server, &id);
    holds(
        &server,
        &id,
        "fs_read",
        &json!({"path": ".env"}),
        &json!([]),
    );
    // Its notification, which the dot of the bot's row is lit by.
    store_of(&server)
        .execute(
            "INSERT INTO notifications (source, at, kind, session, title, excerpt) \
             VALUES ('request:1', 1797940000000, 'request', ?1, 'Request #1 waits for you', \
             'Read .env')",
            [&id],
        )
        .unwrap();
    // Another page is shown, and the row says that something waits.
    let (shell, cx) = window_signing(&pc, cx);
    until(&shell, cx, "the request in the bell", |cx| {
        shell.read_with(cx, |shell, cx| {
            shell
                .bell_list()
                .read(cx)
                .said()
                .iter()
                .any(|(label, _, _)| label == "Request #1 waits for you")
        })
    });
    shell.update_in(cx, |shell, window, cx| {
        shell.open(
            flottille_window::shell::Selection::Project("app".into()),
            window,
            cx,
        )
    });
    settle(&shell, cx);

    click(&shell, cx, flottille_window::bots::bot_row_id(&id));
    until(&shell, cx, "its card, lit", |cx| {
        let page = shell.read_with(cx, |s, cx| s.main().read(cx).session_page().cloned());
        page.is_some_and(|page| {
            let waiting = page.read_with(cx, |page, cx| page.waiting(cx));
            waiting.read_with(cx, |waiting, _| waiting.pointed() == Some(1))
        })
    });
}

#[gpui_kit::test]
fn the_requests_of_a_bot_of_another_machine_wait_in_its_rail(cx: &mut TestAppContext) {
    use flottille_window::bots::{rail_toggle_id, rail_toggle_waiting_id};
    let (_hub, pc, server, id) = a_bot_on_the_server();
    a_long_conversation(&server, &id);
    holds(
        &server,
        &id,
        "fs_read",
        &json!({"path": ".env"}),
        &json!([]),
    );
    let (shell, cx, _page) = its_page_on_the_pc(&pc, &id, cx);
    until(&shell, cx, "its card", |cx| present(cx, "allow-1"));
    settle(&shell, cx);
    let bounds = |cx: &mut VisualTestContext, id: &'static str| {
        cx.update(|window, _| window.find(id).bounds())
    };
    let (rail, section) = (bounds(cx, "session-rail"), bounds(cx, "rail-waiting"));
    assert!(section.left() >= rail.left() && section.bottom() <= rail.bottom());
    assert!(!present(cx, "bot-waiting"), "none above the composer");
    assert!(!present(cx, rail_toggle_waiting_id()));

    // Closed, its toggle says it; open again, the request is answered on its machine.
    click(&shell, cx, rail_toggle_id());
    assert!(present(cx, rail_toggle_waiting_id()) && !present(cx, "allow-1"));
    click(&shell, cx, rail_toggle_id());
    click(&shell, cx, "deny-1");
    eventually("the answer there", || {
        server.user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .is_empty()
    });
}

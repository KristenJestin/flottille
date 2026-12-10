//! The scenarios of #1732: an agent's ` ```chart ` fence (JSON) is drawn as a bar or a line chart
//! in the conversation, in the kit's drawn block (Chart | Table, copy the table); still streaming
//! it shows its source, and a block that cannot be drawn stays its source with the reason. On
//! GPUI's test platform in front of real daemons whose agent is the fake ACP agent, with
//! throwaway users (and for another machine, a hub served in the test on 127.0.0.1). No window
//! opens on a screen.

use crate::common;
use crate::remote::{Machine, pc_and_server_on};

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::device::Device;
use flottille_window::drawn_blocks::ARRIVING;
use flottille_window::model::elsewhere_id;
use flottille_window::session::COPIED;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

const BAR: &str = r#"{"type": "bar", "title": "Builds this week", "unit": "runs", "x": ["Mon", "Tue", "Wed"], "series": [{"name": "Builds", "values": [3, 7.5, 5]}]}"#;
const LINE: &str = r#"{"type": "line", "x": ["Mon", "Tue", "Wed"], "series": [{"name": "Builds", "values": [3, 7, 5]}, {"name": "Failures", "values": [1, 0, 2]}]}"#;
/// What copy puts on the clipboard for [`BAR`]: its table.
const BAR_TABLE: &str = "\tBuilds (runs)\nMon\t3\nTue\t7.5\nWed\t5\n";

fn reply(chart: &str) -> String {
    format!("Here is the week:\n\n```chart\n{chart}\n```\n\nThat is all.")
}

const WAIT: Duration = Duration::from_secs(60);

/// The id of the block a fence of `reply` is drawn in, `part` of it.
fn block(reply: &str, part: &str) -> String {
    format!("chart-{}-{part}", reply.find("```chart").unwrap())
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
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
    let deadline = Instant::now() + WAIT;
    loop {
        step(shell, cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(20));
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

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn click(cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
}

fn shows(shell: &Entity<Shell>, cx: &mut VisualTestContext, said: &str) -> bool {
    shell.read_with(cx, |s, cx| {
        s.main().read(cx).session_page().is_some_and(|page| {
            page.read(cx)
                .conversation()
                .read(cx)
                .blocks()
                .iter()
                .any(|b| matches!(b, Block::Text { text } if text == said))
        })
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

fn user(script: Value) -> User {
    let user = User::with_fake_agent();
    user.fake_script(script);
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

/// A session of `user` asked `message`: its id.
fn run(user: &User, message: &str) -> String {
    user.call("agent.run", json!({"project": "app", "message": message}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The window of `user`, the session `agent` open in it.
fn window<'a>(
    user: &User,
    device: Option<Device>,
    agent: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect = Arc::new(user.connector());
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1440.), px(1200.)));
    until(&shell, cx, "the session is in the tree", |cx| {
        present(cx, session_id(agent))
    });
    settle(&shell, cx);
    click(cx, session_id(agent));
    until(&shell, cx, "the session's page is open", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).session_page().is_some())
    });
    (shell, cx)
}

/// A session whose agent said `reply` and ended its turn, open in the window.
fn answered<'a>(
    reply: &str,
    cx: &'a mut TestAppContext,
) -> (User, Entity<Shell>, &'a mut VisualTestContext) {
    let user = user(json!({"turns": [{"when": "draw it", "do": [{"say": reply}]}]}));
    project(&user);
    let agent = run(&user, "draw it");
    eventually("the turn ended", || {
        let shown: Value = user.call("agent.show", json!({"agent": agent})).unwrap();
        shown["agent"]["state"] == "idle"
    });
    let (shell, cx) = window(&user, None, &agent, cx);
    until(&shell, cx, "the reply shows", |cx| shows(&shell, cx, reply));
    settle(&shell, cx);
    (user, shell, cx)
}

#[gpui_kit::test]
fn a_bar_chart_is_drawn_from_a_valid_block(cx: &mut TestAppContext) {
    let said = reply(BAR);
    let (_user, shell, cx) = answered(&said, cx);

    until(&shell, cx, "the chart is drawn", |cx| {
        present(cx, block(&said, "plot"))
    });
    assert_eq!(
        label(cx, &block(&said, "title")).as_deref(),
        Some("Builds this week")
    );
    assert_eq!(
        label(cx, &block(&said, "meta")).as_deref(),
        Some("chart · bar")
    );
    assert_eq!(
        label(cx, &block(&said, "legend-0")).as_deref(),
        Some("Builds")
    );
    assert!(
        !present(cx, block(&said, "source")),
        "its table is one click away"
    );
    assert!(!present(cx, block(&said, "reason")));
}

#[gpui_kit::test]
fn a_line_chart_is_drawn_from_a_valid_block(cx: &mut TestAppContext) {
    let said = reply(LINE);
    let (_user, shell, cx) = answered(&said, cx);

    until(&shell, cx, "the chart is drawn", |cx| {
        present(cx, block(&said, "plot"))
    });
    assert_eq!(label(cx, &block(&said, "title")).as_deref(), Some("Chart"));
    assert_eq!(
        label(cx, &block(&said, "meta")).as_deref(),
        Some("chart · line")
    );
    assert_eq!(
        label(cx, &block(&said, "legend-0")).as_deref(),
        Some("Builds")
    );
    assert_eq!(
        label(cx, &block(&said, "legend-1")).as_deref(),
        Some("Failures")
    );
}

#[gpui_kit::test]
fn chart_table_switches_copy_copies_the_table(cx: &mut TestAppContext) {
    let said = reply(BAR);
    let (_user, shell, cx) = answered(&said, cx);
    let id = |part: &str| block(&said, part);
    until(&shell, cx, "the chart is drawn", |cx| {
        present(cx, id("plot"))
    });

    click(cx, id("faces-table"));
    settle(&shell, cx);
    assert!(!present(cx, id("plot")), "Table hides the chart");
    assert_eq!(label(cx, &id("cell-0-1")).as_deref(), Some("Builds (runs)"));
    assert_eq!(label(cx, &id("cell-2-0")).as_deref(), Some("Tue"));
    assert_eq!(label(cx, &id("cell-2-1")).as_deref(), Some("7.5"));
    click(cx, id("faces-chart"));
    settle(&shell, cx);
    assert!(present(cx, id("plot")), "Chart shows the chart again");
    assert!(!present(cx, id("cell-0-1")));

    assert_eq!(label(cx, &id("copy")).as_deref(), Some("Copy the table"));
    click(cx, id("copy"));
    settle(&shell, cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(BAR_TABLE));
    assert_eq!(toasts(&shell, cx), [COPIED]);
}

#[gpui_kit::test]
fn an_invalid_block_stays_its_source_with_the_reason(cx: &mut TestAppContext) {
    let pie = r#"{"type": "pie", "x": ["a"], "series": [{"name": "A", "values": [1]}]}"#;
    let said = reply(pie);
    let (_user, shell, cx) = answered(&said, cx);

    until(&shell, cx, "the reason shows", |cx| {
        present(cx, block(&said, "reason"))
    });
    assert_eq!(
        label(cx, &block(&said, "reason")).as_deref(),
        Some("This chart could not be drawn: `type` is \"bar\" or \"line\", not \"pie\".")
    );
    assert!(present(cx, block(&said, "source")), "it stays its source");
    assert!(!present(cx, block(&said, "plot")));
    click(cx, block(&said, "copy"));
    settle(&shell, cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(pie), "copy copies the source");
}

#[gpui_kit::test]
fn a_block_still_streaming_shows_its_source_then_the_chart(cx: &mut TestAppContext) {
    let whole = reply(BAR);
    let first = &whole[..whole.find("\"series\"").unwrap()];
    // The daemon holds back the last word of a reply still streaming and records it when the
    // agent does something else: a permission it asks, which draws nothing.
    let asks = json!({"permission": {"tool": "Bash", "title": "ls"}});
    let user = user(json!({"turns": [{"when": "stream it", "do": [
        {"say": first}, asks, {"hold": "chunk-0"},
        {"say": &whole[first.len()..]}
    ]}]}));
    project(&user);
    let agent = run(&user, "stream it");
    let (shell, cx) = window(&user, None, &agent, cx);

    until(&shell, cx, "the open fence shows", |cx| {
        shows(&shell, cx, first)
    });
    settle(&shell, cx);
    let id = |part: &str| block(first, part);
    assert!(present(cx, id("source")), "the source shows as it grows");
    assert_eq!(label(cx, &id("arriving")).as_deref(), Some(ARRIVING));
    assert!(!present(cx, id("reason")), "a half block is no error");
    assert!(!present(cx, id("plot")));

    std::fs::write(user.path("fake/chunk-0"), "").unwrap();
    until(&shell, cx, "the fence closes", |cx| {
        shows(&shell, cx, &whole)
    });
    until(&shell, cx, "the chart is drawn", |cx| {
        present(cx, id("plot"))
    });
    settle(&shell, cx);
    assert!(!present(cx, id("source")), "the source faded out");
    assert!(!present(cx, id("arriving")), "the waiting line folded away");
}

#[gpui_kit::test]
fn a_session_on_another_machine_shows_the_same_chart(cx: &mut TestAppContext) {
    let said = reply(LINE);
    let script = json!({"turns": [{"when": "", "do": [{"say": said}]}]});
    let (_hub, pc, server) = pc_and_server_on(Machine::of(user(script.clone())), user(script));
    project(&server.user);
    let started = server
        .user
        .call(
            "agent.start",
            json!({"project": "app", "message": "Chart the week"}),
        )
        .unwrap();
    let there = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the server's session answered", || {
        let shown = server
            .user
            .call("agent.show", json!({"agent": there, "after": 0}))
            .unwrap();
        shown.to_string().contains("That is all.")
    });

    let device = Some(Device::in_folder(pc.folder()));
    let (shell, cx) = window(&pc.user, device, &elsewhere_id("server", &there), cx);
    until(&shell, cx, "the server's reply shows", |cx| {
        shows(&shell, cx, &said)
    });
    until(&shell, cx, "the chart is drawn here", |cx| {
        present(cx, block(&said, "plot"))
    });
    assert_eq!(
        label(cx, &block(&said, "meta")).as_deref(),
        Some("chart · line")
    );
    assert_eq!(
        label(cx, &block(&said, "legend-1")).as_deref(),
        Some("Failures")
    );
}

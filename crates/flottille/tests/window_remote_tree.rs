//! The scenarios of #819: sessions on other machines shown under their pilot (`docs/remote.md`,
//! "Requests from another machine's clients", "A tree across machines"). On GPUI's test platform
//! in front of real daemons, each with its own temporary HOME and XDG folders, fake agents and no
//! keyring, and a hub served in the test on 127.0.0.1: the window signs with the device key file
//! of its machine's key folder. Throwaway repositories. No window opens on a screen.

use crate::common;
use crate::remote::{Machine, TestHub, pc_and_server_on};

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::protocol::Event;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::device::Device;
use flottille_window::leads::{led_row_id, led_waits_id};
use flottille_window::link::Connect;
use flottille_window::model::elsewhere_id;
use flottille_window::project::{SessionLine, session_end_id, session_menu_id, session_row_id};
use flottille_window::session_link::SessionUpdate;
use flottille_window::shell::Selection;
use flottille_window::state::{Mark, mark_id};
use flottille_window::tree::{session_id, session_mark_id};
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

/// How long a link, a launch or a read of the machines may take.
const WAIT: Duration = Duration::from_secs(60);

/// A user whose agents are the fake agent, Claude enabled and signed in (its login file only
/// there, never read), offers looked at often.
fn runner() -> User {
    let user = User::with_fake_agent()
        .with_env("FLOTTILLE_TEST_OFFER_MS", "300")
        .with_env("ANTHROPIC_API_KEY", "")
        .with_env("CLAUDE_CODE_OAUTH_TOKEN", "")
        .with_env("ANTHROPIC_AUTH_TOKEN", "");
    let claude = user.path("home/.claude");
    let user = user.with_env("CLAUDE_CONFIG_DIR", claude.to_str().unwrap());
    user.write_providers("[claude]\nenabled = true\n");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::write(claude.join(".credentials.json"), "{}").unwrap();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// The project `app` of `machine`, its one repository at `work/app`.
fn register(machine: &Machine) {
    let text = format!(
        "folder = \"{}\"\nworkspaces_root = \"{}\"\nbranch_prefix = \"\"\n\
         [[repositories]]\npath = \".\"\nbase = [\"main\"]\n",
        machine.user.path("work/app").display(),
        machine.user.path("work/app-work").display()
    );
    machine.user.write_project_file("app", &text);
    machine.user.call("project.list", json!({})).unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A hub, `pc` its first member with the project `app` on `feat/export`, and `server` a runner
/// paired with it, `app` registered there, its judge allowing; the two linked, `server` offering.
pub(crate) fn pc_and_server() -> (TestHub, Machine, Machine) {
    pc_and_server_as(runner())
}

/// The same, `server` being `user`.
fn pc_and_server_as(user: User) -> (TestHub, Machine, Machine) {
    let server = user.with_judge(json!([
        {"say": "{\"verdict\": \"allow\", \"reason\": \"It fits the task.\"}"}
    ]));
    let (hub, pc, server) = pc_and_server_on(Machine::of(runner()), server);
    let repo = pc.user.path("work/app");
    pc.user.git_init(&repo);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    pc.user.git(&repo, &["add", "."]);
    pc.user.git(&repo, &["commit", "--quiet", "-m", "first"]);
    pc.user
        .git(&repo, &["checkout", "--quiet", "-b", "feat/export"]);
    register(&pc);
    register(&server);
    eventually("server offers app", || {
        let machines = pc.remote();
        machines["machines"].as_array().unwrap().iter().any(|m| {
            m["name"] == "server"
                && m["offers"]["projects"]
                    .as_array()
                    .is_some_and(|projects| projects.iter().any(|p| p["name"] == "app"))
        })
    });
    (hub, pc, server)
}

/// A session the user starts in `app` on `pc`, its first turn ended, in `mode`: its id and its
/// MCP session.
fn root(pc: &Machine, mode: &str) -> (String, Mcp) {
    let opened = pc.user.received_requests("session/new").len();
    let started = pc
        .user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(&pc.user, opened);
    eventually("the root's first turn", || {
        pc.user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    pc.user
        .call("agent.mode", json!({"agent": id, "mode": mode}))
        .unwrap();
    (id, Mcp::initialize(&url, &authorization))
}

/// A session led by `pc`'s root started on `server`: its id there.
fn led_on_server(mcp: &Mcp) -> String {
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "base": "as it is", "machine": "server", "title": "Finish the export",
            "brief": "Finish the export of the report."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let at = answer
        .text
        .find("(agent ")
        .unwrap_or_else(|| panic!("no agent in {}", answer.text));
    answer.text[at + 7..at + 19].to_owned()
}

fn window<'a>(
    machine: &Machine,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: machine.user.path("os-release"),
        state_home: machine.user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: Connect = Arc::new(machine.user.connector());
    let device = Some(Device::in_folder(
        machine.user.path("state/flottille/remote"),
    ));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1280.), px(800.)));
    (shell, cx)
}

/// One step of the window as the platform would run it.
fn step(shell: &Entity<Shell>, by: Duration, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(by);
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
        step(shell, Duration::from_millis(16), cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        step(shell, Duration::from_millis(16), cx);
    }
}

fn present(cx: &mut VisualTestContext, id: gpui_kit::ElementId) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label(cx: &mut VisualTestContext, id: gpui_kit::ElementId) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// The heights of `frame`: none once it is gone.
fn heights(cx: &mut VisualTestContext, frame: &str) -> Vec<f32> {
    cx.update(|window, _| {
        window
            .find_all(frame.to_owned())
            .iter()
            .map(|found| f32::from(found.bounds().size.height))
            .collect()
    })
}

/// The row of the launch `agent` of another machine among its pilot's Agents.
fn launch_id(agent: &str) -> gpui_kit::ElementId {
    gpui_kit::ElementId::Name(format!("rail-remote-{agent}").into())
}

/// The frame the row of the launch `agent` unfolds and folds away in.
fn launch_frame(agent: &str) -> String {
    format!("rail-remote-{agent}-block")
}

/// What the row of the launch `row` among its pilot's Agents says of its machine and its state:
/// `server · running`.
fn machine_said(cx: &mut VisualTestContext, row: &str) -> Option<String> {
    let agent = row.split('@').next().unwrap_or_default();
    label(
        cx,
        gpui_kit::ElementId::Name(format!("rail-remote-{agent}-state").into()),
    )
    .or_else(|| label(cx, flottille_window::leads::led_waits_id(row)))
}

/// What the window says of the state of the launch `row`, as its pilot's panel and row carry it.
fn mark_said(shell: &Entity<Shell>, row: &str, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |s, _| {
        s.snapshot()
            .elsewhere(row)
            .map(|session| session.mark_said.clone())
            .unwrap_or_default()
    })
}

/// The session whose Agents panel holds the launch `row`.
fn pilot_of(shell: &Entity<Shell>, row: &str, cx: &mut VisualTestContext) -> Option<String> {
    shell.read_with(cx, |s, _| {
        s.snapshot()
            .elsewhere(row)
            .and_then(|session| session.pilot.clone())
    })
}

/// The window on `pc`, its pilot's page open with the session launched on `server` among its
/// Agents: a session an agent launched is no row of the sidebar (#1537).
fn the_led_row<'a>(
    pc: &Machine,
    agent: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext, String) {
    let (shell, cx) = window(pc, cx);
    let row = elsewhere_id("server", agent);
    until(&shell, cx, "its pilot", |cx| {
        pilot_of(&shell, &row, cx).is_some()
    });
    let pilot = pilot_of(&shell, &row, cx).unwrap();
    open_page(&shell, &pilot, cx);
    until(&shell, cx, "its row among its pilot's Agents", |cx| {
        present(cx, launch_id(agent))
    });
    settle(&shell, cx);
    assert!(
        !rows_of_app(&shell, cx).contains(&row),
        "a row of the sidebar"
    );
    (shell, cx, row)
}

#[gpui_kit::test]
fn a_session_on_another_machine_shows_in_its_pilot_s_panel_with_the_machine(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let (_pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    eventually("the session runs on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok()
    });

    let (_shell, cx, row) = the_led_row(&pc, &agent, cx);

    // Among its pilot's Agents, tied to it, with its title.
    assert!(present(cx, turn_of(&row)), "tied to its pilot");
    let named = label(cx, launch_id(&agent)).unwrap_or_default();
    assert_eq!(named, "Finish the export on server");
    // Its machine's name and its state, as that machine lists it or as last known.
    let said = machine_said(cx, &row).unwrap_or_default();
    assert!(said.starts_with("server · "), "{said}");
    let state = said.trim_start_matches("server · ");
    assert!(
        ["running", "idle", "waiting", "reported"].contains(&state),
        "{said}"
    );
}

/// A hub, `pc` its first member with the project `app` on `feat/export`, `more` the more lines of
/// its file, and `server` a runner paired with it that has no project: the launch makes it there.
fn pc_and_bare_server(more: &str) -> (TestHub, Machine, Machine) {
    let server = runner().with_judge(json!([
        {"say": "{\"verdict\": \"allow\", \"reason\": \"It fits the task.\"}"}
    ]));
    let (hub, pc, server) = pc_and_server_on(Machine::of(runner()), server);
    let repo = pc.user.path("work/app");
    pc.user.git_init(&repo);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    pc.user.git(&repo, &["add", "."]);
    pc.user.git(&repo, &["commit", "--quiet", "-m", "first"]);
    pc.user
        .git(&repo, &["checkout", "--quiet", "-b", "feat/export"]);
    // No branch convention of its own: one would make the launch the user's to decide there.
    let text = format!(
        "folder = \"{}\"\nworkspaces_root = \"{}\"\n{more}\n\
         [[repositories]]\npath = \".\"\nbase = [\"main\"]\n",
        pc.user.path("work/app").display(),
        pc.user.path("work/app-work").display()
    );
    pc.user.write_project_file("app", &text);
    pc.user.call("project.list", json!({})).unwrap();
    eventually("server offers Claude", || {
        pc.remote()["machines"].as_array().unwrap().iter().any(|m| {
            m["name"] == "server"
                && m["offers"]["agents"]
                    .as_array()
                    .is_some_and(|agents| agents.iter().any(|a| a == "claude"))
        })
    });
    (hub, pc, server)
}

#[gpui_kit::test]
fn the_making_of_a_project_shows_on_the_launch_s_row(cx: &mut TestAppContext) {
    // The project is made there, and its session says nothing back for a while.
    let (_hub, pc, server) = pc_and_bare_server("");
    server.user.fake_script(json!({"turns": [
        {"when": "Finish the export", "do": [{"wait": 60000}, {"say": "done"}]}
    ]}));
    let (_pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    eventually("the session made on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok()
    });

    let (shell, cx, row) = the_led_row(&pc, &agent, cx);

    let deadline = Instant::now() + WAIT;
    loop {
        step(&shell, Duration::from_millis(16), cx);
        let said = machine_said(cx, &row);
        if said.as_deref() == Some("server · preparing app") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the row says {said:?}\n{}",
            server.log()
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The page in front, and the agent it shows.
fn showing(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<(String, String)> {
    shell.read_with(cx, |s, cx| {
        s.main().read(cx).session_page().map(|page| {
            let page = page.read(cx);
            (page.id().to_owned(), page.shown().to_owned())
        })
    })
}

/// How many rows the conversation shown holds.
fn conversation_rows(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .session_page()
            .map_or(0, |page| page.read(cx).conversation().read(cx).rows().len())
    })
}

#[gpui_kit::test]
fn a_launch_of_another_machine_opens_in_its_pilot_s_page_with_the_panel_kept(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    eventually("the session runs on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok()
    });
    let (shell, cx, row) = the_led_row(&pc, &agent, cx);

    cx.update(|window, cx| window.click(format!("rail-remote-{agent}-row"), cx));

    // Its conversation, read on server, opens in its pilot's page, as a child's would: nothing
    // moves to another page, and the panel stays with its pilot in view.
    until(&shell, cx, "its conversation in its pilot's page", |cx| {
        showing(&shell, cx).is_some_and(|(page, shown)| page == pilot && shown != pilot)
            && conversation_rows(&shell, cx) > 0
    });
    settle(&shell, cx);
    assert_eq!(shell.read_with(cx, |s, _| s.machine_shown()), None);
    assert!(present(cx, launch_id(&agent)), "the panel stays");
    assert!(
        present(
            cx,
            gpui_kit::ElementId::Name(format!("rail-row-{pilot}").into())
        ),
        "the parent stays in view"
    );
    assert_eq!(
        label(cx, flottille_window::session::LAUNCHED_BY.into()).as_deref(),
        Some("launched by the conversation")
    );
    let page = shell.read_with(cx, |s, cx| {
        s.main().read(cx).session_page().cloned().unwrap()
    });
    assert!(
        page.read_with(cx, |p, _| p.reply().is_none()),
        "no composer"
    );
    let (bar, back) = page.read_with(cx, |p, _| p.read_only_text()).unwrap();
    assert!(bar.starts_with("Launched by the conversation, "), "{bar}");
    assert_eq!(back, "Back");
    assert!(server.log().contains("asked by pc"), "{}", server.log());
    assert!(!rows_of_app(&shell, cx).contains(&row));

    // Back: the pilot's conversation.
    cx.update(|window, cx| window.click("back-to-root", cx));
    until(&shell, cx, "the pilot's conversation", |cx| {
        showing(&shell, cx) == Some((pilot.clone(), pilot.clone()))
    });

    // Stop goes to the machine it runs on.
    cx.update(|window, cx| window.click(format!("rail-remote-{agent}-row"), cx));
    until(&shell, cx, "its conversation again", |cx| {
        showing(&shell, cx).is_some_and(|(page, shown)| page == pilot && shown != pilot)
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(flottille_window::session::STOP_SHOWN, cx));
    eventually("it ended on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok_and(|shown| shown["agent"]["state"] == "ended")
    });
    assert_ne!(
        pc.user.call("agent.show", json!({"agent": pilot})).unwrap()["agent"]["state"],
        "ended",
        "its launcher goes on"
    );
}

/// The question the session `agent` of `machine` asks its pilot, once it waits on it: its number.
fn asked_of_pilot(machine: &Machine, agent: &str) -> u64 {
    let deadline = Instant::now() + WAIT;
    loop {
        let tree = machine
            .user
            .call("agent.tree", json!({"agent": agent}))
            .unwrap();
        let entry = &tree["agents"][0];
        if entry["waiting_on"] == "pilot"
            && let Some(seq) = entry["launcher_questions"][0]["seq"].as_u64()
        {
            return seq;
        }
        assert!(
            Instant::now() < deadline,
            "it never asked its pilot: {entry}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[gpui_kit::test]
fn the_pilot_s_page_answers_a_question_of_a_launch_of_another_machine(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    server.user.fake_script(json!({"turns": [
        {"when": "Finish the export of the report.", "times": 1, "do": [
            {"mcp": {"tool": "ask", "arguments": {"questions": [{"question": "CSV or JSON first?",
                "options": [{"label": "CSV"}, {"label": "JSON"}]}]}}}
        ]}
    ]}));
    let (pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    let seq = asked_of_pilot(&server, &agent);
    let (shell, cx, _) = the_led_row(&pc, &agent, cx);

    cx.update(|window, cx| window.click(format!("rail-remote-{agent}-row"), cx));
    until(&shell, cx, "its conversation in its pilot's page", |cx| {
        showing(&shell, cx).is_some_and(|(page, shown)| page == pilot && shown != pilot)
            && conversation_rows(&shell, cx) > 0
    });
    let page = shell.read_with(cx, |s, cx| {
        s.main().read(cx).session_page().cloned().unwrap()
    });

    // Its question is the user's to answer too, as one of a launch of the page's own machine.
    until(&shell, cx, "its question's card", |cx| {
        page.read_with(cx, |p, cx| p.ask_dock().read(cx).card(seq, cx).is_some())
    });
    let (bar, _) = page.read_with(cx, |p, _| p.read_only_text()).unwrap();
    assert!(
        bar.ends_with(flottille_window::session::LAUNCHER_ANSWERS),
        "{bar}"
    );

    // The answer goes to the machine it runs on, to it.
    page.update(cx, |p, cx| {
        let answer = flottille_core::question::Answer {
            choices: vec!["CSV".to_owned()],
            text: String::new(),
        };
        p.answer_question(seq, vec![answer], cx)
    });
    eventually("it waits on its pilot no more", || {
        server
            .user
            .call("agent.tree", json!({"agent": agent}))
            .unwrap()["agents"][0]["waiting_on"]
            .is_null()
    });
}

/// `pc`'s pilot and the session it led on `server`, which asks there to read `.env` (a call
/// held for the user): the pilot, the session's id there, and the request's number there.
fn launch_that_asks(pc: &Machine, server: &Machine) -> (String, String, u64) {
    server.user.fake_script(json!({"turns": [
        {"when": "Finish the export of the report.", "times": 1, "do": [
            {"mcp": {"tool": "fs_read", "arguments": {"path": ".env"}}},
            {"say": "I asked to read it."}
        ]}
    ]}));
    let (pilot, mcp) = root(pc, "auto");
    let agent = led_on_server(&mcp);
    let number = || held_on(server, &agent);
    eventually("its call is held on server", || number().is_some());
    (pilot, agent.clone(), number().unwrap())
}

/// The number of the call `agent` asked on `machine` that waits for the user.
fn held_on(machine: &Machine, agent: &str) -> Option<u64> {
    machine.user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["agent"] == agent && r["tool"] == "fs_read")
        .and_then(|r| r["number"].as_u64())
}

/// The decision `machine` took on its request `number` of the tree of `agent`.
fn decided_on(machine: &Machine, agent: &str, number: u64) -> serde_json::Value {
    let listed = machine
        .user
        .call("approval.list", json!({"tree": agent}))
        .unwrap();
    listed["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["number"] == number)
        .map_or(serde_json::Value::Null, |r| r["decision"].clone())
}

/// The id of a part of the card of `server`'s request `number`: told from this machine's own.
fn server_card(part: &str, number: u64) -> gpui_kit::ElementId {
    gpui_kit::ElementId::Name(format!("{part}-server-{number}").into())
}

#[gpui_kit::test]
fn a_launched_session_of_another_machine_s_request_is_answered_here(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, agent, number) = launch_that_asks(&pc, &server);
    let (shell, cx, _) = the_led_row(&pc, &agent, cx);

    cx.update(|window, cx| window.click(format!("rail-remote-{agent}-row"), cx));
    until(&shell, cx, "its conversation in its pilot's page", |cx| {
        showing(&shell, cx).is_some_and(|(page, shown)| page == pilot && shown != pilot)
            && conversation_rows(&shell, cx) > 0
    });

    // Its request is on its page as any request: its line, and its card with its actions.
    until(&shell, cx, "its request's line and card", |cx| {
        present(
            cx,
            gpui_kit::ElementId::Name(format!("approval-line-{number}").into()),
        ) && present(cx, server_card("allow", number))
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(server_card("allow", number), cx));
    eventually("server answered it", || held_on(&server, &agent).is_none());
    assert_eq!(decided_on(&server, &agent, number), json!("once"));
}

#[gpui_kit::test]
fn a_remote_launch_s_request_waits_for_you_in_its_launcher_s_rail_while_the_launcher_is_shown(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, agent, number) = launch_that_asks(&pc, &server);
    let (shell, cx, _) = the_led_row(&pc, &agent, cx);

    // The pilot's own conversation shown: the card waits in its rail, as a local launch's does.
    until(&shell, cx, "its card in the pilot's rail", |cx| {
        present(cx, server_card("allow", number))
    });
    settle(&shell, cx);
    assert_eq!(showing(&shell, cx), Some((pilot.clone(), pilot.clone())));
    // Its line is its own conversation's, not the pilot's.
    assert!(!present(
        cx,
        gpui_kit::ElementId::Name(format!("approval-line-{number}").into())
    ));
    cx.update(|window, cx| window.click(server_card("allow", number), cx));
    eventually("server answered it", || held_on(&server, &agent).is_none());
    assert_eq!(decided_on(&server, &agent, number), json!("once"));
    until(&shell, cx, "its card leaves", |cx| {
        !present(cx, server_card("allow", number))
    });
}

#[gpui_kit::test]
fn a_local_answer_that_comes_back_while_a_remote_launch_is_shown_decides_only_its_own_request(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, agent, number) = launch_that_asks(&pc, &server);
    let (shell, cx, _) = the_led_row(&pc, &agent, cx);
    cx.update(|window, cx| window.click(format!("rail-remote-{agent}-row"), cx));
    until(
        &shell,
        cx,
        "the remote launch shown, its card waiting",
        |cx| {
            showing(&shell, cx).is_some_and(|(page, shown)| page == pilot && shown != pilot)
                && present(cx, server_card("allow", number))
        },
    );
    let page = shell.read_with(cx, |s, cx| {
        s.main().read(cx).session_page().cloned().unwrap()
    });

    // The answer to a request of `pc` bearing the same number comes back now, as the Allow of a
    // card of the pilot's tree clicked before the launch was opened.
    page.update(cx, |page, cx| {
        page.answered(
            flottille_window::session::RequestKey::page(number),
            Some("once".to_owned()),
            None,
            cx,
        )
    });
    settle(&shell, cx);

    // Server's request still waits, here and there.
    assert!(present(cx, server_card("allow", number)));
    assert_eq!(
        page.read_with(cx, |p, _| p.decision(number).map(str::to_owned)),
        None
    );
    assert_eq!(held_on(&server, &agent), Some(number));
}

#[gpui_kit::test]
fn a_refused_stop_of_a_launch_of_another_machine_is_said_in_its_launcher_s_page(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    eventually("the session runs on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok()
    });
    let (shell, cx, _) = the_led_row(&pc, &agent, cx);
    cx.update(|window, cx| window.click(format!("rail-remote-{agent}-row"), cx));
    until(&shell, cx, "its conversation in its pilot's page", |cx| {
        showing(&shell, cx).is_some_and(|(page, shown)| page == pilot && shown != pilot)
            && conversation_rows(&shell, cx) > 0
    });
    settle(&shell, cx);

    // It ends on server before the page hears of it: server refuses the Stop, and the page that
    // sent it says so, as for a launch of its own machine.
    server
        .user
        .call("agent.stop", json!({"agent": agent}))
        .unwrap();
    cx.update(|window, cx| window.click(flottille_window::session::STOP_SHOWN, cx));
    until(&shell, cx, "the refusal said", |cx| {
        shell.read_with(cx, |s, cx| {
            s.toasts()
                .read(cx)
                .toasts()
                .any(|toast| toast.title() == flottille_window::session::NOT_STOPPED)
        })
    });
}

/// A picture of `width` by 8 pixels, in PNG, in base64.
fn picture(width: u32) -> String {
    use base64::Engine as _;
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_fn(width, 8, |x, y| {
        image::Rgb([(x * 7) as u8, (y * 9) as u8, 3])
    })
    .write_to(&mut out, image::ImageFormat::Png)
    .unwrap();
    base64::engine::general_purpose::STANDARD.encode(out.into_inner())
}

#[gpui_kit::test]
fn the_pictures_of_a_launch_of_another_machine_are_read_on_its_machine(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    server
        .user
        .fake_script(json!({"images": true, "turns": []}));
    let (pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    eventually("the session at rest on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok_and(|shown| shown["agent"]["state"] == "idle")
    });
    // The user of server shows it a picture there.
    server
        .user
        .call(
            "agent.send",
            json!({"agent": agent, "message": "this one [Image 1: shot.png] overflows",
                "images": [{"mime": "image/png", "data": picture(60)}]}),
        )
        .unwrap();
    let (shell, cx, _) = the_led_row(&pc, &agent, cx);

    cx.update(|window, cx| window.click(format!("rail-remote-{agent}-row"), cx));
    until(&shell, cx, "its conversation in its pilot's page", |cx| {
        showing(&shell, cx).is_some_and(|(page, shown)| page == pilot && shown != pilot)
            && conversation_rows(&shell, cx) > 0
    });
    let page = shell.read_with(cx, |s, cx| {
        s.main().read(cx).session_page().cloned().unwrap()
    });

    // Its picture is read where it was sent, on server.
    until(&shell, cx, "its picture read", |cx| {
        page.read_with(cx, |p, _| p.pictures_read() == 1)
    });
}

#[gpui_kit::test]
fn the_window_s_history_keeps_a_launch_of_another_machine_shown(cx: &mut TestAppContext) {
    use flottille_window::history::Way;
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    eventually("the session runs on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok()
    });
    let (shell, cx, row) = the_led_row(&pc, &agent, cx);
    cx.update(|window, cx| window.click(format!("rail-remote-{agent}-row"), cx));
    until(&shell, cx, "its conversation in its pilot's page", |cx| {
        showing(&shell, cx) == Some((pilot.clone(), row.clone()))
    });
    settle(&shell, cx);

    // Back shows its pilot's conversation, Forward shows it again, read on server.
    shell.update_in(cx, |s, window, cx| s.go(Way::Back, window, cx));
    until(&shell, cx, "the pilot's conversation", |cx| {
        showing(&shell, cx) == Some((pilot.clone(), pilot.clone()))
    });
    shell.update_in(cx, |s, window, cx| s.go(Way::Forward, window, cx));
    until(&shell, cx, "its conversation again", |cx| {
        showing(&shell, cx) == Some((pilot.clone(), row.clone()))
            && conversation_rows(&shell, cx) > 0
    });
    let aside = shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .session_page()
            .and_then(|page| page.read(cx).aside().map(|launch| launch.agent.clone()))
    });
    assert_eq!(aside.as_deref(), Some(agent.as_str()));
}

#[gpui_kit::test]
fn its_state_follows_offline_and_back(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (_pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    eventually("the session runs on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok()
    });
    let (shell, cx, row) = the_led_row(&pc, &agent, cx);
    let before = machine_said(cx, &row).unwrap_or_default();
    assert!(!before.contains("offline"), "{before}");

    assert!(server.user.run(&["daemon", "stop"]).status.success());
    pc.wait_for("server", "offline");
    until(&shell, cx, "the row says server is offline", |cx| {
        machine_said(cx, &row).is_some_and(|said| said.starts_with("server · offline since "))
    });

    server.user.status();
    pc.wait_for("server", "online");
    until(&shell, cx, "the row says its state again", |cx| {
        machine_said(cx, &row)
            .is_some_and(|said| said.starts_with("server · ") && !said.contains("offline"))
    });
}

#[gpui_kit::test]
fn rows_of_other_machines_unfold_and_fold_away(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    // In Full, its end is let through as a session's it leads on this machine would be.
    let (pilot, mcp) = root(&pc, "full");
    let (shell, cx) = window(&pc, cx);
    open_page(&shell, &pilot, cx);
    settle(&shell, cx);

    // A launch arriving unfolds its row into its pilot's panel (#1537).
    let agent = led_on_server(&mcp);
    let frame = launch_frame(&agent);
    until(&shell, cx, "the row comes", |cx| {
        !heights(cx, &frame).is_empty()
    });
    let coming = heights(cx, &frame).into_iter().fold(f32::MAX, f32::min);
    settle(&shell, cx);
    let full = heights(cx, &frame).into_iter().fold(0., f32::max);
    assert!(full > 0., "{full}");
    assert!(
        coming < full,
        "the row unfolds from nothing: {coming} of {full}"
    );

    let stopped = mcp.call("agent_stop", json!({"agent_id": agent}));
    assert!(!stopped.error, "{}", stopped.text);
    eventually("the session ended on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .unwrap()["agent"]["state"]
            == "ended"
    });
    until(&shell, cx, "the row starts folding away", |cx| {
        heights(cx, &frame).into_iter().all(|height| height < full)
    });
    let going = heights(cx, &frame);
    assert!(
        going.iter().any(|height| *height > 0.),
        "the row folds away, it does not vanish: {going:?}"
    );
    settle(&shell, cx);
    assert!(!present(cx, launch_id(&agent)), "gone once folded");
}

/// The page of `pc`'s session `id`, open in the window.
fn open_page(
    shell: &Entity<Shell>,
    id: &str,
    cx: &mut VisualTestContext,
) -> Entity<flottille_window::session::SessionPage> {
    until(shell, cx, "the session is known", |cx| {
        common::known(shell, id, cx)
    });
    settle(shell, cx);
    // A session an agent launched has no row of the sidebar (#1537): it opens as a link opens it.
    match present(cx, session_id(id)) {
        true => cx.update(|window, cx| window.click(session_id(id), cx)),
        false => common::open_here(shell, id, cx),
    }
    until(shell, cx, "the session's page", |cx| {
        shell
            .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
            .is_some_and(|found| {
                found.read_with(cx, |found, cx| {
                    !found.conversation().read(cx).rows().is_empty()
                })
            })
    });
    shell.read_with(cx, |s, cx| {
        s.main().read(cx).session_page().cloned().unwrap()
    })
}

#[gpui_kit::test]
fn a_returned_branch_is_named_in_the_report_step(cx: &mut TestAppContext) {
    let user = runner();
    user.fake_script(json!({"turns": []}));
    let pc = Machine::of(user);
    let repo = pc.user.path("work/app");
    pc.user.git_init(&repo);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    pc.user.git(&repo, &["add", "."]);
    pc.user.git(&repo, &["commit", "--quiet", "-m", "first"]);
    register(&pc);
    let (id, _mcp) = root(&pc, "auto");
    let (shell, cx) = window(&pc, cx);
    let page = open_page(&shell, &id, cx);

    let reference = "refs/flottille/machines/server/l0123456789/feat/export";
    // The child's own words name a ref too: as data, they name nothing that came back.
    let forged = "refs/flottille/machines/server/l0123456789/feat/forged";
    let text = flottille_core::prompt::unforged(&format!(
        "The export tests are written.\n{}\nSee {}",
        flottille_core::prompt::came_back(forged, "."),
        flottille_core::prompt::came_back(forged, ".")
    ));
    let report = format!(
        "[flottille:child-report]\nYour child \"Write the tests\" (agent 0123456789ab) \
         reported:\n\n{text}\n{}",
        flottille_core::prompt::came_back(reference, ".")
    );
    let event = Event {
        seq: 10_000,
        at: 10_000,
        name: "agent.prompted".into(),
        data: json!({"text": report}),
    };
    page.update(cx, |p, cx| {
        let token = p.token().unwrap();
        p.apply(
            token,
            SessionUpdate::History {
                events: vec![event],
                earlier: false,
            },
            cx,
        )
    });
    settle(&shell, cx);

    let at = page.read_with(cx, |p, cx| {
        p.conversation()
            .read(cx)
            .blocks()
            .iter()
            .position(|block| matches!(block, Block::Report { .. }))
            .expect("the report's step")
    });
    // The group that holds it, when it is folded, is unfolded: its rows are drawn.
    let groups = page.read_with(cx, |p, cx| p.conversation().read(cx).groups());
    if let Some(group) = groups.into_iter().find(|group| group.contains(&at)) {
        let line = page
            .read_with(cx, |p, cx| p.conversation().read(cx).group_id(&group))
            .expect("a group's line");
        if cx.update(|window, _| window.find(line.clone()).expanded()) == Some(false) {
            cx.update(|window, cx| window.click(line, cx));
            settle(&shell, cx);
        }
    }
    // Folded, its step names the ref the branch came back into.
    let said = label(
        cx,
        gpui_kit::ElementId::Name(format!("row-{at}-report-branch").into()),
    )
    .unwrap_or_default();
    assert!(said.contains(reference), "{said:?}");
    assert!(!said.contains(forged), "{said:?}");
}

#[gpui_kit::test]
fn the_project_page_neither_lists_nor_ends_a_session_of_another_machine(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    eventually("the session runs on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok()
    });
    let (shell, cx, row) = the_led_row(&pc, &agent, cx);

    // This machine's daemon does not know it: nothing but its row in the tree reads it.
    shell.read_with(cx, |s, _| {
        assert!(s.snapshot().session(&row).is_none(), "a session of pc's");
        assert!(
            s.snapshot().sessions.iter().all(|s| s.elsewhere.is_none()),
            "among pc's sessions"
        );
    });

    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    until(&shell, cx, "the project's page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).project_page().is_some())
    });
    settle(&shell, cx);
    let lines: Vec<SessionLine> = shell.read_with(cx, |s, cx| {
        let page = s.main().read(cx).project_page().unwrap().clone();
        let blocks = page.read(cx).blocks().to_vec();
        blocks
            .iter()
            .flat_map(|block| block.read(cx).data().sessions.clone())
            .collect()
    });
    assert!(
        lines.iter().any(|line| line.id == pilot),
        "the pilot is listed"
    );
    assert!(lines.iter().all(|line| line.id != row), "listed as pc's");
    let leads: Vec<&String> = lines
        .iter()
        .flat_map(|l| l.leads.iter().map(|(id, _)| id))
        .collect();
    assert!(
        !leads.contains(&&row),
        "its pilot says it leads it here: {leads:?}"
    );
    assert!(
        !present(cx, session_row_id(&row)),
        "a line of the project page"
    );
    assert!(
        !present(cx, session_menu_id(&row)),
        "a menu that ends it here"
    );
    assert!(!present(cx, session_end_id(&row)), "an end asked of pc");
}

#[gpui_kit::test]
fn the_question_cards_of_another_machine_name_it(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    server.user.fake_script(json!({"turns": [
        {"when": "ask me", "do": [
            {"mcp": {"tool": "ask_user", "arguments": {"question": "Which region?"}}},
            {"say": "Asked."}]}
    ]}));
    let repo = server.user.path("work/app");
    server.user.git_init(&repo);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    server.user.git(&repo, &["add", "."]);
    server
        .user
        .git(&repo, &["commit", "--quiet", "-m", "first"]);
    let started = server
        .user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let shown = || {
        server
            .user
            .call("agent.show", json!({"agent": id}))
            .unwrap()["agent"]
            .clone()
    };
    eventually("its first turn on server", || shown()["state"] == "idle");
    server
        .user
        .call("agent.mode", json!({"agent": id, "mode": "auto"}))
        .unwrap();
    server
        .user
        .call("agent.send", json!({"agent": id, "message": "ask me"}))
        .unwrap();
    eventually("it asks the user on server", || {
        shown()["waiting_on_answer"] == true
    });
    let (shell, cx) = window(&pc, cx);
    settle(&shell, cx);

    // Its page is the server's, from its row of the one list.
    let row = flottille_window::model::elsewhere_id("server", &id);
    let page = open_page(&shell, &row, cx);
    until(&shell, cx, "the question's card", |cx| {
        page.read_with(cx, |p, cx| p.ask_dock().read(cx).shown().is_some())
    });
    settle(&shell, cx);
    let meta = page.read_with(cx, |p, cx| {
        let card = p.ask_dock().read(cx).shown().unwrap().clone();
        card.read(cx).meta(cx).to_string()
    });
    assert!(meta.ends_with(" · on server"), "{meta:?}");
}

/// Runs the window until it asked for no animation frame over a second of its clock and two of
/// real time (`window_at_rest`'s wait): what the daemons answer late has come.
fn quiet(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    const STEP: Duration = Duration::from_millis(16);
    let began = Instant::now();
    let mut last_asked = began;
    let mut still = Duration::ZERO;
    while still < Duration::from_secs(1) || last_asked.elapsed() < Duration::from_secs(2) {
        assert!(
            began.elapsed() < WAIT,
            "the window never stopped asking for animation frames"
        );
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(STEP);
        cx.run_until_parked();
        let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if asked == 0 {
            still += STEP;
        } else {
            still = Duration::ZERO;
            last_asked = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui_kit::test]
fn a_row_of_another_machine_draws_no_frame_at_rest(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    // A running row's spinner turns by design: a led session whose turn ended is at rest. (A
    // child that reported is no row of the sidebar any more, #1520.)
    let (_pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    eventually("its turn ended on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok_and(|shown| shown["agent"]["state"] == "idle")
    });
    let (shell, cx, row) = the_led_row(&pc, &agent, cx);
    until(&shell, cx, "the row says it is at rest", |cx| {
        matches!(
            machine_said(cx, &row).as_deref(),
            Some("server · idle" | "server · waiting")
        )
    });
    // The pulse of a new wait moves by design; past it, the dot is still.
    cx.executor()
        .advance_clock(flottille_window::state::PULSE_SPAN);
    quiet(&shell, cx);

    cx.update(|window, _| window.reset_layout_stats());
    let mut asked = 0;
    let mut gone = Duration::ZERO;
    while gone < Duration::from_secs(10) {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        asked += cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        gone += Duration::from_millis(16);
    }
    let drawn = cx.update(|window, _| window.layout_stats().frames);
    assert_eq!((drawn, asked), (0, 0), "(frames drawn, frames asked)");
}

#[gpui_kit::test]
fn the_session_header_names_its_machine_by_its_icon(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    let (pilot, _mcp) = root(&pc, "auto");
    let (shell, cx) = window(&pc, cx);
    open_page(&shell, &pilot, cx);

    // `[icon] pc / main`: the machine, then the place, in the header's path.
    until(&shell, cx, "the header names the machine", |cx| {
        label(cx, "session-machine".into()).as_deref() == Some("pc")
    });
    let mark = label(cx, "session-machine-mark".into()).unwrap_or_default();
    assert!(
        mark.contains(" in "),
        "its icon and colour, in words: {mark:?}"
    );
    assert!(present(cx, "session-place".into()), "the place stays");
}

#[gpui_kit::test]
fn a_session_led_on_another_machine_is_in_the_rail_with_its_machine_icon(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    eventually("the session runs on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok()
    });
    let (shell, cx, _row) = the_led_row(&pc, &agent, cx);
    open_page(&shell, &pilot, cx);

    let id = format!("rail-remote-{agent}");
    until(&shell, cx, "its row in the rail's Agents", |cx| {
        present(cx, id.clone().into())
    });
    let said = label(cx, id.clone().into()).unwrap_or_default();
    assert!(said.starts_with("Finish the export"), "{said}");
    assert!(said.contains("server"), "{said}");
    let mark = label(cx, format!("{id}-mark").into()).unwrap_or_default();
    assert!(mark.contains(" in "), "{mark:?}");
}

#[gpui_kit::test]
fn a_session_led_on_another_machine_is_indented_under_its_pilot_with_its_branch_line(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    eventually("the session runs on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok()
    });
    let (shell, cx, key) = the_led_row(&pc, &agent, cx);
    open_page(&shell, &pilot, cx);

    let row = gpui_kit::ElementId::Name(format!("rail-remote-{agent}-row").into());
    until(&shell, cx, "its row in the rail's Agents", |cx| {
        present(cx, row.clone())
    });
    settle(&shell, cx);
    // Under its pilot's row, indented as a child is, with the line of a child.
    let (root_row, launch) = cx.update(|window, _| {
        (
            window.find(format!("rail-row-{pilot}")).bounds(),
            window.find(row.clone()).bounds(),
        )
    });
    assert!(launch.left() > root_row.left(), "{root_row:?} {launch:?}");
    assert!(launch.top() >= root_row.bottom(), "{root_row:?} {launch:?}");
    assert!(present(cx, turn_of(&key)), "no branch line");
}

/// The turn of the kit's connector on the rail's row `row`.
fn turn_of(row: &str) -> gpui_kit::ElementId {
    gpui_design_system::tie_turn_id(gpui_kit::ElementId::Name(row.to_owned().into()))
}

/// Whether two positions are within half a pixel of each other: a line of one pixel is centred.
fn near(a: gpui_kit::Pixels, b: gpui_kit::Pixels) -> bool {
    f32::from(a - b).abs() <= 0.5
}

/// That `turn` ends against the left side of the drawn `icon`, at its middle.
fn ends_at(turn: gpui_kit::Bounds<gpui_kit::Pixels>, icon: gpui_kit::Bounds<gpui_kit::Pixels>) {
    assert!(
        near(turn.right(), icon.left()),
        "against the left side of the drawn icon: {turn:?} {icon:?}"
    );
    assert!(
        near(turn.bottom() - px(0.5), icon.center().y),
        "at the middle of the drawn icon: {turn:?} {icon:?}"
    );
}

#[gpui_kit::test]
fn a_launch_on_another_machine_s_turn_ends_at_its_machine_icon(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    eventually("the session runs on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok()
    });
    let (shell, cx, key) = the_led_row(&pc, &agent, cx);
    open_page(&shell, &pilot, cx);
    let row = gpui_kit::ElementId::Name(format!("rail-remote-{agent}-row").into());
    until(&shell, cx, "its row in the rail's Agents", |cx| {
        present(cx, row.clone())
    });
    settle(&shell, cx);

    let (turn, icon) = cx.update(|window, _| {
        (
            window.find(turn_of(&key)).bounds(),
            window.find(format!("rail-remote-{agent}-mark")).bounds(),
        )
    });
    ends_at(turn, icon);
}

#[gpui_kit::test]
fn a_led_session_s_turn_ends_at_its_icon(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on_one_repository();
    let (pilot, mcp) = root(&pc, "full");
    let (shell, cx) = window(&server, cx);
    let pilot_row = elsewhere_id("pc", &pilot);
    until(&shell, cx, "the pilot's row on server", |cx| {
        present(cx, session_id(&pilot_row))
    });
    let agent = led_on_server(&mcp);
    until(&shell, cx, "it is known on server", |cx| {
        common::known(&shell, &agent, cx)
    });
    cx.update(|window, cx| window.click(session_id(&pilot_row), cx));
    let led = led_row_id(&agent);
    until(&shell, cx, "its row among its pilot's Agents", |cx| {
        present(cx, led.clone())
    });
    settle(&shell, cx);

    let (turn, icon) = cx.update(|window, _| {
        let turn = window.find(turn_of(&agent)).bounds();
        let within = window.within(led.clone());
        let icon = [
            Mark::Spinner,
            Mark::Pulse,
            Mark::Hollow,
            Mark::Clock,
            Mark::Person,
            Mark::Check,
            Mark::Cross,
        ]
        .into_iter()
        .find_map(|mark| within.try_find(mark_id(mark)).map(|found| found.bounds()))
        .expect("its state icon");
        (turn, icon)
    });
    ends_at(turn, icon);
}

#[gpui_kit::test]
fn a_child_on_another_machine_is_in_the_sub_agents_list_with_its_machine_icon(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = root(&pc, "auto");
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "child", "machine": "server", "title": "Render the year",
            "brief": "Render a year of invoices."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let at = answer.text.find("(agent ").expect("an agent");
    let agent = answer.text[at + 7..at + 19].to_owned();
    eventually("the child runs on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok()
    });
    let (shell, cx) = window(&pc, cx);
    let page = open_page(&shell, &pilot, cx);

    // The conversation names the launch: its sub-agents card lists the child, on its machine.
    let call = |seq: u64, data: serde_json::Value, name: &str| Event {
        seq,
        at: seq,
        name: name.into(),
        data,
    };
    let events = vec![
        call(
            20_000,
            json!({"id": "l", "title": "mcp__flottille__agent_launch", "status": "in_progress",
                "raw_input": {"title": "Render the year", "kind": "child", "machine": "server"}}),
            "agent.tool_call",
        ),
        call(
            20_001,
            json!({"id": "l", "update": true, "status": "completed"}),
            "agent.tool_call",
        ),
        call(
            20_002,
            json!({"text": "Rendering it on the server."}),
            "agent.message",
        ),
    ];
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
    settle(&shell, cx);
    let at = page.read_with(cx, |p, cx| {
        p.conversation()
            .read(cx)
            .blocks()
            .iter()
            .position(|block| matches!(block, Block::SubAgents))
            .expect("the sub-agents card")
    });
    cx.update(|window, cx| window.click(format!("row-{at}-sub-agents-toggle"), cx));
    settle(&shell, cx);

    let row = format!("sub-agent-{}", elsewhere_id("server", &agent));
    assert!(present(cx, row.clone().into()), "{row}");
    let mark = label(cx, format!("{row}-mark").into()).unwrap_or_default();
    assert!(mark.contains(" in "), "{mark:?}");

    // At rest the row is whole. When its launch is no longer listed it folds away over several
    // frames, then is gone: the frames are drawn with no read of the machines, which would list
    // the launch again.
    let item = format!("{row}-item");
    let height = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .try_find(item.clone())
                .map(|found| f32::from(found.bounds().size.height))
        })
    };
    let whole = height(cx).expect("the row's frame");
    assert!(whole > 20., "{whole}");
    cx.update(|_, cx| {
        cx.set_global(flottille_window::model::RemoteAgents(Vec::new()));
        cx.refresh_windows();
    });
    let mut drawn = Vec::new();
    for _ in 0..60 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        match height(cx) {
            Some(height) => drawn.push(height),
            None => break,
        }
    }
    assert!(
        drawn.iter().any(|h| *h > 1. && *h < whole - 1.),
        "it folds before it is gone: {drawn:?}"
    );
    assert!(!present(cx, row.clone().into()), "gone once the fold ended");
}

/// A session led by `pc`'s root, in Ask, started on `server` and held there for its user: its id
/// there, once its request waits.
fn held_on_server(mcp: &Mcp, server: &Machine) -> String {
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "base": "as it is", "machine": "server", "title": "Finish the export",
            "brief": "You build the export of the report.\nStart with the totals."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let deadline = Instant::now() + WAIT;
    loop {
        let requests = server.user.call("approval.list", json!({})).unwrap();
        if let Some(agent) = requests["requests"][0]["agent"].as_str() {
            return agent.to_owned();
        }
        assert!(
            Instant::now() < deadline,
            "the launch was never held on server"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The state `machine` lists its session `agent` in, for the other machines.
fn listed_state(machine: &Machine, agent: &str) -> Option<String> {
    let lists = machine.user.call("remote.sessions", json!({})).ok()?;
    lists["this"]
        .as_array()?
        .iter()
        .find(|session| session["id"] == agent)
        .and_then(|session| session["state"].as_str())
        .map(str::to_owned)
}

#[gpui_kit::test]
fn a_launch_held_on_another_machine_shows_it_waits_for_the_user(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (_pilot, mcp) = root(&pc, "ask");
    let agent = held_on_server(&mcp, &server);

    // Its machine lists it as needing the user, as its own window shows it.
    eventually("server lists the held session as needing the user", || {
        listed_state(&server, &agent).as_deref() == Some("needs you")
    });
    let (shell, cx, row) = the_led_row(&pc, &agent, cx);
    // From the moment it is held, and for as long as it is, never running: the lists the
    // machines send each other meanwhile say the same.
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until {
        step(&shell, Duration::from_millis(16), cx);
        assert_eq!(mark_said(&shell, &row, cx), "Needs you on server");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        machine_said(cx, &row).as_deref(),
        Some("server · needs you")
    );
    let mark = shell.read_with(cx, |s, _| {
        s.snapshot()
            .elsewhere(&row)
            .and_then(|session| session.mark)
    });
    assert_eq!(mark, Some(flottille_window::state::AgentState::NeedsYou));
}

#[gpui_kit::test]
fn a_launch_held_on_another_machine_is_titled_with_its_title(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (_pilot, mcp) = root(&pc, "ask");
    let agent = held_on_server(&mcp, &server);

    // On the window of the machine it is held on: its title, never its brief's first line.
    let (shell, cx) = window(&server, cx);
    // Led by an agent of pc, it is in its pilot's panel, no row of the sidebar (#1537).
    until(&shell, cx, "the held session is known", |cx| {
        common::known(&shell, &agent, cx)
    });
    settle(&shell, cx);
    assert!(!present(cx, session_id(&agent)));
    let title = shell.read_with(cx, |s, _| {
        s.snapshot()
            .session(&agent)
            .map(|session| session.title.clone())
    });
    assert_eq!(title.as_deref(), Some("Finish the export"));
    // Its machine lists it so for the others.
    let lists = server.user.call("remote.sessions", json!({})).unwrap();
    let listed = lists["this"]
        .as_array()
        .unwrap()
        .iter()
        .find(|session| session["id"] == agent.as_str())
        .cloned()
        .unwrap_or_default();
    assert_eq!(listed["title"], "Finish the export", "{lists}");
}

#[gpui_kit::test]
fn the_page_of_a_held_launch_says_it_waits_for_the_user_s_decision(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (_pilot, mcp) = root(&pc, "ask");
    let agent = held_on_server(&mcp, &server);

    let (shell, cx) = window(&server, cx);
    let page = open_page(&shell, &agent, cx);
    settle(&shell, cx);
    let lines: Vec<String> = page.read_with(cx, |page, cx| {
        let conversation = page.conversation().read(cx);
        conversation
            .groups()
            .iter()
            .filter_map(|group| conversation.group_id(group))
            .collect()
    });
    let said: Vec<Option<String>> = lines
        .iter()
        .map(|line| label(cx, line.clone().into()))
        .collect();
    // No step was run: the line over its request says what it waits for, not `0 steps · 0.0s`.
    assert_eq!(
        said,
        [Some("Waits for your decision".to_owned())],
        "{lines:?}"
    );
}

#[gpui_kit::test]
fn a_running_root_of_another_machine_with_a_question_shows_needs_you(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    // Its own repository on server, for a session started there.
    let repo = server.user.path("work/app");
    server.user.git_init(&repo);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    server.user.git(&repo, &["add", "."]);
    server
        .user
        .git(&repo, &["commit", "--quiet", "-m", "first"]);
    // It runs, then asks the user and goes on working: an ask does not hold the turn.
    server.user.fake_script(json!({"turns": [
        {"when": "Export the totals", "do": [
            {"hold": "release"},
            {"mcp": {"tool": "ask", "arguments": {"question": "CSV or JSON first?"}}},
            {"wait": 60000},
            {"say": "done"}
        ]}
    ]}));
    let started = server
        .user
        .call(
            "agent.run",
            json!({"project": "app", "message": "Export the totals of the year"}),
        )
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();

    // Its row in the server's group of the tree, running, the window open before it asks.
    let (shell, cx) = window(&pc, cx);
    let row = elsewhere_id("server", &id);
    until(&shell, cx, "the running root of server", |cx| {
        label(cx, session_mark_id(&row)).as_deref() == Some("Running")
    });

    std::fs::write(server.user.path("fake/release"), "").unwrap();
    let deadline = Instant::now() + WAIT;
    loop {
        let agent = server
            .user
            .call("agent.show", json!({"agent": id}))
            .unwrap()["agent"]
            .clone();
        if agent["waiting_on_answer"] == true && agent["state"] == "working" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "it never asked while its turn ran: {agent}\n{}",
            server.log()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    // Needs you wins over running, as on its machine.
    let deadline = Instant::now() + WAIT;
    loop {
        step(&shell, Duration::from_millis(16), cx);
        let said = label(cx, session_mark_id(&row));
        if said.as_deref() == Some("Needs you") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the row says {said:?}, server lists it {:?}",
            listed_state(&server, &id)
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    let mark = shell.read_with(cx, |s, _| {
        s.snapshot()
            .elsewhere(&row)
            .and_then(|session| session.mark)
    });
    assert_eq!(mark, Some(flottille_window::state::AgentState::NeedsYou));

    let agent = server
        .user
        .call("agent.show", json!({"agent": id}))
        .unwrap()["agent"]
        .clone();
    assert_eq!(agent["state"], "working", "its turn still runs");
}

#[gpui_kit::test]
fn a_led_session_of_another_machine_that_asks_the_user_needs_you_in_its_pilot_s_panel(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    // It asks once its pilot's machine is off: the question goes to the user there.
    server.user.fake_script(json!({"turns": [
        {"when": "Finish the export of the report.", "times": 1, "do": [
            {"hold": "release"},
            {"mcp": {"tool": "ask", "arguments": {"question": "CSV or JSON first?"}}}
        ]}
    ]}));
    let (_pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    eventually("the session runs on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok_and(|shown| shown["agent"]["state"] == "working")
    });
    let stopped = pc.user.run(&["daemon", "stop"]);
    assert!(stopped.status.success(), "{}", pc.log());
    eventually("server sees pc offline", || {
        server.remote()["machines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["name"] == "pc" && m["state"] != "online")
    });
    std::fs::write(server.user.path("fake/release"), "").unwrap();
    eventually("the session waits on the user of server", || {
        server
            .user
            .call("agent.tree", json!({"agent": agent}))
            .unwrap()["agents"][0]["waiting_on"]
            == "user"
    });
    // pc back, its link to server up again.
    pc.user.status();
    eventually("pc sees server online", || {
        pc.remote()["machines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["name"] == "server" && m["state"] == "online")
    });

    // In its pilot's panel, its row says what server says of it: it needs the user there.
    let (shell, cx, row) = the_led_row(&pc, &agent, cx);
    let deadline = Instant::now() + WAIT;
    loop {
        step(&shell, Duration::from_millis(16), cx);
        let said = mark_said(&shell, &row, cx);
        if said == "Needs you on server" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the row says {said:?}, server lists it {:?}",
            listed_state(&server, &agent)
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(
        machine_said(cx, &row).as_deref(),
        Some("server · needs you")
    );
}

#[gpui_kit::test]
fn a_child_launched_from_another_machine_is_not_a_root_in_the_window(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = root(&pc, "auto");
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "child", "machine": "server", "title": "Write the tests",
            "brief": "Write the tests of the export."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let at = answer
        .text
        .find("(agent ")
        .unwrap_or_else(|| panic!("no agent in {}", answer.text));
    let child = answer.text[at + 7..at + 19].to_owned();
    eventually("the child runs on server", || {
        server
            .user
            .call("agent.show", json!({"agent": child}))
            .is_ok()
    });
    let (shell, cx) = window(&server, cx);

    open_page(&shell, &child, cx);

    // Its parent writes to it: a bar naming that agent stands where the composer would, with
    // nothing to go back to.
    until(&shell, cx, "the bar in place of the composer", |cx| {
        present(cx, "read-only".into())
    });
    let said = label(cx, "read-only".into()).unwrap_or_default();
    assert!(
        said.contains(&format!("a child of agent {pilot} of pc")),
        "{said}"
    );
    assert!(!present(cx, "composer-field".into()), "no composer");
    assert!(!present(cx, "back-to-root".into()));
}

/// The address of the one repository of `app`, on both machines: one project row on either window.
const APP: &str = "https://git.example/acme/app.git";

/// [`pc_and_server`], `app` over the same repository on both machines, each machine told the
/// other's: the sidebar of either window holds one row of `app`, with both machines' sessions.
fn pc_and_server_on_one_repository() -> (TestHub, Machine, Machine) {
    let (hub, pc, server) = pc_and_server();
    pc.user
        .git(&pc.user.path("work/app"), &["remote", "add", "origin", APP]);
    // A launch finds the project it runs in by a root commit in common (`travelled::recognise`):
    // a clone has the pc's, where a commit of its own would share it only when both fell in the
    // same second, else the server would make `app-2` and the session be in no row of `app`.
    let repo = server.user.path("work/app");
    let work = server.user.path("work");
    std::fs::create_dir_all(&work).unwrap();
    server.user.git(
        &work,
        &[
            "clone",
            "--quiet",
            "--branch",
            "main",
            pc.user.path("work/app").to_str().unwrap(),
            repo.to_str().unwrap(),
        ],
    );
    server
        .user
        .git(&repo, &["remote", "set-url", "origin", APP]);
    assert_eq!(
        server
            .user
            .git_output(&repo, &["rev-list", "--max-parents=0", "main"]),
        pc.user.git_output(
            &pc.user.path("work/app"),
            &["rev-list", "--max-parents=0", "main"]
        ),
        "the two repositories of app share no root commit"
    );
    register(&pc);
    register(&server);
    let told = |machine: &Machine| {
        machine.user.call("remote.sessions", json!({})).unwrap()["machines"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|m| m["projects"].as_array().cloned().unwrap_or_default())
            .any(|p| p["name"] == "app" && p["remotes"] == json!(["git.example/acme/app"]))
    };
    eventually("each machine is told the other's app", || {
        told(&pc) && told(&server)
    });
    (hub, pc, server)
}

/// Another window, on `machine`'s daemon, in the application of the first one.
fn open<'a>(
    machine: &Machine,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let connect: Connect = Arc::new(machine.user.connector());
    let device = Some(Device::in_folder(
        machine.user.path("state/flottille/remote"),
    ));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1280.), px(800.)));
    (shell, cx)
}

/// The ids of the rows of the project `app`, in the order the tree draws them.
fn rows_of_app(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.project("app")
            .map(|node| {
                node.read(cx)
                    .sessions(cx)
                    .iter()
                    .map(|row| row.read(cx).id().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    })
}

#[gpui_kit::test]
fn a_led_session_of_another_machine_is_in_its_pilot_s_panel(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on_one_repository();
    // In Full, its end is let through as a session's it leads on this machine would be.
    let (pilot, mcp) = root(&pc, "full");

    // On the machine it runs on: no row of the sidebar, as a local led session (#1537); its
    // pilot's page, that machine's, holds it among its Agents.
    let agent = {
        let (shell, cx) = window(&server, cx);
        let pilot_row = elsewhere_id("pc", &pilot);
        until(&shell, cx, "the pilot's row on server", |cx| {
            present(cx, session_id(&pilot_row))
        });
        settle(&shell, cx);

        let agent = led_on_server(&mcp);
        until(&shell, cx, "it is known on server", |cx| {
            common::known(&shell, &agent, cx)
        });
        settle(&shell, cx);
        assert!(
            !rows_of_app(&shell, cx).contains(&agent),
            "{:?}",
            rows_of_app(&shell, cx)
        );
        cx.update(|window, cx| window.click(session_id(&pilot_row), cx));
        let led = flottille_window::leads::led_row_id(&agent);
        let frame = format!("rail-led-item-{agent}");
        until(&shell, cx, "its row among its pilot's Agents", |cx| {
            present(cx, led.clone())
        });
        settle(&shell, cx);
        let full = heights(cx, &frame).into_iter().fold(0., f32::max);
        assert!(full > 0., "{full}");

        // It ends: its row folds away from its pilot's Agents.
        let stopped = mcp.call("agent_stop", json!({"agent_id": agent}));
        assert!(!stopped.error, "{}", stopped.text);
        until(&shell, cx, "the row starts folding away", |cx| {
            heights(cx, &frame).into_iter().all(|height| height < full)
        });
        settle(&shell, cx);
        assert!(!present(cx, led), "gone once folded");
        agent
    };

    // On the pilot's machine, a led session of server that lives: in its pilot's panel, with
    // server's mark, and no row of the sidebar.
    let other = led_on_server(&mcp);
    assert_ne!(other, agent);
    let (shell, cx) = open(&pc, cx);
    let row = elsewhere_id("server", &other);
    until(&shell, cx, "it is known on pc", |cx| {
        common::known(&shell, &row, cx)
    });
    open_page(&shell, &pilot, cx);
    until(&shell, cx, "its row among its pilot's Agents", |cx| {
        present(cx, launch_id(&other))
    });
    assert!(!rows_of_app(&shell, cx).contains(&row));
    let said = machine_said(cx, &row).unwrap_or_default();
    assert!(said.starts_with("server · "), "{said}");
}

#[gpui_kit::test]
fn a_session_led_from_another_machine_opens_in_its_pilot_s_page_there(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on_one_repository();
    let (pilot, mcp) = root(&pc, "full");
    let (shell, cx) = window(&server, cx);
    let pilot_row = elsewhere_id("pc", &pilot);
    until(&shell, cx, "the pilot's row on server", |cx| {
        present(cx, session_id(&pilot_row))
    });
    let agent = led_on_server(&mcp);
    until(&shell, cx, "it is known on server", |cx| {
        common::known(&shell, &agent, cx)
    });
    cx.update(|window, cx| window.click(session_id(&pilot_row), cx));
    let led = flottille_window::leads::led_row_id(&agent);
    until(&shell, cx, "its row among its pilot's Agents", |cx| {
        present(cx, led.clone())
    });
    settle(&shell, cx);

    cx.update(|window, cx| window.click(format!("rail-led-row-{agent}"), cx));

    // Its conversation opens in its pilot's page, pc's: the panel stays.
    until(&shell, cx, "its conversation in its pilot's page", |cx| {
        showing(&shell, cx) == Some((pilot.clone(), agent.clone()))
            && conversation_rows(&shell, cx) > 0
    });
    settle(&shell, cx);
    assert_eq!(
        shell.read_with(cx, |s, _| s.machine_shown()).as_deref(),
        Some("pc")
    );
    assert!(present(cx, led.clone()), "the panel stays");
    assert!(present(cx, flottille_window::session::STOP_SHOWN.into()));

    cx.update(|window, cx| window.click("back-to-root", cx));
    until(&shell, cx, "the pilot's conversation", |cx| {
        showing(&shell, cx) == Some((pilot.clone(), pilot.clone()))
    });
}

#[gpui_kit::test]
fn a_child_launched_here_from_another_machine_is_in_its_launcher_s_panel_here(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server_on_one_repository();
    let (pilot, mcp) = root(&pc, "full");
    let (shell, cx) = window(&server, cx);
    let pilot_row = elsewhere_id("pc", &pilot);
    until(&shell, cx, "the pilot's row on server", |cx| {
        present(cx, session_id(&pilot_row))
    });
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "child", "machine": "server", "title": "Write the tests",
            "brief": "Write the tests of the export."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let at = answer
        .text
        .find("(agent ")
        .unwrap_or_else(|| panic!("no agent in {}", answer.text));
    let child = answer.text[at + 7..at + 19].to_owned();
    until(&shell, cx, "the child is known on server", |cx| {
        common::known(&shell, &child, cx)
    });
    cx.update(|window, cx| window.click(session_id(&pilot_row), cx));

    // Out of the sidebar, it is a row of its launcher's panel, here as on its launcher's machine.
    let row = launch_id(&child);
    until(&shell, cx, "its row among its launcher's Agents", |cx| {
        present(cx, row.clone())
    });
    assert!(
        !rows_of_app(&shell, cx).contains(&child),
        "a row of the sidebar"
    );
    settle(&shell, cx);

    // It opens in its launcher's page, read here.
    cx.update(|window, cx| window.click(format!("rail-remote-{child}-row"), cx));
    until(
        &shell,
        cx,
        "its conversation in its launcher's page",
        |cx| {
            showing(&shell, cx) == Some((pilot.clone(), child.clone()))
                && conversation_rows(&shell, cx) > 0
        },
    );
    assert!(present(cx, row), "the panel stays");
    assert!(present(cx, flottille_window::session::STOP_SHOWN.into()));
}

#[gpui_kit::test]
fn a_launch_of_this_machine_is_reached_as_this_machine_s_from_another_machine_s_page(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server_on_one_repository();
    let (pilot, _mcp) = root(&pc, "full");
    let (shell, cx) = window(&server, cx);
    let pilot_row = elsewhere_id("pc", &pilot);
    until(&shell, cx, "the pilot's row on server", |cx| {
        present(cx, session_id(&pilot_row))
    });
    cx.update(|window, cx| window.click(session_id(&pilot_row), cx));
    until(&shell, cx, "pc's page in front", |cx| {
        shell.read_with(cx, |s, _| s.machine_shown()).as_deref() == Some("pc")
    });

    // What a launch of this machine answers, from pc's page, is said of this machine: the page
    // that shows it takes it (#2143).
    let here = shell.update_in(cx, |s, _, _| {
        s.reach_of(None).1.updates.machine().map(str::to_owned)
    });
    assert_eq!(here, None);
    let there = shell.update_in(cx, |s, _, _| {
        s.reach_of(Some("pc".into()))
            .1
            .updates
            .machine()
            .map(str::to_owned)
    });
    assert_eq!(there.as_deref(), Some("pc"));
}

#[gpui_kit::test]
fn a_page_of_another_machine_hears_what_its_bell_hears_there(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, _mcp) = root(&pc, "full");
    let (shell, cx) = window(&server, cx);
    until(&shell, cx, "the pilot's row on server", |cx| {
        present(cx, session_id(&elsewhere_id("pc", &pilot)))
    });

    // A page of pc follows pc with what the window hears of pc: its follow is checked against
    // it, as a page of this machine is against the window's own link (#2143).
    let heard = shell
        .update_in(cx, |s, _, _| s.reach_of(Some("pc".into())).1.heard)
        .expect("what the window hears of pc");
    let before = heard.last_seq.load(std::sync::atomic::Ordering::Relaxed);
    // pc keeps saying something until its bell hears it: what pc said before the bell followed
    // it is not heard, only what the bell receives (#2143).
    let turn = std::cell::Cell::new(0usize);
    until(&shell, cx, "pc's event heard", |_| {
        if heard.last_seq.load(std::sync::atomic::Ordering::Relaxed) > before {
            return true;
        }
        let n = turn.replace(turn.get() + 1);
        if n.is_multiple_of(20) {
            let mode = ["ask", "full"][(n / 20) % 2];
            pc.user
                .call("agent.mode", json!({"agent": pilot, "mode": mode}))
                .unwrap();
        }
        false
    });
}

/// The notification `machine` keeps of a request held for its session `agent`: its number there,
/// once it is kept.
fn request_noted(machine: &Machine, agent: &str) -> u64 {
    let deadline = Instant::now() + WAIT;
    loop {
        let listed = machine
            .user
            .call("notifications.list", json!({"limit": 100}))
            .unwrap();
        let found = listed["notifications"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|row| row["kind"] == "request" && row["session"] == agent)
            .and_then(|row| row["id"].as_u64());
        if let Some(id) = found {
            return id;
        }
        assert!(
            Instant::now() < deadline,
            "the request was never noted: {listed}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether `machine` says its notification `id` was read.
fn noted_read(machine: &Machine, id: u64) -> bool {
    let listed = machine
        .user
        .call("notifications.list", json!({"limit": 100}))
        .unwrap();
    listed["notifications"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|row| row["id"] == id && !row["read_at"].is_null())
}

#[gpui_kit::test]
fn the_bell_holds_a_request_of_another_machine(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (_pilot, mcp) = root(&pc, "ask");
    let agent = held_on_server(&mcp, &server);
    let id = request_noted(&server, &agent);

    // On pc's window, the bell holds what waits on server, said of server.
    let (shell, cx, row) = the_led_row(&pc, &agent, cx);
    shell.update(cx, |shell, cx| shell.toggle_bell(cx));
    let key = format!("n-{id}@server");
    until(&shell, cx, "the bell holds server's request", |cx| {
        shell.read_with(cx, |s, cx| s.bell_list().read(cx).order().contains(&key))
    });
    // Its row unfolds into the open panel, from nothing.
    let item = format!("bell-item-{key}");
    let coming = heights(cx, &item).into_iter().fold(f32::MAX, f32::min);
    settle(&shell, cx);
    let full = heights(cx, &item).into_iter().fold(0., f32::max);
    assert!(coming < full, "the row unfolds: {coming} of {full}");
    let titles = shell.read_with(cx, |s, cx| s.bell_sessions(cx));
    assert!(
        titles
            .iter()
            .any(|title| title == "Finish the export · on server"),
        "{titles:?}"
    );
    let counts = label(cx, gpui_kit::ElementId::Name("bell-counts".into())).unwrap_or_default();
    assert!(counts.contains("need you"), "{counts}");

    // Chosen, it opens server's page of its session, and it is read there.
    shell.update_in(cx, |shell, window, cx| shell.choose(&key, window, cx));
    until(&shell, cx, "server's page of the session", |cx| {
        shell.read_with(cx, |s, _| {
            s.machine_shown().as_deref() == Some("server")
                && s.selected() == Some(&Selection::Session(row.clone()))
        })
    });
    eventually("server says its notification was read", || {
        noted_read(&server, id)
    });
}

/// A session the user starts on `server` in `app`, its first turn ended, then ended: its id.
fn ended_on_server(server: &Machine) -> String {
    let repo = server.user.path("work/app");
    server.user.git_init(&repo);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    server.user.git(&repo, &["add", "."]);
    server
        .user
        .git(&repo, &["commit", "--quiet", "-m", "first"]);
    let started = server
        .user
        .call(
            "agent.run",
            json!({"project": "app", "message": "Fix the export of the report"}),
        )
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let state = || {
        server
            .user
            .call("agent.show", json!({"agent": id}))
            .unwrap()["agent"]["state"]
            .clone()
    };
    eventually("its first turn on server", || state() == "idle");
    server
        .user
        .call("agent.stop", json!({"agent": id}))
        .unwrap();
    eventually("it ended on server", || state() == "ended");
    id
}

/// The ids of the rows of the "Ended" group.
fn ended_rows(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.ended()
            .map(|group| {
                group
                    .read(cx)
                    .sessions(cx)
                    .iter()
                    .map(|row| row.read(cx).id().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// Opens the "Ended" group, or closes it.
fn toggle_ended(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let group = shell.read_with(cx, |s, _| s.ended().cloned()).unwrap();
    group.update(cx, |group, cx| group.toggle(cx));
}

#[gpui_kit::test]
fn an_ended_session_of_another_machine_is_in_ended(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let agent = ended_on_server(&server);
    let row = elsewhere_id("server", &agent);

    // Opened on pc, the "Ended" group asks server for its ended sessions: there with its title
    // and its machine.
    let (shell, cx) = window(&pc, cx);
    until(&shell, cx, "the Ended group", |cx| {
        shell.read_with(cx, |s, _| s.ended().is_some())
    });
    if !shell.read_with(cx, |s, cx| s.ended().unwrap().read(cx).is_open()) {
        toggle_ended(&shell, cx);
    }
    until(&shell, cx, "server's ended session is in Ended", |cx| {
        ended_rows(&shell, cx).contains(&row) && present(cx, session_id(&row))
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, session_id(&row)).as_deref(),
        Some("Fix the export of the report")
    );
    let scope = shell.read_with(cx, |s, cx| {
        s.session(&row)
            .and_then(|found| found.read(cx).scope().map(str::to_owned))
    });
    assert_eq!(scope.as_deref(), Some("app on server"));

    // Off, it says so once when the group is opened again, and its sessions are not listed.
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    pc.wait_for("server", "offline");
    until(&shell, cx, "the window sees server off", |cx| {
        shell.read_with(cx, |s, cx| {
            s.machines()
                .read(cx)
                .machines()
                .and_then(|read| read.machine("server"))
                .is_some_and(|server| !server.online())
        })
    });
    toggle_ended(&shell, cx);
    settle(&shell, cx);
    toggle_ended(&shell, cx);
    let unlisted = gpui_kit::ElementId::Name("ended-unlisted".into());
    until(&shell, cx, "the group says server is off", |cx| {
        label(cx, unlisted.clone()).is_some_and(|said| {
            said.starts_with("server is offline since ")
                && said.ends_with(": its ended sessions are not listed")
        })
    });
    settle(&shell, cx);
    assert!(!ended_rows(&shell, cx).contains(&row));
}

/// Stops `server`'s daemon and waits until `pc` and its window see it off.
fn server_off(pc: &Machine, server: &Machine, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    pc.wait_for("server", "offline");
    until(shell, cx, "the window sees server off", |cx| {
        shell.read_with(cx, |s, cx| {
            s.machines()
                .read(cx)
                .machines()
                .and_then(|read| read.machine("server"))
                .is_some_and(|server| !server.online())
        })
    });
}

#[gpui_kit::test]
fn an_off_machine_s_bell_is_not_asked_again_and_again(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    until(&shell, cx, "the bell and Ended read the server", |cx| {
        shell.read_with(cx, |s, _| s.bell_reached("server"))
    });

    // Off, server is not dialled again and again while it stays off.
    server_off(&pc, &server, &shell, cx);
    settle(&shell, cx);
    let before = shell.read_with(cx, |s, _| s.bell_dials("server"));
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        step(&shell, Duration::from_millis(16), cx);
        std::thread::sleep(Duration::from_millis(50));
    }
    let after = shell.read_with(cx, |s, _| s.bell_dials("server"));
    assert!(
        after <= before + 1,
        "server was dialled {} times in 3 seconds off",
        after - before
    );
}

#[gpui_kit::test]
fn an_off_machine_s_notifications_leave_the_bell(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (_pilot, mcp) = root(&pc, "ask");
    let agent = held_on_server(&mcp, &server);
    let id = request_noted(&server, &agent);
    let (shell, cx, _row) = the_led_row(&pc, &agent, cx);
    shell.update(cx, |shell, cx| shell.toggle_bell(cx));
    let key = format!("n-{id}@server");
    until(&shell, cx, "the bell holds server's request", |cx| {
        shell.read_with(cx, |s, cx| s.bell_list().read(cx).order().contains(&key))
    });
    settle(&shell, cx);
    let counts = shell.read_with(cx, |s, cx| s.bell_list().read(cx).counts());

    // Off, its request leaves the bell, folding away, and is no longer counted.
    server_off(&pc, &server, &shell, cx);
    until(&shell, cx, "server's request leaves the bell", |cx| {
        !shell.read_with(cx, |s, cx| s.bell_list().read(cx).order().contains(&key))
    });
    let item = format!("bell-item-{key}");
    let going = heights(cx, &item);
    assert!(
        going.iter().any(|height| *height > 0.),
        "the row folds away, it does not vanish: {going:?}"
    );
    settle(&shell, cx);
    assert!(heights(cx, &item).is_empty(), "gone once folded");
    let now = shell.read_with(cx, |s, cx| s.bell_list().read(cx).counts());
    assert!(now.0 < counts.0, "{counts:?} then {now:?}");
}

#[gpui_kit::test]
fn opening_ended_twice_reads_each_machine_once(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    ended_on_server(&server);
    let (shell, cx) = window(&pc, cx);
    until(&shell, cx, "the bell and Ended read the server", |cx| {
        shell.read_with(cx, |s, _| s.bell_reached("server"))
    });
    settle(&shell, cx);
    let before = shell.read_with(cx, |s, _| s.ended_reads("server"));

    // Opened twice before server answers, "Ended" reads it once.
    shell.update(cx, |s, cx| {
        s.ended_opened(cx);
        s.ended_opened(cx);
    });
    settle(&shell, cx);
    let after = shell.read_with(cx, |s, _| s.ended_reads("server"));
    assert_eq!(after, before + 1, "reads of server's ended sessions");
}

#[gpui_kit::test]
fn an_ended_row_of_another_machine_opens_that_machine_s_page(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let agent = ended_on_server(&server);
    let row = elsewhere_id("server", &agent);
    let (shell, cx) = window(&pc, cx);
    until(&shell, cx, "the Ended group", |cx| {
        shell.read_with(cx, |s, _| s.ended().is_some())
    });
    if !shell.read_with(cx, |s, cx| s.ended().unwrap().read(cx).is_open()) {
        toggle_ended(&shell, cx);
    }
    until(&shell, cx, "server's ended session is in Ended", |cx| {
        ended_rows(&shell, cx).contains(&row) && present(cx, session_id(&row))
    });
    settle(&shell, cx);

    cx.update(|window, cx| window.click(session_id(&row), cx));
    until(&shell, cx, "server's page of the ended session", |cx| {
        shell.read_with(cx, |s, _| {
            s.machine_shown().as_deref() == Some("server")
                && s.selected() == Some(&Selection::Session(row.clone()))
        })
    });
}

#[gpui_kit::test]
fn mark_all_read_marks_read_on_the_other_machine(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (_pilot, mcp) = root(&pc, "ask");
    let agent = held_on_server(&mcp, &server);
    let id = request_noted(&server, &agent);
    let (shell, cx, _row) = the_led_row(&pc, &agent, cx);
    shell.update(cx, |shell, cx| shell.toggle_bell(cx));
    let key = format!("n-{id}@server");
    until(&shell, cx, "the bell holds server's request", |cx| {
        shell.read_with(cx, |s, cx| s.bell_list().read(cx).order().contains(&key))
    });
    settle(&shell, cx);

    cx.update(|window, cx| window.click("bell-mark-all", cx));
    eventually("server says its notification was read", || {
        noted_read(&server, id)
    });
}

#[gpui_kit::test]
fn a_led_session_of_another_machine_says_what_it_needs_on_its_row_of_agents(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    // On server, the led session asks the user for a launch of its own.
    server.user.fake_script(json!({"turns": [
        {"when": "Finish the export of the report.", "times": 1, "do": [
            {"mcp": {"tool": "agent_launch", "arguments": {"kind": "handed",
                "title": "Proofs", "brief": "Proofread the export."}}}
        ]}
    ]}));
    let (pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);

    let (shell, cx) = window(&pc, cx);
    let row = elsewhere_id("server", &agent);
    until(&shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(&pilot))
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&pilot), cx));

    // The row of its launch says it, its machine first, and it has no second row. Nothing says
    // here what it needs, so its state's words are all there is: they are not said again.
    let state = gpui_kit::ElementId::Name(format!("rail-remote-{agent}-state").into());
    until(&shell, cx, "what it needs on its row", |cx| {
        label(cx, state.clone()).is_some_and(|said| said == "server · needs you")
    });
    assert!(!present(cx, led_waits_id(&row)));
    // A row of its own drawn before the page knew the launch's has folded away.
    settle(&shell, cx);
    assert!(!present(cx, led_row_id(&row)));
}

#[gpui_kit::test]
fn a_pilot_of_another_machine_keeps_its_led_rows_as_the_window_polls(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    // A pilot the user started on server, which leads a session there.
    let repo = server.user.path("work/app");
    server.user.git_init(&repo);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    server.user.git(&repo, &["add", "."]);
    server
        .user
        .git(&repo, &["commit", "--quiet", "-m", "first"]);
    let opened = server.user.received_requests("session/new").len();
    let started = server
        .user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let pilot = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(&server.user, opened);
    eventually("the pilot's first turn", || {
        server
            .user
            .call("agent.show", json!({"agent": pilot}))
            .unwrap()["agent"]["state"]
            == "idle"
    });
    server
        .user
        .call("agent.mode", json!({"agent": pilot, "mode": "full"}))
        .unwrap();
    let mcp = Mcp::initialize(&url, &authorization);
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "title": "Finish the export",
            "brief": "Finish the export of the report."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let at = answer
        .text
        .find("(agent ")
        .unwrap_or_else(|| panic!("no agent in {}", answer.text));
    let led = answer.text[at + 7..at + 19].to_owned();

    let (shell, cx) = window(&pc, cx);
    let pilot = elsewhere_id("server", &pilot);
    // The pilot's page is server's: its tree holds the session it leads there (#1537).
    let row = gpui_kit::ElementId::Name(format!("rail-row-{led}").into());
    until(&shell, cx, "the pilot's row of server", |cx| {
        present(cx, session_id(&pilot))
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&pilot), cx));
    until(&shell, cx, "the led session's row among the Agents", |cx| {
        present(cx, row.clone())
    });

    // Something changes on this machine: the window reads its sessions again.
    pc.user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    // Each poll reads the lists again: the page's Agents keep its row, at every step.
    let rows = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .session_page()
                .map_or(0, |page| page.read(cx).led().len())
        })
    };
    // It never folds away to come back either: at rest, nothing moves.
    quiet(&shell, cx);
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        assert_eq!(rows(cx), 1, "the led session's row stays");
        assert_eq!(asked, 0, "nothing moves on the page at rest");
    }
    assert!(present(cx, row));
}

#[gpui_kit::test]
fn a_session_launched_on_another_machine_closes_from_this_machine_as_a_local_one(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let (_pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    eventually("its turn ended on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok_and(|shown| shown["agent"]["state"] == "idle")
    });
    let (shell, cx, row) = the_led_row(&pc, &agent, cx);
    let frame = launch_frame(&agent);
    let full = heights(cx, &frame).into_iter().fold(0., f32::max);
    assert!(full > 0., "{full}");

    // Ended as a local session is, through this machine's daemon: what its row's menu (#1536)
    // does once the user confirms.
    shell.update_in(cx, |shell, window, cx| {
        shell.end_confirmed(row.clone(), window, cx)
    });

    // It folds away from its pilot's Agents, then is gone, and it ended on its machine.
    until(&shell, cx, "the row starts folding away", |cx| {
        heights(cx, &frame).iter().all(|height| *height < full)
    });
    let going = heights(cx, &frame);
    assert!(
        going.iter().any(|height| *height > 0.),
        "the row folds away, it does not vanish: {going:?}"
    );
    eventually("the session ended on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .unwrap()["agent"]["state"]
            == "ended"
    });
    settle(&shell, cx);
    assert!(!present(cx, launch_id(&agent)), "gone once folded");
}

#[gpui_kit::test]
fn a_child_launched_on_another_machine_that_reported_leaves_the_panel(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    server.user.fake_script(json!({"turns": [
        {"when": "Render a year of invoices.", "times": 1, "do": [
            {"hold": "release"},
            {"mcp": {"tool": "report", "arguments": {"text": "The year is rendered."}}}
        ]}
    ]}));
    let (pilot, mcp) = root(&pc, "auto");
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "child", "machine": "server", "title": "Render the year",
            "brief": "Render a year of invoices."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let at = answer.text.find("(agent ").expect("an agent");
    let agent = answer.text[at + 7..at + 19].to_owned();
    let (shell, cx, _row) = the_led_row(&pc, &agent, cx);
    let frame = launch_frame(&agent);
    let full = heights(cx, &frame).into_iter().fold(0., f32::max);

    std::fs::write(server.user.path("fake/release"), "").unwrap();

    // It ended: its row folds away from the panel, which shows no ended agent (#1537).
    until(&shell, cx, "its row starts folding away", |cx| {
        heights(cx, &frame).iter().all(|height| *height < full)
    });
    let going = heights(cx, &frame);
    assert!(
        going.iter().any(|height| *height > 0.),
        "the row folds away, it does not vanish: {going:?}"
    );
    settle(&shell, cx);
    assert!(!present(cx, launch_id(&agent)), "a live row of the rail");
    assert!(
        !present(cx, format!("rail-ended-{pilot}").into()),
        "no ended row"
    );
}

#[gpui_kit::test]
fn a_launch_closed_while_its_machine_is_off_leaves_its_pilot_s_rail_too(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (_pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    eventually("its turn ended on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok_and(|shown| shown["agent"]["state"] == "idle")
    });
    let (shell, cx, row) = the_led_row(&pc, &agent, cx);
    server_off(&pc, &server, &shell, cx);

    // The user ends it, the close waiting for its machine: what its row's menu (#1536) does.
    shell.update_in(cx, |shell, window, cx| {
        shell.end_confirmed(row.clone(), window, cx)
    });

    // Its row leaves the pilot's rail: no live row is left for a session the user closed.
    until(&shell, cx, "its row leaves the pilot's rail", |cx| {
        !present(cx, launch_id(&agent))
    });
}

/// The workspace `server` made for its session `agent` and that workspace's branch, once made.
fn workspace_there(server: &Machine, agent: &str) -> (String, String) {
    eventually("its workspace on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok_and(|shown| shown["agent"]["workspace"].is_string())
    });
    let shown = server
        .user
        .call("agent.show", json!({"agent": agent}))
        .unwrap();
    let workspace = shown["agent"]["workspace"].as_str().unwrap().to_owned();
    let branch = server
        .user
        .call("workspace.list", json!({"project": "app"}))
        .unwrap()["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["name"] == workspace.as_str())
        .unwrap()["branch"]
        .as_str()
        .unwrap()
        .to_owned();
    (workspace, branch)
}

/// `server`'s `app` on GitHub `acme/app`, as the fake `gh` answers it: its ticket #5, its pull
/// request #12 on `branch`, its one check failed, and the run 900 in progress; a round of the
/// items reads them.
fn red_pull_on(server: &Machine, branch: &str) {
    // Its remote read once, as a project's that was pushed, then said to be GitHub's.
    let repo = server.user.path("work/app");
    let bare = server.user.path("remotes/app.git");
    server.user.git(
        &server.user.path(""),
        &["init", "--quiet", "--bare", bare.to_str().unwrap()],
    );
    let remotes = server.user.git_output(&repo, &["remote"]);
    let set = match remotes.lines().any(|remote| remote == "origin") {
        true => "set-url",
        false => "add",
    };
    server
        .user
        .git(&repo, &["remote", set, "origin", bare.to_str().unwrap()]);
    server
        .user
        .git(&repo, &["push", "--quiet", "origin", "--all"]);
    server.user.git(&repo, &["fetch", "--quiet", "origin"]);
    server.user.git(
        &repo,
        &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
    );
    server
        .user
        .call(
            "project.set_settings",
            json!({"name": "app", "repositories": [{"path": ".",
                "forge": {"kind": "github", "repository": "acme/app"}}],
                "tracker": {"kind": "github", "repository": "."}}),
        )
        .unwrap();
    server.user.gh_script(json!({
        "issues": {"acme/app": {"5": {
            "number": 5, "title": "The export is slow", "state": "OPEN", "body": "What it is.",
            "url": "https://github.com/acme/app/issues/5",
            "createdAt": "2026-10-01T10:00:00Z", "updatedAt": "2999-01-01T00:00:00Z",
            "comments": []
        }}},
        "pulls": {"acme/app": {branch: {
            "number": 12, "title": "Export the report", "state": "OPEN", "isDraft": false,
            "headRefName": branch, "baseRefName": "main",
            "headRefOid": "0123456789abcdef0123456789abcdef01234567",
            "url": "https://github.com/acme/app/pull/12",
            "author": {"login": "someone"}, "assignees": [], "labels": [],
            "updatedAt": "2999-02-01T00:00:02Z",
            "mergeable": "MERGEABLE", "reviewDecision": "REVIEW_REQUIRED",
            "statusCheckRollup": [{"__typename": "CheckRun", "name": "build",
                "status": "COMPLETED", "conclusion": "FAILURE",
                "detailsUrl": "https://github.com/acme/app/actions/runs/900/job/build"}],
            "comments": [], "reviews": [], "body": ""
        }}},
        "runs": {"acme/app": []},
        "run_views": {"acme/app": {"900": {
            "databaseId": 900, "workflowName": "CI", "status": "in_progress", "conclusion": "",
            "url": "https://github.com/acme/app/actions/runs/900",
            "startedAt": "2026-11-01T11:00:00Z", "updatedAt": "2026-11-01T11:02:05Z",
            "headBranch": branch,
            "jobs": [{"databaseId": 901, "name": "build", "status": "in_progress",
                "conclusion": ""}]
        }}}
    }));
    server
        .user
        .call("items.refresh", json!({"project": "app"}))
        .unwrap();
}

#[gpui_kit::test]
fn a_led_session_on_another_machine_with_a_failing_pull_request_has_no_red_mark_on_its_row(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server_as(runner().with_fake_gh());
    // On server, the led session waits for its pull request, then follows its run.
    server.user.fake_script(json!({"turns": [
        {"when": "Finish the export of the report.", "times": 1, "do": [
            {"hold": "release"},
            {"mcp": {"tool": "forge", "arguments": {"action": "follow_run", "run": 900}}},
            {"say": "Following the run."}
        ]}
    ]}));
    let (pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    let (workspace, branch) = workspace_there(&server, &agent);
    red_pull_on(&server, &branch);
    // Its workspace there works on the ticket #5, whose pull request it is.
    server
        .user
        .call(
            "workspace.link_ticket",
            json!({"project": "app", "name": workspace, "ticket": "#5"}),
        )
        .unwrap();
    eventually("server's line says its pull request", || {
        server.user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| {
                line["id"] == agent.as_str() && line["subject"]["pull_request"]["key"] == "#12"
            })
    });
    std::fs::write(server.user.path("fake/release"), "").unwrap();
    eventually("it follows its run on server", || {
        server.user.call("subscription.list", json!({})).unwrap()["subscriptions"]
            .as_array()
            .is_some_and(|subscriptions| {
                subscriptions
                    .iter()
                    .any(|s| s["agent"] == agent.as_str() && s["source"] == "run")
            })
    });

    let (shell, cx) = window(&pc, cx);
    let row = elsewhere_id("server", &agent);
    until(&shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(&pilot))
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&pilot), cx));

    // Its pilot's summary counts its red check, as one of this machine's; its row among the
    // Agents says none, as one of this machine's does not (#1494).
    until(&shell, cx, "the summary counts its red check", |cx| {
        label(cx, flottille_window::tree::session_summary_id(&pilot)).as_deref()
            == Some("leads 1 · 1 red check")
    });
    until(&shell, cx, "its row among the Agents", |cx| {
        led_row_drawn(cx, &row, &agent)
    });
    settle(&shell, cx);
    assert!(no_red_mark(cx, &["#12, checks failing", "#12"]));
}

/// Whether the row of the led session `row` (`agent` on its machine) is among its pilot's
/// Agents: a row of its own, or its launch's.
fn led_row_drawn(cx: &mut VisualTestContext, row: &str, agent: &str) -> bool {
    present(cx, led_row_id(row)) || present(cx, launch_id(agent))
}

/// Whether no element of the window is labelled with one of `labels`: a red mark of a led row,
/// as it was labelled before the summary alone said red checks.
fn no_red_mark(cx: &mut VisualTestContext, labels: &[&str]) -> bool {
    cx.update(|window, _| {
        labels
            .iter()
            .all(|label| window.find_all_by_label(label).is_empty())
    })
}

/// `server`'s fake `gh` with no pull request, and its run 900 `status`, ended `conclusion`.
fn run_900_on(server: &Machine, branch: &str, status: &str, conclusion: &str) {
    server.user.gh_script(json!({
        "issues": {"acme/app": {}},
        "pulls": {"acme/app": {}},
        "runs": {"acme/app": []},
        "run_views": {"acme/app": {"900": {
            "databaseId": 900, "workflowName": "CI", "status": status, "conclusion": conclusion,
            "url": "https://github.com/acme/app/actions/runs/900",
            "startedAt": "2026-11-01T11:00:00Z", "updatedAt": "2026-11-01T11:02:05Z",
            "headBranch": branch,
            "jobs": [{"databaseId": 901, "name": "build", "status": status,
                "conclusion": conclusion}]
        }}}
    }));
    server
        .user
        .call("items.refresh", json!({"project": "app"}))
        .unwrap();
}

#[gpui_kit::test]
fn a_led_session_on_another_machine_whose_followed_run_ended_red_counts_as_a_red_check_off_its_row(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server_as(runner().with_fake_gh());
    // On server, the led session follows its run.
    server.user.fake_script(json!({"turns": [
        {"when": "Finish the export of the report.", "times": 1, "do": [
            {"hold": "release"},
            {"mcp": {"tool": "forge", "arguments": {"action": "follow_run", "run": 900}}},
            {"say": "Following the run."}
        ]}
    ]}));
    let (pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    let (_workspace, branch) = workspace_there(&server, &agent);
    // Its project there takes its GitHub remote and settings from `red_pull_on`; the script
    // `run_900_on` writes then has no pull request, so only its run can be red.
    red_pull_on(&server, &branch);
    run_900_on(&server, &branch, "in_progress", "");
    std::fs::write(server.user.path("fake/release"), "").unwrap();
    eventually("it follows its run on server", || {
        server.user.call("subscription.list", json!({})).unwrap()["subscriptions"]
            .as_array()
            .is_some_and(|subscriptions| {
                subscriptions
                    .iter()
                    .any(|s| s["agent"] == agent.as_str() && s["source"] == "run")
            })
    });

    let (shell, cx) = window(&pc, cx);
    let row = elsewhere_id("server", &agent);
    until(&shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(&pilot))
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&pilot), cx));
    until(&shell, cx, "the pilot's summary", |cx| {
        label(cx, flottille_window::tree::session_summary_id(&pilot)).as_deref() == Some("leads 1")
    });

    // The run ends red on server: its pilot counts it, as one of this machine's, and its row
    // here says no red mark, as one of this machine's does not.
    run_900_on(&server, &branch, "completed", "failure");
    until(&shell, cx, "the summary counts it", |cx| {
        label(cx, flottille_window::tree::session_summary_id(&pilot)).as_deref()
            == Some("leads 1 · 1 red check")
    });
    assert!(led_row_drawn(cx, &row, &agent), "its row is still there");
    settle(&shell, cx);
    assert!(no_red_mark(
        cx,
        &["Run 900 of app, ended failure", "Run 900"]
    ));
}

#[gpui_kit::test]
fn a_wait_ending_on_another_machine_clears_its_row_here(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (_pilot, mcp) = root(&pc, "auto");
    let opened = server.user.received_requests("session/new").len();
    let agent = led_on_server(&mcp);
    let (url, authorization) = server_of(&server.user, opened);
    eventually("the led session's first turn on server", || {
        server
            .user
            .call("agent.show", json!({"agent": agent}))
            .is_ok_and(|shown| shown["agent"]["state"] == "idle")
    });
    // It asks to be woken: it waits on server, and its row here says so.
    let led = Mcp::initialize(&url, &authorization);
    let woken = led.call("wake", json!({"minutes": 20, "why": "the export"}));
    assert!(!woken.error, "{}", woken.text);
    let (shell, cx, row) = the_led_row(&pc, &agent, cx);
    until(&shell, cx, "the row says it waits", |cx| {
        machine_said(cx, &row).as_deref() == Some("server · waiting")
    });

    // Its wait ends there: the row here no longer says it waits, with no other event.
    let listed = server
        .user
        .call("subscription.list", json!({"tree": agent}))
        .unwrap();
    let id = listed["subscriptions"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    server
        .user
        .call("subscription.cancel", json!({"subscription": id}))
        .unwrap();
    until(&shell, cx, "the row no longer says it waits", |cx| {
        machine_said(cx, &row).as_deref() == Some("server · idle")
    });
    settle(&shell, cx);
    let said = mark_said(&shell, &row, cx);
    assert!(!said.starts_with("Waiting"), "{said}");
}

#[gpui_kit::test]
fn a_connection_card_of_a_remote_launch_offers_open_which_reads_it_on_its_machine(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    // The launch on server proposes a connection: what it would write is read before it is
    // accepted, on server, as a local card's is.
    let fake_mcp =
        std::path::Path::new(env!("CARGO_BIN_EXE_flottille")).with_file_name("flottille-fake-mcp");
    let script = server.user.path("almanac-script.json");
    std::fs::write(
        &script,
        json!({"server": {"name": "almanac", "version": "1.0.0"}, "tools": []}).to_string(),
    )
    .unwrap();
    let line = format!("{} --script {}", fake_mcp.display(), script.display());
    server.user.fake_script(json!({"turns": [
        {"when": "Finish the export of the report.", "times": 1, "do": [
            {"mcp": {"tool": "connections", "arguments": {"action": "add", "name": "almanac",
                "about": "The notes of the user.", "command": line}}},
            {"say": "I proposed it."}
        ]}
    ]}));
    let (pilot, mcp) = root(&pc, "auto");
    let agent = led_on_server(&mcp);
    let proposed = || {
        server.user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["agent"] == agent.as_str() && r["tool"] == "connections")
            .and_then(|r| r["number"].as_u64())
    };
    eventually("its proposal is held on server", || proposed().is_some());
    let number = proposed().unwrap();
    let (shell, cx, _) = the_led_row(&pc, &agent, cx);

    until(
        &shell,
        cx,
        "its card offers Open in the pilot's rail",
        |cx| present(cx, server_card("open-request", number)),
    );
    settle(&shell, cx);
    assert_eq!(showing(&shell, cx), Some((pilot.clone(), pilot.clone())));
    assert!(!present(cx, server_card("allow", number)), "no Allow");
    cx.update(|window, cx| window.click(server_card("open-request", number), cx));
    let dialog = shell.read_with(cx, |s, _| s.connection_request().clone());
    until(&shell, cx, "its dialog opens, on server", |cx| {
        dialog.read_with(cx, |d, _| d.is_open() && d.machine() == Some("server"))
    });
}

/// The reason the launch on `server` gives for the vault entry it asks there.
const REPORT_WHY: &str = "to send the report";

/// `pc`'s pilot and the session it led on `server`, which asks the user there for the vault
/// entry `report-token`: the pilot, the session's id there, and the ask's number there.
fn launch_that_asks_for_an_entry(pc: &Machine, server: &Machine) -> (String, String, u64) {
    server.user.fake_script(json!({"turns": [
        {"when": "Finish the export of the report.", "times": 1, "do": [
            {"mcp": {"tool": "vault", "arguments":
                {"action": "ask", "name": "report-token", "why": REPORT_WHY}}},
            {"say": "I asked for the token."}
        ]}
    ]}));
    // The vault's tool is offered to an agent whose project sees an entry.
    server
        .user
        .call(
            "vault.set",
            json!({"name": "mail-token", "secret": "m4il-t0ken"}),
        )
        .unwrap();
    let (pilot, mcp) = root(pc, "auto");
    let agent = led_on_server(&mcp);
    let number = || asked_on(server, &agent);
    eventually("its ask waits on server", || number().is_some());
    (pilot, agent.clone(), number().unwrap())
}

/// The number of the open request for a vault entry `agent` asked on `machine`.
fn asked_on(machine: &Machine, agent: &str) -> Option<u64> {
    machine.user.call("vault.asks", json!({})).unwrap()["asks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ask| ask["agent"] == agent)
        .and_then(|ask| ask["ask"].as_u64())
}

/// The names of the entries of `machine`'s vault.
fn entries_on(machine: &Machine) -> Vec<String> {
    machine.user.call("vault.list", json!({})).unwrap()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["name"].as_str().map(str::to_owned))
        .collect()
}

/// The id of a part of the card of `server`'s request `number` for a vault entry: told from
/// this machine's own.
fn server_ask(part: &str, number: u64) -> gpui_kit::ElementId {
    gpui_kit::ElementId::Name(format!("vault-ask-server-{number}-{part}").into())
}

#[gpui_kit::test]
fn a_remote_launch_s_vault_ask_waits_for_you_in_its_launcher_s_rail(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, agent, number) = launch_that_asks_for_an_entry(&pc, &server);
    let (shell, cx, _) = the_led_row(&pc, &agent, cx);

    // The pilot's own conversation shown: the card waits in its rail, as a local launch's does.
    until(&shell, cx, "its card in the pilot's rail", |cx| {
        present(cx, server_ask("dismiss", number))
    });
    settle(&shell, cx);
    assert_eq!(showing(&shell, cx), Some((pilot.clone(), pilot.clone())));
    assert_eq!(
        label(cx, server_ask("name", number)).as_deref(),
        Some("Entry: report-token")
    );
    assert_eq!(
        label(cx, server_ask("add", number)).as_deref(),
        Some("New entry")
    );

    // Dismiss is answered on server, the ask's own machine; pc held no ask.
    cx.update(|window, cx| window.click(server_ask("dismiss", number), cx));
    eventually("server dismissed it", || {
        asked_on(&server, &agent).is_none()
    });
    assert!(asked_on(&pc, &agent).is_none());
    until(&shell, cx, "its card leaves", |cx| {
        !present(cx, server_ask("dismiss", number))
    });
}

#[gpui_kit::test]
fn a_remote_launch_s_vault_ask_is_saved_in_the_vault_of_its_own_machine(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (_pilot, agent, number) = launch_that_asks_for_an_entry(&pc, &server);
    let (shell, cx, _) = the_led_row(&pc, &agent, cx);
    until(&shell, cx, "its card in the pilot's rail", |cx| {
        present(cx, server_ask("add", number))
    });
    settle(&shell, cx);

    // New entry opens server's own vault form, prefilled: the secret is typed for server and
    // kept there, never on pc.
    cx.update(|window, cx| window.click(server_ask("add", number), cx));
    settle(&shell, cx);
    let vault = shell
        .read_with(cx, |s, cx| s.vault_on(Some("server"), cx))
        .expect("server's vault");
    assert!(vault.read_with(cx, |v, _| v.is_open()), "its form is open");
    let name = vault.read_with(cx, |v, _| v.name_field().cloned()).unwrap();
    assert_eq!(
        name.read_with(cx, |f, _| f.value().to_string()),
        "report-token"
    );
    let secret = vault
        .read_with(cx, |v, _| v.secret_field().cloned())
        .unwrap();
    cx.update(|window, cx| secret.update(cx, |f, cx| f.set_value("r3port-t0ken", window, cx)));
    cx.update(|window, cx| window.click("save-vault-entry", cx));
    until(&shell, cx, "server saved it", |cx| {
        if let Some(why) = vault.read_with(cx, |v, _| v.form_error().map(str::to_owned)) {
            panic!("the form refused: {why}");
        }
        asked_on(&server, &agent).is_none()
    });
    assert!(entries_on(&server).contains(&"report-token".to_owned()));
    assert!(!entries_on(&pc).contains(&"report-token".to_owned()));
    until(&shell, cx, "its card leaves", |cx| {
        !present(cx, server_ask("add", number))
    });
}

/// The bot Ada of `pc`, the default one, in Full, once it answered its first
/// message: its id and its MCP session.
fn bot_on(pc: &Machine) -> (String, Mcp) {
    let made = pc
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full",
                "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = pc.user.received_requests("session/new").len();
    pc.user
        .call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&pc.user, opened);
    eventually("the bot's answer", || {
        pc.user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization))
}

#[gpui_kit::test]
fn a_bot_s_task_opens_its_session_on_another_machine_from_its_line_and_its_card(
    cx: &mut TestAppContext,
) {
    use flottille_window::bot_tasks::{card_session_id, task_line_id, task_session_id};
    let (_hub, pc, _server) = pc_and_server();
    let (bot, mcp) = bot_on(&pc);
    let added = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "Finish the export"}),
    );
    assert!(!added.error, "{}", added.text);
    let task: u64 = added.text["Task ".len()..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "base": "as it is", "machine": "server", "task": task, "title": "Finish the export",
            "brief": "Finish the export of the report."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let at = answer.text.find("(agent ").unwrap();
    let session = answer.text[at + 7..at + 19].to_owned();
    let row = elsewhere_id("server", &session);
    let (shell, cx) = window(&pc, cx);
    // Its line is in the Tasks section of the bot's rail.
    until(&shell, cx, "the bot's rail", |cx| {
        present(cx, flottille_window::bot_tasks::TASKS_HEADING.into())
    });
    // Under what is to do, folded at first.
    let group = flottille_window::bot_tasks::group_heading(3);
    until(&shell, cx, "its group", |cx| {
        present(cx, group.clone().into())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(group, cx));
    until(&shell, cx, "the bot's task", |cx| {
        present(cx, task_line_id(task))
    });
    settle(&shell, cx);

    // From its line in the rail.
    cx.update(|window, cx| window.click(task_line_id(task), cx));
    until(&shell, cx, "its session under it", |cx| {
        present(cx, task_session_id(task, &session))
    });
    settle(&shell, cx);
    // Its row says the machine it runs on, under its title.
    let facts =
        gpui_kit::ElementId::NamedChild(Arc::new(task_session_id(task, &session)), "facts".into());
    let said = label(cx, facts).unwrap_or_default();
    assert!(said.contains("on server"), "{said}");
    cx.update(|window, cx| window.click(task_session_id(task, &session), cx));
    until(&shell, cx, "its page on server", |cx| {
        shell.read_with(cx, |s, _| {
            s.selected() == Some(&Selection::Session(row.clone()))
        })
    });

    // From its card in the bot's conversation.
    shell.update_in(cx, |shell, window, cx| shell.open_bot(&bot, window, cx));
    until(&shell, cx, "the card's session line", |cx| {
        present(cx, card_session_id(task, &session))
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(card_session_id(task, &session), cx));
    until(&shell, cx, "its page on server again", |cx| {
        shell.read_with(cx, |s, _| {
            s.selected() == Some(&Selection::Session(row.clone()))
        })
    });
}

#[gpui_kit::test]
fn a_bot_s_agent_on_another_machine_is_in_its_rail(cx: &mut TestAppContext) {
    let server = runner();
    server.fake_script(json!({"turns": [
        {"when": "Read the logs of the deploy", "times": 1, "do": [{"hold": "release"}]}
    ]}));
    let (_hub, pc, _server) = pc_and_server_as(server);
    let (_, mcp) = bot_on(&pc);
    let (shell, cx) = window(&pc, cx);
    let toggle = flottille_window::bots::rail_toggle_id();
    let counts = flottille_window::bots::rail_toggle_counts_id();
    until(&shell, cx, "the bot's rail", |cx| {
        present(cx, toggle.clone())
    });
    settle(&shell, cx);
    // The rail closed: its count still follows the server's news.
    cx.update(|window, cx| window.click(toggle.clone(), cx));
    settle(&shell, cx);
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "child", "machine": "server", "project": "app",
            "title": "Read the server's logs", "brief": "Read the logs of the deploy."}),
    );
    assert!(!answer.error, "{}", answer.text);
    until(&shell, cx, "its agent counted, the rail closed", |cx| {
        label(cx, counts.clone()).as_deref() == Some("No task · 1 agent")
    });
    // Open, its row is in the bot's own list, the row of one of this machine: its whole title,
    // its "⋯" (#2124). Machines are one.
    cx.update(|window, cx| window.click(toggle.clone(), cx));
    settle(&shell, cx);
    let key = cx.update(|_, cx| {
        cx.try_global::<flottille_window::model::RemoteAgents>()
            .and_then(|found| found.0.first().map(|agent| agent.key.clone()))
            .expect("its launch is known")
    });
    until(&shell, cx, "its row in the rail", |cx| {
        label(
            cx,
            gpui_kit::ElementId::Name(format!("rail-name-{key}").into()),
        )
        .as_deref()
            == Some("Read the server's logs")
    });
    assert!(present(
        cx,
        gpui_kit::ElementId::Name(format!("rail-agent-more-{key}").into())
    ));
    // Its "⋯" stops it there, as one of this machine is stopped here: the count follows.
    cx.update(|window, cx| {
        window.click(
            gpui_kit::ElementId::Name(format!("rail-agent-more-{key}-button").into()),
            cx,
        )
    });
    settle(&shell, cx);
    cx.update(|window, cx| {
        window.click(
            gpui_kit::ElementId::Name(format!("rail-agent-menu-{key}-stop").into()),
            cx,
        )
    });
    until(&shell, cx, "its agent gone from the count", |cx| {
        label(cx, counts.clone()).as_deref() == Some("No task")
    });
    settle(&shell, cx);
    assert!(present(cx, "rail-agents-none".into()));
}

#[gpui_kit::test]
fn a_bot_of_another_machine_has_its_rail(first: &mut TestAppContext, second: &mut TestAppContext) {
    use flottille_window::bot_tasks::{TASKS_HEADING, task_line_id};
    let (_hub, pc, server) = pc_and_server();
    let (bot, mcp) = bot_on(&server);
    let added = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "Tidy the logs"}),
    );
    assert!(!added.error, "{}", added.text);
    let task: u64 = added.text["Task ".len()..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let on_its_page = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        until(shell, cx, "the server's bot", |cx| {
            shell.read_with(cx, |shell, _| {
                shell
                    .snapshot()
                    .bots
                    .iter()
                    .any(|b| b.id == bot && b.machine.as_deref() == Some("server"))
            })
        });
        shell.update_in(cx, |shell, window, cx| shell.open_bot(&bot, window, cx));
        until(shell, cx, "its rail's tasks counted", |cx| {
            label(cx, format!("{TASKS_HEADING}-count").into()).as_deref() == Some("1")
        });
        settle(shell, cx);
    };
    let (shell, cx) = window(&pc, first);
    on_its_page(&shell, cx);
    // What is to do is folded at first, as for a bot of its own (#2622).
    assert!(!present(cx, task_line_id(task)));
    cx.update(|window, cx| window.click(flottille_window::bot_tasks::group_heading(3), cx));
    until(&shell, cx, "its task", |cx| present(cx, task_line_id(task)));
    assert_eq!(
        label(cx, task_line_id(task)).as_deref(),
        Some("Tidy the logs · To do")
    );

    // Folded, it is kept for that bot by this machine's window, as for a bot of its own (#2251).
    cx.update(|window, cx| window.click(TASKS_HEADING, cx));
    settle(&shell, cx);
    assert!(!present(cx, task_line_id(task)));
    eventually("the fold kept", || {
        pc.user.call("window.get", json!({})).unwrap()["state"][format!("rail-section:{bot}:tasks")]
            == false
    });
    let (shell, cx) = window(&pc, second);
    on_its_page(&shell, cx);
    assert!(!present(cx, task_line_id(task)));
}

#[gpui_kit::test]
fn a_folded_question_of_a_bot_of_another_machine_is_folded_when_its_page_is_opened_again(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    server.user.fake_script(json!({"turns": [
        {"when": "ask me", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Which region?"}}},
            {"say": "Asked."}]}
    ]}));
    let (bot, _mcp) = bot_on(&server);
    let (session, _) = root(&pc, "auto");
    server
        .user
        .call("bot.send", json!({"bot": bot, "message": "ask me"}))
        .unwrap();
    let on_its_page = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        until(shell, cx, "the server's bot", |cx| {
            shell.read_with(cx, |shell, _| {
                let mut bots = shell.snapshot().bots.iter();
                bots.any(|b| b.id == bot && b.machine.as_deref() == Some("server"))
            })
        });
        shell.update_in(cx, |shell, window, cx| shell.open_bot(&bot, window, cx));
        let shown = |cx: &mut VisualTestContext| {
            shell.read_with(cx, |shell, cx| {
                let page = shell.main().read(cx).session_page()?;
                page.read(cx).ask_dock().read(cx).shown().cloned()
            })
        };
        // The dock is the bot's, there before its page is read: the opening is over after that.
        until(shell, cx, "its page read, its question's card", |cx| {
            let read = shell.read_with(cx, |shell, cx| {
                let page = shell.main().read(cx).session_page();
                page.is_some_and(|page| {
                    let page = page.read(cx);
                    page.id() == bot && !page.conversation().read(cx).rows().is_empty()
                })
            });
            read && shown(cx).is_some()
        });
        settle(shell, cx);
        shown(cx).unwrap()
    };
    let (shell, cx) = window(&pc, first);
    let card = on_its_page(&shell, cx);
    let ask = card.read_with(cx, |card, _| card.seq());
    let fold = gpui_kit::ElementId::Name(format!("ask-{ask}-question-fold").into());
    cx.update(|window, cx| window.click(fold, cx));
    settle(&shell, cx);
    assert!(card.read_with(cx, |card, _| card.is_folded()));

    // A session's page takes its place: the bot's is made again.
    open_page(&shell, &session, cx);
    until(&shell, cx, "the session's page in its place", |cx| {
        shell.read_with(cx, |s, cx| {
            let page = s.main().read(cx).session_page().cloned();
            page.is_some_and(|page| page.read(cx).id() == session)
        })
    });
    settle(&shell, cx);
    let card = on_its_page(&shell, cx);
    assert!(card.read_with(cx, |card, _| card.is_folded()), "as left");

    // This machine's window keeps it, as for a bot of its own.
    eventually("the fold kept", || {
        pc.user.call("window.get", json!({})).unwrap()["state"][format!("ask-folded:{bot}:{ask}")]
            == true
    });
    let (shell, cx) = window(&pc, second);
    let card = on_its_page(&shell, cx);
    assert!(card.read_with(cx, |card, _| card.is_folded()), "as left");
}

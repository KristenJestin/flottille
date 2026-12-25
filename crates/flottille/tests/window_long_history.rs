//! A machine whose session has a long history, read from another (#2105): every answer that
//! crosses the link holds what fits in one frame, so its project's page shows; and a single item
//! past it is given cut (#2217), never the whole read of that machine lost (the page left black
//! behind its skeleton). On GPUI's test platform in front of two real daemons, each with its
//! own temporary HOME and XDG folders and fake agents, and a hub served in the test on 127.0.0.1.
//! No window opens on a screen.

use crate::remote::{Machine, TestHub, eventually, pc_and_server_on};
use crate::window_any_machine::{present, project, runner, settle, toasts, until, window};
use crate::window_whole_list::{Read, connect, read_with};

use std::time::Duration;

use flottille_window::Shell;
use flottille_window::model::elsewhere_id;
use flottille_window::shell::Selection;
use gpui_kit::{Entity, VisualTestContext};
use serde_json::json;

/// The pc, and the server whose project `reports` has a session whose first message is a
/// greeting: the window looks through its history for its title. The session's id.
fn a_session_on_the_server() -> (TestHub, Machine, Machine, String) {
    let (hub, pc, server) = pc_and_server_on(Machine::of(runner()), runner());
    project(&pc.user, "app");
    project(&server.user, "reports");
    let id = server
        .user
        .call(
            "agent.run",
            json!({"project": "reports", "message": "hello"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its turn", || {
        server
            .user
            .call("agent.show", json!({"agent": id}))
            .unwrap()["agent"]["state"]
            == "idle"
    });
    (hub, pc, server, id)
}

/// Adds to the session `id` of `machine` the messages `texts`, as its agent would have said them.
fn said(machine: &Machine, id: &str, texts: impl Iterator<Item = String>) {
    let store =
        rusqlite::Connection::open(machine.user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(5)).unwrap();
    for (n, text) in texts.enumerate() {
        let data = json!({"agent": id, "text": text, "message_id": format!("said-{n}")});
        store
            .execute(
                "INSERT INTO events (at, name, data) VALUES (?1, 'agent.message', ?2)",
                rusqlite::params![1_790_000_000_000u64 + n as u64, data.to_string()],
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

/// Opens the server's `reports` from the pc's window: its page, its read of the server done.
fn open_reports(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Project("reports".into()), window, cx)
    });
    until(shell, cx, "the server's page of reports, read", |cx| {
        shell.read_with(cx, |s, cx| {
            s.machine_shown().as_deref() == Some("server")
                && s.main()
                    .read(cx)
                    .project_page()
                    .is_some_and(|page| page.read(cx).name() == "reports")
        }) && !present(cx, "main-skeleton")
    });
    settle(shell, cx);
}

#[gpui_kit::test]
fn a_project_of_another_machine_whose_session_has_a_long_history_shows(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (_hub, pc, server, id) = a_session_on_the_server();
    // A thousand long messages: past a megabyte, the history a long session has.
    let line = "a line of what it read, long enough to weigh what a real output weighs. ";
    said(&server, &id, (0..1100).map(|_| line.repeat(14)));
    let (shell, cx) = window(&pc, cx);
    open_reports(&shell, cx);

    for id in ["project-tabs", "project-work", "project-settings"] {
        assert!(present(cx, id), "{id}");
    }
    let row = elsewhere_id("server", &id);
    assert!(
        shell.read_with(cx, |s, _| s.session(&row).is_some()),
        "its session is listed"
    );
    assert!(
        !toasts(&shell, cx)
            .iter()
            .any(|title| title.contains("could not be read")),
        "everything was read"
    );
}

#[gpui_kit::test]
fn a_message_past_what_a_link_carries_is_read_cut(cx: &mut gpui_kit::TestAppContext) {
    let (_hub, pc, server, id) = a_session_on_the_server();
    // One message past a frame of the link: it crosses cut (#2217).
    said(&server, &id, std::iter::once("x".repeat(1_200_000)));
    let (shell, cx) = window(&pc, cx);
    open_reports(&shell, cx);

    // The rest of the server is read: its page and its session.
    for id in ["project-tabs", "project-work", "project-settings"] {
        assert!(present(cx, id), "{id}");
    }
    let row = elsewhere_id("server", &id);
    assert!(shell.read_with(cx, |s, _| s.session(&row).is_some()));
    assert!(
        !toasts(&shell, cx)
            .iter()
            .any(|title| title.contains("could not be read")),
        "everything was read"
    );
}

/// Holds for the user, from the session `id` of `machine`, `count` launches of sessions that each
/// say a text of `chars` characters: a listed request gives it whole up to 8,000, its call far less.
fn held(machine: &Machine, id: &str, count: usize, chars: usize) {
    let store =
        rusqlite::Connection::open(machine.user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(5)).unwrap();
    for n in 0..count {
        let call = json!({"kind": "led", "title": "Login", "brief": "Fix the login."}).to_string();
        let says = json!(["x".repeat(chars)]).to_string();
        store
            .execute(
                "INSERT INTO approval_requests (agent, call_key, tool, arguments, shown, says, \
                 reasons, sensitive, identity, held_by, forwards, state, created_at) VALUES (?1, \
                 ?2, 'agent_launch', ?3, ?3, ?4, '[]', 0, ?2, 'user', '[]', 'pending', 1790000000000)",
                rusqlite::params![id, format!("held-{n}"), call, says],
            )
            .unwrap();
    }
}

#[gpui_kit::test]
fn projects_and_bots_stay_shown_when_the_requests_are_past_what_a_link_carries(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (_hub, pc, server, id) = a_session_on_the_server();
    let bot = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full"}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // Requests that weigh more, together, than one frame of the link, as they are listed: a bound
    // of what a listed request gives that makes them fit fails here, not in silence (#2265).
    held(&server, &id, 200, 8_000);
    let listed = server.user.call("approval.list", json!({})).unwrap();
    assert_eq!(listed["waiting"], 200);
    let bytes = 200 * listed["requests"][0].to_string().len();
    assert!(
        bytes > flottille_link::FRAME_LIMIT,
        "the 200 requests weigh {bytes} bytes as listed: they fit in a frame"
    );
    assert_eq!(listed["more"], true, "one answer does not hold them");
    let (shell, cx) = window(&pc, cx);
    open_reports(&shell, cx);

    for id in ["project-tabs", "project-work", "project-settings"] {
        assert!(present(cx, id), "{id}");
    }
    let row = elsewhere_id("server", &id);
    assert!(shell.read_with(cx, |s, _| s.session(&row).is_some()));
    until(&shell, cx, "the server's bot", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().bots.iter().any(|b| b.id == bot))
    });
    settle(&shell, cx);
    assert!(
        !toasts(&shell, cx)
            .iter()
            .any(|title| title.contains("could not be read")),
        "everything was read"
    );

    // What the window reads of the server: the project, the bot and every request, by pages.
    let shown = |released: bool| {
        let read = Read::default();
        let shown = read_with(&connect(&pc.user, Some(pc.device()), released, &read));
        assert!(shown.projects.iter().any(|p| p.name == "reports"));
        assert!(shown.bots.iter().any(|b| b.id == bot));
        let session = shown.sessions.iter().find(|s| s.id == id);
        (session.expect("its session").held, shown.not_read)
    };
    assert_eq!(shown(false), (200, Vec::new()));

    // A server of a version before the pages gives those one answer holds, and it is said.
    let (held, not_read) = shown(true);
    assert!(held > 0 && held < 200, "{held}");
    assert_eq!(
        not_read,
        [
            "Some requests that wait for you are not shown: the Flottille of that machine is too \
             old to give them all. Update it there to see them."
        ]
    );
}

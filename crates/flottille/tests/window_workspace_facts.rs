//! The scenarios of the rail's Workspace facts (#230), on GPUI's test platform in front of a real
//! daemon whose agents are the fake ACP agent and whose forge is the fake `gh`: the ticket comes
//! before the pull request, the icons share one column, the labels start at one x, the values end
//! at one right edge and are drawn at one text size. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::session::SessionPage;
use flottille_window::shell::Selection;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Bounds, Entity, Focusable, Pixels, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

const TITLE: &str = "Write a README that says what the project is for and how to start";

fn user() -> User {
    User::with_fake_agent().with_fake_gh()
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The project `app` (repository `api` on GitHub `acme/api`), its ready workspace `login` on the
/// branch `app/login`, and an agent the user started there, its first turn ended: its id and MCP
/// session.
fn lead(user: &User) -> (String, Mcp) {
    lead_with(user, &[])
}

/// `lead`, its project having the teardown steps `teardown` before its workspace is made.
fn lead_with(user: &User, teardown: &[serde_json::Value]) -> (String, Mcp) {
    let repository = "api";
    let folder = user.path("work/app");
    let dir = match repository {
        "." => folder.clone(),
        repository => folder.join(repository),
    };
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
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    for step in teardown {
        user.call(
            "setup.add",
            json!({"project": "app", "teardown": true, "step": step}),
        )
        .unwrap();
    }
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login"}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    user.git(
        &dir,
        &["remote", "set-url", "origin", "git@github.com:acme/api.git"],
    );
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [
            {"path": repository, "forge": {"kind": "github", "repository": "acme/api"}}
        ]}),
    )
    .unwrap();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "login", "message": "hello"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("its first turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization))
}

/// The workspace `login` with the pull request #12 of its branch and the ticket #7 linked.
fn with_ticket_and_pull(user: &User) {
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [{"path": "api", "forge": {"kind": "github", "repository": "acme/api"}}],
            "tracker": {"kind": "github", "repository": "api"}}),
    )
    .unwrap();
    user.gh_script(json!({
        "pulls": {"acme/api": {"app/login": {
            "number": 12, "title": "Add the login page", "state": "OPEN", "isDraft": false,
            "headRefOid": "aaaaaaa1", "baseRefName": "main",
            "url": "https://github.com/acme/api/pull/12",
            "statusCheckRollup": [
                {"__typename": "CheckRun", "name": "build", "status": "COMPLETED", "conclusion": "SUCCESS"}
            ],
            "comments": [], "reviews": []
        }}},
        "issues": {"acme/api": {"7": {
            "number": 7, "title": TITLE, "state": "OPEN", "body": "", "comments": [],
            "url": "https://github.com/acme/api/issues/7"
        }}}
    }));
    user.call(
        "workspace.link_ticket",
        json!({"project": "app", "name": "login", "ticket": "#7"}),
    )
    .unwrap();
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
    cx.simulate_resize(size(px(1280.), px(800.)));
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

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..30 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

fn session_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .expect("a session's page is open")
}

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

fn rect(cx: &mut VisualTestContext, id: &str) -> Bounds<Pixels> {
    cx.update(|window, _| window.find(id.to_owned()).bounds())
}

/// The session's page open on the rail with its ticket, its pull request and its facts drawn.
fn open_rail<'a>(user: &User, lead: &str, cx: &'a mut TestAppContext) -> &'a mut VisualTestContext {
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(lead)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(lead), cx));
    until(
        &shell,
        cx,
        "the ticket and the pull request in the rail",
        |cx| {
            let _ = session_page(&shell, cx);
            present(cx, "rail-ticket")
                && present(cx, "rail-pull-api")
                && present(cx, "rail-workspace-read")
        },
    );
    settle(cx);
    cx
}

#[gpui_kit::test]
fn the_session_rail_lists_the_ticket_above_the_pull_request(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _) = lead(&user);
    with_ticket_and_pull(&user);
    let cx = open_rail(&user, &lead, cx);

    let ticket = rect(cx, "rail-line-ticket");
    let pull = rect(cx, "rail-line-pull-api");
    assert!(
        ticket.bottom() <= pull.origin.y,
        "the ticket is why the workspace exists: {ticket:?} above {pull:?}"
    );
}

/// A fact of the Workspace drawn besides the ticket and the pull request: where the workspace
/// was made from.
fn other_fact(cx: &mut VisualTestContext) -> &'static str {
    ["rail-fact-From"]
        .into_iter()
        .find(|id| present(cx, id))
        .expect("a fact of the Workspace is drawn")
}

#[gpui_kit::test]
fn the_workspace_section_does_not_show_prepared(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _) = lead(&user);
    with_ticket_and_pull(&user);
    let cx = open_rail(&user, &lead, cx);

    let other = other_fact(cx);
    assert!(present(cx, other), "the other facts are still there");
    for id in [
        "rail-fact-Prepared",
        "rail-fact-Prepared-label",
        "rail-fact-Prepared-value",
    ] {
        assert!(
            !present(cx, id),
            "the time the workspace took is not drawn: {id}"
        );
    }
}

#[gpui_kit::test]
fn the_icons_of_the_repository_the_ticket_and_the_pull_request_share_one_x_and_so_do_their_labels(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (lead, _) = lead(&user);
    with_ticket_and_pull(&user);
    let cx = open_rail(&user, &lead, cx);

    let other = format!("{}-icon", other_fact(cx));
    let icons = [
        "rail-repository-api-icon",
        "rail-line-ticket-icon",
        "rail-line-pull-api-icon",
        other.as_str(),
    ];
    let at: Vec<_> = icons.iter().map(|id| rect(cx, id).origin.x).collect();
    assert!(
        at.iter().all(|x| *x == at[0]),
        "one column for the icons: {icons:?} {at:?}"
    );
    // A fact with no icon keeps its place in the column, so its label starts where the others do.
    let other = format!("{}-label", other_fact(cx));
    let labels = [
        "rail-repository-api-label",
        "rail-line-ticket-label",
        "rail-line-pull-api-label",
        other.as_str(),
    ];
    let at: Vec<_> = labels.iter().map(|id| rect(cx, id).origin.x).collect();
    assert!(
        at.iter().all(|x| *x == at[0]),
        "the labels start at one x: {labels:?} {at:?}"
    );
}

#[gpui_kit::test]
fn every_fact_s_value_ends_at_the_same_right_edge_and_truncates_before_its_label(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (lead, _) = lead(&user);
    with_ticket_and_pull(&user);
    let cx = open_rail(&user, &lead, cx);

    let other = format!("{}-value", other_fact(cx));
    let values = [
        "rail-repository-api-value",
        "rail-ticket",
        "rail-pull-api",
        other.as_str(),
    ];
    let right: Vec<_> = values.iter().map(|id| rect(cx, id).right()).collect();
    assert!(
        right.iter().all(|edge| *edge == right[0]),
        "one right edge: {values:?} {right:?}"
    );
    let label = rect(cx, "rail-line-ticket-label");
    let value = rect(cx, "rail-ticket");
    assert!(
        value.origin.x >= label.right(),
        "a long title is cut before it reaches its label: {value:?} after {label:?}"
    );
}

#[gpui_kit::test]
fn the_values_of_the_ticket_and_the_pull_request_are_drawn_at_the_size_of_the_other_facts(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (lead, _) = lead(&user);
    with_ticket_and_pull(&user);
    let cx = open_rail(&user, &lead, cx);

    // The line height follows the text size (`mono(size)` is 1.4 times it): one height, one size.
    let other = format!("{}-value", other_fact(cx));
    let others = rect(cx, &other).size.height;
    for id in ["rail-ticket", "rail-pull-api"] {
        assert_eq!(rect(cx, id).size.height, others, "{id}");
    }
}

#[gpui_kit::test]
fn the_project_page_s_workspace_row_shows_its_pull_request_then_its_ticket(
    cx: &mut TestAppContext,
) {
    let user = user();
    lead(&user);
    with_ticket_and_pull(&user);
    let (shell, cx) = window(&user, cx);
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    until(
        &shell,
        cx,
        "the ticket and the pull request on the place's row",
        |cx| present(cx, "ticket-login") && present(cx, "pull-login-api"),
    );
    settle(cx);

    let (ticket, pull, row) = (
        rect(cx, "ticket-login"),
        rect(cx, "pull-login-api"),
        rect(cx, "place-row-login"),
    );
    assert!(
        pull.right() <= ticket.origin.x,
        "{pull:?} before {ticket:?}"
    );
    for chip in [ticket, pull] {
        assert!(
            chip.origin.y >= row.origin.y && chip.bottom() <= row.bottom(),
            "{chip:?} on {row:?}"
        );
    }
}

// ── Removing the workspace from the session's rail (#384) ────────────────────────────────────

/// The session `id` open, its rail drawn with the Workspace section's facts.
fn open_session<'a>(
    user: &User,
    id: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(id)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(id), cx));
    until(&shell, cx, "the rail's facts", |cx| {
        let _ = session_page(&shell, cx);
        present(cx, "rail-workspace-read")
    });
    settle(cx);
    (shell, cx)
}

/// Another session of the project `app`, started in the workspace `login` or, without one, in
/// the project's folder: its id.
fn another_session(user: &User, workspace: Option<&str>, message: &str) -> String {
    let mut params = json!({"project": "app", "message": message});
    if let Some(workspace) = workspace {
        params["workspace"] = json!(workspace);
    }
    user.call("agent.run", params).unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn labelled(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// The toasts on screen, newest first, each as its title and detail.
fn toast_lines(cx: &mut VisualTestContext) -> Vec<String> {
    (1..20)
        .rev()
        .filter_map(|n| labelled(cx, &format!("toast-{n}")))
        .collect()
}

fn workspaces_of_app(user: &User) -> usize {
    user.call("workspace.list", json!({"project": "app"}))
        .unwrap()["workspaces"]
        .as_array()
        .unwrap()
        .len()
}

#[gpui_kit::test]
fn the_rail_s_workspace_menu_offers_removal(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _) = lead(&user);
    let (_shell, cx) = open_session(&user, &lead, cx);

    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    assert!(present(cx, "open-in-editor"), "the menu is open");
    assert!(
        present(cx, "remove-workspace"),
        "Remove workspace… is in the rail's menu too"
    );
}

#[gpui_kit::test]
fn a_workspace_without_a_ticket_offers_no_unlink(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _) = lead(&user);
    let (_shell, cx) = open_session(&user, &lead, cx);

    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    assert!(present(cx, "open-in-editor"), "the menu is open");
    assert_eq!(
        labelled(cx, "workspace-link-ticket-label").as_deref(),
        Some("Link a ticket…")
    );
    assert!(
        !present(cx, "workspace-unlink-ticket"),
        "there is no ticket to unlink"
    );
}

#[gpui_kit::test]
fn a_workspace_with_a_ticket_offers_change_and_unlink(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _) = lead(&user);
    with_ticket_and_pull(&user);
    let cx = open_rail(&user, &lead, cx);

    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    assert_eq!(
        labelled(cx, "workspace-link-ticket-label").as_deref(),
        Some("Change the ticket…")
    );
    assert_eq!(
        labelled(cx, "workspace-unlink-ticket-label").as_deref(),
        Some("Leave the ticket")
    );
}

#[gpui_kit::test]
fn an_icon_of_a_workspace_menu_is_on_one_row_alone(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _) = lead(&user);
    with_ticket_and_pull(&user);
    let (shell, cx) = {
        let (shell, cx) = window(&user, cx);
        until(&shell, cx, "the ticket in the rail", |cx| {
            cx.update(|window, _| window.try_find(session_id(&lead)).is_some())
        });
        cx.update(|window, cx| window.click(session_id(&lead), cx));
        until(&shell, cx, "the ticket in the rail", |cx| {
            let _ = session_page(&shell, cx);
            present(cx, "rail-ticket")
        });
        (shell, cx)
    };
    let rows = session_page(&shell, cx).read_with(cx, |page, cx| {
        page.rail().read(cx).workspace_menu().read(cx).entries()
    });
    assert!(rows.len() >= 4, "{rows:?}");
    // Leaving the ticket would take the drawing of the row above it: its words are alone (#2673).
    let bare: Vec<_> = rows.iter().filter(|(_, _, icon)| icon.is_none()).collect();
    assert_eq!(bare.len(), 1, "{rows:?}");
    assert_eq!(bare[0].1.to_string(), "Leave the ticket");
    let mut icons: Vec<_> = rows.iter().filter_map(|(_, _, icon)| *icon).collect();
    icons.sort_by_key(|icon| format!("{icon:?}"));
    icons.dedup();
    assert_eq!(icons.len(), rows.len() - 1, "no two rows share an icon");
}

/// Stops the agent, and waits until the window knows its session ended.
fn ended(user: &User, agent: &str, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    user.call("agent.stop", json!({"agent": agent})).unwrap();
    until(shell, cx, "the session ended", |cx| {
        shell.read_with(cx, |s, _| {
            s.snapshot()
                .session(agent)
                .is_some_and(|session| session.ended)
        })
    });
}

#[gpui_kit::test]
fn the_rail_refuses_the_removal_while_sessions_work_there_and_names_them(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _) = lead(&user);
    another_session(&user, Some("login"), "Add the logout button");
    let (shell, cx) = open_session(&user, &lead, cx);

    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-workspace", cx));
    settle(cx);
    assert!(cx.update(|window, _| window.find("rail-workspace-removal").visible()));
    let why = labelled(cx, "rail-workspace-removal-refused").unwrap_or_default();
    let own = shell.read_with(cx, |s, _| {
        s.snapshot().session(&lead).unwrap().title.clone()
    });
    assert!(why.contains(&own), "this session is named ({own}): {why}");
    assert!(
        why.contains("Add the logout button"),
        "the other one too: {why}"
    );
    assert!(why.contains("End them first"), "{why}");
    let said = labelled(cx, "rail-workspace-removal-sentence").unwrap_or_default();
    assert!(!said.contains("without a place"), "{said}");
    cx.update(|window, cx| window.click("rail-workspace-removal-action", cx));
    settle(cx);
    assert!(
        !present(cx, "rail-removing"),
        "the disabled button does nothing"
    );
    assert_eq!(workspaces_of_app(&user), 1, "nothing was removed");
}

#[gpui_kit::test]
fn removing_from_the_rail_once_its_sessions_ended(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _) = lead(&user);
    let (shell, cx) = open_session(&user, &lead, cx);
    ended(&user, &lead, &shell, cx);

    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-workspace", cx));
    settle(cx);
    assert!(cx.update(|window, _| window.find("rail-workspace-removal").visible()));
    assert!(labelled(cx, "rail-workspace-removal-refused").is_none());
    assert_eq!(workspaces_of_app(&user), 1, "asking removes nothing");

    // Cancelling leaves it all as it was.
    cx.update(|window, cx| window.click("rail-workspace-removal-cancel", cx));
    settle(cx);
    assert!(!present(cx, "rail-workspace-removal"));
    assert_eq!(workspaces_of_app(&user), 1);

    // Confirming runs `workspace.remove`: the section says so while it runs, then folds away,
    // a toast says it, and the session's page stays open.
    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-workspace", cx));
    settle(cx);
    cx.update(|window, cx| window.click("rail-workspace-removal-action", cx));
    settle(cx);
    assert!(
        present(cx, "rail-removing"),
        "the section shows it is being removed"
    );
    until(&shell, cx, "the daemon removed it", |_| {
        workspaces_of_app(&user) == 0
    });
    until(&shell, cx, "a toast says it", |cx| {
        toast_lines(cx)
            .iter()
            .any(|line| line.starts_with("Workspace login removed"))
    });
    let before = rect(cx, "rail-workspace").size.height;
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    let folding = if present(cx, "rail-workspace") {
        rect(cx, "rail-workspace").size.height
    } else {
        px(0.)
    };
    assert!(
        folding < before,
        "it folds away: {before:?} then {folding:?}"
    );
    settle(cx);
    assert!(
        !present(cx, "rail-workspace"),
        "the section is gone once folded"
    );
    let _ = session_page(&shell, cx);
    assert!(
        present(cx, "session-header"),
        "the session's page stays open"
    );
    assert!(!present(cx, "rail-removing"));
}

#[gpui_kit::test]
fn a_session_in_the_main_checkout_offers_no_removal(cx: &mut TestAppContext) {
    let user = user();
    lead(&user);
    let main = another_session(&user, None, "Tidy the notes");
    let (_shell, cx) = open_session(&user, &main, cx);

    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    assert!(present(cx, "open-in-editor"), "the menu is open");
    assert!(
        !present(cx, "remove-workspace"),
        "a session in the project's folder has no workspace to remove"
    );
}

#[gpui_kit::test]
fn a_session_in_the_project_folder_is_offered_no_ticket_to_link(cx: &mut TestAppContext) {
    let user = user();
    lead(&user);
    let main = another_session(&user, None, "Tidy the notes");
    let (_shell, cx) = open_session(&user, &main, cx);

    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    // The menu offers Open in editor only: a ticket belongs to a workspace.
    let offered: Vec<&str> = [
        "open-in-editor",
        "workspace-link-ticket",
        "workspace-unlink-ticket",
        "remove-workspace",
    ]
    .into_iter()
    .filter(|id| present(cx, id))
    .collect();
    assert_eq!(offered, ["open-in-editor"]);
}

#[gpui_kit::test]
fn a_session_in_a_workspace_still_links_a_ticket_from_its_rail(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _) = lead(&user);
    with_ticket_and_pull(&user);
    user.call(
        "workspace.link_ticket",
        json!({"project": "app", "name": "login", "ticket": null}),
    )
    .unwrap();
    let (shell, cx) = open_session(&user, &lead, cx);

    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    cx.update(|window, cx| window.click("workspace-link-ticket", cx));
    settle(cx);
    let field = session_page(&shell, cx)
        .read_with(cx, |p, cx| p.rail().read(cx).ticket_field().cloned())
        .expect("the entry shows the field");
    cx.update(|window, cx| {
        let focus = field.read(cx).focus_handle(cx);
        window.focus(&focus, cx)
    });
    cx.simulate_input("#7");
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the ticket linked", |cx| {
        session_page(&shell, cx).read_with(cx, |p, cx| {
            let rail = p.rail().read(cx);
            assert_eq!(rail.ticket_error(), None);
            rail.place().is_some_and(|place| place.ticket.is_some())
        })
    });
    let shown = user
        .call("workspace.show", json!({"project": "app", "name": "login"}))
        .unwrap();
    assert_eq!(shown["ticket"], "#7", "{shown}");
}

#[gpui_kit::test]
fn a_refused_removal_from_the_rail_shows_why(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _) = lead(&user);
    // A commit on no remote: the daemon refuses it, the dialog could not tell.
    let folder = std::path::PathBuf::from(
        user.call("workspace.show", json!({"project": "app", "name": "login"}))
            .unwrap()["folder"]
            .as_str()
            .unwrap(),
    )
    .join("api");
    std::fs::write(folder.join("login.rs"), "fn login() {}\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "add the login"]);
    let (shell, cx) = open_session(&user, &lead, cx);
    ended(&user, &lead, &shell, cx);

    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-workspace", cx));
    settle(cx);
    cx.update(|window, cx| window.click("rail-workspace-removal-action", cx));
    until(&shell, cx, "a toast says it was not removed", |cx| {
        toast_lines(cx)
            .iter()
            .any(|line| line.starts_with("Workspace login was not removed"))
    });
    let said = toast_lines(cx).join(" | ");
    assert!(said.contains("commits on no remote"), "the why: {said}");
    assert_eq!(workspaces_of_app(&user), 1, "nothing was removed");
    settle(cx);
    assert!(
        present(cx, "rail-workspace"),
        "the section stays when the removal was refused"
    );
    assert!(
        !present(cx, "rail-removing"),
        "it is no longer being removed"
    );
    assert!(!present(cx, "rail-workspace-removal"), "the dialog is shut");
}

#[gpui_kit::test]
fn a_file_not_committed_disables_the_rail_s_removal_with_its_reason(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _) = lead(&user);
    let folder = std::path::PathBuf::from(
        user.call("workspace.show", json!({"project": "app", "name": "login"}))
            .unwrap()["folder"]
            .as_str()
            .unwrap(),
    )
    .join("api");
    std::fs::write(folder.join("NOTES.md"), "not committed\n").unwrap();
    let (shell, cx) = open_session(&user, &lead, cx);
    until(&shell, cx, "the rail knows what is not committed", |cx| {
        session_page(&shell, cx).read_with(cx, |page, cx| {
            page.rail()
                .read(cx)
                .place()
                .is_some_and(|place| place.statuses.iter().any(|s| s.uncommitted == Some(1)))
        })
    });

    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-workspace", cx));
    settle(cx);
    let why = labelled(cx, "rail-workspace-removal-refused").unwrap_or_default();
    assert!(why.contains("1 file is not committed in api"), "{why}");
    cx.update(|window, cx| window.click("rail-workspace-removal-action", cx));
    settle(cx);
    assert_eq!(
        workspaces_of_app(&user),
        1,
        "the disabled button does nothing"
    );
}

// ── Where a session works, said by its icon (#1287) ──────────────────────────────────────────

#[gpui_kit::test]
fn the_side_panel_says_where_a_session_works_by_its_icon(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _) = lead(&user);
    let in_folder = another_session(&user, None, "work in the project folder");
    let folder = user
        .call("workspace.show", json!({"project": "app", "name": "login"}))
        .unwrap()["folder"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = open_session(&user, &lead, cx);

    // In a workspace: the branch icon says it, with the workspace's folder.
    assert_eq!(
        labelled(cx, "rail-repository-api-icon").as_deref(),
        Some(format!("Works in a workspace of its own: {folder}").as_str()),
    );
    for row in ["rail-fact-Place", "rail-fact-Machine"] {
        assert!(!present(cx, row), "{row} is not a row of the side panel");
    }

    // In the project folder: the folder icon says it.
    cx.update(|window, cx| window.click(session_id(&in_folder), cx));
    until(&shell, cx, "the project folder's side panel", |cx| {
        labelled(cx, "rail-repository-api-icon").as_deref()
            == Some("Works in the project folder itself")
    });
    settle(cx);
    for row in ["rail-fact-Place", "rail-fact-Machine"] {
        assert!(!present(cx, row), "{row} is not a row of the side panel");
    }
}

/// #1285: a session in the project's folder, whose repository `api` is on a long branch.
#[gpui_kit::test]
fn a_repository_s_name_stays_whole_beside_a_long_branch(cx: &mut TestAppContext) {
    let user = user();
    let folder = user.path("work/app");
    let dir = folder.join("api");
    user.git_init(&dir);
    std::fs::write(dir.join("README.md"), "api\n").unwrap();
    user.git(&dir, &["add", "."]);
    user.git(&dir, &["commit", "--quiet", "-m", "start"]);
    user.git(
        &dir,
        &[
            "checkout",
            "--quiet",
            "-b",
            "fix/a-long-branch-name-of-a-fix",
        ],
    );
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let lead = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its first turn", || {
        user.call("agent.show", json!({"agent": lead})).unwrap()["agent"]["state"] == "idle"
    });

    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&lead)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&lead), cx));
    until(&shell, cx, "the rail names the repository", |cx| {
        let _ = session_page(&shell, cx);
        present(cx, "rail-repository-api-value")
    });
    settle(cx);

    let name = rect(cx, "rail-repository-api-label");
    let branch = rect(cx, "rail-repository-api-value");
    let line = rect(cx, "rail-line-repository-api");
    assert!(
        f32::from(name.size.height) <= 24.,
        "the name is one line, not a letter a line: {name:?}"
    );
    assert!(
        name.right() <= branch.origin.x,
        "{name:?} before {branch:?}"
    );
    assert!(
        branch.right() <= line.right(),
        "the branch is cut, it never leaves the rail: {branch:?} in {line:?}"
    );
}

fn checked(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.find(id.to_owned()).selected()) == Some(true)
}

#[gpui_kit::test]
fn the_removal_checks_each_teardown_step_at_its_default_and_unchecking_one_skips_it(
    cx: &mut TestAppContext,
) {
    let user = user();
    let record = user.path("record.txt");
    let fake = user.path("tools/fake.sh");
    std::fs::create_dir_all(fake.parent().unwrap()).unwrap();
    std::fs::write(&fake, format!("echo \"$1\" >> {}\n", record.display())).unwrap();
    let run = |word: &str| format!("sh {} {word}", fake.display());
    let (lead, _) = lead_with(
        &user,
        &[
            json!({"label": "Drop the database", "run": run("drop")}),
            json!({"label": "Free the port", "run": run("port"), "checked": false}),
        ],
    );
    let (shell, cx) = open_session(&user, &lead, cx);
    ended(&user, &lead, &shell, cx);

    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-workspace", cx));
    settle(cx);

    // One box per step, with its label and its line, at its default.
    assert_eq!(
        labelled(cx, "rail-teardown-0").as_deref(),
        Some("Drop the database")
    );
    assert!(checked(cx, "rail-teardown-0"));
    assert_eq!(
        labelled(cx, "rail-teardown-1").as_deref(),
        Some("Free the port")
    );
    assert!(!checked(cx, "rail-teardown-1"));
    assert!(present(cx, "rail-teardown-0-line"));
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "the boxes are still once they came in"
    );

    // The user unchecks the first and checks the second.
    cx.update(|window, cx| window.click("rail-teardown-0", cx));
    cx.update(|window, cx| window.click("rail-teardown-1", cx));
    settle(cx);
    assert!(!checked(cx, "rail-teardown-0"));
    assert!(checked(cx, "rail-teardown-1"));
    cx.update(|window, cx| window.click("rail-workspace-removal-action", cx));
    until(&shell, cx, "the daemon removed it", |_| {
        workspaces_of_app(&user) == 0
    });

    assert_eq!(
        std::fs::read_to_string(&record).unwrap_or_default(),
        "port\n",
        "only the step left checked ran"
    );
}

#[gpui_kit::test]
fn a_teardown_step_that_failed_is_said_in_the_removal_s_toast(cx: &mut TestAppContext) {
    let user = user();
    let failing = user.path("tools/failing.sh");
    std::fs::create_dir_all(failing.parent().unwrap()).unwrap();
    std::fs::write(&failing, "echo 'cannot reach the database'\nexit 1\n").unwrap();
    let (lead, _) = lead_with(
        &user,
        &[json!({"label": "Drop the database", "run": format!("sh {}", failing.display())})],
    );
    let (shell, cx) = open_session(&user, &lead, cx);
    ended(&user, &lead, &shell, cx);

    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-workspace", cx));
    settle(cx);
    cx.update(|window, cx| window.click("rail-workspace-removal-action", cx));
    until(&shell, cx, "a toast says the step failed", |cx| {
        toast_lines(cx).iter().any(|line| {
            line.starts_with("Workspace login removed, but a teardown step failed")
                && line.contains("“Drop the database” failed: cannot reach the database")
        })
    });
    assert_eq!(workspaces_of_app(&user), 0);
}

#[gpui_kit::test]
fn an_agent_s_removal_card_checks_each_teardown_step_and_the_answer_runs_those_left_checked(
    cx: &mut TestAppContext,
) {
    let user = user();
    let record = user.path("record.txt");
    let fake = user.path("tools/fake.sh");
    std::fs::create_dir_all(fake.parent().unwrap()).unwrap();
    std::fs::write(&fake, format!("echo \"$1\" >> {}\n", record.display())).unwrap();
    let run = |word: &str| format!("sh {} {word}", fake.display());
    let (lead, mcp) = lead_with(
        &user,
        &[
            json!({"label": "Drop the database", "run": run("drop")}),
            json!({"label": "Free the port", "run": run("port"), "checked": false}),
        ],
    );
    let held = mcp.call("workspace", json!({"action": "remove"}));
    let number: u64 = held
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split('.').next())
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("not held: {}", held.text));
    let (shell, cx) = open_session(&user, &lead, cx);
    let first = format!("approval-{number}-teardown-0");
    let second = format!("approval-{number}-teardown-1");
    until(&shell, cx, "the card's boxes", |cx| present(cx, &second));
    settle(cx);

    assert_eq!(labelled(cx, &first).as_deref(), Some("Drop the database"));
    assert!(checked(cx, &first));
    assert_eq!(labelled(cx, &second).as_deref(), Some("Free the port"));
    assert!(!checked(cx, &second));

    cx.update(|window, cx| window.click(first.clone(), cx));
    settle(cx);
    assert!(!checked(cx, &first), "its mark is the user's now");
    cx.update(|window, cx| window.click(format!("allow-{number}"), cx));
    until(&shell, cx, "the daemon removed it", |_| {
        workspaces_of_app(&user) == 0
    });

    assert_eq!(
        std::fs::read_to_string(&record).unwrap_or_default(),
        "",
        "the step unchecked on the card did not run"
    );
}

/// The removal of `login` was cut, and the disk its folder is on is not mounted: the dialog says
/// that its files stay there, and removing it again forgets it.
#[gpui_kit::test]
fn removing_a_workspace_again_from_the_window_ends_the_wait_for_its_disk(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _) = lead(&user);
    user.call("agent.stop", json!({"agent": lead})).unwrap();
    eventually("the session's process gone", || {
        user.call("agent.show", json!({"agent": lead})).unwrap()["agent"]["state"] == "ended"
    });
    let folder = std::path::PathBuf::from(
        user.call("workspace.show", json!({"project": "app", "name": "login"}))
            .unwrap()["folder"]
            .as_str()
            .unwrap(),
    );
    assert!(user.run(&["daemon", "stop"]).status.success());
    let kept = rusqlite::Connection::open(user.path("state/flottille/flottille.db"))
        .unwrap()
        .execute(
            "UPDATE workspaces SET removal = ?1",
            [json!({"since": 1, "agent": null, "moves": false, "teardown": []}).to_string()],
        )
        .unwrap();
    assert_eq!(kept, 1);
    let disk = folder.parent().unwrap();
    std::fs::rename(disk, disk.with_extension("unmounted")).unwrap();
    user.status();
    eventually("the user told", || {
        user.call("notifications.list", json!({})).unwrap()["notifications"]
            .to_string()
            .contains("disk that is not mounted")
    });
    // Ended, the session is folded away in the sidebar.
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is read", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().session(&lead).is_some())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Session(lead.clone()), window, cx)
    });
    until(&shell, cx, "the rail's facts", |cx| {
        present(cx, "rail-workspace-read")
    });
    settle(cx);

    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-workspace", cx));
    settle(cx);
    let said = labelled(cx, "rail-workspace-removal-sentence").unwrap_or_default();
    assert!(said.contains("files stay in"), "{said}");
    assert!(said.contains(folder.to_str().unwrap()), "{said}");
    assert!(labelled(cx, "rail-workspace-removal-refused").is_none());
    cx.update(|window, cx| window.click("rail-workspace-removal-action", cx));

    until(&shell, cx, "a toast says its files stay", |cx| {
        toast_lines(cx)
            .iter()
            .any(|line| line.contains("files stay in"))
    });
    assert_eq!(workspaces_of_app(&user), 0);
    assert!(disk.with_extension("unmounted").join("login").exists());
}

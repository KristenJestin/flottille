//! A pilot sums up the sessions it leads (#1452): its row's second line says the summary of
//! `flottille_core::leads` and its led rows are folded by default. Its page has no section of its
//! own for them (#1610): each has a short row among its Agents, in the rail, which says what the
//! user can act on, and a launch held for the user is its card in "Waiting for you". On GPUI's
//! test platform in front of a real daemon whose agents are the fake ACP agent and whose forge is
//! the fake `gh`. No window opens on a screen.

use crate::common;
use crate::kit_common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::leads::led_row_id;
use flottille_window::link::Connect;
use flottille_window::machines::{Launched, Machines};
use flottille_window::model::{RemoteAgent, RemoteAgents, remote_agents};
use flottille_window::state::AgentState;
use flottille_window::tree::{
    SessionRow, session_id, session_place_id, session_summary_id, session_summary_part_id,
    session_waits_id,
};
use gpui_design_system::omarchy::Environment;
use gpui_design_system::seen::seen;
use gpui_design_system::toggle_id;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{
    AppContext as _, Context, ElementId, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, TestAppContext, VisualTestContext, WeakEntity, Window, div, px, size,
};
use serde_json::{Value, json};

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn agents(user: &User) -> Vec<Value> {
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .clone()
}

fn requests(user: &User) -> Vec<Value> {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .clone()
}

/// A user whose fake agent runs `turns`.
fn user(turns: Value) -> User {
    let user = User::with_fake_agent()
        .with_fake_gh()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({ "turns": turns }));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// The project `atlas`, one repository with a remote.
fn atlas(user: &User) {
    let folder = user.path("work/atlas");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "atlas\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "atlas"}))
        .unwrap();
}

/// The pilot the user starts in `project` with `message`: its id once its launch is held.
fn pilot(user: &User, project: &str, message: &str) -> (String, u64) {
    let lead = user
        .call(
            "agent.start",
            json!({"project": project, "message": message}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the launch is held", || !requests(user).is_empty());
    let number = requests(user)[0]["number"].as_u64().unwrap();
    (lead, number)
}

/// Allows the held launch `number` of `lead`: the id of the session it starts.
fn allow(user: &User, lead: &str, number: u64) -> String {
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    eventually("the led session exists", || {
        agents(user).iter().any(|a| a["led_by"] == lead)
    });
    agents(user)
        .into_iter()
        .find(|a| a["led_by"] == lead)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A pilot in `atlas` that leads the session `Docs`: their ids.
fn docs(user: &User) -> (String, String) {
    atlas(user);
    let (lead, number) = pilot(user, "atlas", "begin the docs session");
    let led = allow(user, &lead, number);
    (lead, led)
}

const DOCS: &str = "begin the docs session";

fn launch_docs() -> Value {
    json!({"when": DOCS, "do": [{"mcp": {"tool": "agent_launch",
        "arguments": {"title": "Docs", "brief": "Write the docs", "kind": "led"}}}]})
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
    let connect: Connect = Arc::new(user.connector());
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

fn label(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// The element `id`, which the window draws: a short message when it does not, as the kit's own
/// lists every path the window registered.
fn found(
    window: &gpui_kit::Window,
    id: impl Into<gpui_kit::ElementId>,
) -> gpui_kit::test::ElementSnapshot {
    let id = id.into();
    window
        .try_find(id.clone())
        .unwrap_or_else(|| panic!("{id:?} is not drawn"))
}

fn present(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..30 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
    }
    cx.run_until_parked();
}

/// The ids of the rows of the project's level, in the order drawn.
fn listed(shell: &Entity<Shell>, project: &str, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.project(project)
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

/// Opens the page of `session` from its row.
fn open(shell: &Entity<Shell>, session: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click(session_id(session), cx));
    until(shell, cx, "its page", |cx| {
        shell
            .read_with(cx, |s, cx| {
                s.main()
                    .read(cx)
                    .session_page()
                    .map(|page| page.read(cx).id().to_owned())
            })
            .as_deref()
            == Some(session)
    });
}

#[gpui_kit::test]
fn a_pilot_s_row_sums_up_the_sessions_it_leads(cx: &mut TestAppContext) {
    let user = user(json!([launch_docs(), {"when": "Write the docs", "do": [{"hang": true}]}]));
    let (lead, _led) = docs(&user);
    let (shell, cx) = window(&user, cx);

    until(&shell, cx, "the pilot's summary", |cx| {
        label(cx, session_summary_id(&lead)).as_deref() == Some("1 child session")
    });
    // Its second line: where it works, then the summary, whose one part is the count.
    assert_eq!(label(cx, session_place_id(&lead)).as_deref(), Some("main"));
    assert_eq!(
        label(cx, session_summary_part_id(&lead, "leads")).as_deref(),
        Some("1 child session")
    );
    assert!(!present(cx, session_summary_part_id(&lead, "needs")));
    assert!(!present(cx, session_summary_part_id(&lead, "red")));
    // The place comes before the summary, on the same line.
    let (place, summary) = cx.update(|window, _| {
        (
            found(window, session_place_id(&lead)).bounds(),
            found(window, session_summary_id(&lead)).bounds(),
        )
    });
    assert!(place.right() <= summary.left(), "{place:?} {summary:?}");
    // Its first line keeps its own title: the summary speaks for what it leads.
    assert_eq!(label(cx, session_id(&lead)).as_deref(), Some(DOCS));
}

#[gpui_kit::test]
fn a_session_an_agent_launched_is_not_in_the_sidebar(cx: &mut TestAppContext) {
    // The led session asks the user to allow a launch of its own: it needs them.
    let user = user(json!([
        launch_docs(),
        {"when": "Write the docs", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Proofs", "brief": "Proofread the docs", "kind": "handed"}}}]}
    ]));
    let (lead, led) = docs(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's summary says it needs you", |cx| {
        label(cx, session_summary_id(&lead)).as_deref() == Some("1 child session · 1 needs you")
    });
    settle(cx);

    // The sidebar holds the user's sessions only: no row of it, and nothing to unfold.
    assert_eq!(listed(&shell, "atlas", cx), std::slice::from_ref(&lead));
    assert!(!present(cx, session_id(&led)));
    assert!(
        !present(cx, toggle_id(session_id(&lead))),
        "no pilot's chevron"
    );
}

#[gpui_kit::test]
fn the_sidebar_highlights_the_launcher_of_an_open_launch(cx: &mut TestAppContext) {
    let user = user(json!([launch_docs(), {"when": "Write the docs", "do": [{"hang": true}]}]));
    let (lead, led) = docs(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(&lead))
    });
    let highlighted = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            s.project("atlas")
                .and_then(|node| {
                    node.read(cx)
                        .sessions(cx)
                        .into_iter()
                        .find(|row| row.read(cx).id() == lead)
                })
                .map(|row| row.read(cx).is_selected())
        })
    };
    assert_eq!(highlighted(cx), Some(false), "nothing is open yet");

    // The launch has no row of the sidebar: its page opens from a link or a notification.
    shell.update_in(cx, |shell, window, cx| {
        shell.open(
            flottille_window::shell::Selection::Session(led.clone()),
            window,
            cx,
        )
    });
    until(
        &shell,
        cx,
        "the launcher's row takes the selected state",
        |cx| highlighted(cx) == Some(true),
    );
    assert!(!present(cx, session_id(&led)), "the launch has no row");

    // Another page (Settings is a modal over the page, which keeps its row): the launcher's
    // row lets it go.
    shell.update_in(cx, |shell, window, cx| {
        shell.open(flottille_window::shell::Selection::Services, window, cx)
    });
    until(&shell, cx, "the launcher's row lets the state go", |cx| {
        highlighted(cx) == Some(false)
    });
}

/// The state the mark of `agent`'s row among the Agents of the page open is drawn with.
fn rail_mark(shell: &Entity<Shell>, agent: &str, cx: &mut VisualTestContext) -> Option<AgentState> {
    shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .session_page()
            .and_then(|page| page.read(cx).rail().read(cx).mark_of(agent, cx))
    })
}

#[gpui_kit::test]
fn a_led_row_of_the_agents_panel_says_it_needs_the_user(cx: &mut TestAppContext) {
    // The led session asks the user to allow a launch of its own.
    let user = user(json!([
        launch_docs(),
        {"when": "Write the docs", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Proofs", "brief": "Proofread the docs", "kind": "handed"}}}]}
    ]));
    let (lead, led) = docs(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(&lead))
    });
    open(&shell, &lead, cx);
    until(&shell, cx, "its row says it needs the user", |cx| {
        rail_mark(&shell, &led, cx) == Some(AgentState::NeedsYou)
    });
}

#[gpui_kit::test]
fn a_folded_row_takes_the_most_urgent_mark_it_hides(cx: &mut TestAppContext) {
    // The led session leads one of its own, which works on.
    let user = user(json!([
        launch_docs(),
        {"when": "Write the docs", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Proofs", "brief": "Proofread the docs", "kind": "led"}}}]},
        {"when": "Proofread the docs", "do": [{"hang": true}]}
    ]));
    let (lead, led) = docs(&user);
    eventually("its own launch is held", || !requests(&user).is_empty());
    let number = requests(&user)[0]["number"].as_u64().unwrap();
    let proofs = allow(&user, &led, number);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(&lead))
    });
    open(&shell, &lead, cx);
    let proofs_row = ElementId::Name(format!("rail-row-{proofs}").into());

    // A launch's own launches are folded: its row says that one runs.
    until(&shell, cx, "the folded row says what it hides runs", |cx| {
        rail_mark(&shell, &led, cx) == Some(AgentState::Running)
    });
    settle(cx);
    assert!(!present(cx, proofs_row.clone()), "folded");

    // Unfolded, it says its own state, and the launch says its own.
    cx.update(|window, cx| {
        window.click(
            toggle_id(ElementId::Name(format!("rail-row-{led}").into())),
            cx,
        )
    });
    until(&shell, cx, "its own launch's row", |cx| {
        present(cx, proofs_row.clone())
    });
    settle(cx);
    assert_eq!(rail_mark(&shell, &led, cx), Some(AgentState::Idle));
    assert_eq!(rail_mark(&shell, &proofs, cx), Some(AgentState::Running));
}

#[gpui_kit::test]
fn a_folded_row_whose_child_waits_for_the_user_says_so_on_the_row(cx: &mut TestAppContext) {
    // The led session leads one of its own, which asks the user to allow a launch of its own.
    let user = user(json!([
        launch_docs(),
        {"when": "Write the docs", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Proofs", "brief": "Proofread the docs", "kind": "led"}}}]},
        {"when": "Proofread the docs", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Index", "brief": "Index the docs", "kind": "handed"}}}]}
    ]));
    let (lead, led) = docs(&user);
    eventually("its own launch is held", || !requests(&user).is_empty());
    let number = requests(&user)[0]["number"].as_u64().unwrap();
    let proofs = allow(&user, &led, number);
    eventually("the launch of its child is held", || {
        requests(&user)
            .iter()
            .any(|request| request["agent"] == proofs.as_str())
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(&lead))
    });
    open(&shell, &lead, cx);

    // Folded, its child hidden: its mark says the child needs the user, its line how many it
    // holds beside what it said.
    until(
        &shell,
        cx,
        "the folded row says its child needs the user",
        |cx| rail_mark(&shell, &led, cx) == Some(AgentState::NeedsYou),
    );
    settle(cx);
    assert!(!present(
        cx,
        ElementId::Name(format!("rail-row-{proofs}").into())
    ));
    let said = label(cx, format!("rail-runs-on-{led}")).unwrap();
    assert!(said.ends_with(" · 1 agent"), "{said}");
    assert!(
        said.len() > " · 1 agent".len(),
        "beside its own line: {said}"
    );
}

#[gpui_kit::test]
fn a_launcher_s_row_carries_the_most_urgent_mark_of_its_tree(cx: &mut TestAppContext) {
    let user = user(json!([
        launch_docs(),
        {"when": "Write the docs", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Proofs", "brief": "Proofread the docs", "kind": "handed"}}}]}
    ]));
    let (lead, _led) = docs(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's row needs you", |cx| {
        shell.read_with(cx, |s, cx| {
            s.session(&lead).and_then(|row| row.read(cx).mark())
        }) == Some(AgentState::NeedsYou)
    });
    // Its tooltip names the launch that needs the user.
    let said = shell.read_with(cx, |s, cx| {
        s.session(&lead).map(|row| row.read(cx).said().to_owned())
    });
    assert_eq!(
        said.as_deref(),
        Some("Needs you: a permission of Write the docs")
    );
}

/// The project `app` of one repository on GitHub `acme/api`, its issues the tracker, and its
/// ready workspace `login`, linked to the ticket #5.
fn app(user: &User) {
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
}

fn branch(user: &User) -> String {
    user.call("workspace.list", json!({"project": "app"}))
        .unwrap()["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["name"] == "login")
        .unwrap()["branch"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn issue(number: u64, title: &str) -> Value {
    json!({
        "number": number, "title": title, "state": "OPEN", "body": "What it is.",
        "url": format!("https://github.com/acme/api/issues/{number}"),
        "createdAt": "2026-10-01T10:00:00Z", "updatedAt": "2999-01-01T00:00:00Z",
        "comments": []
    })
}

/// The pull request #12 of `acme/api` on `branch`, its one check failed.
fn red_pull(branch: &str) -> Value {
    json!({
        "number": 12, "title": "Fix the login", "state": "OPEN", "isDraft": false,
        "headRefName": branch, "baseRefName": "main",
        "headRefOid": "0123456789abcdef0123456789abcdef01234567",
        "url": "https://github.com/acme/api/pull/12",
        "author": {"login": "someone"}, "assignees": [], "labels": [],
        "updatedAt": "2999-02-01T00:00:02Z",
        "mergeable": "MERGEABLE", "reviewDecision": "REVIEW_REQUIRED",
        "statusCheckRollup": [{"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
            "conclusion": "FAILURE",
            "detailsUrl": "https://github.com/acme/api/actions/runs/900/job/build"}],
        "comments": [], "reviews": [], "body": ""
    })
}

/// The fake `gh` answers the ticket #5, the red pull request on `login`'s branch and the run 900
/// in progress, and a round of the items reads them.
fn forge(user: &User) {
    let branch = branch(user);
    user.gh_script(json!({
        "issues": {"acme/api": {"5": issue(5, "The login fails")}},
        "pulls": {"acme/api": {branch.clone(): red_pull(&branch)}},
        "runs": {"acme/api": []},
        "run_views": {"acme/api": {"900": {
            "databaseId": 900, "workflowName": "CI", "status": "in_progress", "conclusion": "",
            "url": "https://github.com/acme/api/actions/runs/900",
            "startedAt": "2026-11-01T11:00:00Z", "updatedAt": "2026-11-01T11:02:05Z",
            "headBranch": branch,
            "jobs": [{"databaseId": 901, "name": "build", "status": "in_progress", "conclusion": ""}]
        }}}
    }));
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
}

#[gpui_kit::test]
fn a_pilot_that_leads_nothing_shows_what_it_is_about(cx: &mut TestAppContext) {
    let user = user(json!([]));
    app(&user);
    forge(&user);
    user.call(
        "workspace.link_ticket",
        json!({"project": "app", "name": "login", "ticket": "#5"}),
    )
    .unwrap();
    let id = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "login", "message": "fix the login form"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = window(&user, cx);

    until(&shell, cx, "the row says its ticket", |cx| {
        label(cx, session_id(&id)).as_deref() == Some("The login fails")
    });
    settle(cx);
    assert!(
        !present(cx, session_summary_id(&id)),
        "a session that leads nothing has no summary"
    );
}

#[gpui_kit::test]
fn the_summary_changes_when_a_led_session_needs_the_user(cx: &mut TestAppContext) {
    let user = user(json!([
        launch_docs(),
        {"when": "Write the docs", "do": [{"say": "Ready."}]},
        {"when": "Proofread now", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Proofs", "brief": "Proofread the docs", "kind": "handed"}}}]}
    ]));
    let (lead, led) = docs(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's summary", |cx| {
        label(cx, session_summary_id(&lead)).as_deref() == Some("1 child session")
    });
    settle(cx);
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing asks for a frame while the summary rests"
    );

    // The led session asks the user for a launch: the pilot's summary says it needs them.
    user.call(
        "agent.send",
        json!({"agent": led, "message": "Proofread now"}),
    )
    .unwrap();
    until(&shell, cx, "the summary says it needs you", |cx| {
        label(cx, session_summary_id(&lead)).as_deref() == Some("1 child session · 1 needs you")
    });
    assert_eq!(
        label(cx, session_summary_part_id(&lead, "needs")).as_deref(),
        Some("1 needs you")
    );
    // The words do not swap at once: they fade back in, partway, then rest whole.
    let words = ElementId::Name(format!("session-summary-words-{lead}").into());
    let fading = opacities(&words, cx);
    assert!(
        fading.iter().any(|&o| o > 0.0 && o < 1.0),
        "the words fade back in: {fading:?}"
    );
    assert_eq!(fading.last().copied(), Some(1.0), "then rest: {fading:?}");
}

/// The opacities the kit notes for `id` as the next frames draw, one of 16 ms after another.
fn opacities(id: &ElementId, cx: &mut VisualTestContext) -> Vec<f32> {
    let mut seen_at = vec![seen(id.clone()).unwrap_or(0.0)];
    for _ in 0..30 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        seen_at.push(seen(id.clone()).unwrap_or(0.0));
    }
    seen_at
}

#[gpui_kit::test]
fn the_pilot_s_page_has_no_leads_section(cx: &mut TestAppContext) {
    let user = user(json!([launch_docs(), {"when": "Write the docs", "do": [{"hang": true}]}]));
    let (lead, _led) = docs(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's summary", |cx| {
        label(cx, session_summary_id(&lead)).as_deref() == Some("1 child session")
    });
    open(&shell, &lead, cx);
    settle(cx);

    assert!(!present(cx, ElementId::Name("session-leads".into())));
    // Nor does anything on the page say the section's title, under whatever id.
    let said: Vec<String> = cx.update(|window, _| {
        window
            .elements()
            .iter()
            .filter_map(|element| element.label().map(str::to_owned))
            .collect()
    });
    assert!(
        said.iter().any(|label| label == "Write the docs"),
        "the page's words are read: {said:?}"
    );
    assert!(
        !said
            .iter()
            .any(|label| label.starts_with("Leads") || label.starts_with("LEADS")),
        "{said:?}"
    );
}

/// The page shown in the window: its id, and the agent whose conversation it shows.
fn showing(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<(String, String)> {
    shell.read_with(cx, |s, cx| {
        s.main().read(cx).session_page().map(|page| {
            let page = page.read(cx);
            (page.id().to_owned(), page.shown().to_owned())
        })
    })
}

#[gpui_kit::test]
fn an_agent_opened_from_the_panel_has_stop_and_back(cx: &mut TestAppContext) {
    let user = user(json!([launch_docs(), {"when": "Write the docs", "do": [{"hang": true}]}]));
    let (lead, led) = docs(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(&lead))
    });
    open(&shell, &lead, cx);
    let led_row = ElementId::Name(format!("rail-row-{led}").into());
    until(&shell, cx, "the led session among its Agents", |cx| {
        present(cx, led_row.clone())
    });
    settle(cx);

    // A click opens its conversation in the pilot's page, as a child's: the panel stays.
    cx.update(|window, cx| window.click(led_row.clone(), cx));
    until(&shell, cx, "its conversation", |cx| {
        showing(&shell, cx) == Some((lead.clone(), led.clone()))
    });
    settle(cx);
    assert!(present(cx, led_row.clone()), "the panel stays");
    assert!(
        present(cx, format!("rail-row-{lead}")),
        "the parent stays in view"
    );
    // The header says who launched it, as a link.
    assert_eq!(
        label(cx, flottille_window::session::LAUNCHED_BY).as_deref(),
        Some("launched by the conversation")
    );
    // A bar with Stop and Back; the page's own composer is the pilot's, not drawn.
    let page = shell.read_with(cx, |s, cx| {
        s.main().read(cx).session_page().cloned().unwrap()
    });
    assert!(
        page.read_with(cx, |p, _| p.reply().is_none()),
        "no composer"
    );
    let (bar, back) = page.read_with(cx, |p, _| p.read_only_text()).unwrap();
    assert_eq!(
        bar,
        "Launched by the conversation, which talks to it. You can write to it, answer its \
         questions or stop it."
    );
    assert_eq!(back, "Back");
    assert!(present(cx, flottille_window::session::STOP_SHOWN));
    assert!(present(cx, "back-to-root"));

    // Back: the pilot's conversation and its composer.
    cx.update(|window, cx| window.click("back-to-root", cx));
    until(&shell, cx, "the pilot's conversation", |cx| {
        showing(&shell, cx) == Some((lead.clone(), lead.clone()))
    });
    // The link opens the launcher too.
    cx.update(|window, cx| window.click(led_row.clone(), cx));
    until(&shell, cx, "its conversation again", |cx| {
        showing(&shell, cx) == Some((lead.clone(), led.clone()))
    });
    settle(cx);
    cx.update(|window, cx| window.click(flottille_window::session::LAUNCHED_BY, cx));
    until(&shell, cx, "the launcher's conversation", |cx| {
        showing(&shell, cx) == Some((lead.clone(), lead.clone()))
    });

    // Stop stops it, on its own.
    cx.update(|window, cx| window.click(led_row.clone(), cx));
    until(&shell, cx, "its conversation once more", |cx| {
        showing(&shell, cx) == Some((lead.clone(), led.clone()))
    });
    settle(cx);
    cx.update(|window, cx| window.click(flottille_window::session::STOP_SHOWN, cx));
    eventually("it ended", || {
        agents(&user)
            .iter()
            .any(|a| a["id"] == led.as_str() && a["state"] == "ended")
    });
    assert!(
        agents(&user)
            .iter()
            .any(|a| a["id"] == lead.as_str() && a["state"] != "ended"),
        "its launcher goes on"
    );
}

/// Whether the window says, in a toast, that an agent was not stopped.
fn stop_refused_said(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .any(|toast| toast.title() == flottille_window::session::NOT_STOPPED)
    })
}

#[gpui_kit::test]
fn a_refused_stop_of_an_agent_opened_from_the_panel_is_said(cx: &mut TestAppContext) {
    let user = user(json!([launch_docs(), {"when": "Write the docs", "do": [{"hang": true}]}]));
    let (lead, led) = docs(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(&lead))
    });
    open(&shell, &lead, cx);
    let led_row = ElementId::Name(format!("rail-row-{led}").into());
    until(&shell, cx, "the led session among its Agents", |cx| {
        present(cx, led_row.clone())
    });
    settle(cx);
    cx.update(|window, cx| window.click(led_row.clone(), cx));
    until(&shell, cx, "its conversation", |cx| {
        showing(&shell, cx) == Some((lead.clone(), led.clone()))
    });
    settle(cx);

    // It ends meanwhile, before the page hears of it: the daemon refuses the Stop, and the page
    // that sent it says so.
    user.call("agent.stop", json!({"agent": led})).unwrap();
    cx.update(|window, cx| window.click(flottille_window::session::STOP_SHOWN, cx));
    until(&shell, cx, "the refusal said", |cx| {
        stop_refused_said(&shell, cx)
    });
}

#[gpui_kit::test]
fn a_session_handed_to_the_user_moves_to_the_sidebar(cx: &mut TestAppContext) {
    let user = user(json!([launch_docs(), {"when": "Write the docs", "do": [{"hang": true}]}]));
    let (lead, led) = docs(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(&lead))
    });
    open(&shell, &lead, cx);
    let led_row = ElementId::Name(format!("rail-row-{led}").into());
    until(&shell, cx, "the led session among its Agents", |cx| {
        present(cx, led_row.clone())
    });
    assert!(!listed(&shell, "atlas", cx).contains(&led));

    // Detached from its lead, it is the user's: it leaves the panel for the sidebar.
    user.call("agent.detach", json!({"agent": led})).unwrap();
    until(&shell, cx, "its row in the sidebar", |cx| {
        listed(&shell, "atlas", cx).contains(&led)
    });
    until(&shell, cx, "its row gone from the panel", |cx| {
        !present(cx, led_row.clone())
    });
}

#[gpui_kit::test]
fn a_held_launch_waits_for_the_user_in_the_rail_until_its_session_takes_a_row(
    cx: &mut TestAppContext,
) {
    let user = user(json!([launch_docs(), {"when": "Write the docs", "do": [{"hang": true}]}]));
    atlas(&user);
    let (lead, number) = pilot(&user, "atlas", DOCS);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(&lead))
    });
    open(&shell, &lead, cx);
    // It is no session yet: the user is asked in "Waiting for you", with no row among the Agents.
    let card = ElementId::Name(format!("approval-title-{number}").into());
    until(&shell, cx, "the held launch's card", |cx| {
        present(cx, card.clone())
    });
    assert!(present(cx, "rail-waiting"));
    assert!(!present(cx, led_row_id(&format!("held-{number}"))));

    // Allowed, it starts: its session takes a row among the Agents.
    let led = allow(&user, &lead, number);
    until(&shell, cx, "the led session's row", |cx| {
        present(cx, format!("rail-row-{led}"))
    });
}

/// The heights the element `id` is drawn at, one frame of 16 ms after another, while the window
/// asks for frames: none once it is gone.
fn heights(cx: &mut VisualTestContext, id: &gpui_kit::ElementId) -> Vec<f32> {
    let mut seen = Vec::new();
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        let height = cx.update(|window, _| {
            window
                .try_find(id.clone())
                .map(|found| f32::from(found.bounds().size.height))
        });
        seen.push(height.unwrap_or(0.0));
    }
    seen
}

#[gpui_kit::test]
fn a_launch_arriving_unfolds_its_row_into_the_panel(cx: &mut TestAppContext) {
    let user = user(json!([launch_docs(), {"when": "Write the docs", "do": [{"hang": true}]}]));
    atlas(&user);
    // A session of the user's that launches nothing yet: its page is open when the launch comes.
    let lead = user
        .call(
            "agent.start",
            json!({"project": "atlas", "message": "a session of its own"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its first turn ended", || {
        agents(&user)
            .iter()
            .any(|a| a["id"] == lead.as_str() && a["state"] == "idle")
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(&lead))
    });
    open(&shell, &lead, cx);
    // The panel's first read of the tree shows what it holds as it is: the launch comes after it,
    // or it is in that read and never unfolds (#1655).
    until(&shell, cx, "the panel's first read", |cx| {
        rail_mark(&shell, &lead, cx).is_some()
    });
    settle(cx);

    // It launches a session: its row unfolds among the Agents, from nothing.
    user.call("agent.send", json!({"agent": lead, "message": DOCS}))
        .unwrap();
    eventually("the launch is held", || !requests(&user).is_empty());
    let number = requests(&user)[0]["number"].as_u64().unwrap();
    let led = allow(&user, &lead, number);
    let item = ElementId::Name(format!("rail-agent-item-{led}").into());
    until(&shell, cx, "the launch's row", |cx| {
        present(cx, item.clone())
    });
    let coming = heights(cx, &item);
    let full = *coming.last().unwrap();
    assert!(
        full > 0.0 && coming.iter().any(|&h| h > 0.0 && h < full),
        "the row unfolds: {coming:?}"
    );
}

#[gpui_kit::test]
fn the_summary_counts_the_red_check_its_led_row_shows(cx: &mut TestAppContext) {
    let user = user(json!([
        {"when": "lead the login work", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Login", "brief": "Fix the login form", "kind": "led",
                "workspace": "login"}}}]},
        {"when": "Fix the login form", "do": [{"hang": true}]}
    ]));
    app(&user);
    // The forge has the red pull request, but no round of the items read it: the tree's lines
    // say no pull request of the session yet.
    let branch = branch(&user);
    user.gh_script(json!({
        "issues": {"acme/api": {}},
        "pulls": {"acme/api": {branch.clone(): red_pull(&branch)}},
        "runs": {"acme/api": []}
    }));
    let (lead, number) = pilot(&user, "app", "lead the login work");
    let led = allow(&user, &lead, number);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's summary", |cx| {
        label(cx, session_summary_id(&lead)).is_some()
    });
    // The project's page reads the workspace's pull request from the forge itself.
    shell.update_in(cx, |shell, window, cx| {
        shell.open(
            flottille_window::shell::Selection::Project("app".into()),
            window,
            cx,
        )
    });
    for _ in 0..40 {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        settle(cx);
        std::thread::sleep(Duration::from_millis(25));
    }
    open(&shell, &lead, cx);
    until(&shell, cx, "the led session's row", |cx| {
        present(cx, format!("rail-row-{led}"))
    });
    settle(cx);
    // What the pilot counts is what the tree's lines say, as every client's summary.
    assert_eq!(
        label(cx, session_summary_id(&lead)).as_deref(),
        Some("1 child session")
    );
}

/// The fake `gh` with no pull request, and the run 900 of `acme/api` `status`, ended `conclusion`.
fn run_900(user: &User, status: &str, conclusion: &str) {
    let branch = branch(user);
    user.gh_script(json!({
        "issues": {"acme/api": {}},
        "pulls": {"acme/api": {}},
        "runs": {"acme/api": []},
        "run_views": {"acme/api": {"900": {
            "databaseId": 900, "workflowName": "CI", "status": status, "conclusion": conclusion,
            "url": "https://github.com/acme/api/actions/runs/900",
            "startedAt": "2026-11-01T11:00:00Z", "updatedAt": "2026-11-01T11:02:05Z",
            "headBranch": branch,
            "jobs": [{"databaseId": 901, "name": "build", "status": status,
                "conclusion": conclusion}]
        }}}
    }));
}

#[gpui_kit::test]
fn a_led_session_whose_followed_run_ended_red_counts_as_a_red_check(cx: &mut TestAppContext) {
    let user = user(json!([
        {"when": "lead the login work", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Login", "brief": "Fix the login form", "kind": "led",
                "workspace": "login"}}}]},
        {"when": "Fix the login form", "do": [
            {"mcp": {"tool": "forge", "arguments": {"action": "follow_run", "run": 900}}},
            {"say": "Following the run."}
        ]}
    ]));
    app(&user);
    run_900(&user, "in_progress", "");
    let (lead, number) = pilot(&user, "app", "lead the login work");
    let led = allow(&user, &lead, number);
    eventually("the led session follows its run", || {
        user.call("subscription.list", json!({})).unwrap()["subscriptions"]
            .as_array()
            .is_some_and(|all| all.iter().any(|s| s["agent"] == led.as_str()))
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's summary", |cx| {
        label(cx, session_summary_id(&lead)).as_deref() == Some("1 child session")
    });
    open(&shell, &lead, cx);
    until(&shell, cx, "the led session's row", |cx| {
        present(cx, format!("rail-row-{led}"))
    });
    settle(cx);
    assert_eq!(
        label(cx, session_summary_id(&lead)).as_deref(),
        Some("1 child session"),
        "a run still running is no red check"
    );

    // The run ends red: a round of the items reads it, and the following ends.
    run_900(&user, "completed", "failure");
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    until(&shell, cx, "the summary counts the red run", |cx| {
        label(cx, session_summary_id(&lead)).as_deref() == Some("1 child session · 1 red check")
    });
    assert_eq!(
        label(cx, session_summary_part_id(&lead, "red")).as_deref(),
        Some("1 red check")
    );
    // The summary alone says a red check: no led row says one, on this machine or another
    // (`window_remote_tree`).
}

/// Whether the opacities of a fade went partway and ended whole.
fn faded(fading: &[f32]) -> bool {
    fading.iter().any(|&o| o > 0.0 && o < 1.0) && fading.last() == Some(&1.0)
}

/// Whether the element `id` is drawn, frame after frame of 16 ms.
fn drawn(id: impl Into<ElementId>, cx: &mut VisualTestContext) -> Vec<bool> {
    let id = id.into();
    let mut drawn = Vec::new();
    for _ in 0..30 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        drawn.push(present(cx, id.clone()));
    }
    drawn
}

/// A row of the sidebar alone, as wide as the sidebar.
struct RowView(Entity<SessionRow>);

impl Render for RowView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(280.)).child(self.0.clone())
    }
}

fn parts(needs: usize) -> Option<Vec<flottille_core::leads::Part>> {
    let led: Vec<flottille_core::leads::Led> = (0..2)
        .map(|at| flottille_core::leads::Led {
            needs_you: at < needs,
            red: false,
            run_red: false,
            blocked_by: Vec::new(),
        })
        .collect();
    flottille_core::leads::summary(&led, 0)
}

fn row_view(cx: &mut TestAppContext) -> (Entity<SessionRow>, &mut VisualTestContext) {
    kit_common::init(cx, kit_common::Desktop::new(false).env());
    let (view, cx) = cx.add_window_view(|_, cx| {
        RowView(cx.new(|cx| {
            let mut row = SessionRow::new("p1".into(), WeakEntity::new_invalid(), cx);
            row.set("Pilot", None, 0, 0, cx);
            row
        }))
    });
    settle(cx);
    let row = view.read_with(cx, |view, _| view.0.clone());
    (row, cx)
}

#[gpui_kit::test]
fn the_summary_s_words_fade_when_they_change(cx: &mut TestAppContext) {
    let (row, cx) = row_view(cx);
    row.update(cx, |row, cx| row.set_summary(parts(0), cx));
    settle(cx);
    assert_eq!(
        label(cx, session_summary_id("p1")).as_deref(),
        Some("2 child sessions")
    );

    row.update(cx, |row, cx| row.set_summary(parts(1), cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    let fading = opacities(&ElementId::Name("session-summary-words-p1".into()), cx);
    assert!(faded(&fading), "the words fade back in: {fading:?}");
    assert_eq!(
        label(cx, session_summary_id("p1")).as_deref(),
        Some("2 child sessions · 1 needs you")
    );
}

#[gpui_kit::test]
fn a_pilot_s_waits_fade_out_as_its_summary_comes(cx: &mut TestAppContext) {
    let (row, cx) = row_view(cx);
    row.update(cx, |row, cx| row.set_waits("waits for Docs", cx));
    settle(cx);
    assert_eq!(
        label(cx, session_waits_id("p1")).as_deref(),
        Some("waits for Docs")
    );

    // Its summary takes their place: the words fade out, never leave at once.
    row.update(cx, |row, cx| row.set_summary(parts(0), cx));
    let going = drawn(session_waits_id("p1"), cx);
    assert!(
        going.first() == Some(&true),
        "the waits fade out: {going:?}"
    );
    assert!(going.last() == Some(&false), "then leave: {going:?}");
}

/// A pilot in `atlas` with one child, `Review`, and one led session, `Docs`: their ids.
fn pilot_with_child_and_docs(user: &User) -> (String, String, String) {
    atlas(user);
    let lead = user
        .call(
            "agent.start",
            json!({"project": "atlas", "message": "begin the docs session"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the led launch is held", || !requests(user).is_empty());
    let number = requests(user)[0]["number"].as_u64().unwrap();
    let led = allow(user, &lead, number);
    eventually("the child exists", || {
        agents(user).iter().any(|a| a["parent"] == lead.as_str())
    });
    let child = agents(user)
        .into_iter()
        .find(|a| a["parent"] == lead.as_str())
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    (lead, child, led)
}

fn pilot_with_child_turns() -> Value {
    json!([
        {"when": DOCS, "do": [
            {"mcp": {"tool": "agent_launch",
                "arguments": {"title": "Review", "brief": "Review the pull request",
                    "kind": "child"}}},
            {"mcp": {"tool": "agent_launch",
                "arguments": {"title": "Docs", "brief": "Write the docs", "kind": "led"}}}]},
        {"when": "Write the docs", "do": [{"hang": true}]},
        {"when": "Review the pull request", "do": [{"hang": true}]}
    ])
}

#[gpui_kit::test]
fn a_lasting_launch_and_a_child_share_one_row(cx: &mut TestAppContext) {
    let user = user(pilot_with_child_turns());
    let (lead, child, led) = pilot_with_child_and_docs(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(&lead))
    });
    open(&shell, &lead, cx);
    let child_row = ElementId::Name(format!("rail-row-{child}").into());
    let led_row = ElementId::Name(format!("rail-row-{led}").into());
    let pilot_row = ElementId::Name(format!("rail-row-{lead}").into());
    until(
        &shell,
        cx,
        "the child's row and the lasting launch's",
        |cx| present(cx, child_row.clone()) && present(cx, led_row.clone()),
    );
    settle(cx);

    // One row shape, one tree: the lasting launch's row is a child's, not a row of its own kind.
    assert!(!present(cx, led_row_id(&led)), "no second drawing");
    let (pilot, kid, row, led_title, child_title) = cx.update(|window, _| {
        (
            found(window, pilot_row.clone()).bounds(),
            found(window, child_row.clone()).bounds(),
            found(window, led_row.clone()).bounds(),
            found(window, ElementId::Name(format!("rail-name-{led}").into())).bounds(),
            found(window, ElementId::Name(format!("rail-name-{child}").into())).bounds(),
        )
    });
    // Under the root, as indented as its child, after it.
    assert!(row.left() > pilot.left(), "{pilot:?} {row:?}");
    assert_eq!(row.left(), kid.left(), "{kid:?} {row:?}");
    assert!(kid.bottom() <= row.top(), "{kid:?} {row:?}");
    assert_eq!(row.size.height, kid.size.height);
    assert_eq!(led_title.size.height, child_title.size.height);
    // Its second line says its place, where a child's says its model.
    assert!(
        label(cx, format!("rail-runs-on-{led}")).is_some_and(|said| said.starts_with("main")),
        "{:?}",
        label(cx, format!("rail-runs-on-{led}"))
    );
    // The branch line turns into it, and the child's goes on to it.
    assert!(present(cx, turn_of(&led)), "no branch line");
    assert!(present(cx, below_of(&child)), "the child's line stops");
}

#[gpui_kit::test]
fn the_only_led_row_of_a_pilot_is_tied_to_it(cx: &mut TestAppContext) {
    let user = user(json!([launch_docs(), {"when": "Write the docs", "do": [{"hang": true}]}]));
    let (lead, led) = docs(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(&lead))
    });
    open(&shell, &lead, cx);
    let pilot_row = ElementId::Name(format!("rail-row-{lead}").into());
    let led_row = ElementId::Name(format!("rail-row-{led}").into());
    until(&shell, cx, "the pilot's row and the led row", |cx| {
        present(cx, pilot_row.clone()) && present(cx, led_row.clone())
    });
    settle(cx);
    let (pilot, row) = cx.update(|window, _| {
        (
            found(window, pilot_row.clone()).bounds(),
            found(window, led_row.clone()).bounds(),
        )
    });
    assert!(row.left() > pilot.left(), "{pilot:?} {row:?}");
    assert!(present(cx, turn_of(&led)), "no branch line");
}

/// A pilot in `atlas` with one live child, `Review`, and no led session: their ids.
fn pilot_with_child(user: &User) -> (String, String) {
    atlas(user);
    let lead = user
        .call(
            "agent.start",
            json!({"project": "atlas", "message": "begin the docs session"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the child exists", || {
        agents(user).iter().any(|a| a["parent"] == lead.as_str())
    });
    let child = agents(user)
        .into_iter()
        .find(|a| a["parent"] == lead.as_str())
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    (lead, child)
}

fn only_a_child_turns() -> Value {
    json!([
        {"when": DOCS, "do": [
            {"mcp": {"tool": "agent_launch",
                "arguments": {"title": "Review", "brief": "Review the pull request",
                    "kind": "child"}}}]},
        {"when": "Review the pull request", "do": [{"hang": true}]}
    ])
}

/// What the window knows of a launch of `lead` on the machine `server`: its key is its row's id
/// among the Agents.
fn launched(lead: &str, agent: &str, kind: &str) -> RemoteAgent {
    RemoteAgent {
        key: format!("server:{agent}"),
        machine: "server".into(),
        agent: agent.into(),
        caller: lead.into(),
        kind: kind.into(),
        title: format!("Work of {agent}"),
        state: "running".into(),
        mark: AgentState::Running,
        icon: "desktop".into(),
        colour: "grey".into(),
        offline: false,
        from: None,
        here: false,
    }
}

/// The launches the window knows now, with no more poll, as it shares them.
fn know(launches: Vec<RemoteAgent>, cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        cx.set_global(RemoteAgents(launches));
        cx.refresh_windows();
    });
}

/// The window on `user`, its pilot `lead` opened, the row of its child `child` drawn.
fn on_the_pilot<'a>(
    user: &User,
    lead: &str,
    child: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(lead))
    });
    open(&shell, lead, cx);
    let row = ElementId::Name(format!("rail-row-{child}").into());
    until(&shell, cx, "the child's row", |cx| present(cx, row.clone()));
    settle(cx);
    (shell, cx)
}

#[gpui_kit::test]
fn a_led_launch_that_ends_leaves_no_line_under_the_last_child(cx: &mut TestAppContext) {
    let user = user(only_a_child_turns());
    let (lead, child) = pilot_with_child(&user);
    let (_shell, cx) = on_the_pilot(&user, &lead, &child, cx);
    let row = ElementId::Name("rail-remote-s1-row".into());

    // A session the pilot leads on another machine comes under its child: the child's line goes
    // on to it.
    know(vec![launched(&lead, "s1", "led")], cx);
    settle(cx);
    assert!(present(cx, row.clone()), "the launch's row");
    assert!(
        present(cx, below_of(&child)),
        "the child's line goes on to the launch"
    );

    // It ends, its row folds away: the child is the last again, its line stops at its row.
    know(Vec::new(), cx);
    settle(cx);
    assert!(!present(cx, row), "the row is gone");
    assert!(
        !present(cx, below_of(&child)),
        "a line that leads to nothing"
    );
}

#[gpui_kit::test]
fn a_child_started_on_another_machine_is_indented_under_its_caller_with_its_branch_line(
    cx: &mut TestAppContext,
) {
    let user = user(only_a_child_turns());
    let (lead, child) = pilot_with_child(&user);
    let (_shell, cx) = on_the_pilot(&user, &lead, &child, cx);
    let (row, key) = (
        ElementId::Name("rail-remote-c1-row".into()),
        launched(&lead, "c1", "child").key,
    );

    know(vec![launched(&lead, "c1", "child")], cx);
    settle(cx);
    assert!(present(cx, row.clone()), "the child's row");
    let (pilot, kid, remote) = cx.update(|window, _| {
        (
            found(window, format!("rail-row-{lead}")).bounds(),
            found(window, format!("rail-row-{child}")).bounds(),
            found(window, row.clone()).bounds(),
        )
    });
    // As indented as the child of this machine, after it, and no root.
    assert!(remote.left() > pilot.left(), "{pilot:?} {remote:?}");
    assert_eq!(remote.left(), kid.left(), "{kid:?} {remote:?}");
    assert!(kid.bottom() <= remote.top(), "{kid:?} {remote:?}");
    // Its branch line turns into it, and its sibling's goes on to it.
    assert!(present(cx, turn_of(&key)), "no branch line");
    assert!(present(cx, below_of(&child)), "the sibling's line stops");
    assert!(!present(cx, below_of(&key)), "the last line goes on");
}

#[gpui_kit::test]
fn a_child_of_another_machine_that_ended_leaves_the_panel(cx: &mut TestAppContext) {
    let user = user(only_a_child_turns());
    let (lead, child) = pilot_with_child(&user);
    let (_shell, cx) = on_the_pilot(&user, &lead, &child, cx);

    // As the window learns it: the launches of `remote.launches`, through `Machines`.
    let launch = |agent: &str, state: &str, heard: Option<&str>| Launched {
        machine: "server".into(),
        caller: lead.clone(),
        kind: "child".into(),
        title: format!("Work of {agent}"),
        agent: agent.into(),
        state: state.into(),
        heard: heard.map(str::to_owned),
        heard_at: None,
        at: 1,
        making: None,
    };
    let machines = Machines {
        launches: vec![
            launch("c1", "ended", Some("child-report")),
            launch("c2", "started", None),
        ],
        ..Machines::default()
    };
    know(remote_agents(&machines), cx);
    settle(cx);

    assert!(present(cx, ElementId::Name("rail-remote-c2-row".into())));
    assert!(!present(cx, ElementId::Name("rail-remote-c1-row".into())));
    assert!(!present(cx, format!("rail-ended-{lead}")), "no `N ended`");
}

#[gpui_kit::test]
fn a_launched_session_of_another_machine_is_in_its_launcher_s_panel(cx: &mut TestAppContext) {
    let user = user(only_a_child_turns());
    let (lead, child) = pilot_with_child(&user);
    let (shell, cx) = on_the_pilot(&user, &lead, &child, cx);

    know(vec![launched(&lead, "s1", "led")], cx);
    settle(cx);
    let row = ElementId::Name("rail-remote-s1-row".into());
    assert!(
        present(cx, row.clone()),
        "its row among its launcher's Agents"
    );
    let (pilot, remote) = cx.update(|window, _| {
        (
            found(window, format!("rail-row-{lead}")).bounds(),
            found(window, row.clone()).bounds(),
        )
    });
    assert!(
        remote.left() > pilot.left(),
        "under its launcher: {pilot:?} {remote:?}"
    );
    // Its launcher's own session alone is in the sidebar.
    assert_eq!(listed(&shell, "atlas", cx), std::slice::from_ref(&lead));
}

#[gpui_kit::test]
fn an_agent_that_ended_leaves_the_panel(cx: &mut TestAppContext) {
    let user = user(json!([
        {"when": DOCS, "do": [
            {"mcp": {"tool": "agent_launch",
                "arguments": {"title": "Review", "brief": "Review the pull request",
                    "kind": "child"}}},
            {"mcp": {"tool": "agent_launch",
                "arguments": {"title": "Check", "brief": "Check the links", "kind": "child"}}}]},
        {"when": "Review the pull request", "do": [{"hang": true}]},
        {"when": "Check the links", "do": [{"hang": true}]}
    ]));
    atlas(&user);
    let lead = user
        .call("agent.start", json!({"project": "atlas", "message": DOCS}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("both children", || {
        agents(&user)
            .iter()
            .filter(|a| a["parent"] == lead.as_str())
            .count()
            == 2
    });
    let children: Vec<String> = agents(&user)
        .iter()
        .filter(|a| a["parent"] == lead.as_str())
        .map(|a| a["id"].as_str().unwrap().to_owned())
        .collect();
    let (shell, cx) = on_the_pilot(&user, &lead, &children[0], cx);
    let gone = ElementId::Name(format!("rail-agent-item-{}", children[0]).into());

    user.call("agent.stop", json!({"agent": children[0]}))
        .unwrap();
    until(&shell, cx, "its row folding away", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().is_some_and(|page| {
                page.read(cx)
                    .tree()
                    .iter()
                    .any(|a| a.id == children[0] && a.state == "ended")
            })
        })
    });
    let going = heights(cx, &gone);
    assert!(
        going.iter().any(|&h| h > 0.0) && going.last() == Some(&0.0),
        "the row folds away: {going:?}"
    );
    settle(cx);
    assert!(
        !present(cx, format!("rail-row-{}", children[0])),
        "it left the panel"
    );
    assert!(!present(cx, format!("rail-ended-{lead}")), "no `N ended`");
    assert!(present(cx, format!("rail-row-{}", children[1])));
}

#[gpui_kit::test]
fn the_agents_panel_scrolls_within_its_height(cx: &mut TestAppContext) {
    let user = user(pilot_with_child_turns());
    let (lead, child, _led) = pilot_with_child_and_docs(&user);
    let (shell, cx) = on_the_pilot(&user, &lead, &child, cx);
    // A short window: three rows are more than half its height.
    cx.simulate_resize(size(px(1280.), px(220.)));
    settle(cx);

    let list = cx.update(|window, _| {
        found(window, flottille_window::session::AGENTS_LIST.to_owned()).bounds()
    });
    assert!(
        f32::from(list.size.height) <= 110.5,
        "within half the window: {list:?}"
    );
    let rail = shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .session_page()
            .unwrap()
            .read(cx)
            .rail()
            .clone()
    });
    let overflow = rail.read_with(cx, |rail, _| rail.agents_overflow());
    assert!(overflow > 0.0, "it scrolls: {overflow}");
}

/// The turn of the kit's connector on the rail's row `row`.
fn turn_of(row: &str) -> ElementId {
    gpui_design_system::tie_turn_id(ElementId::Name(row.to_owned().into()))
}

/// The line that goes on below the turn on the rail's row `row`.
fn below_of(row: &str) -> ElementId {
    gpui_design_system::tie_below_id(ElementId::Name(row.to_owned().into()))
}

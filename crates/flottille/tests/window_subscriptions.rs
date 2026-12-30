//! The scenarios of a session's subscriptions in the window (#208), on GPUI's test platform in
//! front of a real daemon whose agents are the fake ACP agent and whose forge is the fake `gh`:
//! the rail lists what the agent waits for and Cancel ends it through the daemon, and the
//! delivery that wakes the agent says what woke it. No window opens on a screen, no forge is read.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::protocol::Event;
use flottille_core::store::Store;
use flottille_core::subscription::{NO_DEADLINE, Subscription};
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::session::{SessionPage, state_of};
use flottille_window::session_link::SessionUpdate;
use flottille_window::state::{AgentState, Mark, mark_id};
use flottille_window::subscriptions::SubscriptionRow;
use flottille_window::tree::{session_id, session_mark_id};
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn user() -> User {
    User::with_fake_agent()
        .with_fake_gh()
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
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
    lead_in(user, "api")
}

/// [`lead`], the project's one repository being `repository`: `.` is the project folder itself.
fn lead_in(user: &User, repository: &str) -> (String, Mcp) {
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
    // The daemon read the project's pull requests once.
    a_round(user);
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

fn check(name: &str, status: &str, conclusion: &str, job: u64) -> Value {
    json!({"__typename": "CheckRun", "name": name, "status": status, "conclusion": conclusion,
        "detailsUrl": format!("https://github.com/acme/api/actions/runs/900/job/{job}")})
}

/// The pull request #12 of `app/login`, its checks running.
fn pull() -> Value {
    json!({
        "number": 12, "title": "Add the login page", "state": "OPEN", "isDraft": false,
        "headRefOid": "aaaaaaa1", "baseRefName": "main",
        "url": "https://github.com/acme/api/pull/12",
        "statusCheckRollup": [
            check("build", "COMPLETED", "SUCCESS", 1),
            check("test", "IN_PROGRESS", "", 456)
        ],
        "comments": [], "reviews": []
    })
}

/// The same pull request, its checks ended, `test` failing.
fn ended() -> Value {
    let mut pull = pull();
    pull["statusCheckRollup"][1] = check("test", "COMPLETED", "FAILURE", 456);
    pull
}

/// The fake `gh` answers `pull`, changed now (a newer `updatedAt`), and the failed job's log.
fn script(user: &User, mut pull: Value) {
    static CHANGES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CHANGES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    pull["updatedAt"] = format!("2999-01-01T{:02}:{:02}:00Z", n / 60 % 24, n % 60).into();
    let log = "test\tRun cargo test\t2026-01-01T00:00:00.1234567Z test login::form ... FAILED\n";
    user.gh_script(json!({
        "pulls": {"acme/api": {"app/login": pull}},
        "logs": {"acme/api": {"456": log}}
    }));
}

fn subscribe(mcp: &Mcp, events: Value) -> String {
    let answer: Answer = mcp.call(
        "forge",
        json!({"action": "subscribe", "events": events, "minutes": 30}),
    );
    assert!(!answer.error, "{}", answer.text);
    answer.text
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

fn open_session<'a>(
    user: &User,
    lead: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(lead)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(lead), cx));
    until(&shell, cx, "the session's page shows", |cx| {
        session_page(&shell, cx).read_with(cx, |page, cx| {
            !page.conversation().read(cx).rows().is_empty() && !page.tree().is_empty()
        })
    });
    (shell, cx)
}

fn session_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .expect("a session's page is open")
}

fn rows(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<SubscriptionRow> {
    page.read_with(cx, |page, cx| {
        page.subscriptions(cx).read(cx).rows().to_vec()
    })
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn mark_of(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) -> Option<AgentState> {
    shell.read_with(cx, |shell, cx| {
        shell.session(id).and_then(|row| row.read(cx).mark())
    })
}

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

/// Whether the session's row in the sidebar draws that shape of mark.
fn drawn(cx: &mut VisualTestContext, id: &str, shape: Mark) -> bool {
    cx.update(|window, _| {
        window
            .within(session_mark_id(id))
            .try_find(mark_id(shape))
            .is_some()
    })
}

fn blocks(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<Block> {
    page.read_with(cx, |page, cx| {
        page.conversation().read(cx).blocks().to_vec()
    })
}

/// A round of the project's items, as the daemon makes every few minutes: what a subscription
/// hears.
fn a_round(user: &User) {
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
}

#[gpui_kit::test]
fn a_subscription_shows_in_the_rail_with_its_pull_request_its_events_and_when_it_expires(
    cx: &mut TestAppContext,
) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead(&user);
    subscribe(&mcp, json!(["checks", "review", "approved"]));
    let (shell, cx) = open_session(&user, &lead, cx);
    let page = session_page(&shell, cx);

    until(&shell, cx, "the rail lists the subscription", |cx| {
        !rows(&page, cx).is_empty()
    });
    settle(cx);
    unfold_subscriptions(cx);

    let listed = rows(&page, cx);
    assert_eq!(listed.len(), 1, "{listed:?}");
    let id = &listed[0].id;
    assert_eq!(
        label(cx, &format!("subscription-pull-{id}")).unwrap(),
        "#12 of api"
    );
    // Its events and its times are in the title's tooltip (#1640).
    let tip = tooltip(cx, &format!("subscription-pull-{id}")).unwrap();
    assert!(
        tip.starts_with("checks, review, approved · ")
            && tip.contains("since")
            && tip.contains("expires in 30 min"),
        "{tip}"
    );
    assert!(
        present(cx, &format!("subscription-cancel-{id}")),
        "a subscription has its Cancel"
    );
    assert_eq!(
        label(cx, &format!("subscription-cancel-{id}")).unwrap(),
        "Cancel"
    );
}

#[gpui_kit::test]
fn a_session_with_no_subscription_has_no_section(cx: &mut TestAppContext) {
    let user = user();
    script(&user, pull());
    let (lead, _mcp) = lead(&user);
    let (shell, cx) = open_session(&user, &lead, cx);
    settle(cx);
    let _ = shell;

    assert!(!present(cx, HEADING));
}

#[gpui_kit::test]
fn cancel_ends_the_subscription_through_the_daemon_and_the_row_folds_away(cx: &mut TestAppContext) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead(&user);
    subscribe(&mcp, json!(["checks"]));
    let (shell, cx) = open_session(&user, &lead, cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the rail lists the subscription", |cx| {
        !rows(&page, cx).is_empty()
    });
    settle(cx);
    unfold_subscriptions(cx);
    let id = rows(&page, cx)[0].id.clone();

    cx.update(|window, cx| window.click(format!("subscription-cancel-{id}"), cx));
    until(&shell, cx, "the subscription is gone", |cx| {
        rows(&page, cx).is_empty()
    });
    settle(cx);

    // The daemon ended it: its list is empty, and what the agent reads says so.
    let listed = user
        .call("subscription.list", json!({"tree": lead}))
        .unwrap();
    assert_eq!(listed["subscriptions"], json!([]), "{listed}");
    let shown = mcp.call("forge", json!({"action": "show"}));
    assert!(!shown.text.contains("Your subscriptions"), "{}", shown.text);
    assert!(!present(cx, &format!("subscription-pull-{id}")));
    assert!(!present(cx, HEADING));
    // Nothing is delivered of what the agent no longer waits for.
    script(&user, ended());
    a_round(&user);
    std::thread::sleep(Duration::from_millis(500));
    let prompts = user.received_requests("session/prompt");
    assert!(
        prompts
            .iter()
            .all(|p| !p.to_string().contains("[flottille:subscription]")),
        "{prompts:?}"
    );
}

#[gpui_kit::test]
fn a_subscription_that_delivers_stays_in_the_rail_until_its_pull_request_is_merged(
    cx: &mut TestAppContext,
) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead(&user);
    // No deadline: it lasts until the pull request is merged or closed.
    let answer: Answer = mcp.call(
        "forge",
        json!({"action": "subscribe", "events": ["checks"]}),
    );
    assert!(!answer.error, "{}", answer.text);
    let (shell, cx) = open_session(&user, &lead, cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the rail lists the subscription", |cx| {
        !rows(&page, cx).is_empty()
    });
    let times = rows(&page, cx)[0].times(0);
    assert!(
        times.starts_with("since") && times.ends_with(" · until merged or closed"),
        "{times}"
    );

    script(&user, ended());
    a_round(&user);
    until(&shell, cx, "the delivery is in the conversation", |cx| {
        blocks(&page, cx)
            .iter()
            .any(|b| matches!(b, Block::Notice { kind, .. } if kind == "woken by"))
    });
    settle(cx);

    let woken: Vec<String> = blocks(&page, cx)
        .into_iter()
        .filter_map(|b| match b {
            Block::Notice { kind, text } if kind == "woken by" => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(woken.len(), 1, "{woken:?}");
    // Its first line says what woke the agent, the forge's text follows it.
    assert_eq!(
        woken[0].lines().next(),
        Some("checks of #12 ended, 1 failed")
    );
    assert!(
        woken[0].contains("test login::form ... FAILED"),
        "{woken:?}"
    );
    assert_eq!(rows(&page, cx).len(), 1, "it goes on");

    let mut merged = ended();
    merged["state"] = "MERGED".into();
    script(&user, merged);
    a_round(&user);
    until(&shell, cx, "the subscription left the rail", |cx| {
        rows(&page, cx).is_empty()
    });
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

/// The row of the conversation that shows the delivery, as the page numbers it.
fn woken_row(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Option<usize> {
    blocks(page, cx)
        .iter()
        .position(|b| matches!(b, Block::Notice { kind, .. } if kind == "woken by"))
}

#[gpui_kit::test]
fn the_delivery_is_a_folded_step_that_says_what_woke_the_agent_and_a_click_unfolds_the_forge_text(
    cx: &mut TestAppContext,
) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead(&user);
    subscribe(&mcp, json!(["checks"]));
    let (shell, cx) = open_session(&user, &lead, cx);
    let page = session_page(&shell, cx);
    script(&user, ended());
    a_round(&user);
    until(&shell, cx, "the step is in the conversation", |cx| {
        woken_row(&page, cx).is_some()
    });
    settle(cx);
    let at = woken_row(&page, cx).unwrap();
    unfold(&page, at, cx);

    assert_eq!(
        label(cx, &format!("row-{at}-notice-summary")).unwrap(),
        "checks of #12 ended, 1 failed"
    );
    assert!(
        !present(cx, &format!("row-{at}-notice-text")),
        "the forge's text is folded"
    );
    assert!(
        !blocks(&page, cx).iter().any(|b| matches!(
            b,
            Block::Notice { kind, .. } if kind == "subscription"
        )),
        "never the raw delivery"
    );

    cx.update(|window, cx| window.click(format!("row-{at}-notice-toggle"), cx));
    settle(cx);
    let text = label(cx, &format!("row-{at}-notice-text")).expect("a click unfolds it");
    assert!(text.contains("test login::form ... FAILED"), "{text}");

    cx.update(|window, cx| window.click(format!("row-{at}-notice-toggle"), cx));
    settle(cx);
    assert!(
        !present(cx, &format!("row-{at}-notice-text")),
        "and folds again"
    );
}

#[gpui_kit::test]
fn the_error_of_a_cancel_unfolds_and_folds_away_it_does_not_jump(cx: &mut TestAppContext) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead(&user);
    subscribe(&mcp, json!(["checks"]));
    let (shell, cx) = open_session(&user, &lead, cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the rail lists the subscription", |cx| {
        !rows(&page, cx).is_empty()
    });
    settle(cx);
    let list = page.read_with(cx, |page, cx| page.subscriptions(cx));

    list.update(cx, |list, cx| {
        list.failed(Some("the daemon said no".into()), cx)
    });
    settle(cx);
    assert_eq!(
        label(cx, "rail-subscriptions-error").as_deref(),
        Some("the daemon said no")
    );

    list.update(cx, |list, cx| list.failed(None, cx));
    one_frame(cx);
    assert!(
        present(cx, "rail-subscriptions-error"),
        "the line is still drawn while it folds away"
    );
    settle(cx);
    assert!(
        !present(cx, "rail-subscriptions-error"),
        "and gone once folded"
    );
}

/// One frame of the clock and of drawing.
fn one_frame(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_failure_and_an_ending_say_their_whole_reason_and_are_never_folded(cx: &mut TestAppContext) {
    let user = user();
    script(&user, pull());
    let (lead, _mcp) = lead(&user);
    let (shell, cx) = open_session(&user, &lead, cx);
    let page = session_page(&shell, cx);
    let token = page.read_with(cx, |page, _| page.token()).unwrap();
    let reason = "the agent's process died three times:\nfirst: exit 3\nlast: exit 3, no output";
    page.update(cx, |page, cx| {
        let event = Event {
            seq: 1 << 40,
            at: 1 << 40,
            name: "agent.failed".into(),
            data: json!({"agent": lead, "reason": reason}),
        };
        page.apply(token, SessionUpdate::Live(event), cx);
    });
    settle(cx);
    let at = blocks(&page, cx)
        .iter()
        .position(|b| matches!(b, Block::Notice { kind, .. } if kind == "failed"))
        .expect("the failure is in the conversation");

    assert!(
        !present(cx, &format!("row-{at}-notice-toggle")),
        "a failure has nothing folded behind a chevron"
    );
    assert_eq!(label(cx, &format!("row-{at}-notice")).unwrap(), reason);
}

#[gpui_kit::test]
fn a_session_that_waits_on_a_subscription_is_waiting_not_idle_in_the_sidebar_and_the_rail(
    cx: &mut TestAppContext,
) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead(&user);
    subscribe(&mcp, json!(["checks", "review"]));
    let (shell, cx) = open_session(&user, &lead, cx);
    let page = session_page(&shell, cx);

    until(&shell, cx, "the sidebar says it waits", |cx| {
        mark_of(&shell, &lead, cx) == Some(AgentState::Waiting)
    });
    // The rail's row of the agent: the state, and what it waits for, shortest.
    until(&shell, cx, "the rail's row says it waits", |cx| {
        page.read_with(cx, |page, _| {
            page.tree()
                .first()
                .is_some_and(|agent| state_of(agent) == AgentState::Waiting)
        })
    });
    let doing = page.read_with(cx, |page, _| page.tree()[0].doing.clone());
    assert_eq!(doing, "waiting for #12: checks, review");
    assert_eq!(
        label(cx, &format!("rail-waiting-{lead}")).as_deref(),
        Some("waiting for #12: checks, review")
    );

    // Ended by the user: it is at rest again.
    let id = rows(&page, cx)
        .first()
        .map(|row| row.id.clone())
        .unwrap_or_else(|| {
            user.call("subscription.list", json!({"tree": lead}))
                .unwrap()["subscriptions"][0]["id"]
                .as_str()
                .unwrap()
                .to_owned()
        });
    user.call("subscription.cancel", json!({"subscription": id}))
        .unwrap();
    until(&shell, cx, "the sidebar is at rest again", |cx| {
        mark_of(&shell, &lead, cx).is_none()
    });
    until(&shell, cx, "the rail's row is idle again", |cx| {
        page.read_with(cx, |page, _| {
            page.tree()
                .first()
                .is_some_and(|agent| state_of(agent) == AgentState::Idle)
        })
    });
}

#[gpui_kit::test]
fn a_waiting_session_has_its_own_mark_not_the_ring_of_rest(cx: &mut TestAppContext) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead(&user);
    subscribe(&mcp, json!(["checks", "review"]));
    let (shell, cx) = open_session(&user, &lead, cx);
    until(&shell, cx, "the sidebar says it waits", |cx| {
        mark_of(&shell, &lead, cx) == Some(AgentState::Waiting)
    });
    settle(cx);

    // A clock on its row, not the ring that idle, denied and stopped keep.
    assert!(drawn(cx, &lead, Mark::Clock), "a clock is drawn");
    assert!(!drawn(cx, &lead, Mark::Hollow), "no ring beside it");

    // At rest again, the clock is gone: the row shows the time since it was active.
    let id = rows(&session_page(&shell, cx), cx)[0].id.clone();
    user.call("subscription.cancel", json!({"subscription": id}))
        .unwrap();
    until(&shell, cx, "the sidebar is at rest again", |cx| {
        mark_of(&shell, &lead, cx).is_none()
    });
    settle(cx);
    assert!(!drawn(cx, &lead, Mark::Clock), "the clock folded away");
}

#[gpui_kit::test]
fn a_waiting_session_says_what_it_waits_for_on_its_row(cx: &mut TestAppContext) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead(&user);
    subscribe(&mcp, json!(["checks", "review"]));
    let (shell, cx) = open_session(&user, &lead, cx);

    until(&shell, cx, "the row says what it waits for", |cx| {
        label(cx, &format!("session-waits-{lead}")).is_some()
    });
    assert_eq!(
        label(cx, &format!("session-waits-{lead}")).as_deref(),
        Some("waits for checks, review of #12")
    );
    // The mark's tooltip keeps its words.
    assert_eq!(
        shell.read_with(cx, |s, _| s
            .snapshot()
            .session(&lead)
            .unwrap()
            .mark_said
            .clone()),
        "Waiting: checks, review of #12"
    );
}

/// A date days away is one its agent keeps (#2752): what it waits for is the pull request.
#[gpui_kit::test]
fn the_rail_says_what_a_session_waits_for_not_a_wake_days_away(cx: &mut TestAppContext) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead(&user);
    subscribe(&mcp, json!(["checks", "review"]));
    let kept = mcp.call("wake", json!({"minutes": 9 * 1440, "why": "the demo"}));
    assert!(!kept.error, "{}", kept.text);
    let (shell, cx) = open_session(&user, &lead, cx);

    let line = format!("rail-waiting-{lead}");
    until(&shell, cx, "the rail says it waits", |cx| {
        label(cx, &line).is_some() && present(cx, flottille_window::coming::HEADING)
    });
    settle(cx);
    let said = label(cx, &line).unwrap();
    assert!(said.contains("#12") && !said.contains("wake"), "{said}");
}

#[gpui_kit::test]
fn the_waiting_line_folds_away_once_it_stops_waiting(cx: &mut TestAppContext) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead(&user);
    subscribe(&mcp, json!(["checks", "review"]));
    let (shell, cx) = open_session(&user, &lead, cx);
    until(&shell, cx, "the row says what it waits for", |cx| {
        present(cx, &format!("session-waits-{lead}"))
    });
    settle(cx);

    let id = rows(&session_page(&shell, cx), cx)[0].id.clone();
    user.call("subscription.cancel", json!({"subscription": id}))
        .unwrap();
    until(&shell, cx, "the model no longer waits", |cx| {
        mark_of(&shell, &lead, cx).is_none()
    });
    // It does not vanish: it stays for the frames of its fold, then is gone.
    let mut folding = 0;
    for _ in 0..60 {
        step(&shell, Duration::from_millis(16), cx);
        if present(cx, &format!("session-waits-{lead}")) {
            folding += 1;
        } else {
            break;
        }
    }
    assert!(folding >= 2, "it folded over {folding} frames");
    assert!(
        !present(cx, &format!("session-waits-{lead}")),
        "then it is gone"
    );
}

/// The size of what is drawn at `id` in the last frame.
fn size_of(cx: &mut VisualTestContext, id: &str) -> Option<gpui_kit::Size<gpui_kit::Pixels>> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .map(|found| found.bounds().size)
    })
}

#[gpui_kit::test]
fn the_waiting_line_unfolds_when_a_wait_begins_and_the_row_keeps_its_height(
    cx: &mut TestAppContext,
) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        present(cx, &format!("session-{lead}"))
    });
    settle(cx);
    assert!(
        !present(cx, &format!("session-waits-{lead}")),
        "it waits for nothing"
    );
    let height = size_of(cx, &format!("session-{lead}")).unwrap().height;

    subscribe(&mcp, json!(["checks"]));
    until(&shell, cx, "the line begins to unfold", |cx| {
        present(cx, &format!("session-waits-{lead}"))
    });
    let mut widths = Vec::new();
    for _ in 0..30 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        widths.push(size_of(cx, &format!("session-waits-{lead}")).unwrap().width);
        assert_eq!(
            size_of(cx, &format!("session-{lead}")).unwrap().height,
            height,
            "the row is as high as before, all along"
        );
    }
    let last = *widths.last().unwrap();
    assert!(last > px(0.), "it ends drawn: {widths:?}");
    assert!(
        widths.iter().any(|&w| w > px(0.) && w < last),
        "partway it is between nothing and its width: {widths:?}"
    );
    assert!(
        widths.windows(2).all(|pair| pair[0] <= pair[1]),
        "it only unfolds: {widths:?}"
    );
}

/// How many frames in a row, 16 ms apart, the window asks for until it is at rest.
fn frames_until_rest(cx: &mut VisualTestContext) -> usize {
    let mut frames = 0;
    for _ in 0..60 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        if cx.update(|window, cx| window.simulate_next_frame(cx)) == 0 {
            break;
        }
        frames += 1;
    }
    frames
}

#[gpui_kit::test]
fn the_waiting_words_fade_into_the_next_when_what_it_waits_for_changes(cx: &mut TestAppContext) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead(&user);
    subscribe(&mcp, json!(["checks"]));
    let (shell, cx) = window(&user, cx);
    let says = |cx: &mut VisualTestContext| label(cx, &format!("session-waits-{lead}"));
    until(&shell, cx, "the row says what it waits for", |cx| {
        says(cx).is_some()
    });
    let first = says(cx).unwrap();
    // The first answers that follow, such as the pull request's, move things of their own.
    frames_until_rest(cx);
    until(&shell, cx, "the next answer", |cx| says(cx).is_some());
    frames_until_rest(cx);
    assert_eq!(frames_until_rest(cx), 0, "the words rest");

    // Asking for another event replaces what it listens to: the words change under the row.
    subscribe(&mcp, json!(["review"]));
    until(&shell, cx, "the words change", |cx| {
        says(cx).is_some_and(|now| now != first)
    });
    // They do not swap at once: they fade back in over a few frames, then rest.
    let frames = frames_until_rest(cx);
    assert!(frames >= 4, "the words fade over HOVER, {frames} frames");
}

#[gpui_kit::test]
fn a_repository_that_is_the_project_folder_is_named_by_the_project_in_the_rail(
    cx: &mut TestAppContext,
) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead_in(&user, ".");
    subscribe(&mcp, json!(["checks"]));
    let (shell, cx) = open_session(&user, &lead, cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the rail lists the subscription", |cx| {
        !rows(&page, cx).is_empty()
    });
    settle(cx);
    unfold_subscriptions(cx);

    let id = rows(&page, cx)[0].id.clone();
    assert_eq!(
        label(cx, &format!("subscription-pull-{id}")).unwrap(),
        "#12 of app"
    );
}

/// One step of the window as the platform would run it; how many animation frames were asked.
fn step(shell: &Entity<Shell>, by: Duration, cx: &mut VisualTestContext) -> usize {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(by);
    cx.run_until_parked();
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    asked
}

/// What the window drew and asked for over ten seconds of its clock: the frames drawn, the
/// animation frames asked.
fn frames_at_rest(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (u64, usize) {
    cx.update(|window, _| window.reset_layout_stats());
    let mut asked = 0;
    let mut gone = Duration::ZERO;
    while gone < Duration::from_secs(10) {
        asked += step(shell, Duration::from_millis(16), cx);
        gone += Duration::from_millis(16);
    }
    let drawn = cx.update(|window, _| window.layout_stats().frames);
    (drawn, asked)
}

/// Lets every motion and every late answer of the daemon end, in real time too.
fn rest(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(2) {
        step(shell, Duration::from_millis(16), cx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui_kit::test]
fn a_paused_following_says_so_in_the_rail_and_resume_resumes_it(cx: &mut TestAppContext) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead(&user);
    // Nothing is judged: the launch starts the session at once.
    user.call("agent.mode", json!({"agent": lead, "mode": "full"}))
        .unwrap();
    let opened = user.received_requests("session/new").len();
    let launched = mcp.call(
        "agent_launch",
        json!({"title": "Docs", "brief": "Write the docs.", "kind": "led"}),
    );
    assert!(!launched.error, "{}", launched.text);
    let (url, authorization) = server_of(&user, opened);
    let second = Mcp::initialize(&url, &authorization);
    let session = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["title"] == "Docs")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = open_session(&user, &lead, cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the rail lists the following", |cx| {
        rows(&page, cx).iter().any(|row| row.following)
    });
    settle(cx);
    unfold_subscriptions(cx);
    let id = rows(&page, cx)[0].id.clone();
    assert_eq!(
        label(cx, &format!("subscription-pull-{id}")).unwrap(),
        "Following Docs"
    );
    let times = rows(&page, cx)[0].times(0);
    assert!(
        times.starts_with("since") && !times.contains("expires"),
        "{times}"
    );
    assert!(!present(cx, &format!("subscription-paused-{id}")));

    for (from, to) in [(&mcp, &session), (&second, &lead)]
        .into_iter()
        .cycle()
        .take(50)
    {
        let sent = from.call("session_send", json!({"session": to, "text": "again"}));
        assert!(!sent.error, "{}", sent.text);
    }

    until(&shell, cx, "the rail says the following paused", |cx| {
        rows(&page, cx).iter().any(|row| row.paused)
            && present(cx, &format!("subscription-paused-{id}"))
    });
    settle(cx);
    assert_eq!(
        label(cx, &format!("subscription-paused-{id}")).unwrap(),
        flottille_window::subscriptions::PAUSED
    );
    assert_eq!(
        label(cx, &format!("subscription-resume-{id}")).unwrap(),
        "Resume"
    );

    cx.update(|window, cx| window.click(format!("subscription-resume-{id}"), cx));

    until(&shell, cx, "the following resumed", |cx| {
        !rows(&page, cx).iter().any(|row| row.paused)
    });
    rest(&shell, cx);
    assert!(
        !present(cx, &format!("subscription-paused-{id}")),
        "the pause folded away"
    );
    let listed = user
        .call("subscription.list", json!({"tree": lead}))
        .unwrap();
    assert_eq!(listed["subscriptions"][0]["paused"], false, "{listed}");
    eventually("the agents at rest", || {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["state"] != "working" && a["state"] != "starting")
    });
    rest(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn a_following_says_what_its_session_waits_for_you_and_folds_it_away_once_answered(
    cx: &mut TestAppContext,
) {
    let user = user();
    script(&user, pull());
    // Connections on: a root may then propose entries, and so has the tool `vault`.
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    user.fake_script(json!({"turns": [
        // Once: the session's turn on the user's answer asks nothing again.
        {"when": "Sign in to staging.", "times": 1, "do": [
            {"mcp": {"tool": "vault", "arguments": {"action": "ask", "name": "staging-login",
                "why": "to sign in to staging"}}},
            {"say": "Waiting for the vault entry."}]}
    ]}));
    let (lead, mcp) = lead(&user);
    user.call("agent.mode", json!({"agent": lead, "mode": "full"}))
        .unwrap();
    let (shell, cx) = open_session(&user, &lead, cx);
    let page = session_page(&shell, cx);
    let launched = mcp.call(
        "agent_launch",
        json!({"title": "Staging", "brief": "Sign in to staging.", "kind": "led"}),
    );
    assert!(!launched.error, "{}", launched.text);
    until(&shell, cx, "the rail lists the following", |cx| {
        rows(&page, cx).iter().any(|row| row.following)
    });
    settle(cx);
    unfold_subscriptions(cx);

    until(
        &shell,
        cx,
        "the rail says what the session waits for",
        |cx| {
            rows(&page, cx)
                .iter()
                .any(|row| row.following && present(cx, &format!("subscription-waits-{}", row.id)))
        },
    );
    settle(cx);
    let id = rows(&page, cx)[0].id.clone();
    let number = user.call("vault.asks", json!({})).unwrap()["asks"][0]["ask"]
        .as_u64()
        .unwrap();
    assert_eq!(
        label(cx, &format!("subscription-waits-{id}")).unwrap(),
        format!(
            "Waits for you: request #{number}, a vault entry asked: staging-login: to sign in to staging"
        )
    );

    user.call("vault.ask_dismiss", json!({"ask": number}))
        .unwrap();
    eventually("the daemon says nothing waits", || {
        let listed = user
            .call("subscription.list", json!({"tree": lead}))
            .unwrap();
        listed["subscriptions"][0]["waits"] == json!([])
    });

    until(&shell, cx, "the wait is over", |cx| {
        rows(&page, cx).iter().all(|row| row.waits.is_empty())
    });
    rest(&shell, cx);
    assert!(
        !present(cx, &format!("subscription-waits-{id}")),
        "the line folded away"
    );
    eventually("the agents at rest", || {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["state"] != "working" && a["state"] != "starting")
    });
    rest(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

/// A session of `kind` titled `title` that the agent of `mcp` starts: its id and MCP session.
fn launch(user: &User, mcp: &Mcp, title: &str, brief: &str, kind: &str) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": kind, "title": title, "brief": brief}),
    );
    assert!(!answer.error, "{}", answer.text);
    let (url, authorization) = server_of(user, opened);
    let id = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["title"] == title)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    (id, Mcp::initialize(&url, &authorization))
}

/// A lead whose session "Login", in Ask, is followed and listed in the rail with nothing that
/// waits for the user. Then the session's child "Reader" asks to read `.env`, a call its parent
/// held and forwards to the user: the shell, the page, the following's id, the child's id and the
/// request's number.
fn a_child_asks_below_a_followed_session<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    &'a mut VisualTestContext,
    Entity<SessionPage>,
    String,
    String,
    u64,
) {
    script(user, pull());
    user.fake_script(json!({"turns": [
        {"when": "Read the env.", "do": [{"say": "Waiting for my parent."}]},
        {"when": "Fix the login.", "do": [{"say": "Ready."}]}
    ]}));
    let (lead, mcp) = lead(user);
    // Nothing is judged for the lead: its launch starts the session at once.
    user.call("agent.mode", json!({"agent": lead, "mode": "full"}))
        .unwrap();
    let (shell, cx) = open_session(user, &lead, cx);
    let page = session_page(&shell, cx);
    let (session, second) = launch(user, &mcp, "Login", "Fix the login.", "led");
    user.call("agent.mode", json!({"agent": session, "mode": "ask"}))
        .unwrap();
    until(&shell, cx, "the rail lists the following", |cx| {
        rows(&page, cx).iter().any(|row| row.following)
    });
    // The session's own answers have come and gone: only the child's request is still to come.
    rest(&shell, cx);
    unfold_subscriptions(cx);
    let id = rows(&page, cx)[0].id.clone();
    assert!(rows(&page, cx)[0].waits.is_empty());
    assert!(!present(cx, &format!("subscription-waits-{id}")));

    let (child, worker) = launch(user, &second, "Reader", "Read the env.", "child");
    // Its call is held by its parent, which passes it up: it is the user's now.
    let held = worker.call("fs_read", json!({"path": ".env"}));
    assert!(!held.error, "{}", held.text);
    let number: u64 = held
        .text
        .split_once("request #")
        .unwrap_or_else(|| panic!("not held: {}", held.text))
        .1
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap();
    let forwarded = second.call(
        "approval_answer",
        json!({"request_id": number, "decision": "forward", "why": "the user decides"}),
    );
    assert!(!forwarded.error, "{}", forwarded.text);
    (shell, cx, page, id, child, number)
}

#[gpui_kit::test]
fn the_rail_shows_a_child_s_request_as_it_reaches_the_user(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx, page, id, _child, number) = a_child_asks_below_a_followed_session(&user, cx);

    // Nothing else moves the following: only the child's request does.
    until(&shell, cx, "the rail says what the child waits for", |cx| {
        present(cx, &format!("subscription-waits-{id}"))
    });
    // It unfolds, it does not appear: the section grows over frames, partway between its
    // height without the line and with it.
    let mut heights = Vec::new();
    for _ in 0..30 {
        step(&shell, Duration::from_millis(16), cx);
        heights.push(size_of(cx, "rail-subscriptions").unwrap().height);
    }
    let last = *heights.last().unwrap();
    assert!(
        heights.iter().any(|&h| h < last),
        "partway it is not at its height yet: {heights:?}"
    );
    assert!(
        heights.windows(2).all(|pair| pair[0] <= pair[1]),
        "it only unfolds: {heights:?}"
    );
    let said = label(cx, &format!("subscription-waits-{id}")).unwrap();
    assert!(
        said.starts_with(&format!("Waits for you: request #{number}, ")) && said.contains("Reader"),
        "{said}"
    );
    assert_eq!(rows(&page, cx)[0].waits.len(), 1);
    rest(&shell, cx);
    // The marks of a new wait for the user pulse for `PULSE_SPAN` of the window's clock, by
    // design, and `rest` waits in real time: the window's clock is moved past the pulse, and the
    // last frame of each still dot is drawn.
    step(&shell, flottille_window::state::PULSE_SPAN, cx);
    settle(cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_rail_drops_a_child_s_request_once_answered(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx, page, id, _child, number) = a_child_asks_below_a_followed_session(&user, cx);
    until(&shell, cx, "the rail says what the child waits for", |cx| {
        present(cx, &format!("subscription-waits-{id}"))
    });
    rest(&shell, cx);

    user.call("approval.deny", json!({"number": number}))
        .unwrap();

    until(&shell, cx, "the wait is over", |cx| {
        rows(&page, cx).iter().all(|row| row.waits.is_empty())
    });
    // It does not vanish: it stays for the frames of its fold, then is gone.
    let mut folding = 0;
    for _ in 0..60 {
        step(&shell, Duration::from_millis(16), cx);
        if present(cx, &format!("subscription-waits-{id}")) {
            folding += 1;
        } else {
            break;
        }
    }
    assert!(folding > 1, "the line folds over frames, not at once");
    rest(&shell, cx);
    assert!(
        !present(cx, &format!("subscription-waits-{id}")),
        "the line folded away"
    );
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

/// The section's heading, which folds its list (#1640).
const HEADING: &str = "rail-subscriptions-heading";
/// The list under it, which scrolls past its maximum height.
const LIST: &str = "rail-subscriptions-list";
/// A subscription's line.
const ROW: gpui_kit::Pixels = px(flottille_window::session::RAIL_LINE);
/// The most the list is tall.
const LIST_MAX: gpui_kit::Pixels = px(flottille_window::session::RAIL_LIST_MAX);

/// [`lead`], its agent waiting on `count` pull requests, written as a restart would find them.
fn lead_waiting(user: &User, count: u64) -> (String, Mcp) {
    let (lead, mcp) = lead(user);
    let mut store = Store::open(&user.path("state/flottille/flottille.db")).unwrap();
    for n in 0..count {
        let subscription = Subscription {
            id: format!("sub-{n}"),
            agent: lead.clone(),
            source: "forge".into(),
            target: json!({"project": "app", "workspace": "login", "repository": "api",
                "number": 100 + n}),
            events: vec!["checks".into()],
            from: "anyone".into(),
            seen: json!({}),
            created_at: n,
            expires_at: NO_DEADLINE,
        };
        store.subscribe(&subscription).unwrap();
    }
    (lead, mcp)
}

/// What the tooltip of `id` says, once the pointer rested on it.
fn tooltip(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    cx.update(|window, cx| window.hover(id.to_owned(), cx));
    for _ in 0..90 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    label(cx, &format!("{id}-tooltip"))
}

/// The session open, its `count` subscriptions listed and the window at rest.
fn listed<'a>(
    user: &User,
    lead: &str,
    count: usize,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = open_session(user, lead, cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the rail lists the subscriptions", |cx| {
        rows(&page, cx).len() == count
    });
    settle(cx);
    (shell, cx)
}

/// A click on the section's heading, and the fold played out.
fn unfold_subscriptions(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click(HEADING, cx));
    settle(cx);
}

fn bounds_of(cx: &mut VisualTestContext, id: &str) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    cx.update(|window, _| window.find(id.to_owned()).bounds())
}

fn expanded(cx: &mut VisualTestContext, id: &str) -> Option<bool> {
    cx.update(|window, _| window.find(id.to_owned()).expanded())
}

#[gpui_kit::test]
fn the_subscriptions_section_is_folded_at_first_and_shows_its_count(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _mcp) = lead_waiting(&user, 8);
    let (shell, cx) = listed(&user, &lead, 8, cx);

    assert_eq!(expanded(cx, HEADING), Some(false), "folded at first");
    assert_eq!(
        label(cx, &format!("{HEADING}-title")).as_deref(),
        Some("Subscriptions")
    );
    assert_eq!(label(cx, &format!("{HEADING}-count")).as_deref(), Some("8"));
    assert!(!present(cx, LIST), "no row is drawn while it is folded");
    assert_eq!(
        bounds_of(cx, HEADING).size.height,
        px(32.),
        "as tall as the rail's other headings"
    );

    unfold_subscriptions(cx);
    assert_eq!(expanded(cx, HEADING), Some(true));
    assert!(present(cx, LIST), "a click unfolds it");

    // A Cancel takes it off the count at once, while its row folds away.
    let page = session_page(&shell, cx);
    let gone = rows(&page, cx)[0].id.clone();
    cx.update(|window, cx| window.click(format!("subscription-cancel-{gone}"), cx));
    until(&shell, cx, "the daemon ended it", |cx| {
        rows(&page, cx).len() == 7
    });
    assert_eq!(label(cx, &format!("{HEADING}-count")).as_deref(), Some("7"));
    assert!(
        present(cx, &format!("subscription-item-{gone}")),
        "its row is still folding away"
    );
    settle(cx);

    // Kept as chosen while the session's page stays.
    unfold_subscriptions(cx);
    assert_eq!(
        expanded(cx, HEADING),
        Some(false),
        "a second click folds it"
    );
    assert!(!present(cx, LIST));
}

#[gpui_kit::test]
fn a_subscription_is_one_line_with_its_details_in_its_tooltip(cx: &mut TestAppContext) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead(&user);
    subscribe(&mcp, json!(["checks", "review", "approved"]));
    let (shell, cx) = listed(&user, &lead, 1, cx);
    unfold_subscriptions(cx);
    let id = rows(&session_page(&shell, cx), cx)[0].id.clone();

    // Its icon, its title and its Cancel, on one line of a row's height.
    assert_eq!(
        label(cx, &format!("subscription-pull-{id}")).as_deref(),
        Some("#12 of api")
    );
    assert!(present(cx, &format!("subscription-cancel-{id}")));
    assert_eq!(
        bounds_of(cx, &format!("subscription-row-{id}")).size.height,
        ROW,
        "one line"
    );
    assert!(!present(cx, &format!("subscription-events-{id}")));
    assert!(!present(cx, &format!("subscription-times-{id}")));

    // The events, since when and until when are said under the pointer.
    let tip = tooltip(cx, &format!("subscription-pull-{id}")).expect("a tooltip");
    assert!(
        tip.contains("checks, review, approved")
            && tip.contains("since")
            && tip.contains("expires in 30 min"),
        "{tip}"
    );
}

#[gpui_kit::test]
fn eight_subscriptions_scroll_inside_a_list_of_bounded_height(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _mcp) = lead_waiting(&user, 8);
    let (_shell, cx) = listed(&user, &lead, 8, cx);
    unfold_subscriptions(cx);

    assert_eq!(
        bounds_of(cx, LIST).size.height,
        LIST_MAX,
        "the list stops at its maximum"
    );
    assert!(LIST_MAX < ROW * 8., "which is less than eight rows");
    assert!(
        present(cx, &format!("{LIST}-scrollbar")),
        "a bar says it scrolls"
    );
    // The heading stays in place above the list.
    assert!(bounds_of(cx, HEADING).bottom() <= bounds_of(cx, LIST).top());
}

#[gpui_kit::test]
fn the_section_under_subscriptions_stays_in_sight(cx: &mut TestAppContext) {
    let user = user();
    // Twenty of them, drawn whole, would run far past the bottom of the window.
    let (lead, _mcp) = lead_waiting(&user, 20);
    // And under them, the session holds an exception: the rail's Exceptions section.
    Store::open(&user.path("state/flottille/flottille.db"))
        .unwrap()
        .grant_exception(
            &lead,
            "force-push",
            "To publish the rebased branch.",
            1,
            &flottille_core::approval::Scope::default(),
        )
        .unwrap();
    let (shell, cx) = listed(&user, &lead, 20, cx);
    until(&shell, cx, "the rail lists the exception", |cx| {
        present(cx, "rail-exceptions")
    });
    settle(cx);
    unfold_subscriptions(cx);

    let list = bounds_of(cx, LIST);
    let under = bounds_of(cx, "rail-exceptions");
    assert!(under.top() >= list.bottom(), "under the list");
    assert!(
        under.top() - list.bottom() <= gpui_design_system::space::MD,
        "right under it, whatever the number of subscriptions: {under:?} {list:?}"
    );
    let rail = bounds_of(cx, "rail");
    assert!(
        under.top() >= rail.top() && under.bottom() <= rail.bottom(),
        "the section under it is in sight: {under:?} {rail:?}"
    );
}

#[gpui_kit::test]
fn two_subscriptions_take_their_own_height_with_no_scrollbar(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _mcp) = lead_waiting(&user, 2);
    let (_shell, cx) = listed(&user, &lead, 2, cx);
    unfold_subscriptions(cx);

    assert_eq!(
        bounds_of(cx, LIST).size.height,
        ROW * 2.,
        "as tall as its rows, no empty space"
    );
    assert!(!present(cx, &format!("{LIST}-scrollbar")), "no bar");
}

#[gpui_kit::test]
fn a_subscription_that_opens_unfolds_inside_the_scrolling_list(cx: &mut TestAppContext) {
    let user = user();
    script(&user, pull());
    let (lead, mcp) = lead_waiting(&user, 7);
    let (shell, cx) = listed(&user, &lead, 7, cx);
    unfold_subscriptions(cx);
    let page = session_page(&shell, cx);
    let before: Vec<String> = rows(&page, cx).into_iter().map(|row| row.id).collect();
    assert_eq!(label(cx, &format!("{HEADING}-count")).as_deref(), Some("7"));

    // One that opens through the daemon, which says so to the window.
    subscribe(&mcp, json!(["checks"]));
    until(&shell, cx, "the eighth is listed", |cx| {
        rows(&page, cx).len() == 8
    });
    assert_eq!(
        label(cx, &format!("{HEADING}-count")).as_deref(),
        Some("8"),
        "the count says it as it opens"
    );
    let id = rows(&page, cx)
        .into_iter()
        .map(|row| row.id)
        .find(|id| !before.contains(id))
        .unwrap();
    let item = format!("subscription-item-{id}");
    let mut heights = Vec::new();
    for _ in 0..30 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        heights.push(size_of(cx, &item).map_or(px(0.), |size| size.height));
        assert!(
            bounds_of(cx, LIST).size.height <= LIST_MAX,
            "the list never grows past its maximum"
        );
    }
    assert!(
        heights.iter().any(|&h| h > px(0.) && h < ROW),
        "it unfolds, it does not appear: {heights:?}"
    );
    assert_eq!(*heights.last().unwrap(), ROW);
    assert!(
        bounds_of(cx, &format!("{LIST}-scroll")).top() == bounds_of(cx, LIST).top()
            && bounds_of(cx, &format!("subscription-item-{}", before[0])).top()
                <= bounds_of(cx, LIST).top() + px(1.),
        "the list is not scrolled to it by force"
    );
}

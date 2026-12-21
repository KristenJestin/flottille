//! The Usage tab of Settings (#547, `docs/usage.md`): the cost per merged task with its counts,
//! the cost of a review, and the weighted tokens by day, model, tuning, purpose and session, as
//! `usage.stats` says them. On GPUI's test
//! platform in front of a real daemon in temporary folders, its forge the fake `gh`, its turns rows
//! written in its store. No window opens on a screen, and no agent runs.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::User;
use flottille_window::Shell;
use flottille_window::shell::Selection;
use gpui_design_system::motion::PANEL;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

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
    // The Usage tab is long: its weekly trend, where the tokens go and the costliest tasks come
    // before the splits and the calls, all in view.
    cx.simulate_resize(size(px(1280.), px(4800.)));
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
        cx.executor().advance_clock(Duration::from_millis(16));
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

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

/// A project `app` on GitHub (`acme/api`) with the workspace `login`, whose pull request was
/// merged, and `search`, removed without one.
fn user() -> User {
    let user = User::new()
        .with_fake_gh()
        .with_fetcher()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/app.git");
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    user.git(
        &folder,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    user.git(&folder, &["push", "--quiet", "origin", "HEAD"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let mut branches = Vec::new();
    for name in ["login", "search"] {
        let created = user
            .call(
                "workspace.create",
                json!({"project": "app", "name": name, "offline": true}),
            )
            .unwrap();
        branches.push(created["branch"].as_str().unwrap().to_owned());
        let deadline = Instant::now() + Duration::from_secs(30);
        while user
            .call("workspace.show", json!({"project": "app", "name": name}))
            .map(|shown| shown["state"] != "ready")
            .unwrap_or(true)
        {
            assert!(Instant::now() < deadline, "{name} never got ready");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    user.git(
        &folder,
        &["remote", "set-url", "origin", "git@github.com:acme/api.git"],
    );
    let login = &branches[0];
    user.gh_script(json!({"pulls": {"acme/api": {login.clone(): {
        "number": 1, "title": "Add the login", "state": "MERGED", "isDraft": false,
        "headRefName": login, "baseRefName": "main",
        "headRefOid": "0123456789abcdef0123456789abcdef01234567",
        "url": "https://github.com/acme/api/pull/1",
        "author": {"login": "someone"}, "assignees": [], "labels": [],
        "updatedAt": "2026-01-01T00:00:00Z", "mergeable": "MERGEABLE",
        "reviewDecision": "REVIEW_REQUIRED", "statusCheckRollup": [], "comments": [],
        "reviews": []
    }}}}));
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [
            {"path": ".", "forge": {"kind": "github", "repository": "acme/api"}}]}),
    )
    .unwrap();
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    user.call(
        "workspace.remove",
        json!({"project": "app", "name": "search"}),
    )
    .unwrap();
    user
}

/// Writes a turn of `input` tokens and `cache_read` cache reads in `workspace`, this week, as the
/// daemon records one.
fn turn(user: &User, workspace: Option<&str>, model: &str, input: u64, cache_read: u64) {
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    let at = this_week();
    store
        .execute(
            "INSERT INTO turn_usage (agent, session, project, workspace, provider, role, model, \
             started_at, ended_at, stop_reason, input, output, cache_read, cache_write) \
             VALUES ('a1', 'a1', 'app', ?1, 'claude', 'lead', ?2, ?3, ?4, 'end_turn', ?5, 0, ?6, 0)",
            rusqlite::params![workspace, model, at, at + 1000, input, cache_read],
        )
        .unwrap();
}

/// A turn of the session `session` titled `title`, for `purpose` at `effort`, in `login`, this
/// week: `review` names the pilot of the review a turn of a review is of. Its cache writes are not
/// said, so that nothing of it reads as too short to cache.
fn work(user: &User, session: &str, title: &str, purpose: &str, review: Option<&str>, input: u64) {
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    let at = this_week();
    let agent = review.map_or(session.to_owned(), |pilot| format!("{pilot}-{input}"));
    store
        .execute(
            "INSERT INTO turn_usage (agent, title, session, project, workspace, provider, role, \
             model, started_at, ended_at, stop_reason, input, output, cache_read, cache_write, \
             effort, purpose, review) \
             VALUES (?1, ?2, ?3, 'app', 'login', 'claude', 'lead', 'fable', ?4, ?5, 'end_turn', \
             ?6, 0, 0, NULL, 'xhigh', ?7, ?8)",
            rusqlite::params![agent, title, session, at, at + 1000, input, purpose, review],
        )
        .unwrap();
}

/// What the daemon answers for the tab's first read: the window shows it, not its own sums.
fn stats(user: &User) -> Value {
    user.call("usage.stats", json!({"by": "model"})).unwrap()
}

/// The window on Settings, its Usage tab read.
fn on_usage<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx);
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        present(cx, "settings-tabs-usage")
    });
    cx.update(|window, cx| window.click("settings-tabs-usage", cx));
    until(&shell, cx, "the usage is read", |cx| {
        present(cx, "usage-summary-cost-value")
            && present(cx, "usage-model-fable")
            && present(cx, "usage-tuning-none")
    });
    settle(cx);
    (shell, cx)
}

#[gpui_kit::test]
fn the_usage_tab_shows_the_cost_per_merged_task(cx: &mut TestAppContext) {
    let user = user();
    // The merged task cost 600, the failed one 400: 1,000 per merged task. `main` is in the
    // totals alone.
    turn(&user, Some("login"), "fable", 500, 1000);
    turn(&user, Some("search"), "fable", 400, 0);
    turn(&user, None, "sonnet", 2000, 0);
    let said = stats(&user);
    assert_eq!(said["tasks"]["cost_per_merged_task"].as_f64(), Some(1000.0));

    let (shell, cx) = on_usage(&user, cx);

    // The tab is Settings' last.
    assert_eq!(label(cx, "settings-tabs-usage").as_deref(), Some("Usage"));
    // The cost per merged task, with its counts, as the daemon said them.
    assert_eq!(
        label(cx, "usage-summary-cost-value").as_deref(),
        Some("1,000")
    );
    assert_eq!(
        label(cx, "usage-summary-merged-value").as_deref(),
        Some("1")
    );
    assert_eq!(
        label(cx, "usage-summary-failed-value").as_deref(),
        Some("1")
    );
    assert_eq!(
        label(cx, "usage-summary-in-progress-value").as_deref(),
        Some("0")
    );
    assert_eq!(
        label(cx, "usage-summary-weighted-value").as_deref(),
        Some("3,000")
    );
    // Every project has a forge: nothing is said of the others.
    assert!(!present(cx, "usage-summary-unknown"));
    // By model, the most used first, each with its share of cache reads.
    assert_eq!(
        label(cx, "usage-model-sonnet-value").as_deref(),
        Some("2,000")
    );
    assert_eq!(
        label(cx, "usage-model-fable-value").as_deref(),
        Some("1,000")
    );
    assert!(present(cx, "usage-model-fable-meter-0.5000"));
    // By tuning: none was on.
    assert!(present(cx, "usage-tuning-none"));
    // By day: today's row.
    assert!(
        cx.update(|window, _| window.try_find("usage-day-list").is_some()),
        "the days are listed"
    );

    // The period is a segmented choice; another one reads the numbers again.
    assert!(present(cx, "usage-period-30"));
    cx.update(|window, cx| window.click("usage-period-7", cx));
    until(&shell, cx, "the week is read", |cx| {
        label(cx, "usage-summary-cost-value").as_deref() == Some("1,000")
    });
    settle(cx);
    assert!(present(cx, "usage-project"));
}

#[gpui_kit::test]
fn the_usage_tab_says_once_that_the_period_cuts_the_tasks(cx: &mut TestAppContext) {
    let user = user();
    turn(&user, Some("login"), "fable", 500, 0);
    let (_shell, cx) = on_usage(&user, cx);

    assert_eq!(
        label(cx, "usage-summary-period-note").as_deref(),
        Some("Turns in the period only.")
    );
}

#[gpui_kit::test]
fn the_usage_tab_says_the_period_once(cx: &mut TestAppContext) {
    let user = user();
    turn(&user, Some("login"), "fable", 500, 0);
    let (_shell, cx) = on_usage(&user, cx);

    // The choice is labelled `Period`; the section that holds it is not.
    assert_ne!(
        label(cx, "usage-period-section-title").as_deref(),
        Some("Period")
    );
    assert!(present(cx, "usage-period-section-title"));
}

#[gpui_kit::test]
fn the_usage_tab_shows_each_purpose_with_its_share_of_the_total(cx: &mut TestAppContext) {
    let user = user();
    work(&user, "s1", "Login page", "session", None, 600);
    work(&user, "s1", "Review: bugs", "review", Some("p1"), 300);
    work(&user, "s1", "Login page", "judge", None, 100);
    let (_shell, cx) = on_usage(&user, cx);

    assert_eq!(
        label(cx, "usage-purpose-title").as_deref(),
        Some("By purpose")
    );
    // A bar per purpose, its share of the whole.
    assert_eq!(
        label(cx, "usage-purpose-review-value").as_deref(),
        Some("300")
    );
    assert!(present(cx, "usage-purpose-session-meter-0.6000"));
    assert!(present(cx, "usage-purpose-review-meter-0.3000"));
    assert!(present(cx, "usage-purpose-judge-meter-0.1000"));
    assert_eq!(
        label(cx, "usage-purpose-review-line").as_deref(),
        Some("30% of the total")
    );
    // The cost of a review, beside the cost of a task: the task cost 1,000.
    assert_eq!(
        label(cx, "usage-summary-review-value").as_deref(),
        Some("300")
    );
    assert_eq!(
        label(cx, "usage-summary-review-line").as_deref(),
        Some("1 review, 1 agent each, at xhigh: 30% of a merged task")
    );
}

#[gpui_kit::test]
fn the_usage_tab_lists_the_costliest_sessions_and_opens_one(cx: &mut TestAppContext) {
    let user = user();
    work(&user, "s1", "Login page", "session", None, 600);
    work(&user, "s2", "Search", "session", None, 900);
    let (shell, cx) = on_usage(&user, cx);

    assert_eq!(
        label(cx, "usage-session-title").as_deref(),
        Some("By session")
    );
    assert_eq!(label(cx, "usage-session-s2").as_deref(), Some("Search"));
    assert_eq!(label(cx, "usage-session-s2-value").as_deref(), Some("900"));
    // The costliest first.
    let top = |cx: &mut VisualTestContext, id: &str| {
        cx.update(|window, _| window.find(id.to_owned()).bounds().origin.y)
    };
    assert!(
        top(cx, "usage-session-s2") < top(cx, "usage-session-s1"),
        "the costliest is not first"
    );

    cx.update(|window, cx| window.click("usage-session-s1", cx));
    settle(cx);

    assert_eq!(
        shell.read_with(cx, |shell, _| shell.selected().cloned()),
        Some(Selection::Session("s1".to_owned()))
    );
}

#[gpui_kit::test]
fn a_session_that_comes_into_the_usage_tab_unfolds(cx: &mut TestAppContext) {
    let user = user();
    work(&user, "s1", "Login page", "session", None, 600);
    let (shell, cx) = on_usage(&user, cx);
    assert!(!present(cx, "usage-session-s2"));

    work(&user, "s2", "Search", "session", None, 900);
    cx.update(|window, cx| window.click("usage-again", cx));
    until(&shell, cx, "the new session is listed", |cx| {
        present(cx, "usage-session-s2-item")
    });
    let height = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.find("usage-session-s2-item").bounds().size.height)
    };
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let start = height(cx);
    cx.executor().advance_clock(PANEL / 3);
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let part = height(cx);
    settle(cx);
    let whole = height(cx);

    assert!(start < whole, "it is there at once: {start:?} of {whole:?}");
    assert!(part > start && part < whole, "unfolding: {part:?}");
}

/// A tool call of the agent `a1` that ended `outcome` at `at`, as the daemon records it
/// (`docs/events.md`, `agent.tool_served`).
fn served(user: &User, outcome: &str, at: u64) {
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    let data = json!({"agent": "a1", "tool": "run", "outcome": outcome});
    store
        .execute(
            "INSERT INTO events (at, name, data) VALUES (?1, 'agent.tool_served', ?2)",
            rusqlite::params![at, data.to_string()],
        )
        .unwrap();
}

/// The Monday `weeks` weeks before this one's, in the machine's time zone as the daemon reads
/// it, and noon of the Wednesday after it, in milliseconds: far from the edges of its week.
fn week_ago(weeks: i64) -> (String, u64) {
    let today = jiff::Zoned::now().date();
    let monday = today
        .checked_sub(
            jiff::Span::new().days(today.weekday().to_monday_zero_offset() as i64 + 7 * weeks),
        )
        .unwrap();
    let wednesday = monday
        .checked_add(jiff::Span::new().days(2))
        .unwrap()
        .at(12, 0, 0, 0)
        .to_zoned(jiff::tz::TimeZone::system())
        .unwrap();
    (
        monday.to_string(),
        wednesday.timestamp().as_millisecond() as u64,
    )
}

/// An instant of this week, in the machine's time zone as the daemon reads it (#2082): halfway
/// between its Monday and now, so in this week whatever the day and hour, never in the last.
fn this_week() -> u64 {
    let now = now();
    let zone = jiff::tz::TimeZone::system();
    let today = jiff::Timestamp::from_millisecond(now as i64)
        .unwrap()
        .to_zoned(zone.clone())
        .date();
    let monday = today
        .checked_sub(jiff::Span::new().days(today.weekday().to_monday_zero_offset()))
        .unwrap()
        .to_zoned(zone)
        .unwrap()
        .timestamp()
        .as_millisecond() as u64;
    monday + (now - monday) / 2
}

#[gpui_kit::test]
fn the_usage_tab_counts_refused_calls_per_week(cx: &mut TestAppContext) {
    let user = user();
    turn(&user, Some("login"), "fable", 500, 0);
    // Last week: two refused, one failed, and a call that passed. Three weeks ago: one refused.
    // Each in the middle of its week, whenever the test runs.
    let (new, at) = week_ago(1);
    served(&user, "refused", at);
    served(&user, "refused", at + 1000);
    served(&user, "failed", at + 2000);
    served(&user, "ok", at + 3000);
    let (old, at) = week_ago(3);
    served(&user, "refused", at);
    let said = user.call("usage.stats", json!({"by": "model"})).unwrap();
    assert_eq!(
        said["calls"],
        json!([{"week": old, "refused": 1, "failed": 0, "reasons": [
                {"tool": "run", "reason": null, "count": 1, "session": "a1", "agent": "a1"}]},
            {"week": new, "refused": 2, "failed": 1, "reasons": [
                {"tool": "run", "reason": null, "count": 3, "session": "a1", "agent": "a1"}]}])
    );

    let (_shell, cx) = on_usage(&user, cx);

    assert_eq!(
        label(cx, "usage-calls-title").as_deref(),
        Some("Refused and failed calls")
    );
    // A row per week, the newest first, its count beside it and what it is made of under it.
    assert_eq!(
        label(cx, &format!("usage-calls-{new}")),
        Some(format!("Week of {new}"))
    );
    assert_eq!(
        label(cx, &format!("usage-calls-{new}-value")).as_deref(),
        Some("3")
    );
    assert_eq!(
        label(cx, &format!("usage-calls-{new}-line")).as_deref(),
        Some("2 refused, 1 failed")
    );
    assert_eq!(
        label(cx, &format!("usage-calls-{old}-line")).as_deref(),
        Some("1 refused, 0 failed")
    );
    let top = |cx: &mut VisualTestContext, id: &str| {
        cx.update(|window, _| window.find(id.to_owned()).bounds().origin.y)
    };
    assert!(
        top(cx, &format!("usage-calls-{new}")) < top(cx, &format!("usage-calls-{old}")),
        "the newest week is not first"
    );
}

#[gpui_kit::test]
fn the_usage_page_explains_a_model_whose_prompts_are_too_short_to_cache(cx: &mut TestAppContext) {
    let user = user();
    // The small model's turns wrote nothing to the cache and read nothing: every prompt of it was
    // shorter than what its provider caches.
    turn(&user, Some("login"), "haiku", 300, 0);
    turn(&user, Some("login"), "haiku", 200, 0);
    turn(&user, Some("login"), "fable", 500, 1000);
    // A judgement of the same kind: the purpose's row says it too, as `flottille usage` does.
    work(&user, "s1", "Login", "judge", None, 300);
    rusqlite::Connection::open(user.path("state/flottille/flottille.db"))
        .unwrap()
        .execute(
            "UPDATE turn_usage SET cache_write = 0 WHERE session = 's1'",
            [],
        )
        .unwrap();
    let said = stats(&user);
    let part = |key: &str| {
        said["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|group| group["key"] == key)
            .cloned()
            .unwrap()
    };
    assert_eq!(part("haiku")["too_short_to_cache"], true, "{said}");
    assert_eq!(part("fable")["too_short_to_cache"], false, "{said}");

    let (_shell, cx) = on_usage(&user, cx);

    assert_eq!(
        label(cx, "usage-model-haiku-line").as_deref(),
        Some("No cache reads: its prompts are too short to cache")
    );
    assert_eq!(
        label(cx, "usage-model-fable-line").as_deref(),
        Some("Read from the cache: 56% of the context · Cache reads: 11% of the cost")
    );
    assert_eq!(
        label(cx, "usage-purpose-judge-line").as_deref(),
        Some("21% of the total · its prompts are too short to cache")
    );
}

#[gpui_kit::test]
fn turns_without_a_purpose_show_as_not_recorded_with_the_line(cx: &mut TestAppContext) {
    let user = user();
    // One turn recorded before the purpose was (`turn` writes none), one after.
    turn(&user, Some("login"), "fable", 300, 0);
    work(&user, "s1", "Login page", "session", None, 100);
    let (_shell, cx) = on_usage(&user, cx);

    assert_eq!(
        label(cx, "usage-purpose-unknown").as_deref(),
        Some("Not recorded")
    );
    assert_eq!(
        label(cx, "usage-purpose-unknown-line").as_deref(),
        Some("75% of the total, from before Flottille recorded what a turn was for")
    );
    assert_eq!(
        label(cx, "usage-purpose-session-line").as_deref(),
        Some("25% of the total")
    );
}

#[gpui_kit::test]
fn a_period_with_every_purpose_recorded_has_no_turn_not_recorded(cx: &mut TestAppContext) {
    let user = user();
    work(&user, "s1", "Login page", "session", None, 100);
    let (_shell, cx) = on_usage(&user, cx);

    assert!(present(cx, "usage-purpose-session"));
    assert!(!present(cx, "usage-purpose-unknown"));
}

#[gpui_kit::test]
fn an_alias_whose_model_is_not_known_is_said(cx: &mut TestAppContext) {
    let user = user();
    turn(&user, Some("login"), "fable", 500, 0);
    turn(&user, Some("login"), "claude-opus-5-5", 100, 0);
    // An agent of its own whose rows never say what `opus` stood for.
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    let at = this_week();
    store
        .execute(
            "INSERT INTO turn_usage (agent, session, project, provider, role, model, started_at, \
             ended_at, stop_reason, input, output, cache_read, cache_write) \
             VALUES ('a2', 'a2', 'app', 'claude', 'lead', 'opus', ?1, ?2, 'end_turn', 10, 0, 0, 0)",
            rusqlite::params![at, at + 1000],
        )
        .unwrap();
    // Their cache writes not said: the line says the alias, not prompts too short to cache.
    store
        .execute("UPDATE turn_usage SET cache_write = NULL", [])
        .unwrap();
    let (_shell, cx) = on_usage(&user, cx);

    assert_eq!(
        label(cx, "usage-model-opus-line").as_deref(),
        Some(
            "An alias; its model is not known · Read from the cache: 0% of the context · Cache reads: 0% of the cost"
        )
    );
    assert_eq!(
        label(cx, "usage-model-claude-opus-5-5-line").as_deref(),
        Some("Read from the cache: 0% of the context · Cache reads: 0% of the cost")
    );
}

#[gpui_kit::test]
fn the_cache_is_said_as_the_context_read_and_as_its_share_of_the_cost(cx: &mut TestAppContext) {
    let user = user();
    // The context: 500 + 4,500 read from the cache, 90%; weighted: 500 + 450, the reads 47%.
    turn(&user, Some("login"), "fable", 500, 4500);
    let (_shell, cx) = on_usage(&user, cx);

    assert_eq!(
        label(cx, "usage-summary-weighted-line").as_deref(),
        Some("Read from the cache: 90% of the context · Cache reads: 47% of the cost")
    );
}

/// A call of `tool` by the agent `agent` at `at`, refused with `answer` as its agent was told it:
/// the daemon's `agent.tool_served`, then the agent's report of the call (`docs/events.md`).
fn refused_with(user: &User, agent: &str, tool: &str, key: &str, answer: &str, at: u64) {
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    store
        .execute(
            "INSERT OR IGNORE INTO agents (id, provider, role, project, folder, state, created_at, \
             updated_at, instructions, tools) \
             VALUES (?1, 'claude', 'lead', 'app', '/work', 'ended', ?2, ?2, '', '[]')",
            rusqlite::params![agent, at],
        )
        .unwrap();
    let events = [
        (
            "agent.tool_served",
            json!({"agent": agent, "tool": tool, "call_key": key, "outcome": "refused"}),
        ),
        (
            "agent.tool_call",
            json!({"agent": agent, "id": key, "update": true, "status": "failed",
                "content": [{"type": "content", "content": {"type": "text", "text": answer}}]}),
        ),
    ];
    for (name, data) in events {
        store
            .execute(
                "INSERT INTO events (at, name, data) VALUES (?1, ?2, ?3)",
                rusqlite::params![at, name, data.to_string()],
            )
            .unwrap();
        store
            .execute(
                "INSERT INTO agent_events (seq, agent, name) VALUES (last_insert_rowid(), ?1, ?2)",
                rusqlite::params![agent, name],
            )
            .unwrap();
    }
}

const SHELL: &str = "refused: shell syntax is not allowed: `|`.";
const OUTSIDE: &str = "refused: the path is outside the workspace.";

/// Last week: the same rule refused twice in `s1`, another once in `s2`.
fn refusals(user: &User) -> String {
    let (week, at) = week_ago(1);
    refused_with(user, "s1", "run", "k0", &format!("{SHELL} Use `args`."), at);
    refused_with(
        user,
        "s1",
        "run",
        "k1",
        &format!("{SHELL} Pass the words."),
        at + 1,
    );
    refused_with(user, "s2", "fs_read", "k2", OUTSIDE, at + 2);
    week
}

#[gpui_kit::test]
fn a_week_lists_its_most_frequent_refusal_reasons_with_their_counts(cx: &mut TestAppContext) {
    let user = user();
    turn(&user, Some("login"), "fable", 500, 0);
    let week = refusals(&user);
    let (_shell, cx) = on_usage(&user, cx);
    let shell_id = flottille_window::usage::reason_id(&week, "run", Some(SHELL));
    let outside_id = flottille_window::usage::reason_id(&week, "fs_read", Some(OUTSIDE));

    // Folded under the week's row, saying how many there are.
    let fold = format!("usage-calls-{week}-reasons");
    assert_eq!(label(cx, &fold).as_deref(), Some("Most frequent reasons"));
    assert_eq!(
        label(cx, &format!("{fold}-summary")).as_deref(),
        Some("2 reasons")
    );
    let height = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .find(format!("usage-calls-{week}-item"))
                .bounds()
                .size
                .height
        })
    };
    let folded = height(cx);

    cx.update(|window, cx| window.click(fold.clone(), cx));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    cx.executor().advance_clock(PANEL / 3);
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let part = height(cx);
    settle(cx);
    let whole = height(cx);
    assert!(
        folded < part && part < whole,
        "the reasons do not unfold: {folded:?}, {part:?}, {whole:?}"
    );

    // Each reason with its tool and its count, the most frequent first.
    assert_eq!(label(cx, &shell_id).as_deref(), Some(SHELL));
    assert_eq!(
        label(cx, &format!("{shell_id}-line")).as_deref(),
        Some("Tool: run")
    );
    assert_eq!(
        label(cx, &format!("{shell_id}-value")).as_deref(),
        Some("2")
    );
    assert_eq!(label(cx, &outside_id).as_deref(), Some(OUTSIDE));
    assert_eq!(
        label(cx, &format!("{outside_id}-value")).as_deref(),
        Some("1")
    );
    let top = |cx: &mut VisualTestContext, id: &str| {
        cx.update(|window, _| window.find(id.to_owned()).bounds().origin.y)
    };
    assert!(
        top(cx, &shell_id) < top(cx, &outside_id),
        "the most frequent is not first"
    );
}

#[gpui_kit::test]
fn a_reason_links_to_an_example_session(cx: &mut TestAppContext) {
    let user = user();
    turn(&user, Some("login"), "fable", 500, 0);
    let week = refusals(&user);
    let (shell, cx) = on_usage(&user, cx);
    cx.update(|window, cx| window.click(format!("usage-calls-{week}-reasons"), cx));
    settle(cx);

    let outside_id = flottille_window::usage::reason_id(&week, "fs_read", Some(OUTSIDE));
    cx.update(|window, cx| window.click(outside_id, cx));
    settle(cx);

    assert_eq!(
        shell.read_with(cx, |shell, _| shell.selected().cloned()),
        Some(Selection::Session("s2".to_owned()))
    );
}

#[gpui_kit::test]
fn a_week_that_leaves_the_period_comes_back_folded(cx: &mut TestAppContext) {
    let user = user();
    turn(&user, Some("login"), "fable", 500, 0);
    // Three weeks ago: in the last 30 days, not in the last 7.
    let (week, at) = week_ago(3);
    refused_with(&user, "s1", "run", "k0", SHELL, at);
    let (shell, cx) = on_usage(&user, cx);
    let fold = format!("usage-calls-{week}-reasons");
    cx.update(|window, cx| window.click(fold.clone(), cx));
    settle(cx);
    assert!(present(cx, &format!("{fold}-body")), "its reasons are open");

    cx.update(|window, cx| window.click("usage-period-7", cx));
    until(&shell, cx, "the week leaves", |cx| !present(cx, &fold));
    cx.update(|window, cx| window.click("usage-period-30", cx));
    until(&shell, cx, "the week comes back", |cx| present(cx, &fold));
    settle(cx);

    assert!(
        !present(cx, &format!("{fold}-body")),
        "the week came back with its reasons open"
    );
    assert_eq!(
        label(cx, &format!("{fold}-summary")).as_deref(),
        Some("1 reason")
    );
}

/// A turn of the session `session` in `workspace` at `at`, as the daemon records one: `input`
/// tokens, `cache_read` cache reads, the optimisations `tuning` on, for `purpose`, and what filled
/// its context (instructions, files read, tool outputs, replies, compactions).
#[allow(clippy::too_many_arguments)]
fn turn_at(
    user: &User,
    session: &str,
    workspace: &str,
    at: u64,
    input: u64,
    cache_read: u64,
    tuning: &str,
    purpose: &str,
    filled: [u64; 5],
) {
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    store
        .execute(
            "INSERT INTO turn_usage (agent, session, project, workspace, provider, role, model, \
             started_at, ended_at, stop_reason, input, output, cache_read, cache_write, tuning, \
             purpose, filled_instructions, filled_files, filled_tools, filled_replies, \
             filled_compaction) \
             VALUES (?1, ?1, 'app', ?2, 'claude', 'lead', 'fable', ?3, ?4, 'end_turn', ?5, 0, ?6, \
             NULL, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            rusqlite::params![
                session,
                workspace,
                at,
                at + 1000,
                input,
                cache_read,
                tuning,
                purpose,
                filled[0],
                filled[1],
                filled[2],
                filled[3],
                filled[4]
            ],
        )
        .unwrap();
}

/// A call of the agent `agent` refused at `at` (`docs/events.md`, `agent.tool_served`).
fn refused_at(user: &User, agent: &str, at: u64) {
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    store
        .execute(
            "INSERT OR IGNORE INTO agents (id, provider, role, project, folder, state, created_at, \
             updated_at, instructions, tools) \
             VALUES (?1, 'claude', 'lead', 'app', '/work', 'ended', ?2, ?2, '', '[]')",
            rusqlite::params![agent, at],
        )
        .unwrap();
    let data = json!({"agent": agent, "tool": "run", "outcome": "refused"});
    store
        .execute(
            "INSERT INTO events (at, name, data) VALUES (?1, 'agent.tool_served', ?2)",
            rusqlite::params![at, data.to_string()],
        )
        .unwrap();
}

const NOTHING: [u64; 5] = [1, 0, 0, 0, 0];

/// Two weeks ago `login` (merged) and `search` (failed) cost 1,000 each, a call refused; last week
/// `login` cost 600 and 4,000 read from the cache, with the outline on, two calls refused.
fn two_weeks(user: &User) -> (String, String) {
    let (older, older_at) = week_ago(2);
    let (newer, newer_at) = week_ago(1);
    turn_at(
        user, "s1", "login", older_at, 1000, 0, "filters", "session", NOTHING,
    );
    turn_at(
        user, "s2", "search", older_at, 1000, 0, "filters", "session", NOTHING,
    );
    refused_at(user, "s2", older_at);
    turn_at(
        user,
        "s1",
        "login",
        newer_at,
        600,
        4000,
        "filters,outline",
        "session",
        NOTHING,
    );
    refused_at(user, "s1", newer_at);
    refused_at(user, "s1", newer_at + 1);
    (older, newer)
}

#[gpui_kit::test]
fn the_weekly_trend_shows_each_week_s_cost_per_merged_task_cache_share_failure_share_and_refusals(
    cx: &mut TestAppContext,
) {
    let user = user();
    turn(&user, Some("login"), "fable", 500, 0);
    let (older, newer) = two_weeks(&user);
    let (_shell, cx) = on_usage(&user, cx);

    assert_eq!(
        label(cx, "usage-weeks-title").as_deref(),
        Some("Weekly trend")
    );
    // The cost per merged task drawn week by week, by the kit's chart.
    assert!(present(cx, "usage-weeks-chart-plot"));
    assert_eq!(
        label(cx, &format!("usage-weeks-{older}-value")).as_deref(),
        Some("2,000")
    );
    assert_eq!(
        label(cx, &format!("usage-weeks-{older}-line")).as_deref(),
        Some("Cache reads 0% of the cost · 50% of tasks failed · 1 refused call")
    );
    assert_eq!(
        label(cx, &format!("usage-weeks-{newer}-value")).as_deref(),
        Some("1,000")
    );
    // With its change from the week before.
    assert_eq!(
        label(cx, &format!("usage-weeks-{newer}-line")).as_deref(),
        Some(
            "Cost −50% · Cache reads 40% of the cost (+40 pts) · 0% of tasks failed (−50 pts) · \
             2 refused calls (+1)"
        )
    );
    // The newest first.
    let top = |cx: &mut VisualTestContext, id: &str| {
        cx.update(|window, _| window.find(id.to_owned()).bounds().origin.y)
    };
    assert!(
        top(cx, &format!("usage-weeks-{newer}")) < top(cx, &format!("usage-weeks-{older}")),
        "the newest week is not first"
    );
}

#[gpui_kit::test]
fn a_week_with_another_tuning_is_marked(cx: &mut TestAppContext) {
    let user = user();
    turn(&user, Some("login"), "fable", 500, 0);
    let (older, newer) = two_weeks(&user);
    let (_shell, cx) = on_usage(&user, cx);

    assert_eq!(
        label(cx, &format!("usage-weeks-{newer}-tag-0")).as_deref(),
        Some("tuning changed")
    );
    assert!(!present(cx, &format!("usage-weeks-{older}-tag-0")));
}

/// The digest of the memory a first message held is a part of its own (`docs/memory.md`, "What
/// it costs").
#[gpui_kit::test]
fn the_digest_is_its_own_part_of_where_the_tokens_go(cx: &mut TestAppContext) {
    let user = user();
    turn(&user, Some("login"), "fable", 500, 0);
    let (_, at) = week_ago(1);
    // 1,000 shared 3:1 by the instructions and the digest.
    turn_at(
        &user,
        "s1",
        "login",
        at,
        1000,
        0,
        "memory",
        "session",
        [3, 0, 0, 0, 0],
    );
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    store
        .execute(
            "UPDATE turn_usage SET filled_memory = 1 WHERE session = 's1'",
            [],
        )
        .unwrap();
    let (_shell, cx) = on_usage(&user, cx);

    assert_eq!(label(cx, "usage-filled-memory").as_deref(), Some("Memory"));
    assert_eq!(
        label(cx, "usage-filled-memory-value").as_deref(),
        Some("250")
    );
    assert_eq!(
        label(cx, "usage-filled-instructions-value").as_deref(),
        Some("750")
    );
}

#[gpui_kit::test]
fn a_task_s_tokens_are_split_by_what_filled_its_context(cx: &mut TestAppContext) {
    let user = user();
    turn(&user, Some("login"), "fable", 500, 0);
    let (_, at) = week_ago(1);
    // 1,000 shared 1:2:1:0:0 by what filled the context.
    turn_at(
        &user,
        "s1",
        "login",
        at,
        1000,
        0,
        "",
        "session",
        [1, 2, 1, 0, 0],
    );
    let (_shell, cx) = on_usage(&user, cx);

    assert_eq!(
        label(cx, "usage-filled-title").as_deref(),
        Some("Where the tokens go")
    );
    assert_eq!(
        label(cx, "usage-filled-files").as_deref(),
        Some("Files read")
    );
    assert_eq!(
        label(cx, "usage-filled-files-value").as_deref(),
        Some("500")
    );
    assert_eq!(
        label(cx, "usage-filled-files-line").as_deref(),
        Some("33% of the total")
    );
    assert_eq!(
        label(cx, "usage-filled-tools").as_deref(),
        Some("Tool and command outputs")
    );
    // The turn written without it is not recorded.
    assert_eq!(
        label(cx, "usage-filled-unknown-value").as_deref(),
        Some("500")
    );
    // And each costly task says its own.
    assert_eq!(
        label(cx, "usage-tasks-app-login-filled").as_deref(),
        Some("Files read 33% · Instructions 17% · Tool and command outputs 17% · Not recorded 33%")
    );
}

#[gpui_kit::test]
fn the_costliest_tasks_list_their_causes_and_open_their_session(cx: &mut TestAppContext) {
    let user = user();
    turn(&user, Some("login"), "fable", 500, 0);
    let (_, at) = week_ago(1);
    turn_at(
        &user,
        "s2",
        "search",
        at,
        3000,
        0,
        "",
        "session",
        [0, 1, 1, 0, 0],
    );
    turn_at(
        &user,
        "s2",
        "search",
        at + 1,
        1000,
        0,
        "",
        "compaction",
        NOTHING,
    );
    refused_at(&user, "s2", at);
    let (shell, cx) = on_usage(&user, cx);

    assert_eq!(
        label(cx, "usage-tasks-title").as_deref(),
        Some("Costliest tasks")
    );
    assert_eq!(
        label(cx, "usage-tasks-app-search").as_deref(),
        Some("search")
    );
    assert_eq!(
        label(cx, "usage-tasks-app-search-value").as_deref(),
        Some("4,000")
    );
    assert_eq!(
        label(cx, "usage-tasks-app-search-line").as_deref(),
        Some("app · Failed · 2 turns · 1 refused call · 1 compaction · 75% tool outputs")
    );
    let top = |cx: &mut VisualTestContext, id: &str| {
        cx.update(|window, _| window.find(id.to_owned()).bounds().origin.y)
    };
    assert!(
        top(cx, "usage-tasks-app-search") < top(cx, "usage-tasks-app-login"),
        "the costliest is not first"
    );

    cx.update(|window, cx| window.click("usage-tasks-app-search", cx));
    settle(cx);

    assert_eq!(
        shell.read_with(cx, |shell, _| shell.selected().cloned()),
        Some(Selection::Session("s2".to_owned()))
    );
}

#[gpui_kit::test]
fn the_trend_s_chart_folds_away_with_its_last_curve_when_the_period_has_none(
    cx: &mut TestAppContext,
) {
    let user = user();
    // A merged task each week for two weeks before the last seven days, and today.
    turn(&user, Some("login"), "fable", 500, 0);
    for weeks in [2, 3] {
        let (_, at) = week_ago(weeks);
        turn_at(&user, "s1", "login", at, 1000, 0, "", "session", NOTHING);
    }
    let (shell, cx) = on_usage(&user, cx);
    assert!(present(cx, "usage-weeks-chart-plot"));
    let height = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .find("usage-weeks-chart-presence")
                .bounds()
                .size
                .height
        })
    };
    let whole = height(cx);

    // Seven days hold one week with a cost: no curve.
    cx.update(|window, cx| window.click("usage-period-7", cx));
    until(&shell, cx, "the seven days are read", |cx| {
        label(cx, "usage-summary-cost-value").as_deref() == Some("500")
    });
    cx.executor().advance_clock(PANEL / 3);
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();

    // Mid-fold, the last curve is still drawn, in a block folding away.
    assert!(
        present(cx, "usage-weeks-chart-plot"),
        "the chart left at once"
    );
    let folding = height(cx);
    assert!(
        folding < whole && folding > px(0.),
        "the chart does not fold: {whole:?}, {folding:?}"
    );
    settle(cx);
    assert!(!present(cx, "usage-weeks-chart-plot"), "the chart stayed");
}

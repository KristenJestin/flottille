//! What was done, in the window (#2247, `docs/done.md`, "In the window"), on GPUI's test platform in
//! front of a real daemon in temporary folders, with the fake `gh`: the Done tab of a project's page
//! with its totals, its period, its person, its lines by day or by ticket and Copy as Markdown, the
//! same in a bot's "⋯", and the lists of pull requests kept by their author and their merge. No
//! window opens on a screen, no real agent runs.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use jiff::ToSpan as _;
use serde_json::{Value, json};

/// `hours` ago, as GitHub writes a time.
fn ago(hours: i64) -> String {
    let at = jiff::Timestamp::now() - hours.hours();
    at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// What the fake `gh` holds: Maya's #12, merged yesterday for the issue #3 she closed with it, and
/// Kim's #13, merged nine days ago.
fn script() -> Value {
    let pull = |number: u64, title: &str, author: &str, merged: String, body: &str| {
        json!({"number": number, "title": title, "state": "MERGED", "isDraft": false,
            "headRefOid": "0123456789abcdef0123456789abcdef01234567", "baseRefName": "main",
            "url": format!("https://github.com/acme/app/pull/{number}"),
            "author": {"login": author}, "mergedBy": {"login": "kim"}, "mergedAt": merged,
            "updatedAt": merged, "body": body})
    };
    json!({
        "user": {"login": "kim"},
        "pulls": {"acme/app": {
            "feat/export": pull(12, "Add the export", "maya", ago(26), "Closes #3"),
            "feat/login": pull(13, "Login page", "kim", ago(9 * 24), ""),
        }},
        "issues": {"acme/app": {"3": {"number": 3, "title": "Export the invoices",
            "state": "CLOSED", "url": "https://github.com/acme/app/issues/3",
            "updatedAt": ago(26), "closedAt": ago(26)}}},
        "events": {"acme/app": {"3": [{"event": "closed", "created_at": ago(26),
            "actor": {"login": "maya", "type": "User"}}]}},
    })
}

fn user() -> User {
    let user = User::with_fake_agent().with_fake_gh().with_env("TZ", "UTC");
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.git(
        &folder,
        &["remote", "add", "origin", "git@github.com:acme/app.git"],
    );
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}],
            "tracker": {"kind": "github", "repository": "."}}),
    )
    .unwrap();
    user.gh_script(script());
    user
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
    cx.simulate_resize(size(px(1280.), px(2400.)));
    (shell, cx)
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(60);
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

fn gone(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    until(shell, cx, &format!("{id} is gone"), |cx| {
        settle(cx);
        !present(cx, id)
    });
}

/// The row of the pull request `number`.
fn row(number: u64) -> String {
    format!("done-line-pull:https://github.com/acme/app/pull/{number}")
}

/// The window on `app`'s Done tab, once it was read.
fn done_tab<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx);
    click(&shell, cx, "project-app");
    click(&shell, cx, "project-tabs-done");
    until(&shell, cx, "it is read", |cx| present(cx, "done-totals"));
    (shell, cx)
}

#[gpui_kit::test]
fn the_done_tab_says_what_was_done_and_copies_it(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = done_tab(&user, cx);
    // The last seven days at first: the totals, then each line with who and its ticket.
    shows(
        &shell,
        cx,
        "done-totals",
        "1 pull request merged, 1 ticket closed",
    );
    shows(&shell, cx, &row(12), "#12 Add the export");
    let line = format!("{}-line", row(12));
    shows(&shell, cx, &line, "Pull request merged · maya · merged by ");
    shows(&shell, cx, &line, "(you) · #3");
    assert!(!present(cx, &row(13)), "merged before the period");

    click(&shell, cx, "done-copy");
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("copied");
    assert!(copied.starts_with("# What was done"), "{copied}");
    assert!(
        copied.contains("[#12 Add the export](https://github.com/acme/app/pull/12)"),
        "{copied}"
    );
}

#[gpui_kit::test]
fn its_period_its_person_and_its_grouping_are_chosen(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = done_tab(&user, cx);
    click(&shell, cx, "done-period-14");
    shows(&shell, cx, &row(13), "#13 Login page");
    shows(&shell, cx, "done-totals", "2 pull requests merged");

    click(&shell, cx, "done-person");
    click(&shell, cx, "done-person-maya");
    gone(&shell, cx, &row(13));
    shows(&shell, cx, "done-totals", "1 pull request merged");
    click(&shell, cx, "done-person");
    click(&shell, cx, "done-person-everyone");
    shows(&shell, cx, &row(13), "#13");

    click(&shell, cx, "done-grouping-ticket");
    shows(
        &shell,
        cx,
        "done-group-app/#3-title",
        "#3 Export the invoices",
    );
    shows(&shell, cx, "done-group--title", "No ticket");

    // Two dates: the fields unfold, and what they say is read once both are whole.
    click(&shell, cx, "done-period-dates");
    until(&shell, cx, "the fields", |cx| present(cx, "done-from-box"));
    for (field, day) in [
        ("done-from-box", "2020-01-01"),
        ("done-to-box", "2020-01-07"),
    ] {
        click(&shell, cx, field);
        cx.simulate_input(day);
        settle(cx);
    }
    shows(
        &shell,
        cx,
        "done-nothing",
        "Nothing was done in this period.",
    );
}

#[gpui_kit::test]
fn what_could_not_be_read_is_said_in_the_tab(cx: &mut TestAppContext) {
    let user = user();
    let mut script = script();
    script["fail"] = json!({"acme/app": "HTTP 502: Bad Gateway"});
    user.gh_script(script);
    let (shell, cx) = done_tab(&user, cx);
    shows(&shell, cx, "done-missing", "Not read: Pull requests, app:");
    shows(&shell, cx, "done-missing", "502");
}

#[gpui_kit::test]
fn a_bots_menu_opens_what_was_done_in_its_scope(cx: &mut TestAppContext) {
    let user = user();
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "default": true,
            "scope": ["app"]}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    click(&shell, cx, "bot-menu");
    click(&shell, cx, "bot-menu-done");
    shows(&shell, cx, &row(12), "#12 Add the export");
    cx.simulate_keystrokes("escape");
    gone(&shell, cx, "done-totals");
}

#[gpui_kit::test]
fn the_pull_requests_are_kept_by_their_author_and_their_merge(cx: &mut TestAppContext) {
    let user = user();
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    click(&shell, cx, "project-app");
    click(&shell, cx, "project-tabs-pulls");
    click(&shell, cx, "project-items-state-closed");
    let listed = |cx: &mut VisualTestContext, shell: &Entity<Shell>| -> Vec<String> {
        shell.read_with(cx, |shell, cx| {
            let page = shell.main().read(cx).project_page().unwrap().read(cx);
            let items = page.items().read(cx);
            items.rows().iter().map(|row| row.key.clone()).collect()
        })
    };
    click(&shell, cx, "project-items-author");
    click(&shell, cx, "project-items-author-maya");
    until(&shell, cx, "hers alone", |cx| listed(cx, &shell) == ["12"]);
    click(&shell, cx, "project-items-author");
    click(&shell, cx, "project-items-author-kim");
    until(&shell, cx, "the user's alone", |cx| {
        listed(cx, &shell) == ["13"]
    });
    click(&shell, cx, "project-items-merged");
    click(&shell, cx, "project-items-merged-7");
    until(&shell, cx, "none this week", |cx| {
        listed(cx, &shell).is_empty()
    });
    // The daemon keeps by them too.
    let kept = |params: Value| {
        let mut asked = json!({"project": "app", "kind": "pull"});
        for (key, value) in params.as_object().unwrap() {
            asked[key] = value.clone();
        }
        user.call("items.list", asked).unwrap()["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["key"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(kept(json!({"author": "Maya"})), ["12"]);
    let week = jiff::Timestamp::now().as_millisecond() - 7 * 24 * 3_600_000;
    assert_eq!(kept(json!({"merged_since": week})), ["12"]);
    assert_eq!(kept(json!({"merged_until": week})), ["13"]);
}

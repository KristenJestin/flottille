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
    let user = User::with_fake_agent()
        .with_fake_gh()
        .with_fake_ssh(&[])
        .with_env("TZ", "UTC");
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    // What the remote serves over the fake `ssh`: the clone's own branch.
    std::fs::create_dir_all(user.path("remotes")).unwrap();
    std::os::unix::fs::symlink(folder.join(".git"), user.path("remotes/app.git")).unwrap();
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
    until(&shell, cx, "it is read", |cx| {
        present(cx, "done-totals") || present(cx, "done-nothing")
    });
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
        "done-group-app/#3-sentence",
        "Export the invoices",
    );
    // The key alone is in the capitals of a heading.
    shows(&shell, cx, "done-group-app/#3-title", "#3");
    shows(&shell, cx, "done-group--title", "No ticket");

    // Under it, a line says what happened, not the ticket's title again.
    let answer = user
        .call("done.show", json!({"project": "app", "by_ticket": true}))
        .unwrap();
    let lines = answer["groups"][0]["lines"].as_array().unwrap();
    let closed = lines
        .iter()
        .find(|line| line["kind"] == "ticket_closed")
        .unwrap();
    let closed = format!("done-line-{}", closed["id"].as_str().unwrap());
    // A line that changes group is in both while it moves.
    settle(cx);
    shows(&shell, cx, &closed, "Closed");
    let said = label(cx, &closed).unwrap();
    assert!(!said.contains("Export the invoices"), "{said}");
    // The headings are as tall with a button at their end or none.
    let height = |cx: &mut VisualTestContext, id: &str| {
        cx.update(|window, _| window.try_find(id.to_owned()).unwrap().bounds().size.height)
    };
    assert_eq!(height(cx, "done-group-app/#3"), height(cx, "done-group-"));

    // Two dates: the fields unfold, and what they say is read once both are whole.
    click(&shell, cx, "done-period-dates");
    until(&shell, cx, "the fields", |cx| present(cx, "done-from-box"));
    // Filled with the days shown: nothing is read before one changes.
    let days = |cx: &mut VisualTestContext| label(cx, "done-totals");
    assert!(days(cx).is_some(), "the lines stay");
    retype(&shell, cx, "done-from-box", "2020-1-1");
    shows(&shell, cx, "done-from-error", "A day is written as");
    assert!(days(cx).is_some(), "a date that is none asks nothing");
    retype(&shell, cx, "done-to-box", "2020-01-07");
    retype(&shell, cx, "done-from-box", "2020-02-01");
    shows(&shell, cx, "done-to-error", "before the first day");
    retype(&shell, cx, "done-from-box", "2020-01-01");
    shows(
        &shell,
        cx,
        "done-nothing",
        "Nothing was done in this period.",
    );
    // Said once: no total beside it.
    gone(&shell, cx, "done-totals");
}

/// `text` in the date field of the box `id`, in place of what it holds.
fn retype(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, text: &str) {
    click(shell, cx, id);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(text);
    settle(cx);
}

/// The Done tab of the project page shown.
fn tab(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Entity<flottille_window::done::DoneTab> {
    shell.read_with(cx, |shell, cx| {
        let page = shell.main().read(cx).project_page().unwrap().read(cx);
        page.done().clone()
    })
}

#[gpui_kit::test]
fn the_newest_day_is_first(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = done_tab(&user, cx);
    click(&shell, cx, "done-period-14");
    shows(&shell, cx, &row(13), "#13");
    settle(cx);
    let top = |cx: &mut VisualTestContext, number: u64| {
        cx.update(|window, _| window.try_find(row(number)).unwrap().bounds().origin.y)
    };
    assert!(top(cx, 12) < top(cx, 13), "yesterday's before last week's");
    // What is copied keeps the order of time.
    click(&shell, cx, "done-copy");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    let copied = copied.expect("copied");
    assert!(copied.find("#13").unwrap() < copied.find("#12").unwrap());
}

#[gpui_kit::test]
fn an_answer_to_a_view_that_left_is_not_taken_by_the_next(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = done_tab(&user, cx);
    let before = tab(&shell, cx).read_with(cx, |tab, _| tab.asked());
    click(&shell, cx, "done-period-14");
    shows(&shell, cx, &row(13), "#13");
    // Another page, then this one again: a view of its own, what was chosen kept.
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "scope": ["app"]}),
    )
    .unwrap();
    click(&shell, cx, "settings");
    until(&shell, cx, "the settings", |cx| !present(cx, "done-tab"));
    click(&shell, cx, "project-app");
    click(&shell, cx, "project-tabs-done");
    shows(&shell, cx, &row(13), "#13");
    let again = tab(&shell, cx);
    again.update_in(cx, |tab, _, cx| {
        assert_ne!(tab.asked(), before);
        tab.answered(before.clone(), Err("late".into()), cx);
    });
    settle(cx);
    assert!(!present(cx, "done-problem"), "a late answer is dropped");
    assert!(present(cx, &row(13)));
}

#[gpui_kit::test]
fn a_new_read_takes_the_place_of_the_lines_while_it_runs(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = done_tab(&user, cx);
    shows(&shell, cx, &row(12), "#12");
    let mut slow = script();
    slow["listing_delay_ms"] = json!(2000);
    user.gh_script(slow);
    click(&shell, cx, "done-period-14");
    until(&shell, cx, "the wait shows", |cx| {
        present(cx, "done-skeleton")
    });
    shows(&shell, cx, &row(13), "#13");
}

#[gpui_kit::test]
fn someone_with_nothing_in_the_new_period_is_still_named(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = done_tab(&user, cx);
    click(&shell, cx, "done-person");
    click(&shell, cx, "done-person-maya");
    shows(&shell, cx, "done-totals", "1 pull request merged");
    click(&shell, cx, "done-period-dates");
    retype(&shell, cx, "done-from-box", "2020-01-01");
    retype(&shell, cx, "done-to-box", "2020-01-07");
    shows(
        &shell,
        cx,
        "done-nothing",
        "Nothing by maya in this period.",
    );
}

#[gpui_kit::test]
fn a_long_list_is_drawn_fifty_lines_at_a_time(cx: &mut TestAppContext) {
    let user = user();
    let mut long = script();
    for number in 100..180u64 {
        long["pulls"]["acme/app"][format!("work-{number}")] = json!({"number": number,
            "title": format!("Work {number}"), "state": "MERGED", "isDraft": false,
            "baseRefName": "main", "url": format!("https://github.com/acme/app/pull/{number}"),
            "author": {"login": "maya"}, "mergedBy": {"login": "kim"}, "mergedAt": ago(2),
            "updatedAt": ago(2), "body": ""});
    }
    user.gh_script(long);
    let (shell, cx) = done_tab(&user, cx);
    shows(&shell, cx, "done-totals", "81 pull requests merged");
    let drawn = |cx: &mut VisualTestContext| {
        (100..180)
            .filter(|number| present(cx, &row(*number)))
            .count()
    };
    // The page's others: #12, its ticket and the first commit, by the hour they fall in.
    let page = flottille_window::done::PAGE;
    assert!((page - 3..=page).contains(&drawn(cx)), "{}", drawn(cx));
    cx.simulate_resize(size(px(1280.), px(6000.)));
    click(&shell, cx, "done-more");
    until(&shell, cx, "all of them", |cx| drawn(cx) == 80);
    assert!(!present(cx, "done-more"));
}

/// An answer of the daemon: a day of `count` lines each, the last first drawn, read `minutes` ago.
fn answer(days: &[(&str, usize)], minutes: u64) -> Value {
    let now = u64::try_from(jiff::Timestamp::now().as_millisecond()).unwrap();
    let groups: Vec<Value> = days
        .iter()
        .map(|(day, count)| {
            let lines: Vec<Value> = (0..*count)
                .map(|n| {
                    json!({"id": format!("{day}-{n}"), "kind": "commit", "day": day,
                        "what": format!("Work {n}"), "project": "app"})
                })
                .collect();
            json!({"key": day, "name": day, "url": null, "lines": lines})
        })
        .collect();
    json!({"projects": ["app"], "said": "some work", "nothing": null, "markdown": "# Done",
        "read_at": now - minutes * 60_000, "groups": groups, "people": [], "apart": [],
        "not_read": []})
}

/// Gives the tab `said` for its last read.
fn told(shell: &Entity<Shell>, cx: &mut VisualTestContext, said: Result<Value, String>) {
    tab(shell, cx).update_in(cx, |tab, _, cx| {
        let asked = tab.asked();
        tab.answered(asked, said, cx);
    });
    settle(cx);
}

#[gpui_kit::test]
fn a_folded_group_takes_none_of_the_page(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = done_tab(&user, cx);
    shows(&shell, cx, &row(12), "#12");
    cx.simulate_resize(size(px(1280.), px(9000.)));
    let days = [("2026-12-01", 10), ("2026-12-02", 30), ("2026-12-03", 60)];
    told(&shell, cx, Ok(answer(&days, 0)));
    let line = |day: &str, n: usize| format!("done-line-{day}-{n}");
    assert!(present(cx, &line("2026-12-03", 49)));
    assert!(!present(cx, &line("2026-12-03", 50)));
    assert!(!present(cx, "done-group-2026-12-02"), "past the page");

    // Folded, its lines are given back to the days after it.
    click(&shell, cx, "done-group-2026-12-03");
    settle(cx);
    assert!(present(cx, &line("2026-12-02", 29)));
    assert!(present(cx, &line("2026-12-01", 9)));
    assert!(!present(cx, &line("2026-12-03", 0)));
    assert!(!present(cx, "done-more"), "nothing more is to be seen");

    // Unfolded, it is as it was, and more is drawn a page at a time, never while a read runs.
    click(&shell, cx, "done-group-2026-12-03");
    settle(cx);
    assert!(present(cx, &line("2026-12-03", 49)));
    let tab = tab(&shell, cx);
    tab.update_in(cx, |tab, _, cx| {
        tab.read(false, cx);
        for _ in 0..5 {
            tab.load_more(cx);
        }
    });
    told(&shell, cx, Ok(answer(&days, 0)));
    assert!(!present(cx, &line("2026-12-03", 50)), "a page, again");
}

#[gpui_kit::test]
fn what_is_kept_says_its_age_beside_check_again(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = done_tab(&user, cx);
    shows(&shell, cx, &row(12), "#12");
    assert!(!present(cx, "done-age"), "just read");
    told(&shell, cx, Ok(answer(&[("2026-12-01", 1)], 3)));
    assert_eq!(label(cx, "done-age").as_deref(), Some("Read 3m ago"));
}

#[gpui_kit::test]
fn a_read_whose_place_was_taken_is_asked_once_more(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = done_tab(&user, cx);
    shows(&shell, cx, &row(12), "#12");
    let tab = tab(&shell, cx);
    let asked = |cx: &mut VisualTestContext| tab.read_with(cx, |tab, _| tab.asked());
    let first = asked(cx);
    let taken = || Err("another read took its place".to_owned());
    tab.update_in(cx, |tab, _, cx| {
        tab.answered(first.clone(), taken(), cx);
        let second = tab.asked();
        assert_ne!(second, first);
        tab.answered(second.clone(), taken(), cx);
        assert_eq!(tab.asked(), second, "once");
    });
    settle(cx);
    assert!(present(cx, "done-problem"));
}

#[gpui_kit::test]
fn the_dates_are_kept_before_one_is_changed(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = done_tab(&user, cx);
    shows(&shell, cx, &row(12), "#12");
    click(&shell, cx, "done-period-dates");
    until(&shell, cx, "the fields", |cx| present(cx, "done-from-box"));
    click(&shell, cx, "settings");
    until(&shell, cx, "the settings", |cx| !present(cx, "done-tab"));
    click(&shell, cx, "project-app");
    click(&shell, cx, "project-tabs-done");
    until(&shell, cx, "the fields again", |cx| {
        present(cx, "done-from-box")
    });
}

#[gpui_kit::test]
fn a_session_of_what_was_done_behind_a_bot_opens_in_its_place(cx: &mut TestAppContext) {
    let user = user();
    let opened = user.received_requests("session/new").len();
    let run = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "Add the export"}),
        )
        .unwrap();
    let (url, authorization) = common::mcp::server_of(&user, opened);
    let said = common::mcp::Mcp::initialize(&url, &authorization)
        .call("report", json!({"text": "The export is in."}));
    assert!(!said.error, "{}", said.text);
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "default": true, "scope": ["app"]}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    click(&shell, cx, "bot-menu");
    click(&shell, cx, "bot-menu-done");
    let id = run["agent"]["id"].as_str().unwrap();
    click(&shell, cx, &format!("done-line-session:{id}"));
    gone(&shell, cx, "done-tab");
    until(&shell, cx, "the session's page", |cx| {
        shell.read_with(cx, |shell, cx| {
            let page = shell.main().read(cx).session_page().cloned();
            page.is_some_and(|page| page.read(cx).id() == id)
        })
    });
}

#[gpui_kit::test]
fn a_long_title_stays_in_a_narrow_window(cx: &mut TestAppContext) {
    let user = user();
    let mut long = script();
    long["pulls"]["acme/app"]["feat/export"]["title"] =
        json!("Write the invoices of every shop as one file ".repeat(6));
    user.gh_script(long);
    let (shell, cx) = done_tab(&user, cx);
    cx.simulate_resize(size(px(480.), px(1600.)));
    settle(cx);
    shows(&shell, cx, &row(12), "#12 Write the invoices");
    for id in [row(12), "done-totals".to_owned(), "done-person".to_owned()] {
        let bounds = cx.update(|window, _| window.find(id.clone()).bounds());
        let right = f32::from(bounds.origin.x + bounds.size.width);
        assert!(right <= 480., "{id} ends at {right}");
    }
}

#[gpui_kit::test]
fn what_could_not_be_read_is_said_in_the_tab(cx: &mut TestAppContext) {
    let user = user();
    let mut script = script();
    script["fail"] = json!({"acme/app": "HTTP 502: Bad Gateway"});
    user.gh_script(script);
    let (shell, cx) = done_tab(&user, cx);
    shows(&shell, cx, "done-missing", "Pull requests");
    shows(&shell, cx, "done-missing", "GitHub did not answer (502)");
    // Nothing found is not nothing done, and no total says it twice.
    shows(
        &shell,
        cx,
        "done-nothing",
        "Nothing was found in what could be read.",
    );
    gone(&shell, cx, "done-totals");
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
    until(&shell, cx, "the line names the filter", |cx| {
        cx.update(|window, _| window.try_find("project-items-empty").is_some())
    });
    shows(
        &shell,
        cx,
        "project-items-empty",
        "merged in the last 7 days",
    );
    // "Mine" takes the author's place: never both.
    click(&shell, cx, "project-items-merged");
    click(&shell, cx, "project-items-merged-any");
    click(&shell, cx, "project-items-author");
    click(&shell, cx, "project-items-author-maya");
    click(&shell, cx, "project-items-mine");
    until(&shell, cx, "the user's own", |cx| {
        listed(cx, &shell) == ["13"]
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

/// Where no merge date is known (Bitbucket Cloud's list says none), the filter is not offered.
#[gpui_kit::test]
fn the_merge_s_filter_is_offered_where_a_date_is_known(cx: &mut TestAppContext) {
    let user = user();
    let mut undated = script();
    for branch in ["feat/export", "feat/login"] {
        undated["pulls"]["acme/app"][branch]["mergedAt"] = Value::Null;
    }
    user.gh_script(undated);
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    click(&shell, cx, "project-app");
    click(&shell, cx, "project-tabs-pulls");
    click(&shell, cx, "project-items-state-closed");
    until(&shell, cx, "the lists", |cx| {
        present(cx, "project-items-author")
    });
    settle(cx);
    assert!(!present(cx, "project-items-merged"));
}

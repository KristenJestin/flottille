//! The usage on the page of the settings (#2707, `docs/usage.md`): how much, when, who for and what
//! cost the most, a chart one goes into, and lists that add up to the total. In front of a real
//! daemon in temporary folders, its turns rows written in its store, on GPUI's test platform, and
//! with an accessibility client attached (`kit_common::client`). No window opens on a screen.

use crate::common::User;
use crate::kit_common::client::Client;
use crate::kit_common::pictured;

use std::sync::Arc;
use std::time::{Duration, Instant};

use flottille_window::Shell;
use flottille_window::settings::frame::SettingsAsPage;
use flottille_window::shell::Selection;
use gpui_design_system::omarchy::Environment;
use gpui_kit::accesskit::Action as Asked;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext as _, Entity, Role, TestAppContext, VisualTestContext, px, size};
use jiff::civil::Date;
use jiff::{Timestamp, ToSpan as _, Zoned};
use serde_json::{Value, json};

/// A user with the project `app`, whose agents are the fake one.
fn user() -> User {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

/// A turn as the daemon records one.
#[derive(Clone)]
struct Turn {
    at: Timestamp,
    project: &'static str,
    workspace: Option<&'static str>,
    session: String,
    model: Option<&'static str>,
    purpose: Option<&'static str>,
    account: Option<&'static str>,
    /// Empty for none, `None` when it was not recorded.
    bot: Option<String>,
    input: u64,
    cache_read: u64,
}

fn turn(at: Timestamp, input: u64) -> Turn {
    Turn {
        at,
        project: "app",
        workspace: None,
        session: "s1".to_owned(),
        model: Some("claude-opus-5-5"),
        purpose: Some("session"),
        account: Some("Work"),
        bot: Some(String::new()),
        input,
        cache_read: 0,
    }
}

fn record(user: &User, turns: &[Turn]) {
    let mut store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    let writing = store.transaction().unwrap();
    for turn in turns {
        let at = turn.at.as_millisecond();
        writing
            .prepare_cached(
                "INSERT INTO turn_usage (agent, title, session, project, workspace, provider, \
                 role, model, started_at, ended_at, stop_reason, input, output, cache_read, \
                 cache_write, purpose, account, bot, filled_instructions, filled_files, \
                 filled_tools, filled_replies, filled_compaction) \
                 VALUES (?1, 'Draw the map', ?1, ?2, ?3, 'claude', 'lead', ?4, ?5, ?6, \
                 'end_turn', ?7, 0, ?8, 0, ?9, ?10, ?11, 1, 3, 1, 0, 0)",
            )
            .unwrap()
            .execute(rusqlite::params![
                turn.session,
                turn.project,
                turn.workspace,
                turn.model,
                at,
                at + 1000,
                turn.input,
                turn.cache_read,
                turn.purpose,
                turn.account,
                turn.bot,
            ])
            .unwrap();
    }
    writing.commit().unwrap();
}

/// Noon of the day `days` before today, on this machine as the daemon reads it.
fn days_ago(days: i64) -> Timestamp {
    let day = Zoned::now().date().checked_sub(days.days()).unwrap();
    day.at(12, 0, 0, 0)
        .to_zoned(jiff::tz::TimeZone::system())
        .unwrap()
        .timestamp()
}

fn day_of(at: Timestamp) -> Date {
    at.to_zoned(jiff::tz::TimeZone::system()).date()
}

/// The Monday of its week.
fn monday(at: Timestamp) -> Date {
    let day = day_of(at);
    let since = i64::from(day.weekday().to_monday_zero_offset());
    day.checked_sub(since.days()).unwrap()
}

fn hour_key(at: Timestamp) -> String {
    let at = at.to_zoned(jiff::tz::TimeZone::system());
    at.strftime("%Y-%m-%dT%H:00%:z").to_string()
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

fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for _ in 0..60 {
        step(shell, cx);
    }
}

fn click(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) {
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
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

/// The window on the page of the settings, its usage read.
fn on_usage<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| {
        flottille_window::init_with(env, cx);
        cx.set_global(SettingsAsPage(true));
    });
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    // Inside gpui-kit's root, as `flottille window` opens it: Tab is its.
    let mut shell = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let made = cx.new(|cx| Shell::new_polled(connect, window, cx));
        shell = Some(made.clone());
        gpui_kit::base::Root::new(made, window, cx)
    });
    let shell = shell.unwrap();
    // High enough for the whole of it.
    cx.simulate_resize(size(px(1440.), px(3000.)));
    until(&shell, cx, "the daemon is read", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).read())
    });
    click(&shell, "settings", cx);
    click(&shell, "settings-subject-usage", cx);
    until(&shell, cx, "the usage is read", |cx| {
        ["used-total", "used-nothing", "used-nothing-yet"]
            .iter()
            .any(|id| present(cx, id))
    });
    settle(&shell, cx);
    (shell, cx)
}

/// The whole tokens a line says: `1,234 tokens, 29%`.
fn tokens_of(cx: &mut VisualTestContext, line: &str) -> u64 {
    let said = label(cx, &format!("{line}-value")).unwrap_or_else(|| panic!("no line {line}"));
    let (tokens, _) = said.split_once(' ').unwrap();
    tokens.replace(',', "").parse().unwrap()
}

/// Waits until the figure at the top is `figure`.
fn total_is(shell: &Entity<Shell>, cx: &mut VisualTestContext, figure: &str) {
    until(shell, cx, &format!("{figure} is the total"), |cx| {
        label(cx, "used-total").as_deref() == Some(figure)
    });
    settle(shell, cx);
}

#[gpui_kit::test]
fn no_turn_yet_says_what_will_be_counted(cx: &mut TestAppContext) {
    let user = user();
    let (_shell, cx) = on_usage(&user, cx);

    assert_eq!(
        label(cx, "used-nothing-yet-title").as_deref(),
        Some("Nothing yet")
    );
    // There is nothing to choose, nor a list with nothing in it.
    for id in ["used-period", "used-chart", "used-lists", "used-filled"] {
        assert!(!present(cx, id), "{id}");
    }
}

#[gpui_kit::test]
fn a_period_with_no_turn_is_not_a_machine_that_never_worked(cx: &mut TestAppContext) {
    let user = user();
    record(&user, &[turn(days_ago(80), 500)]);
    let (shell, cx) = on_usage(&user, cx);

    assert_eq!(
        label(cx, "used-nothing-title").as_deref(),
        Some("Nobody worked then")
    );
    click(&shell, "used-period-90", cx);
    total_is(&shell, cx, "500");
    assert!(!present(cx, "used-nothing"));
}

#[gpui_kit::test]
fn one_day_is_read_by_its_hours(cx: &mut TestAppContext) {
    let user = user();
    let now = Timestamp::now();
    record(&user, &[turn(now, 3_000), turn(days_ago(1), 6_000)]);
    let (shell, cx) = on_usage(&user, cx);
    total_is(&shell, cx, "9k");
    // By the day, over thirty days: since the first turn ever.
    let today = day_of(now).to_string();
    assert!(present(cx, &format!("used-bar-{today}")));
    assert!(present(cx, "used-total-line"));

    click(&shell, "used-period-today", cx);
    total_is(&shell, cx, "3k");
    let bar = label(cx, &format!("used-bar-{}", hour_key(now))).unwrap();
    assert!(bar.ends_with(": 3k tokens"), "{bar}");
    assert_eq!(
        label(cx, "used-total-line").as_deref(),
        Some("So far, 50% less than the day before")
    );
    // A day has only its hours: nothing to choose, and no week to say.
    assert!(!present(cx, "used-grain"));
    assert!(!present(cx, "used-weeks"));
}

/// A thousand turns over a year.
fn a_year() -> Vec<Turn> {
    (0..1_000)
        .map(|n| turn(days_ago(1 + n * 364 / 1_000), 1_000))
        .collect()
}

#[gpui_kit::test]
fn a_year_of_turns_is_asked_once_for_each_period(cx: &mut TestAppContext) {
    let user = user();
    record(&user, &a_year());
    let stats = |days: i64| -> f64 {
        let since = day_of(days_ago(days - 1))
            .to_zoned(jiff::tz::TimeZone::system())
            .unwrap();
        let since = since.timestamp().as_millisecond();
        let stats = user.call("usage.stats", json!({"since": since})).unwrap();
        stats["total"]["weighted"].as_f64().unwrap()
    };
    let figure = |days: i64| format!("{:.0}k", stats(days) / 1e3);
    let (shell, cx) = on_usage(&user, cx);
    let readings = |cx: &mut VisualTestContext| {
        shell.update(cx, |s, cx| {
            let page = s.main().read(cx).settings_page().unwrap().clone();
            let usage = page.read(cx).usage().clone();
            let usage = usage.update(cx, |usage, cx| usage.page(cx));
            usage.read(cx).readings()
        })
    };
    total_is(&shell, cx, &figure(30));
    let first = readings(cx);

    click(&shell, "used-period-90", cx);
    total_is(&shell, cx, &figure(90));
    assert_eq!(readings(cx), first + 1);
    // Ninety days are said by their weeks, which are all there.
    assert!(present(cx, &format!("used-bar-{}", monday(days_ago(1)))));

    // Back to a period that was read: it is there, and nothing is asked.
    click(&shell, "used-period-30", cx);
    total_is(&shell, cx, &figure(30));
    assert_eq!(readings(cx), first + 1);

    // By the hour, two thousand bars: those in sight are drawn, the latest first.
    click(&shell, "used-period-90", cx);
    click(&shell, "used-grain-hour", cx);
    until(&shell, cx, "the hours are read", |cx| {
        present(cx, &format!("used-bar-{}", hour_key(days_ago(1))))
    });
    assert!(!present(
        cx,
        &format!("used-bar-{}", hour_key(days_ago(80)))
    ));
}

/// Turns of every kind: of a bot, of none, of one not recorded, in no project, whose model, purpose
/// or account was not recorded, with cache reads whose weight is a part of a token.
fn mixed() -> Vec<Turn> {
    let at = days_ago(1);
    let base = turn(at, 1_000);
    vec![
        Turn {
            bot: Some("b1".to_owned()),
            session: "b1".to_owned(),
            cache_read: 3,
            ..base.clone()
        },
        Turn {
            bot: Some("b2".to_owned()),
            session: "s2".to_owned(),
            project: "gone",
            input: 250,
            cache_read: 7,
            ..base.clone()
        },
        Turn {
            bot: None,
            purpose: None,
            account: None,
            model: None,
            input: 33,
            cache_read: 14,
            ..base.clone()
        },
        Turn {
            project: "",
            purpose: Some("judge"),
            account: Some(""),
            model: Some("claude-haiku-5-5"),
            input: 7,
            cache_read: 2,
            ..base
        },
    ]
}

#[gpui_kit::test]
fn each_list_adds_up_to_the_total_to_the_last_token(cx: &mut TestAppContext) {
    let user = user();
    record(&user, &mixed());
    let stats = user
        .call(
            "usage.stats",
            json!({"also": ["bot", "project", "purpose", "model", "account"]}),
        )
        .unwrap();
    let total = stats["total"]["weighted"].as_f64().unwrap().round() as u64;
    assert_eq!(total, 1_293, "{stats}");
    let (shell, cx) = on_usage(&user, cx);

    for by in ["bot", "project", "purpose", "model", "account"] {
        click(&shell, &format!("used-by-{by}"), cx);
        let mut sum = 0;
        for group in stats["also"][by].as_array().unwrap() {
            let key = match group["key"].as_str().unwrap() {
                "" => "none",
                key => key,
            };
            sum += tokens_of(cx, &format!("used-{by}-{key}"));
        }
        assert_eq!(sum, total, "by {by}");
    }
    let filled: u64 = ["files", "tools", "instructions", "unknown", "replies"]
        .iter()
        .map(|key| format!("used-filled-{key}"))
        .filter(|line| cx.update(|window, _| window.try_find(line.clone()).is_some()))
        .collect::<Vec<_>>()
        .iter()
        .map(|line| tokens_of(cx, line))
        .sum();
    assert_eq!(filled, total, "what fills their head");

    // What cannot be given to one has a line of its own, by its name.
    click(&shell, "used-by-bot", cx);
    assert_eq!(
        label(cx, "used-bot-none").as_deref(),
        Some("Your own sessions")
    );
    assert_eq!(
        label(cx, "used-bot-unknown").as_deref(),
        Some("Not recorded")
    );
    click(&shell, "used-by-project", cx);
    assert_eq!(
        label(cx, "used-project-none").as_deref(),
        Some("In no project")
    );
}

#[gpui_kit::test]
fn a_click_goes_in_and_the_way_back_leads_out(cx: &mut TestAppContext) {
    let user = user();
    let (one, other) = (days_ago(8), days_ago(9));
    let evening = one.checked_add(6.hours()).unwrap();
    record(
        &user,
        &[turn(one, 1_000), turn(evening, 3_000), turn(other, 5_000)],
    );
    let (shell, cx) = on_usage(&user, cx);
    total_is(&shell, cx, "9k");

    // A day, by its hours.
    click(&shell, &format!("used-bar-{}", day_of(one)), cx);
    total_is(&shell, cx, "4k");
    assert_eq!(label(cx, "used-back").as_deref(), Some("30 days"));
    assert_eq!(
        label(cx, "used-total-line").as_deref(),
        Some("20% less than the day before")
    );
    assert!(!present(cx, "used-period"));

    // One of its hours, in the chart of the whole day.
    click(&shell, &format!("used-bar-{}", hour_key(evening)), cx);
    total_is(&shell, cx, "3k");
    assert_eq!(
        label(cx, "used-total-line").as_deref(),
        Some("75% of that day")
    );
    assert_eq!(
        label(cx, "used-at-work-line").as_deref(),
        Some("Your own sessions")
    );
    assert!(present(cx, &format!("used-bar-{}", hour_key(one))));

    // Again: the whole day. Then the day before, and out.
    click(&shell, &format!("used-bar-{}", hour_key(evening)), cx);
    total_is(&shell, cx, "4k");
    click(&shell, "used-before", cx);
    total_is(&shell, cx, "5k");
    click(&shell, "used-back", cx);
    total_is(&shell, cx, "9k");
    assert!(present(cx, "used-period"));

    // By the week: its days, then a day of it, whose way back is the week.
    click(&shell, "used-grain-week", cx);
    let day = day_of(one);
    click(&shell, &format!("used-bar-{}", monday(one)), cx);
    assert!(label(cx, "used-when").unwrap().starts_with("Week of "));
    // The week's own days are asked of the daemon as it is gone into.
    until(&shell, cx, "the days of the week", |cx| {
        present(cx, &format!("used-bar-{day}"))
    });
    settle(&shell, cx);
    click(&shell, &format!("used-bar-{day}"), cx);
    total_is(&shell, cx, "4k");
    assert!(label(cx, "used-back").unwrap().starts_with("Week of "));
}

#[gpui_kit::test]
fn the_chart_is_read_and_gone_into_by_keyboard(cx: &mut TestAppContext) {
    let user = user();
    let (first, last) = (days_ago(20), days_ago(2));
    record(&user, &[turn(first, 1_000), turn(last, 2_000)]);
    let (shell, cx) = on_usage(&user, cx);
    total_is(&shell, cx, "3k");

    let focused = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.find("used-chart").focused()) == Some(true)
    };
    for _ in 0..60 {
        if focused(cx) {
            break;
        }
        cx.update(|window, cx| window.press("tab", cx));
        step(&shell, cx);
    }
    assert!(focused(cx), "Tab never reaches the chart");
    // It opens on the latest: its words are shown. The arrows skip the days with nothing.
    let tip = |cx: &mut VisualTestContext| label(cx, "used-tip").unwrap_or_default();
    settle(&shell, cx);
    let day = |at: Timestamp| day_of(at).day().to_string();
    assert!(tip(cx).contains(&day(last)), "{}", tip(cx));
    cx.update(|window, cx| window.press("left", cx));
    settle(&shell, cx);
    assert!(tip(cx).contains(&day(first)), "{}", tip(cx));
    cx.update(|window, cx| window.press("end", cx));
    step(&shell, cx);
    cx.update(|window, cx| window.press("home", cx));
    settle(&shell, cx);
    assert!(tip(cx).contains(&day(first)), "{}", tip(cx));

    cx.update(|window, cx| window.press("enter", cx));
    total_is(&shell, cx, "1k");
    assert!(present(cx, &format!("used-bar-{}", hour_key(first))));
}

#[test]
fn the_chart_is_read_by_a_screen_reader() {
    let user = user();
    let (first, last) = (days_ago(20), days_ago(2));
    record(&user, &[turn(first, 1_000), turn(last, 2_000)]);
    let client = Client::attached_with(&user, |cx| cx.set_global(SettingsAsPage(true)));
    let shell = client.shell.clone();
    client.update(|window, cx| {
        shell.update(cx, |s, cx| s.open(Selection::Settings, window, cx));
    });
    let row = |c: &Client| {
        let mut nodes = c.nodes().into_iter();
        nodes.find(|found| found.name == "Usage" && found.node.supports_action(Asked::Click))
    };
    client.until("the subjects", |c| row(c).is_some());
    client.ask(&row(&client).unwrap(), Asked::Click, None);
    let chart = "Tokens used, By day: 30 days";
    client.until("the chart", |c| c.try_find(Role::Group, chart).is_some());
    client.settle();

    // Each day that has something is a button that says its date and its figure.
    let chart = client.find(Role::Group, chart);
    let mut bars: Vec<String> = (client.under(&chart).iter())
        .filter(|found| found.node.role() == Role::Button)
        .map(|found| found.name.clone())
        .collect();
    assert_eq!(bars.len(), 2, "{bars:?}");
    // `under` says the last first.
    bars.reverse();
    let day = |at: Timestamp| format!(" {} ", day_of(at).day());
    assert!(bars[0].contains(&day(first)) && bars[0].ends_with(": 1k tokens"));
    assert!(bars[1].contains(&day(last)) && bars[1].ends_with(": 2k tokens"));
    // The keyboard on the chart is on one of them.
    client.ask(&chart, Asked::Focus, None);
    assert_eq!(client.focused(), (Role::Button, bars[1].clone()));

    // A client's click goes in as a pointer's does.
    client.click(Role::Button, &bars[0]);
    client.until("the day", |c| {
        c.nodes().iter().any(|found| found.name == "1k")
    });
}

#[gpui_kit::test]
fn a_bot_s_line_opens_the_bot(cx: &mut TestAppContext) {
    let user = user();
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full"}),
        )
        .unwrap();
    let bot = made["bot"]["id"].as_str().unwrap().to_owned();
    record(
        &user,
        &[
            Turn {
                bot: Some(bot.clone()),
                session: bot.clone(),
                ..turn(days_ago(1), 100)
            },
            Turn {
                bot: Some(bot.clone()),
                ..turn(days_ago(1), 200)
            },
        ],
    );
    let (shell, cx) = on_usage(&user, cx);

    let line = format!("used-bot-{bot}");
    assert_eq!(label(cx, &line).as_deref(), Some("Ada"));
    // With what it launched, its own conversation left out.
    assert_eq!(
        label(cx, &format!("{line}-line")).as_deref(),
        Some("1 session")
    );
    click(&shell, &line, cx);
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Bot(bot))
    );
}

#[gpui_kit::test]
fn a_costly_task_unfolds_on_why_and_opens_its_session(cx: &mut TestAppContext) {
    let user = user();
    let task = Turn {
        workspace: Some("map"),
        ..turn(days_ago(3), 4_000)
    };
    record(&user, &[task]);
    let (shell, cx) = on_usage(&user, cx);

    let task = "used-task-app-map";
    assert_eq!(label(cx, task).as_deref(), Some("Draw the map"));
    assert!(!present(cx, &format!("{task}-why")));
    click(&shell, task, cx);
    // 3 of 5 parts of its context were files.
    assert_eq!(
        label(cx, &format!("{task}-why")).as_deref(),
        Some("The files it read filled 60% of it.")
    );
    assert_eq!(
        label(cx, &format!("{task}-fact-0")).as_deref(),
        Some("1 turn")
    );
    click(&shell, &format!("{task}-open"), cx);
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Session("s1".to_owned()))
    );
}

#[gpui_kit::test]
fn the_weeks_found_by_their_name_of_before_unfold(cx: &mut TestAppContext) {
    let user = user();
    record(
        &user,
        &[turn(days_ago(1), 2_000), turn(days_ago(12), 1_000)],
    );
    let (shell, cx) = on_usage(&user, cx);
    click(&shell, "used-period-7", cx);
    total_is(&shell, cx, "2k");
    assert!(!present(cx, "used-weeks"));

    click(&shell, "settings-search", cx);
    cx.simulate_input("weekly trend");
    settle(&shell, cx);
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the weeks unfold", |cx| {
        label(cx, &format!("used-week-{}", monday(days_ago(1))))
            .is_some_and(|said| said.contains("Tokens: "))
    });
    assert_eq!(
        label(cx, "used-none-refused").as_deref(),
        Some("None was, over this period.")
    );
}

#[gpui_kit::test]
fn one_project_s_usage_is_its_own(cx: &mut TestAppContext) {
    let user = user();
    let other = Turn {
        project: "gone",
        ..turn(days_ago(1), 5_000)
    };
    record(&user, &[turn(days_ago(1), 2_000), other]);
    let stats: Value = user.call("usage.stats", json!({"project": "app"})).unwrap();
    assert_eq!(stats["total"]["weighted"], 2_000.0);
    let (shell, cx) = on_usage(&user, cx);
    total_is(&shell, cx, "7k");

    assert_eq!(pictured(cx, "used-project-leading"), None, "all of them");
    click(&shell, "used-project", cx);
    let app = Some("project:app".to_owned());
    assert_eq!(pictured(cx, "used-project-project-app-leading"), app);
    click(&shell, "used-project-project-app", cx);
    total_is(&shell, cx, "2k");
    assert_eq!(
        pictured(cx, "used-project-leading"),
        app,
        "the same, closed"
    );
    // There is no split of one project by project.
    assert!(!present(cx, "used-by-project"));
    assert!(present(cx, "used-by-bot"));
}

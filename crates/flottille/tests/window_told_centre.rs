//! A bot's messages in the notification centre (#2109): what the user reads as it arrives is not
//! notified, a bot's messages are one line of the bell whose click opens its page at the oldest
//! one unread, what was read a day ago leaves, the bell draws what waits and a few read groups
//! with "Show earlier" for the rest, and it opens at once however many notifications it keeps.
//! On GPUI's test platform in front of a real daemon whose agent is the fake ACP agent, with a
//! throwaway user. No window opens on a screen.

use crate::common;
use crate::window_notifications::{bell_count, has, label, settle, until};

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_core::notification::New;
use flottille_core::store::{Store, now_ms};
use flottille_window::Shell;
use flottille_window::session::SessionPage;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// A message as a bot writes one: bold, a trailing colon, a list, code.
const TOLD: &str = "**ABC-12 – Export ready:**\n\n- the `csv` file\n- *its* columns named\n";

/// A question a bot asks, in Markdown.
const QUESTION: &str = "Merge **ABC-12** into `main` now?";

fn user() -> User {
    let user = User::with_fake_agent();
    let tell = |text: String| json!({"mcp": {"tool": "tell", "arguments": {"text": text}}});
    let mut ten: Vec<Value> = (1..=10).map(|n| tell(format!("Step {n} done."))).collect();
    ten.push(json!({"say": "Told the user."}));
    user.fake_script(json!({"turns": [
        {"when": "ten steps", "do": ten},
        {"when": "status", "do": [tell(TOLD.into()), {"say": "Told the user."}]},
        {"when": "which branch", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": QUESTION}}},
            {"say": "Asked the user."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The bot Ada: its id. `default` opens its page when the window starts.
fn bot(user: &User, default: bool) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full",
                "default": default}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

fn told_rows(user: &User) -> Vec<Value> {
    user.call("notifications.list", json!({})).unwrap()["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] == "told")
        .cloned()
        .collect()
}

/// Sends the bot `message`, and waits until the centre keeps `count` of its messages in all.
fn tell(user: &User, bot: &str, message: &str, count: usize) {
    user.call("bot.send", json!({"bot": bot, "message": message}))
        .unwrap();
    eventually("the bot told the user", || told_rows(user).len() >= count);
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1440.), px(900.)));
    (shell, cx)
}

fn open_bell(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click("bell", cx));
    settle(cx);
}

/// Rows written straight into the daemon's store, as many sessions' failures: `read` ones read
/// at their time, each `at` the time given.
fn kept(user: &User, rows: impl IntoIterator<Item = (String, u64, bool)>) {
    let store = Store::open(&user.path("state/flottille/flottille.db")).unwrap();
    for (n, (session, at, read)) in rows.into_iter().enumerate() {
        let id = store
            .add_notification(&New {
                at,
                kind: "failure".into(),
                source: format!("test:{session}:{n}"),
                session: Some(session),
                project: Some("app".into()),
                workspace: None,
                title: "Failed".into(),
                excerpt: format!("Step {n} broke"),
            })
            .unwrap()
            .unwrap();
        if read {
            store
                .read_notifications(flottille_core::notification::Which::Ids(&[id]), at)
                .unwrap();
        }
    }
}

#[gpui_kit::test]
fn a_told_message_to_a_bot_whose_page_is_in_front_adds_nothing_unread(cx: &mut TestAppContext) {
    let user = user();
    let bot = bot(&user, true);
    let (shell, cx) = window(&user, cx);
    cx.update(|window, _| window.activate_window());
    until(&shell, cx, "the bot's page is in front", |cx| {
        shell.read_with(cx, |shell, _| {
            shell.selected() == Some(&flottille_window::shell::Selection::Bot(bot.clone()))
        })
    });
    // The user is at it: any input says so.
    let middle = cx.update(|window, _| window.find("sidebar").bounds().center());
    cx.simulate_event(gpui_kit::ScrollWheelEvent {
        position: middle,
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-20.))),
        ..Default::default()
    });
    eventually("the daemon knows it", || {
        let window = &user.call("notifications.status", json!({})).unwrap()["window"];
        window["focused"] == true && window["session"] == bot.as_str() && window["active"] == true
    });

    tell(&user, &bot, "status", 1);

    assert!(told_rows(&user)[0]["read_at"].is_number());
    until(&shell, cx, "the bell has the row", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().bell.is_empty())
    });
    assert_eq!(bell_count(&shell, cx), 0, "nothing unread");
}

#[gpui_kit::test]
fn ten_told_messages_make_one_line_of_the_bell(cx: &mut TestAppContext) {
    let user = user();
    let bot = bot(&user, false);
    tell(&user, &bot, "ten steps", 10);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bell counts the ten", |cx| {
        bell_count(&shell, cx) == 10
    });
    open_bell(cx);

    let order = shell.read_with(cx, |s, cx| s.bell_list().read(cx).order());
    assert_eq!(
        order,
        [format!("bell-group-{bot}"), format!("bell-told-{bot}")],
        "the bot's heading, then one line for its messages"
    );
    assert_eq!(
        label(format!("bell-told-{bot}"), cx).as_deref(),
        Some("10 messages")
    );
    assert_eq!(
        label(format!("bell-told-{bot}-line"), cx).as_deref(),
        Some("Step 10 done."),
        "its newest's words"
    );
    assert!(has(format!("bell-told-{bot}-time"), cx), "and when");
}

#[gpui_kit::test]
fn a_click_on_a_bots_line_opens_its_page_at_the_oldest_unread_message(cx: &mut TestAppContext) {
    let user = user();
    let bot = bot(&user, false);
    tell(&user, &bot, "ten steps", 10);
    let rows = told_rows(&user);
    // The first three were read before: the oldest unread is the fourth.
    let read: Vec<Value> = rows[..3].iter().map(|row| row["id"].clone()).collect();
    user.call("notifications.read", json!({"ids": read}))
        .unwrap();
    let seq = rows[3]["event"].as_u64().unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bell counts the seven", |cx| {
        bell_count(&shell, cx) == 7
    });
    open_bell(cx);
    assert_eq!(
        label(format!("bell-told-{bot}"), cx).as_deref(),
        Some("7 messages")
    );

    cx.update(|window, cx| window.click(format!("bell-told-{bot}"), cx));

    let page = |cx: &mut VisualTestContext| -> Option<Entity<SessionPage>> {
        shell.read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
    };
    until(&shell, cx, "its page shows the fourth message, lit", |cx| {
        page(cx).is_some_and(|page| {
            page.read_with(cx, |page, cx| {
                let view = page.conversation().read(cx);
                view.row_of(seq)
                    .is_some_and(|at| view.rows()[at].read(cx).is_lit())
            })
        })
    });
    until(&shell, cx, "its messages are read", |cx| {
        bell_count(&shell, cx) == 0
    });
}

#[gpui_kit::test]
fn a_preview_with_markdown_shows_plain_text(cx: &mut TestAppContext) {
    let user = user();
    let bot = bot(&user, false);
    tell(&user, &bot, "status", 1);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bell counts it", |cx| {
        bell_count(&shell, cx) == 1
    });
    open_bell(cx);

    assert_eq!(
        label(format!("bell-told-{bot}-line"), cx).as_deref(),
        Some("ABC-12 – Export ready: the csv file its columns named")
    );
}

#[gpui_kit::test]
fn read_groups_older_than_a_day_are_gone(cx: &mut TestAppContext) {
    let user = user();
    let bot = bot(&user, false);
    let day = 24 * 3_600_000;
    let now = now_ms();
    kept(
        &user,
        [
            ("s-old-read".to_owned(), now - 2 * day, true),
            ("s-old-unread".to_owned(), now - 2 * day, false),
            ("s-new-read".to_owned(), now - day / 2, true),
        ],
    );
    // What the bot tells wakes the keeper, which forgets what is read and old.
    tell(&user, &bot, "status", 1);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bell counts the two unread", |cx| {
        bell_count(&shell, cx) == 2
    });
    open_bell(cx);

    let order = shell.read_with(cx, |s, cx| s.bell_list().read(cx).order());
    assert!(
        order.contains(&"bell-group-s-old-unread".to_owned())
            && order.contains(&"bell-group-s-new-read".to_owned()),
        "{order:?}"
    );
    assert!(
        !order.contains(&"bell-group-s-old-read".to_owned()),
        "{order:?}"
    );
}

#[gpui_kit::test]
fn the_bell_shows_what_waits_then_a_few_read_groups_and_the_rest_on_show_earlier(
    cx: &mut TestAppContext,
) {
    let user = user();
    let now = now_ms();
    kept(
        &user,
        (0..6).map(|n| (format!("s-read-{n}"), now - 60_000 * (n + 1), true)),
    );
    kept(&user, [("s-waits".to_owned(), now - 3_600_000, false)]);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bell counts the one waiting", |cx| {
        bell_count(&shell, cx) == 1
    });
    open_bell(cx);

    let groups = |cx: &mut VisualTestContext| -> Vec<String> {
        shell
            .read_with(cx, |s, cx| s.bell_list().read(cx).order())
            .into_iter()
            .filter(|key| key.starts_with("bell-group-"))
            .collect()
    };
    assert_eq!(
        groups(cx),
        [
            "bell-group-s-waits",
            "bell-group-s-read-0",
            "bell-group-s-read-1",
            "bell-group-s-read-2"
        ]
    );
    assert!(has("bell-earlier", cx), "Show earlier");

    // At the foot of the panel, which scrolls to it.
    let list = cx.update(|window, _| window.find("bell-list").bounds());
    for _ in 0..4 {
        cx.simulate_event(gpui_kit::ScrollWheelEvent {
            position: list.center(),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-400.))),
            ..Default::default()
        });
        settle(cx);
    }
    cx.update(|window, cx| window.click("bell-earlier", cx));
    settle(cx);

    assert_eq!(groups(cx).len(), 7, "{:?}", groups(cx));
    settle(cx);
    assert!(!has("bell-earlier", cx), "nothing left to show");
}

#[gpui_kit::test]
fn opening_the_centre_with_500_notifications_stays_under_the_bound(cx: &mut TestAppContext) {
    let user = user();
    let now = now_ms();
    kept(
        &user,
        (0..500u64).map(|n| (format!("s-{}", n % 50), now - 1_000 * (n + 1), false)),
    );
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bell counts the 500", |cx| {
        bell_count(&shell, cx) == 500
    });
    settle(cx);

    let started = Instant::now();
    open_bell(cx);
    let took = started.elapsed();

    // What fits and a little more is drawn, never the 500 at once.
    let drawn = cx.update(|window, _| {
        window
            .elements()
            .into_iter()
            .filter(|element| match element.path().last() {
                Some(gpui_kit::ElementId::Name(name)) => {
                    name.starts_with("bell-n-") && name.ends_with("-time")
                }
                _ => false,
            })
            .count()
    });
    assert!(drawn > 0 && drawn <= 30, "{drawn} rows drawn");
    assert!(has("bell-earlier", cx), "Show earlier for the rest");
    assert!(
        took < Duration::from_secs(2),
        "the bell took {took:?} to open"
    );
}

/// The window, focused on the bot's page or on none, once the daemon knows it.
fn focused<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx);
    cx.update(|window, _| window.activate_window());
    until(&shell, cx, "the daemon knows the window is focused", |_| {
        user.call("notifications.status", json!({})).unwrap()["window"]["focused"] == true
    });
    settle(cx);
    (shell, cx)
}

#[gpui_kit::test]
fn a_told_message_s_toast_is_titled_by_the_bot_and_says_its_words_without_markdown(
    cx: &mut TestAppContext,
) {
    let user = user();
    let bot = bot(&user, false);
    let (shell, cx) = focused(&user, cx);

    user.call("bot.send", json!({"bot": bot, "message": "status"}))
        .unwrap();

    until(&shell, cx, "the toast", |cx| has("toast-1", cx));
    let said = label("toast-1", cx).unwrap_or_default();
    assert_eq!(
        said, "Ada ABC-12 – Export ready: the csv file its columns named",
        "the bot's name, then its words"
    );
    assert!(!said.contains('*') && !said.contains('`'), "{said}");

    // Its click opens the bot's page.
    cx.update(|window, cx| window.click("toast-1-open", cx));
    until(&shell, cx, "the bot's page", |cx| {
        shell.read_with(cx, |shell, _| {
            shell.selected() == Some(&flottille_window::shell::Selection::Bot(bot.clone()))
        })
    });
}

#[gpui_kit::test]
fn a_bots_question_in_markdown_is_toasted_and_listed_as_plain_words(cx: &mut TestAppContext) {
    let user = user();
    let bot = bot(&user, false);
    let (shell, cx) = focused(&user, cx);

    user.call("bot.send", json!({"bot": bot, "message": "which branch"}))
        .unwrap();

    until(&shell, cx, "the toast", |cx| has("toast-1", cx));
    assert_eq!(
        label("toast-1", cx).as_deref(),
        Some("Asks you a question Merge ABC-12 into main now?")
    );
    let line = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, _| {
            s.snapshot()
                .bell
                .iter()
                .find(|item| item.kind == "question")
                .map(|item| item.detail.clone())
        })
    };
    until(&shell, cx, "the bell has the question", |cx| {
        line(cx).is_some()
    });
    assert_eq!(line(cx).as_deref(), Some("Merge ABC-12 into main now?"));
}

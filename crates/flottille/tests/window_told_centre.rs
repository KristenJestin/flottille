//! A bot's messages in the notification centre (#2109): what the user reads as it arrives is not
//! notified, a message is toasted under the bot's name in plain words, and what was read a day ago
//! leaves. On GPUI's test platform in front of a real daemon whose agent is the fake ACP agent, with
//! a throwaway user. No window opens on a screen.

use crate::common;
use crate::window_notifications::{has, label, settle, unread_count, until};

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_core::notification::New;
use flottille_core::store::{Store, now_ms};
use flottille_window::Shell;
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
    cx.simulate_event(gpui_kit::ScrollEvent {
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
    until(&shell, cx, "the window has the row", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().bell.is_empty())
    });
    assert_eq!(unread_count(&shell, cx), 0, "nothing unread");
}

#[gpui_kit::test]
fn what_was_read_a_day_ago_is_gone(cx: &mut TestAppContext) {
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
    until(&shell, cx, "the window counts the two unread", |cx| {
        unread_count(&shell, cx) == 2
    });

    let kept: Vec<String> = shell.read_with(cx, |s, _| {
        (s.snapshot().bell.iter())
            .filter_map(|item| item.session.clone())
            .collect()
    });
    assert!(
        kept.contains(&"s-old-unread".to_owned()) && kept.contains(&"s-new-read".to_owned()),
        "{kept:?}"
    );
    assert!(!kept.contains(&"s-old-read".to_owned()), "{kept:?}");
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
    until(&shell, cx, "the window has the question", |cx| {
        line(cx).is_some()
    });
    assert_eq!(line(cx).as_deref(), Some("Merge ABC-12 into main now?"));
}

//! What a bot tells the user, notified (#2109): the desktop's notification is titled by the bot
//! with its face as the picture, and says the start of its message, bold and in italics where the
//! server says it draws them (`body-markup`, #2323), else as plain words; a message told while the bot's page is in front of the
//! user is read as it arrives and rings nothing; the centre keeps its words without Markdown, and
//! forgets what was read once it is a day old. A private `dbus-daemon` and a fake notification
//! server on it, a fake audio sink, the fake ACP agent and a throwaway user.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::desktop::{self, Bus, Notifications, Window};
use serde_json::{Value, json};

/// A message as a bot writes one: bold, a trailing colon, a list, code.
const TOLD: &str = "**ABC-12 – Export ready:**\n\n- the `csv` file\n- *its* columns named\n\n\
    ```sh\nmake export\n```\n";

/// What the user reads of it, plain.
const PLAIN: &str = "ABC-12 – Export ready: the csv file its columns named make export";

/// The same for a server that draws the bold and the italics, cut at the same word.
const MARKED: &str =
    "<b>ABC-12 – Export ready:</b> the csv file <i>its</i> columns named make export";

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    let tells = |text: &str| json!({"mcp": {"tool": "tell", "arguments": {"text": text}}});
    let asks = || {
        json!({"mcp": {"tool": "ask", "arguments": {"questions": [
            {"question": "Ship it?", "options": [{"label": "Ship"}, {"label": "Wait"}]}]}}})
    };
    user.fake_script(json!({"turns": [
        {"when": "status", "do": [tells(TOLD), {"say": "Told the user."}]},
        {"when": "finish the export", "do": [tells("Merged."), {"say": "Told the user."}]},
        {"when": "say it bold", "do": [tells("**The report** is checked."), {"say": "Told."}]},
        {"when": "say it slanted", "do": [tells("The *report* is checked."), {"say": "Told."}]},
        {"when": "say it both ways", "do": [
            tells("**The report** is *checked*, ***all of it***."), {"say": "Told."}]},
        {"when": "say the signs", "do": [
            tells("R&D is done: a & b, and 1 < 2."), {"say": "Told."}]},
        {"when": "say the tag", "do": [
            tells("Write `<b>`, `</b>` and `&lt;` in the page."), {"say": "Told."}]},
        {"when": "tell then ask", "do": [tells("Export ready."), asks(), {"say": "Told and asked."}]},
        {"when": "ask then tell", "do": [asks(), tells("Export ready."), {"say": "Asked and told."}]},
        {"when": "just ask", "do": [asks(), {"say": "Asked."}]},
        {"when": "tell twice", "do": [tells("First."), tells("Second."), {"say": "Told."}]},
        {"when": "tell, wait, ask", "do": [
            tells("Export ready."), {"hold": "release"}, asks(), {"say": "Told and asked."}]},
        {"when": "tell then fetch", "do": [
            tells("Export ready."),
            {"mcp": {"tool": "fs_read", "arguments": {"path": "first/.env"}}},
            {"say": "Told, and asked for a file."}]}
    ]}));
    user
}

/// The bot Ada, with a face: its id.
fn bot(user: &User) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"face": {"head": "dome", "colour": "teal"}},
                "mode": "full"}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

/// Sends the bot `message`, and waits for the end of the turn that tells the user.
fn tell(user: &User, bot: &str, message: &str) {
    let before = told_rows(user).len();
    user.call("bot.send", json!({"bot": bot, "message": message}))
        .unwrap();
    eventually("the bot told the user", || told_rows(user).len() > before);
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

struct Desk {
    user: User,
    _bus: Bus,
    server: Notifications,
    bot: String,
}

fn desk(capabilities: &[&str]) -> Option<Desk> {
    let user = user();
    let bus = Bus::start(&user)?;
    let server = Notifications::start(&bus, capabilities);
    // A bot's message rings as a report does, which rings by default.
    desktop::with_fake_audio(&user);
    let bot = bot(&user);
    Some(Desk {
        user,
        _bus: bus,
        server,
        bot,
    })
}

#[test]
fn a_bots_message_is_titled_by_the_bot_and_says_the_plain_start_of_its_text() {
    let Some(desk) = desk(&["actions", "body"]) else {
        return;
    };

    tell(&desk.user, &desk.bot, "status");

    let told = desk.server.wait_for(1);
    let notification = &told[0];
    assert_eq!(notification.summary, "Ada", "{notification:?}");
    // The start of the message, on its own: no Markdown, no line of an empty place.
    assert_eq!(notification.body, PLAIN, "{notification:?}");
    // Its face is its picture.
    let image = notification
        .hints
        .get("image-path")
        .cloned()
        .flatten()
        .unwrap_or_else(|| panic!("no picture: {notification:?}"));
    let file = image.strip_prefix("file://").unwrap();
    let png = std::fs::read(file).unwrap();
    assert!(png.starts_with(b"\x89PNG"), "{image}");
}

#[test]
fn a_notification_s_picture_wears_what_the_bot_wears() {
    use flottille_window::face::{Eyes, Hair, Mark, Still, Style, Temper, Top};
    let Some(desk) = desk(&["actions", "body"]) else {
        return;
    };
    let look = json!({"face": {"head": "dome", "colour": "teal", "eyes": "half", "top": "cook",
        "mark": "whiskers", "temper": "shy", "hair": "curls"}});
    desk.user
        .call("bot.set", json!({"bot": desk.bot, "look": look}))
        .unwrap();

    tell(&desk.user, &desk.bot, "status");

    let told = desk.server.wait_for(1);
    let image = told[0].hints["image-path"].clone().expect("a picture");
    let png = std::fs::read(image.strip_prefix("file://").unwrap()).unwrap();
    let style = Style {
        eyes: Eyes::Half,
        top: Top::Cook,
        mark: Mark::Whiskers,
        hair: Hair::Curls,
        temper: Some(Temper::Shy),
        ..Style::default()
    };
    // In whichever expression it was told.
    let wears = |style: Style| {
        flottille_core::bot::FACE_EXPRESSIONS.iter().any(|shows| {
            let still = Still::named_dressed("dome", "teal", shows, 96, false, style).unwrap();
            still.png().unwrap() == png
        })
    };
    assert!(wears(style), "drawn with all it wears");
    assert!(!wears(Style::default()));
}

/// A server that says it draws plain text only, and one that says it reads markup.
const SERVERS: [&[&str]; 2] = [&["actions", "body"], &["actions", "body", "body-markup"]];

#[test]
fn a_message_s_bold_is_sent_to_a_server_that_draws_it_and_as_plain_words_to_any_other() {
    for (at, capabilities) in SERVERS.into_iter().enumerate() {
        let Some(desk) = desk(capabilities) else {
            return;
        };

        for (count, (asked, said)) in [
            (
                "say it bold",
                ["The report is checked.", "<b>The report</b> is checked."],
            ),
            (
                "say it slanted",
                ["The report is checked.", "The <i>report</i> is checked."],
            ),
            (
                "say it both ways",
                [
                    "The report is checked, all of it.",
                    "<b>The report</b> is <i>checked</i>, <b><i>all of it</i></b>.",
                ],
            ),
            ("status", [PLAIN, MARKED]),
        ]
        .into_iter()
        .enumerate()
        {
            tell(&desk.user, &desk.bot, asked);
            let told = desk.server.wait_for(count + 1);
            assert_eq!(
                told[count].body, said[at],
                "{capabilities:?}: {:?}",
                told[count]
            );
        }
    }
}

#[test]
fn an_ampersand_and_a_lone_less_than_are_escaped_only_for_a_server_that_reads_markup() {
    for (capabilities, said) in SERVERS.into_iter().zip([
        "R&D is done: a & b, and 1 < 2.",
        "R&amp;D is done: a &amp; b, and 1 &lt; 2.",
    ]) {
        let Some(desk) = desk(capabilities) else {
            return;
        };

        tell(&desk.user, &desk.bot, "say the signs");

        let told = desk.server.wait_for(1);
        assert_eq!(told[0].body, said, "{capabilities:?}: {:?}", told[0]);
    }
}

#[test]
fn what_a_server_would_read_as_a_tag_is_escaped() {
    for (capabilities, said) in SERVERS.into_iter().zip([
        "Write <b>, </b> and &lt; in the page.",
        "Write &lt;b&gt;, &lt;/b&gt; and &amp;lt; in the page.",
    ]) {
        let Some(desk) = desk(capabilities) else {
            return;
        };

        tell(&desk.user, &desk.bot, "say the tag");

        let told = desk.server.wait_for(1);
        assert_eq!(told[0].body, said, "{capabilities:?}: {:?}", told[0]);
    }
}

#[test]
fn a_bots_message_while_its_page_is_in_front_is_read_at_once_and_rings_nothing() {
    let Some(desk) = desk(&["actions", "body"]) else {
        return;
    };
    let _window = Window::open(&desk.user, true, Some(&desk.bot));

    tell(&desk.user, &desk.bot, "status");

    let row = told_rows(&desk.user).pop().unwrap();
    assert!(row["read_at"].is_number(), "{row}");
    let unread = desk.user.call("notifications.list", json!({})).unwrap()["unread"].clone();
    assert_eq!(unread, json!({"needs_you": 0, "new": 0}));
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        desk.server.notified().is_empty(),
        "{:?}",
        desk.server.notified()
    );
}

#[test]
fn a_bots_message_on_a_page_the_user_left_is_unread_and_rings_until_their_next_input() {
    let Some(desk) = desk(&["actions", "body"]) else {
        return;
    };
    let watch = desk.user.watch(&[]);
    let mut window = Window::open(&desk.user, true, Some(&desk.bot));
    // Two minutes with no input: the window says it is focused still, nobody is there.
    desk.user
        .call("test.advance", json!({"ms": 2 * 60_000}))
        .unwrap();
    window.tell(true, Some(&desk.bot));

    tell(&desk.user, &desk.bot, "status");
    let row = told_rows(&desk.user).pop().unwrap();
    assert!(row["read_at"].is_null(), "{row}");
    let events = watch.until(|event| event["name"] == "notification.rang");
    assert_eq!(events.last().unwrap()["data"]["id"], row["id"]);

    // Back at the first input: what arrived meanwhile is read, which folds its toast away, and
    // the next is read as it arrives. The same watch: another could begin after the event.
    Window::input(&desk.user);
    let events = watch
        .until(|event| event["name"] == "notifications.changed" && event["data"]["how"] == "read");
    let changed = &events.last().unwrap()["data"];
    assert_eq!(changed["ids"], json!([row["id"]]), "{changed}");
    assert!(told_rows(&desk.user)[0]["read_at"].is_number());
    tell(&desk.user, &desk.bot, "finish the export");
    let row = told_rows(&desk.user).pop().unwrap();
    assert!(row["read_at"].is_number(), "{row}");
}

#[test]
fn the_centre_keeps_a_markdown_message_as_plain_text_and_the_event_it_is() {
    let user = user();
    let bot = bot(&user);

    tell(&user, &bot, "status");

    let row = told_rows(&user).pop().unwrap();
    assert_eq!(row["excerpt"], PLAIN, "{row}");
    let shown = user.call("agent.show", json!({"agent": bot})).unwrap();
    let event = shown["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["name"] == "agent.told")
        .unwrap()["seq"]
        .clone();
    assert_eq!(row["event"], event, "{row}");
}

#[test]
fn read_messages_older_than_a_day_leave_the_centre_and_unread_ones_stay() {
    let user = user();
    let bot = bot(&user);
    tell(&user, &bot, "status");
    tell(&user, &bot, "status");
    let rows = told_rows(&user);
    user.call("notifications.read", json!({"ids": [rows[0]["id"]]}))
        .unwrap();

    user.call("test.advance", json!({"ms": 25 * 3_600_000u64}))
        .unwrap();
    tell(&user, &bot, "finish the export");

    eventually("the read one left", || {
        let ids: Vec<Value> = told_rows(&user)
            .iter()
            .map(|row| row["id"].clone())
            .collect();
        ids.len() == 2 && ids[0] == rows[1]["id"]
    });
}

#[test]
fn a_bots_message_rung_in_the_window_is_titled_by_the_bot() {
    let Some(desk) = desk(&["actions", "body"]) else {
        return;
    };
    let watch = desk.user.watch(&[]);
    // The window is focused on another page than the bot's.
    let _window = Window::open(&desk.user, true, None);

    tell(&desk.user, &desk.bot, "status");

    let events = watch.until(|event| event["name"] == "notification.rang");
    let rang = &events.last().unwrap()["data"];
    assert_eq!(rang["in"], "window", "{rang}");
    assert_eq!(rang["kind"], "told", "{rang}");
    assert_eq!(rang["title"], "Ada", "{rang}");
    assert_eq!(rang["excerpt"], PLAIN, "{rang}");
    assert!(
        desk.server.notified().is_empty(),
        "the window's, not the desktop's"
    );
}

/// The rows of the centre a bot's message or question made, oldest first.
fn heard_rows(user: &User) -> Vec<Value> {
    let rows = user.call("notifications.list", json!({})).unwrap()["notifications"].clone();
    let mut rows: Vec<Value> = rows
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] == "told" || row["kind"] == "question")
        .cloned()
        .collect();
    rows.sort_by_key(|row| row["id"].as_u64());
    rows
}

/// Sends the bot `message` and waits for `count` more rows of its messages and questions, and for
/// the desktop to have been told of each: the sounds of them are played by then, or never.
fn say(desk: &Desk, message: &str, count: usize) {
    let before = heard_rows(&desk.user).len();
    desk.user
        .call("bot.send", json!({"bot": desk.bot, "message": message}))
        .unwrap();
    eventually("its rows", || {
        heard_rows(&desk.user).len() >= before + count
    });
    desk.server.wait_for(before + count);
    // What is played goes out beside what is shown: a moment for a sound that would be late.
    std::thread::sleep(Duration::from_millis(500));
}

fn played(desk: &Desk) -> Vec<String> {
    let file = desk.user.path("played.txt");
    desktop::played(&file)
}

#[test]
fn a_bot_that_tells_and_asks_in_one_turn_is_heard_once() {
    let Some(desk) = desk(&["actions", "body"]) else {
        return;
    };

    say(&desk, "tell then ask", 2);

    // Two notifications, as ever: one sound, the first's.
    assert_eq!(
        desk.server.notified().len(),
        2,
        "{:?}",
        desk.server.notified()
    );
    assert_eq!(played(&desk), ["message"]);
}

#[test]
fn a_bot_that_asks_and_tells_in_one_turn_is_heard_once_by_its_question() {
    let Some(desk) = desk(&["actions", "body"]) else {
        return;
    };

    say(&desk, "ask then tell", 2);

    assert_eq!(
        desk.server.notified().len(),
        2,
        "{:?}",
        desk.server.notified()
    );
    assert_eq!(played(&desk), ["question"]);
}

#[test]
fn a_bot_that_tells_in_one_turn_and_asks_in_the_next_is_heard_twice() {
    let Some(desk) = desk(&["actions", "body"]) else {
        return;
    };

    say(&desk, "finish the export", 1);
    say(&desk, "just ask", 1);

    assert_eq!(played(&desk), ["message", "question"]);
}

#[test]
fn a_bot_that_asks_more_than_a_minute_after_it_told_is_heard_twice() {
    let Some(desk) = desk(&["actions", "body"]) else {
        return;
    };
    desk.user
        .call(
            "bot.send",
            json!({"bot": desk.bot, "message": "tell, wait, ask"}),
        )
        .unwrap();
    eventually("its message", || heard_rows(&desk.user).len() == 1);
    desk.server.wait_for(1);

    // The same turn, a minute and a second on.
    desk.user
        .call("test.advance", json!({"ms": 61_000}))
        .unwrap();
    std::fs::write(desk.user.path("fake").join("release"), "").unwrap();
    eventually("its question", || heard_rows(&desk.user).len() == 2);
    desk.server.wait_for(2);
    std::thread::sleep(Duration::from_millis(500));

    assert_eq!(played(&desk), ["message", "question"]);
}

#[test]
fn two_messages_of_a_bot_in_one_turn_are_each_heard() {
    let Some(desk) = desk(&["actions", "body"]) else {
        return;
    };

    say(&desk, "tell twice", 2);

    assert_eq!(played(&desk), ["message", "message"]);
}

#[test]
fn when_the_sound_of_a_bots_messages_is_off_its_question_is_heard() {
    let Some(desk) = desk(&["actions", "body"]) else {
        return;
    };
    desk.user
        .call(
            "notifications.set_settings",
            json!({"sound": {"kinds": {"report": false}}}),
        )
        .unwrap();

    say(&desk, "tell then ask", 2);

    // A bot's message sounds as a report does: its sound is off, so the question is the one heard.
    assert_eq!(played(&desk), ["question"]);
}

#[test]
fn a_request_for_approval_in_the_turn_of_a_message_is_heard() {
    let Some(desk) = desk(&["actions", "body"]) else {
        return;
    };
    desk.user
        .call("bot.set", json!({"bot": desk.bot, "mode": "ask"}))
        .unwrap();

    desk.user
        .call(
            "bot.send",
            json!({"bot": desk.bot, "message": "tell then fetch"}),
        )
        .unwrap();
    eventually("its message", || heard_rows(&desk.user).len() == 1);
    eventually("its request", || {
        desk.user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .is_some_and(|requests| !requests.is_empty())
    });
    desk.server.wait_for(2);
    std::thread::sleep(Duration::from_millis(500));

    assert_eq!(played(&desk), ["message", "double-tap"]);
}

//! What a notification of the desktop offers beside Open (#2323, `docs/design.md`, §11): a
//! question's choices, a written answer, a reply to a bot; what it says it is, in hints; its bold
//! and its italics where the server draws them. A private `dbus-daemon` and a fake notification
//! server on it, a fake audio sink, the fake ACP agent and a throwaway user.

use crate::common;
use crate::desktop_notifications::{launched, project, root};

use std::time::{Duration, Instant};

use common::User;
use common::desktop::{self, Bus, Notifications, Notified, Window};
use serde_json::{Value, json};

/// A server that draws buttons, and one that takes a written answer too.
const BUTTONS: &[&str] = &["actions", "body"];
const WRITES: &[&str] = &["actions", "body", "inline-reply"];

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn asks(questions: Value) -> Value {
    json!([{"mcp": {"tool": "ask", "arguments": {"questions": questions}}}, {"say": "Asked."}])
}

/// What an agent of these tests does, by what it is told.
fn script() -> Value {
    let options =
        |labels: &[&str]| -> Value { labels.iter().map(|label| json!({"label": label})).collect() };
    let long = "Merge it once the release of the week is out";
    json!({"turns": [
        {"when": "ask which", "do": asks(json!([
            {"question": "Which **branch** first?", "options": options(&["main", "dev"])}]))},
        {"when": "ask in words", "do": asks(json!([{"question": "Which title?"}]))},
        {"when": "ask two", "do": asks(json!([
            {"question": "Which branch?", "options": options(&["main", "dev"])},
            {"question": "Which title?"}]))},
        {"when": "ask several", "do": asks(json!([
            {"question": "Who reviews?", "multiple": true, "options": options(&["Alice", "Bob"])}]))},
        {"when": "ask long", "do": asks(json!([
            {"question": "What now?", "options": options(&[long, "Wait"])}]))},
        {"when": "ask fully", "do": asks(json!([
            {"question": "Release **0.8** now?\nTwo tests still fail on macOS", "options": [
                {"label": "Yes"}, {"label": "No", "description": "wait for the fix"}]}]))},
        {"when": "ask at length", "do": asks(json!([
            {"question": format!("Release 0.8 now?\n{}", "It fails. ".repeat(100)),
                "options": options(&["Yes", "No"])}]))},
        {"when": "leak", "do": asks(json!([
            {"question": "Use ghp_0123**456789abcdefghijklmnopqrstuvwxyz01** now?"}]))},
        {"when": "spill", "do": asks(json!([{"question": "Use plain**value42** now?"}]))},
        {"when": "ask to open", "do": asks(json!([
            {"question": "What now?", "options": options(&["Open", "Close"])}]))},
        {"when": "report", "do": [
            {"mcp": {"tool": "report", "arguments": {"text": "The *login* is **done** & <checked>."}}},
            {"say": "Reported."}]},
        {"when": "tell", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "**ABC-12** is *merged*: R&D, 1 < 2."}}},
            {"say": "Told."}]}
    ]})
}

struct Desk {
    user: User,
    _bus: Bus,
    server: Notifications,
}

/// A user with a private bus and a server that says `capabilities`, or `None` when this machine
/// has no `dbus-daemon`.
fn desk(capabilities: &[&str]) -> Option<Desk> {
    let user = User::with_fake_agent();
    let bus = Bus::start(&user)?;
    let server = Notifications::start(&bus, capabilities);
    desktop::with_fake_audio(&user);
    user.fake_script(script());
    project(&user);
    Some(Desk {
        user,
        _bus: bus,
        server,
    })
}

impl Desk {
    /// A new session told `message`, and the notification it sends: the session's id and it.
    fn session(&self, message: &str) -> (String, Notified) {
        let before = self.server.notified().len();
        let (id, _) = launched(&self.user, message);
        (id, self.server.wait_for(before + 1)[before].clone())
    }

    /// The bot Ada, with a face: its id.
    fn bot(&self) -> String {
        let look = json!({"face": {"head": "dome", "colour": "teal"}});
        let made = self.user.call(
            "bot.create",
            json!({"name": "Ada", "look": look, "mode": "full"}),
        );
        made.unwrap()["bot"]["id"].as_str().unwrap().to_owned()
    }

    /// The bot is told `message`: the notification it sends.
    fn told(&self, bot: &str, message: &str) -> Notified {
        let before = self.server.notified().len();
        self.user
            .call("bot.send", json!({"bot": bot, "message": message}))
            .unwrap();
        self.server.wait_for(before + 1)[before].clone()
    }

    /// The notification of an answer that came too late. The question answered, its session goes on,
    /// and may be said done first.
    fn unanswered(&self) -> Notified {
        let late = || {
            let mut told = self.server.notified().into_iter();
            told.find(|one| one.summary == "The question was not answered")
        };
        eventually("the answer that came too late is told", || late().is_some());
        late().unwrap()
    }

    /// The events `name` of the agent `id`, their data.
    fn events(&self, id: &str, name: &str) -> Vec<Value> {
        let shown = self.user.call("agent.show", json!({"agent": id})).unwrap();
        (shown["events"].as_array().unwrap().iter())
            .filter(|event| event["name"] == name)
            .map(|event| event["data"].clone())
            .collect()
    }

    /// What the user answered the questions of the agent `id`.
    fn answers(&self, id: &str) -> Vec<Value> {
        (self.events(id, "agent.answered").into_iter())
            // Said again, with no answers, once the agent took them.
            .filter(|answered| answered["answers"].is_array())
            .map(|answered| answered["answers"].clone())
            .collect()
    }

    fn rows(&self) -> Vec<Value> {
        let listed = self.user.call("notifications.list", json!({})).unwrap();
        listed["notifications"].as_array().unwrap().clone()
    }
}

#[test]
fn a_question_with_few_choices_has_a_button_for_each_and_a_click_answers_it() {
    let Some(desk) = desk(BUTTONS) else {
        return;
    };
    let (id, asked) = desk.session("ask which");
    assert_eq!(asked.buttons(), ["main", "dev"], "{asked:?}");
    assert_eq!(asked.label_of("default"), Some("Open"));

    desk.server.invoke(asked.id, asked.key_of("dev"));

    eventually("the answer", || !desk.answers(&id).is_empty());
    assert_eq!(desk.answers(&id), [json!([{"choices": ["dev"]}])]);
    // Answered, it leaves the screen, as one answered in the window does.
    desk.server.wait_closed(asked.id);
}

#[test]
fn a_question_with_many_or_long_choices_only_opens() {
    let Some(desk) = desk(WRITES) else {
        return;
    };
    for asked in ["ask two", "ask several", "ask long", "ask to open"] {
        let (_, told) = desk.session(asked);
        assert!(told.buttons().is_empty(), "{asked}: {told:?}");
        assert_eq!(told.label_of("default"), Some("Open"), "{asked}");
    }
}

#[test]
fn a_question_is_answered_from_a_notification_that_says_it_whole_and_only_opened_from_another() {
    let Some(desk) = desk(WRITES) else {
        return;
    };
    let whole = "Release 0.8 now? Two tests still fail on macOS\nNo: wait for the fix";
    let (_, asked) = desk.session("ask fully");
    assert!(asked.body.ends_with(&format!("\n{whole}")), "{asked:?}");
    assert_eq!(asked.buttons(), ["Yes", "No", "Answer"]);
    // The phone and the toast say it whole too.
    let row = desk.rows().pop().unwrap();
    assert_eq!(row["whole"], whole, "{row}");
    assert_eq!(row["excerpt"], "Release 0.8 now?…", "{row}");

    let (_, asked) = desk.session("ask at length");
    assert!(asked.body.ends_with("\nRelease 0.8 now?…"), "{asked:?}");
    assert!(asked.buttons().is_empty(), "{asked:?}");
    let row = desk.rows().pop().unwrap();
    assert_eq!((&row["whole"], &row["offers"]), (&Value::Null, &json!({})));
}

#[test]
fn a_secret_that_marks_cut_in_parts_is_masked_for_every_client() {
    // One known by its form, and one of the daemon's environment.
    let user = User::with_fake_agent().with_env("SHOP_API_TOKEN", "plainvalue42");
    let Some(bus) = Bus::start(&user) else {
        return;
    };
    let capabilities = ["actions", "body", "body-markup", "inline-reply"];
    let server = Notifications::start(&bus, &capabilities);
    desktop::with_fake_audio(&user);
    user.fake_script(script());
    project(&user);
    let secret = |said: &str| said.contains("456789") || said.contains("value42");
    let last = || {
        let listed = user.call("notifications.list", json!({})).unwrap();
        listed["notifications"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone()
    };
    let safe = |said: &Value| {
        assert!(!secret(&said.to_string()), "{said}");
        assert_eq!(
            (&said["whole"], &said["offers"]),
            (&Value::Null, &json!({}))
        );
        let excerpt = said["excerpt"].as_str().unwrap();
        assert!(excerpt.contains("[masked]"), "{said}");
    };
    for (at, asked) in ["leak", "spill"].into_iter().enumerate() {
        root(&user, asked);
        let told = server.wait_for(at + 1)[at].clone();
        assert!(!secret(&told.body), "{told:?}");
        assert!(told.body.contains("[masked]"), "{told:?}");
        assert!(told.buttons().is_empty(), "{told:?}");
        // What the phone reads, and any program.
        safe(&last());
    }
    // What the window's toast says.
    let watch = user.watch(&[]);
    let _window = Window::open(&user, true, None);
    for asked in ["leak", "spill"] {
        root(&user, asked);
        let events = watch.until(|event| event["name"] == "notification.rang");
        safe(&events.last().unwrap()["data"]);
    }
}

#[test]
fn a_reply_said_by_a_connection_that_is_not_the_server_is_ignored() {
    let Some(desk) = desk(WRITES) else {
        return;
    };
    let (id, asked) = desk.session("ask in words");
    Notifications::forge_signal(&desk._bus, "NotificationReplied", asked.id, "Forged");
    std::thread::sleep(Duration::from_millis(500));
    assert!(desk.answers(&id).is_empty());

    desk.server.reply(asked.id, "Export the orders");
    eventually("the server's own", || !desk.answers(&id).is_empty());
    assert_eq!(desk.answers(&id), [json!([{"text": "Export the orders"}])]);
}

#[test]
fn a_reply_that_comes_too_late_is_told_with_its_words_and_opens_the_page() {
    let Some(desk) = desk(WRITES) else {
        return;
    };
    let window = desk.user.path("runtime/flottille/window.sock");
    let window = std::os::unix::net::UnixListener::bind(window).unwrap();
    let (id, asked) = desk.session("ask which");

    // Written while a first answer is on its way.
    desk.server.invoke(asked.id, asked.key_of("dev"));
    desk.server.reply(asked.id, "Neither of them");

    let said = desk.unanswered();
    assert!(
        said.body.ends_with("\nYou wrote: Neither of them"),
        "{said:?}"
    );
    assert_eq!(said.expire_timeout, 0, "it stays: {said:?}");
    let log = desktop::daemon_log(&desk.user);
    assert!(!log.contains("Neither of them"), "{log}");

    desk.server.invoke(said.id, "default");
    let (stream, _) = window.accept().unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(stream), &mut line).unwrap();
    assert_eq!(line.trim(), format!("open {id}"));
}

#[test]
fn a_reply_that_crosses_the_withdrawal_of_its_question_is_told_with_its_words() {
    let Some(desk) = desk(WRITES) else {
        return;
    };
    let (id, asked) = desk.session("ask which");
    desk.server.invoke(asked.id, asked.key_of("dev"));
    // Answered, it leaves the desktop, and the user had just sent their words.
    desk.server.wait_closed(asked.id);

    desk.server.reply(asked.id, "Neither of them");

    let said = desk.unanswered();
    assert!(
        said.body.ends_with("\nYou wrote: Neither of them"),
        "{said:?}"
    );
    assert_eq!(desk.answers(&id), [json!([{"choices": ["dev"]}])]);
}

#[test]
fn a_choice_made_before_the_desktop_said_the_number_of_its_notification_is_taken() {
    let Some(desk) = desk(WRITES) else {
        return;
    };
    desk.server.hold_answers(true);
    let (id, asked) = desk.session("ask which");

    // The desktop's own order: the click goes out, and then the answer to `Notify`.
    desk.server.invoke(asked.id, asked.key_of("dev"));
    std::thread::sleep(Duration::from_millis(300));
    desk.server.hold_answers(false);

    eventually("the choice", || {
        desk.answers(&id) == [json!([{"choices": ["dev"]}])]
    });
    desk.server.wait_closed(asked.id);
}

#[test]
fn a_refusal_on_the_desktop_opens_its_page_after_a_restart() {
    let Some(desk) = desk(WRITES) else {
        return;
    };
    let window = desk.user.path("runtime/flottille/window.sock");
    let window = std::os::unix::net::UnixListener::bind(window).unwrap();
    let (id, asked) = desk.session("ask which");
    desk.server.invoke(asked.id, asked.key_of("dev"));
    desk.server.reply(asked.id, "Neither of them");
    let said = desk.unanswered();
    let file = desk.user.path("state/flottille/rings/desktop.json");
    let kept = || std::fs::read_to_string(&file).unwrap_or_default();
    eventually("it is kept", || kept().contains(&id));
    assert!(!kept().contains("Neither"), "never the words: {}", kept());

    assert!(desk.user.run(&["daemon", "stop"]).status.success());
    desk.user.status();

    // The daemon that starts hears the desktop a moment after it answers.
    window.set_nonblocking(true).unwrap();
    let mut asked = None;
    let deadline = Instant::now() + Duration::from_secs(20);
    while asked.is_none() {
        assert!(Instant::now() < deadline, "its click opened nothing");
        desk.server.invoke(said.id, "default");
        std::thread::sleep(Duration::from_millis(500));
        asked = window.accept().ok();
    }
    let (stream, _) = asked.unwrap();
    stream.set_nonblocking(false).unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(stream), &mut line).unwrap();
    assert_eq!(line.trim(), format!("open {id}"));
    assert!(!desk.server.closed().contains(&said.id), "it stays");
}

#[test]
fn a_reply_written_in_the_notification_answers_the_question() {
    let Some(desk) = desk(WRITES) else {
        return;
    };
    let (id, asked) = desk.session("ask in words");
    assert_eq!(asked.label_of("inline-reply"), Some("Answer"), "{asked:?}");
    let field = asked.hint("x-kde-reply-placeholder-text");
    assert_eq!(field, Some("Your answer"));

    desk.server.reply(asked.id, "Export the orders");

    eventually("the answer", || !desk.answers(&id).is_empty());
    let said = json!([{"text": "Export the orders"}]);
    assert_eq!(desk.answers(&id), [said]);

    // One with choices takes them and an answer of the user's own.
    let (id, asked) = desk.session("ask which");
    assert_eq!(asked.buttons(), ["main", "dev", "Answer"], "{asked:?}");
    desk.server.reply(asked.id, "Neither");
    eventually("the answer", || !desk.answers(&id).is_empty());
    assert_eq!(desk.answers(&id), [json!([{"text": "Neither"}])]);
    // The user's words are in no log.
    let log = desktop::daemon_log(&desk.user);
    assert!(!log.contains("Neither"), "{log}");
}

#[test]
fn a_reply_to_a_bot_s_message_is_sent_to_it() {
    let Some(desk) = desk(WRITES) else {
        return;
    };
    let bot = desk.bot();
    let told = desk.told(&bot, "tell");
    assert_eq!(told.buttons(), ["Reply"], "{told:?}");
    let field = told.hint("x-kde-reply-placeholder-text");
    assert_eq!(field, Some("Message Ada"));

    desk.server.reply(told.id, "Now the export");

    eventually("the bot received it", || {
        let prompts = desk.user.received_requests("session/prompt");
        (prompts.iter()).any(|prompt| prompt.to_string().contains("Now the export"))
    });
    // What it answers was read.
    eventually("the message read", || {
        let rows = desk.rows();
        rows.iter()
            .any(|row| row["kind"] == "told" && row["read_at"].is_number())
    });
}

#[test]
fn a_server_without_inline_reply_is_offered_none() {
    let Some(desk) = desk(BUTTONS) else {
        return;
    };
    let (id, asked) = desk.session("ask in words");
    assert!(asked.buttons().is_empty(), "{asked:?}");
    assert_eq!(asked.hint("x-kde-reply-placeholder-text"), None);

    // One said all the same answers nothing.
    desk.server.reply(asked.id, "Export the orders");
    std::thread::sleep(Duration::from_millis(500));
    assert!(desk.answers(&id).is_empty());
}

#[test]
fn an_answer_from_a_notification_that_comes_too_late_is_told() {
    let Some(desk) = desk(BUTTONS) else {
        return;
    };
    let (id, asked) = desk.session("ask which");

    // A second click before the first one's answer closed it.
    desk.server.invoke(asked.id, asked.key_of("dev"));
    desk.server.invoke(asked.id, asked.key_of("main"));

    let said = desk.unanswered();
    // Given and not yet taken by the agent, or taken.
    let why = ["is answered already", "does not wait for an answer"];
    assert!(why.iter().any(|why| said.body.contains(why)), "{said:?}");
    assert_eq!(desk.answers(&id).len(), 1);
}

#[test]
fn no_choice_and_no_reply_is_offered_where_a_run_may_be_the_server() {
    // As Allow: what answers in the user's name could be a confined command.
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_NO_USER_NAMESPACES", "1");
    let Some(bus) = Bus::start(&user) else {
        return;
    };
    let server = Notifications::start(&bus, WRITES);
    desktop::with_fake_audio(&user);
    user.fake_script(script());
    project(&user);
    root(&user, "ask which");

    let told = server.wait_for(1);
    assert!(told[0].buttons().is_empty(), "{:?}", told[0]);
}

#[test]
fn a_notification_says_its_kind_its_session_and_its_bot_in_hints() {
    let Some(desk) = desk(BUTTONS) else {
        return;
    };
    let hint = |told: &Notified, name: &str| told.hint(name).map(str::to_owned);

    let (id, asked) = desk.session("ask which");
    let tree = desk.user.call("agent.tree", json!({"agent": id})).unwrap();
    let seq = tree["agents"][0]["questions"][0]["seq"].to_string();
    assert_eq!(asked.hint("x-flottille-kind"), Some("question"));
    assert_eq!(asked.hint("x-flottille-session"), Some(id.as_str()));
    assert_eq!(hint(&asked, "x-flottille-question"), Some(seq));
    for none in [
        "x-flottille-bot",
        "x-flottille-machine",
        "x-flottille-expression",
        "x-flottille-request",
        "x-flottille-message",
        "category",
    ] {
        assert!(!asked.hints.contains_key(none), "{none}: {asked:?}");
    }

    let (id, mcp) = root(&desk.user, "hello");
    mcp.call("fs_read", json!({"path": ".env"}));
    let held = desk.server.wait_for(2)[1].clone();
    let list = desk.user.call("approval.list", json!({})).unwrap();
    let number = list["requests"][0]["number"].to_string();
    assert_eq!(held.hint("x-flottille-kind"), Some("request"));
    assert_eq!(held.hint("x-flottille-session"), Some(id.as_str()));
    assert_eq!(hint(&held, "x-flottille-request"), Some(number));

    let bot = desk.bot();
    let told = desk.told(&bot, "tell");
    let row = desk.rows().pop().unwrap();
    assert_eq!(told.hint("x-flottille-kind"), Some("message"));
    assert_eq!(told.hint("x-flottille-session"), Some(bot.as_str()));
    assert_eq!(told.hint("x-flottille-bot"), Some(bot.as_str()));
    assert_eq!(
        hint(&told, "x-flottille-message"),
        Some(row["event"].to_string())
    );
    assert_eq!(told.hint("category"), Some("im.received"));
    assert!(told.hint("x-flottille-expression").is_some(), "{told:?}");

    // A bot that asks has the face that asks, in the hint and in the picture.
    let asked = desk.told(&bot, "ask which");
    assert_eq!(asked.hint("x-flottille-expression"), Some("asking"));
    let picture = |told: &Notified| {
        let file = hint(told, "image-path").unwrap_or_else(|| panic!("no picture: {told:?}"));
        std::fs::read(file.strip_prefix("file://").unwrap()).unwrap()
    };
    assert_ne!(picture(&asked), picture(&told));
}

#[test]
fn a_server_that_says_body_markup_is_given_bold_and_italics_and_any_other_plain_words() {
    let marked = [
        "<b>ABC-12</b> is <i>merged</i>: R&amp;D, 1 &lt; 2.",
        "Which <b>branch</b> first?",
        "The <i>login</i> is <b>done</b> &amp; &lt;checked&gt;.",
    ];
    let plain = [
        "ABC-12 is merged: R&D, 1 < 2.",
        "Which branch first?",
        "The login is done & <checked>.",
    ];
    for (capabilities, said) in [
        (&["actions", "body", "body-markup"][..], marked),
        (BUTTONS, plain),
    ] {
        let Some(desk) = desk(capabilities) else {
            return;
        };
        let bot = desk.bot();
        let told = desk.told(&bot, "tell");
        assert_eq!(told.body, said[0], "{told:?}");
        for (asked, said) in [("ask which", said[1]), ("report", said[2])] {
            let (_, told) = desk.session(asked);
            assert!(told.body.ends_with(&format!("\n{said}")), "{told:?}");
        }
    }
}

#[test]
fn what_a_notification_offers_is_said_once_for_every_client() {
    let Some(desk) = desk(WRITES) else {
        return;
    };
    let answer = json!({"label": "Answer", "placeholder": "Your answer"});
    let choices = json!({"choices": ["main", "dev"], "written": answer});
    let (_, asked) = desk.session("ask which");
    assert_eq!(asked.buttons(), ["main", "dev", "Answer"]);
    // What the phone and any program read.
    let row = desk.rows().pop().unwrap();
    assert_eq!(row["offers"], choices, "{row}");
    assert_eq!(
        row["question"].to_string(),
        asked.hint("x-flottille-question").unwrap()
    );
    let (_, told) = desk.session("ask long");
    assert!(told.buttons().is_empty());
    assert_eq!(desk.rows().pop().unwrap()["offers"], json!({}));

    // What the window is told, and `flottille watch` says.
    let watch = desk.user.watch(&[]);
    let _window = Window::open(&desk.user, true, None);
    root(&desk.user, "ask which");
    let events = watch.until(|event| event["name"] == "notification.rang");
    assert_eq!(events.last().unwrap()["data"]["offers"], choices);
    let (_, mcp) = root(&desk.user, "hello");
    mcp.call("fs_read", json!({"path": ".env"}));
    let events = watch
        .until(|event| event["name"] == "notification.rang" && event["data"]["kind"] == "request");
    let rang = &events.last().unwrap()["data"];
    assert_eq!(
        rang["offers"],
        json!({"allow": true, "deny": true, "button": "Let it read"})
    );
    let row = desk.rows().pop().unwrap();
    assert_eq!(row["offers"], rang["offers"], "{row}");
    assert_eq!(row["whole"], rang["whole"], "{row}");
}

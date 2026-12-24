//! A message to a bot is never queued (#2118): written while the bot is in a step, it is taken at
//! once (the step is cut, as Send now cuts it), drawn as any message being sent, with no queue
//! controls under it, and the bot's face listens from the moment it is sent. A session in the same
//! case keeps its queue (`window_conversation`). On GPUI's test platform in front of a real daemon
//! whose agent is the fake ACP agent, with a throwaway user. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::bots::{page_face_id, row_face_id};
use flottille_window::conversation::Block;
use flottille_window::queued::{WAITS, queued_button, queued_id};
use flottille_window::session::{Reply, SENDING, SessionPage};
use flottille_window::session_link::Queued;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        // Its new session after its compaction, and its memory-first turn, which lasts until the
        // test lets it end.
        {"when": "<checkpoint>", "do": [{"say": "Picking up."},
            {"usage": {"used": 25_000, "size": 200_000}}]},
        {"when": "Before Flottille compacts your conversation", "do": [
            {"hold": "release"}, {"say": "## Goal\nShip the export."}]},
        {"when": "a day of work", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "All done."}}},
            {"usage": {"used": 145_000, "size": 200_000}}]},
        {"when": "a week of work", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "All done."}}},
            {"usage": {"used": 180_000, "size": 200_000}}]},
        // A question asked in a step that lasts until it is cut, and its answer.
        {"when": "Which colour?", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Blue it is."}}}, {"say": "Told."}]},
        {"when": "pick a colour", "do": [
            {"mcp": {"tool": "ask", "arguments": {"questions": [{"question": "Which colour?",
                "options": [{"label": "Blue"}, {"label": "Red"}]}]}}},
            {"hang": true}]},
        // A step that lasts until it is cut.
        {"when": "long job", "do": [{"hang": true}]},
        {"when": "status", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "The export is merged."}}},
            {"say": "Told."}]}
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

/// The bot Ada, the default one, with a face: its id.
fn made(user: &User) -> String {
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"face": {"head": "dome", "colour": "blue"}},
            "mode": "full", "default": true}),
    )
    .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn state(user: &User, id: &str) -> String {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn told(user: &User, id: &str) -> usize {
    user.call("agent.show", json!({"agent": id})).unwrap()["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "agent.told")
        .count()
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
    cx.simulate_resize(size(px(1280.), px(1600.)));
    (shell, cx)
}

/// A frame, without asking the daemon anything.
fn frame(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    frame(cx);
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
    for _ in 0..40 {
        step(shell, cx);
    }
}

fn present(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// The bot's page, open at start as the default one.
fn its_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    until(shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(shell, cx);
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap()
}

/// Writes `text` in the bot's composer and sends it.
fn write(shell: &Entity<Shell>, id: &str, text: &str, cx: &mut VisualTestContext) {
    let reply: Entity<Reply> = shell
        .read_with(cx, |shell, _| shell.reply_of(id).cloned())
        .expect("the page's composer");
    let field = reply.read_with(cx, |reply, _| reply.field().clone());
    field.update_in(cx, |field, window, cx| field.set_value(text, window, cx));
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
}

/// The keys the waiting messages and the messages being sent are drawn under.
fn keys(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<String> {
    let mut keys: Vec<String> = page.read_with(cx, |page, cx| {
        page.queued()
            .read(cx)
            .messages()
            .iter()
            .map(|m| m.delivery.clone())
            .collect()
    });
    keys.extend((0..4).map(|n| format!("pending-{n}")));
    keys
}

fn the_users_message_shows(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> bool {
    page.read_with(cx, |page, cx| {
        page.conversation()
            .read(cx)
            .blocks()
            .iter()
            .any(|b| matches!(b, Block::Message { text, .. } if text == "status"))
    })
}

#[gpui_kit::test]
fn a_message_written_to_a_bot_in_a_step_is_taken_at_once_with_no_queue_controls(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = made(&user);
    user.call("bot.send", json!({"bot": id, "message": "long job"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    until(&shell, cx, "its long step", |_| {
        state(&user, &id) == "working"
    });
    settle(&shell, cx);

    write(&shell, &id, "status", cx);

    // Until the bot read it, no Send now, Edit or Cancel is drawn, and what it says of itself is
    // what a message being sent says.
    let said = std::cell::RefCell::new(Vec::new());
    until(&shell, cx, "the bot's answer", |cx| {
        for key in keys(&page, cx) {
            for which in ["send-now", "edit", "cancel"] {
                assert!(
                    !present(cx, queued_button(&key, which)),
                    "{which} under {key}"
                );
            }
            said.borrow_mut()
                .extend(label(cx, format!("queued-{key}-waits")));
        }
        told(&user, &id) == 1
    });
    let said = said.into_inner();
    assert!(!said.iter().any(|s| s == WAITS), "{said:?}");
    assert!(said.iter().all(|s| s == SENDING), "{said:?}");
    // The step under way was cut, and the bot's turn started with the message.
    assert!(!user.received_requests("session/cancel").is_empty());
    until(&shell, cx, "the message in the conversation", |cx| {
        the_users_message_shows(&page, cx)
    });
    settle(&shell, cx);
    assert!(
        keys(&page, cx)
            .iter()
            .all(|key| !present(cx, format!("queued-item-{key}")))
    );

    // One the tree still lists as waiting (read between two turns, or after a compaction) reads
    // as being sent all the same, with nothing to change on it.
    let waiting = Queued {
        delivery: "user-0a1b2c3d4e5f60718293a4b5".into(),
        text: "and the docs".into(),
        commands: Vec::new(),
        images: 0,
        pictures: Vec::new(),
        quotes: Vec::new(),
        at: 0,
    };
    let key = waiting.delivery.clone();
    page.update(cx, |page, cx| {
        page.queued()
            .update(cx, |queued, cx| queued.set(vec![waiting], cx))
    });
    for _ in 0..20 {
        frame(cx);
    }
    assert!(present(cx, queued_id(&key)));
    assert_eq!(
        label(cx, format!("queued-{key}-waits")).as_deref(),
        Some(SENDING)
    );
    for which in ["send-now", "edit", "cancel"] {
        assert!(!present(cx, queued_button(&key, which)), "{which}");
    }
}

#[gpui_kit::test]
fn the_bot_s_face_listens_as_soon_as_a_message_is_taken(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user);
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    assert_eq!(label(cx, page_face_id(&id)).as_deref(), Some("Awake"));
    // Who writes is at the window: the bot's answer is read as it arrives, never unread.
    cx.update(|window, _| window.activate_window());
    cx.update(|window, cx| window.click("reply-field", cx));
    until(&shell, cx, "the user at its page", |_| {
        let window = &user.call("notifications.status", json!({})).unwrap()["window"];
        window["focused"] == true && window["session"] == id.as_str() && window["active"] == true
    });

    write(&shell, &id, "status", cx);
    // Not a word from the daemon yet: the face listens already, busy as in a turn.
    frame(cx);
    assert_eq!(label(cx, page_face_id(&id)).as_deref(), Some("Busy"));
    // On its row as on its page.
    assert_eq!(label(cx, row_face_id(&id)).as_deref(), Some("Busy"));

    // Once the bot answered and rests, it is awake again.
    until(&shell, cx, "awake after its turn", |cx| {
        told(&user, &id) == 1
            && state(&user, &id) == "idle"
            && label(cx, page_face_id(&id)).as_deref() == Some("Awake")
            && label(cx, row_face_id(&id)).as_deref() == Some("Awake")
    });
}

/// What the composer's bar says beside Send.
fn status(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) -> Option<String> {
    let reply: Entity<Reply> = shell
        .read_with(cx, |shell, _| shell.reply_of(id).cloned())
        .expect("the page's composer");
    reply.read_with(cx, |reply, _| reply.status())
}

#[gpui_kit::test]
fn the_composer_says_that_the_bot_tidies_its_memory_while_it_does(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user);
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);

    user.call("bot.send", json!({"bot": id, "message": "a day of work"}))
        .unwrap();
    until(&shell, cx, "its memory said", |cx| {
        status(&shell, &id, cx).as_deref() == Some("Tidying its memory…")
    });
    settle(&shell, cx);
    // Said beside Send, with nothing to stop, the bot at rest on its face and its row.
    assert_eq!(
        label(cx, "reply-status").as_deref(),
        Some("Tidying its memory…")
    );
    assert!(present(cx, "reply-send") && !present(cx, "reply-stop"));
    assert_eq!(
        user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["state"],
        "at_rest"
    );

    // It lasts until its new session has started, then folds away.
    release(&user);
    until(&shell, cx, "its memory tidied", |cx| {
        status(&shell, &id, cx).is_none()
    });
    settle(&shell, cx);
    assert!(!present(cx, "reply-status"));
}

#[gpui_kit::test]
fn a_message_that_waits_for_the_bot_s_memory_says_so_until_it_is_read(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user);
    user.call("bot.send", json!({"bot": id, "message": "a week of work"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    until(&shell, cx, "its memory said", |cx| {
        status(&shell, &id, cx).as_deref() == Some("Tidying its memory…")
    });

    write(&shell, &id, "status", cx);

    const SAID: &str = "Tidying its memory, reads this right after";
    until(&shell, cx, "what it waits for", |cx| {
        let drawn = cx.update(|window, _| window.find_all_by_label(SAID).len());
        drawn > 0
    });
    settle(&shell, cx);
    assert_eq!(
        cx.update(|window, _| window.find_all_by_label(SENDING).len()),
        0
    );
    release(&user);
    until(&shell, cx, "the message in the conversation", |cx| {
        the_users_message_shows(&page, cx)
    });
}

/// Where the message sent as `key` is drawn: in the conversation, over the composer, or nowhere.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Conversation,
    OverTheComposer,
}

fn places(key: u64, cx: &mut VisualTestContext) -> Vec<Place> {
    let mut places = Vec::new();
    if present(cx, format!("pending-{key}-message")) {
        places.push(Place::Conversation);
    }
    if present(cx, queued_id(&format!("pending-{key}"))) {
        places.push(Place::OverTheComposer);
    }
    places
}

/// Sends `text` and gives the key it is drawn under, `text` drawn from the next frame on.
fn sent(shell: &Entity<Shell>, id: &str, text: &str, cx: &mut VisualTestContext) -> u64 {
    let reply: Entity<Reply> = shell
        .read_with(cx, |shell, _| shell.reply_of(id).cloned())
        .expect("the page's composer");
    // The composer sends one at a time: the daemon took the one before.
    let sending = |cx: &mut VisualTestContext| {
        reply.read_with(cx, |reply, _| reply.pending().iter().any(|p| p.in_flight()))
    };
    if sending(cx) {
        until(shell, cx, "the message before it taken", |cx| !sending(cx));
    }
    write(shell, id, text, cx);
    let key = reply.read_with(cx, |reply, _| {
        let sent = reply.pending().last().expect("it is being sent");
        assert_eq!(sent.text, text);
        sent.key
    });
    frame(cx);
    key
}

/// Follows the messages sent as `keys` frame by frame until each is read (its text in the
/// conversation): each is in `place`, alone, and under the one sent before it.
fn stay_until_read(
    shell: &Entity<Shell>,
    page: &Entity<SessionPage>,
    keys: &[(u64, &str)],
    place: Place,
    cx: &mut VisualTestContext,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let read: Vec<bool> = keys
            .iter()
            .map(|(_, said)| {
                page.read_with(cx, |page, cx| {
                    let blocks = page.conversation().read(cx).blocks();
                    blocks
                        .iter()
                        .any(|b| matches!(b, Block::Message { text, .. } if text == said))
                })
            })
            .collect();
        if read.iter().all(|read| *read) {
            return;
        }
        let mut above = f32::MIN;
        for ((key, said), _) in keys.iter().zip(&read).filter(|(_, read)| !**read) {
            assert_eq!(places(*key, cx), [place], "{said}");
            let id: gpui_kit::ElementId = match place {
                Place::Conversation => format!("pending-{key}-message").into(),
                Place::OverTheComposer => queued_id(&format!("pending-{key}")),
            };
            let top = cx.update(|window, _| f32::from(window.find(id).bounds().top()));
            assert!(top > above, "{said} went above one sent earlier");
            above = top;
        }
        assert!(Instant::now() < deadline, "never read: {keys:?}");
        step(shell, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn release(user: &User) {
    std::fs::write(user.path("fake").join("release"), "").unwrap();
}

/// The bot in its memory-first turn, which the message waits for.
fn holding(user: &User, id: &str) {
    user.call("bot.send", json!({"bot": id, "message": "a week of work"}))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !user
        .received_requests("session/prompt")
        .iter()
        .any(|p| p.to_string().contains("Before Flottille compacts"))
    {
        assert!(Instant::now() < deadline, "its memory-first turn");
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[gpui_kit::test]
fn a_message_sent_never_changes_place_before_it_is_read_by_a_bot_at_rest(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);

    let key = sent(&shell, &id, "status", cx);

    stay_until_read(&shell, &page, &[(key, "status")], Place::Conversation, cx);
}

#[gpui_kit::test]
fn a_message_sent_never_changes_place_before_it_is_read_though_the_bot_only_looked_at_rest(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = made(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    // The window has not heard of it yet: the bot looks at rest, and the daemon holds the message.
    holding(&user, &id);

    let key = sent(&shell, &id, "status", cx);

    let keys = [(key, "status")];
    assert_eq!(places(key, cx), [Place::Conversation]);
    let reply = shell
        .read_with(cx, |shell, _| shell.reply_of(&id).cloned())
        .unwrap();
    until(&shell, cx, "the daemon lists it as waiting", |cx| {
        assert_eq!(places(key, cx), [Place::Conversation]);
        page.read_with(cx, |page, cx| page.queued().read(cx).messages().len() == 1)
            && reply.read_with(cx, |reply, _| reply.pending().len() == 1)
    });
    release(&user);
    stay_until_read(&shell, &page, &keys, Place::Conversation, cx);
    settle(&shell, cx);
    assert!(!present(cx, queued_id(&format!("pending-{key}"))));
}

#[gpui_kit::test]
fn a_message_sent_never_changes_place_before_it_is_read_by_a_bot_in_a_turn(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = made(&user);
    user.call("bot.send", json!({"bot": id, "message": "long job"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    until(&shell, cx, "its long step", |cx| {
        status(&shell, &id, cx).is_some()
    });

    let key = sent(&shell, &id, "status", cx);

    let keys = [(key, "status")];
    stay_until_read(&shell, &page, &keys, Place::OverTheComposer, cx);
}

#[gpui_kit::test]
fn messages_sent_stay_in_the_order_they_were_sent(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user);
    holding(&user, &id);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    until(&shell, cx, "its memory said", |cx| {
        status(&shell, &id, cx).as_deref() == Some("Tidying its memory…")
    });

    // It tidies its memory: each goes over the composer, under the ones that wait already.
    let mut keys = Vec::new();
    for text in ["status", "and the docs", "and the tests"] {
        let key = sent(&shell, &id, text, cx);
        keys.push((key, text));
        for (key, text) in &keys {
            assert_eq!(places(*key, cx), [Place::OverTheComposer], "{text}");
        }
        settle(&shell, cx);
    }
    release(&user);
    stay_until_read(&shell, &page, &keys, Place::OverTheComposer, cx);
}

#[gpui_kit::test]
fn an_answer_to_a_bot_s_card_is_taken_at_once_and_offers_nothing(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user);
    user.call("bot.send", json!({"bot": id, "message": "pick a colour"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    let ask = std::cell::Cell::new(0);
    until(&shell, cx, "its card", |cx| {
        let found = page.read_with(cx, |page, cx| {
            page.conversation()
                .read(cx)
                .blocks()
                .iter()
                .find_map(|b| match b {
                    Block::Question { seq, .. } => Some(*seq),
                    _ => None,
                })
        });
        ask.set(found.unwrap_or_default());
        present(cx, format!("ask-{}-question-0-option-0", ask.get()))
    });
    settle(&shell, cx);
    let ask = ask.get();
    cx.update(|window, cx| window.click(format!("ask-{ask}-question-0-option-0"), cx));
    settle(&shell, cx);
    if present(cx, format!("ask-{ask}-answer-send")) {
        cx.update(|window, cx| window.click(format!("ask-{ask}-answer-send"), cx));
    }

    // The step that hangs is cut, and nothing under the answer says it waits nor offers to change
    // it.
    let key = format!("ask-{ask}");
    let said = std::cell::RefCell::new(Vec::new());
    until(&shell, cx, "the bot's answer", |cx| {
        for which in ["send-now", "edit", "cancel"] {
            assert!(!present(cx, queued_button(&key, which)), "{which}");
        }
        said.borrow_mut()
            .extend(label(cx, format!("queued-{key}-waits")));
        told(&user, &id) == 1
    });
    let said = said.into_inner();
    assert!(said.iter().all(|s| s == SENDING), "{said:?}");
    assert_eq!(user.received_requests("session/cancel").len(), 1);
}

#[gpui_kit::test]
fn a_message_read_is_never_shown_in_both_places(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user);
    user.call("bot.send", json!({"bot": id, "message": "long job"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    until(&shell, cx, "its long step", |cx| {
        status(&shell, &id, cx).is_some()
    });

    let key = sent(&shell, &id, "status", cx);

    let deadline = Instant::now() + Duration::from_secs(30);
    let mut after = 0;
    // Each frame until well after it is read, its bubble's room folded away.
    while after < 40 {
        let over = present(cx, queued_id(&format!("pending-{key}")));
        let read = the_users_message_shows(&page, cx);
        assert!(!(over && read), "drawn in both places");
        assert!(over || read, "drawn nowhere");
        after += usize::from(read);
        assert!(Instant::now() < deadline, "never read");
        step(&shell, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

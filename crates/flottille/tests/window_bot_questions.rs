//! A bot's questions in the window (#1961, `docs/bots.md`, "Its questions"): its `ask` is the real
//! ask card in its conversation, with its questions, their options and "Something else…"; the
//! bell gathers it under the bot's avatar and name and its badge counts it as needing the user;
//! the bot's row says how many of its questions wait. On GPUI's test platform in front of a real
//! daemon with its own temporary HOME and XDG folders, a fake agent and a throwaway repository. No
//! window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::link::Connect;
use flottille_window::session::SessionPage;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_agent();
    set_up(&user);
    user
}

/// The fake agent's script, and the project `app` over a throwaway repository.
fn set_up(user: &User) {
    user.fake_script(json!({"turns": [
        {"when": "ship it", "do": [
            {"mcp": {"tool": "ask", "arguments": {"questions": [
                {"question": "Merge the export pull request now?",
                 "options": [{"label": "Merge"}, {"label": "Wait"}]},
                {"question": "Which format first?",
                 "options": [{"label": "CSV"}, {"label": "JSON"}]}
            ]}}},
            {"say": "Asked."}]},
        {"when": "ask twice", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Q1: which chart?"}}},
            {"mcp": {"tool": "ask", "arguments": {"question": "Q2: which colour?"}}},
            {"say": "Asked."}]},
        // A step that lasts until it is cut, and what cuts it.
        {"when": "long job", "do": [{"hang": true}]},
        {"when": "status", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Merged."}}}, {"say": "Told."}]},
        // The bot answers the user with `tell` (#2048).
        {"when": "Merge", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Merging."}}}, {"say": "Merging."}]},
        {"when": "Bars, blue", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Fine."}}}, {"say": "Fine."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

/// The default bot Ada: its id.
fn bot(user: &User) -> String {
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "default": true}),
    )
    .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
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
    let connect: Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1440.), px(1200.)));
    (shell, cx)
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
    for _ in 0..40 {
        step(shell, cx);
    }
}

fn has(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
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

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

fn page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<SessionPage>> {
    shell.read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
}

fn blocks(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<Block> {
    page(shell, cx)
        .map(|page| {
            page.read_with(cx, |page, cx| {
                page.conversation().read(cx).blocks().to_vec()
            })
        })
        .unwrap_or_default()
}

/// The numbers of the asks of the conversation, in order.
fn asks(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<u64> {
    blocks(shell, cx)
        .into_iter()
        .filter_map(|block| match block {
            Block::Question { seq, .. } => Some(seq),
            _ => None,
        })
        .collect()
}

/// Sends `text` from the composer of the bot's page.
fn send(shell: &Entity<Shell>, id: &str, text: &str, cx: &mut VisualTestContext) {
    let reply = shell
        .read_with(cx, |shell, _| shell.reply_of(id).cloned())
        .expect("the page's composer");
    let field = reply.read_with(cx, |reply, _| reply.field().clone());
    field.update_in(cx, |field, window, cx| field.set_value(text, window, cx));
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
}

/// The window on the bot's page, once its ask's card shows: the ask's number.
fn asked<'a>(
    user: &User,
    message: &str,
    cards: usize,
    cx: &'a mut TestAppContext,
) -> (String, Entity<Shell>, &'a mut VisualTestContext) {
    let id = bot(user);
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the bot's page", |cx| has(cx, "bot-header"));
    settle(&shell, cx);
    send(&shell, &id, message, cx);
    until(&shell, cx, "its asks in its conversation", |cx| {
        asks(&shell, cx).len() == cards
    });
    (id, shell, cx)
}

fn bell_unresolved(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |s, _| {
        s.snapshot()
            .bell
            .iter()
            // What the bot tells the user is in the bell too (#2048): its questions are counted.
            .filter(|item| item.kind == "question")
            .filter(|item| item.session.as_deref() == Some(id) && !item.resolved)
            .count()
    })
}

#[gpui_kit::test]
fn a_bots_ask_with_two_questions_is_one_card_with_both_their_options_and_something_else(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (_, shell, cx) = asked(&user, "ship it", 1, cx);
    let ask = asks(&shell, cx)[0];

    until(&shell, cx, "the card", |cx| {
        has(cx, format!("ask-{ask}-question-0-text"))
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, format!("ask-{ask}-question-step")).as_deref(),
        Some("1 of 2")
    );
    assert!(has(cx, format!("ask-{ask}-question-0-option-0")));
    assert!(has(cx, format!("ask-{ask}-question-0-option-1")));
    assert!(has(cx, format!("ask-{ask}-question-0-other")));
    click(&shell, cx, format!("ask-{ask}-question-next"));
    assert!(has(cx, format!("ask-{ask}-question-1-option-0")));
    assert!(has(cx, format!("ask-{ask}-question-1-other")));
}

#[gpui_kit::test]
fn the_bots_question_is_in_the_bell_under_its_avatar_and_name_and_counted_as_needing_you(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (id, shell, cx) = asked(&user, "ship it", 1, cx);

    until(&shell, cx, "the bell's item", |cx| {
        bell_unresolved(&shell, &id, cx) == 1
    });
    until(&shell, cx, "the badge", |cx| {
        shell.read_with(cx, |s, cx| s.top().read(cx).counts().0) == 1
    });
    let titles = shell.read_with(cx, |s, cx| s.bell_sessions(cx));
    assert_eq!(titles, ["Ada"]);
    click(&shell, cx, "bell");
    until(&shell, cx, "its group", |cx| {
        label(cx, flottille_window::shell::bell_group_title_id(&id)).as_deref() == Some("Ada")
    });
    assert!(has(cx, format!("bell-group-{id}-avatar")));
}

#[gpui_kit::test]
fn answering_the_bots_card_gives_it_one_message_and_folds_the_card(cx: &mut TestAppContext) {
    let user = user();
    let (id, shell, cx) = asked(&user, "ship it", 1, cx);
    let ask = asks(&shell, cx)[0];
    until(&shell, cx, "the card", |cx| {
        has(cx, format!("ask-{ask}-question-0-option-0"))
    });
    settle(&shell, cx);

    click(&shell, cx, format!("ask-{ask}-question-0-option-0"));
    if !has(cx, format!("ask-{ask}-question-1-option-0")) {
        click(&shell, cx, format!("ask-{ask}-question-next"));
    }
    click(&shell, cx, format!("ask-{ask}-question-1-option-0"));
    click(&shell, cx, format!("ask-{ask}-answer-send"));

    until(&shell, cx, "the bot's answer", |cx| {
        blocks(&shell, cx)
            .iter()
            .any(|b| matches!(b, Block::Text { text } if text == "Merging."))
    });
    until(&shell, cx, "the card folded to its answered form", |cx| {
        !has(cx, format!("ask-{ask}-question-text"))
            && has(cx, format!("ask-{ask}-answered-0"))
            && bell_unresolved(&shell, &id, cx) == 0
    });
    assert_eq!(
        label(cx, format!("ask-{ask}-answered-0-answer")).as_deref(),
        Some("Merge")
    );
    assert_eq!(
        label(cx, format!("ask-{ask}-answered-1-answer")).as_deref(),
        Some("CSV")
    );
    let prompts: Vec<String> = user
        .received_requests("session/prompt")
        .iter()
        .map(|r| r["params"]["prompt"].to_string())
        .collect();
    let answered: Vec<&String> = prompts
        .iter()
        .filter(|p| p.contains("Which format first?"))
        .collect();
    assert_eq!(answered.len(), 1, "{prompts:?}");
    assert!(answered[0].contains("CSV"), "{answered:?}");
}

#[gpui_kit::test]
fn a_message_in_the_bots_composer_leaves_its_asks_open(cx: &mut TestAppContext) {
    let user = user();
    let (id, shell, cx) = asked(&user, "ask twice", 2, cx);
    until(&shell, cx, "both in the bell", |cx| {
        bell_unresolved(&shell, &id, cx) == 2
    });

    send(&shell, &id, "Bars, blue", cx);

    until(&shell, cx, "the message read", |_| {
        user.received_requests("session/prompt")
            .iter()
            .any(|r| r["params"]["prompt"].to_string().contains("Bars, blue"))
    });
    settle(&shell, cx);
    assert_eq!(bell_unresolved(&shell, &id, cx), 2);
}

#[gpui_kit::test]
fn a_bot_whose_question_waits_says_needs_you_by_its_row_s_dot_alone(cx: &mut TestAppContext) {
    let user = user();
    let (id, shell, cx) = asked(&user, "ship it", 1, cx);
    // Its pulsing dot on the row, which leaves with the state: no word, row or header (#2112).
    let dot = gpui_kit::ElementId::Name(format!("bot-row-{id}-mark").into());
    let drawn = |cx: &mut VisualTestContext| {
        let dot = dot.clone();
        cx.update(|window, _| window.try_find(dot).is_some())
    };
    until(&shell, cx, "the row's dot", drawn);
    settle(&shell, cx);
    let state = flottille_window::bots::bot_state_id(&id);
    assert!(
        cx.update(|window, _| window.try_find(state).is_none()),
        "no state in words"
    );
    assert!(drawn(cx), "the needs-you dot on the row");

    for ask in asks(&shell, cx) {
        user.call(
            "agent.answer",
            json!({"agent": id, "question": ask, "answers": [
                {"choices": ["Merge"]}, {"choices": ["CSV"]}
            ]}),
        )
        .unwrap();
    }

    until(&shell, cx, "the dot left with the state", |cx| !drawn(cx));
    let row = cx.update(|window, _| {
        window
            .try_find(flottille_window::bots::bot_row_id(&id))
            .map(|found| found.bounds())
    });
    assert!(row.is_some(), "the row stays");
}

/// The window of the pc, signing as its device the requests to its other machines.
fn window_signing<'a>(
    machine: &crate::remote::Machine,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let user = &machine.user;
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: Connect = Arc::new(user.connector());
    let device = Some(flottille_window::device::Device::in_folder(
        user.path("state/flottille/remote"),
    ));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1440.), px(1200.)));
    let folder = machine.folder();
    let sign: flottille_window::link::Sign = Arc::new(move |target, request| {
        let key = flottille_link::DeviceKey::load(&crate::remote::NoKeyring, &folder)
            .map_err(|error| std::io::Error::other(error.to_string()))?
            .ok_or_else(|| std::io::Error::other("no device key"))?;
        let signed = flottille_link::Request::sign(
            &key,
            &request.id,
            target,
            &request.method,
            &request.params,
            std::time::SystemTime::now(),
        )
        .map_err(|error| std::io::Error::other(error.to_string()))?;
        serde_json::to_value(signed).map_err(std::io::Error::other)
    });
    shell.update(cx, |shell, _| shell.sign_with(sign));
    (shell, cx)
}

#[gpui_kit::test]
fn another_machines_bot_asks_and_its_card_answered_here_reaches_it(cx: &mut TestAppContext) {
    use crate::remote::{Machine, pc_and_server_on};
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    set_up(&pc.user);
    set_up(&server.user);
    let id = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    server
        .user
        .call("bot.send", json!({"bot": id, "message": "ship it"}))
        .unwrap();
    let there = flottille_window::model::elsewhere_id("server", &id);
    let (shell, cx) = window_signing(&pc, cx);
    until(&shell, cx, "the server's bot listed", |cx| {
        has(cx, flottille_window::bots::bot_row_id(&id))
    });

    // The bell here groups it under the bot's name and avatar; its row says it needs you.
    until(&shell, cx, "the bell's group, under the bot", |cx| {
        shell.read_with(cx, |s, cx| s.bell_sessions(cx)) == ["Ada"]
    });
    let dot = gpui_kit::ElementId::Name(format!("bot-row-{id}-mark").into());
    until(&shell, cx, "the row says it needs you", |cx| {
        cx.update(|window, _| window.try_find(dot.clone()).is_some())
    });
    click(&shell, cx, "bell");
    until(&shell, cx, "its group's title and avatar", |cx| {
        label(cx, flottille_window::shell::bell_group_title_id(&there)).as_deref() == Some("Ada")
            && has(cx, format!("bell-group-{there}-avatar"))
    });

    // A click on its row opens the bot's page, its card there.
    let row = server.user.call("notifications.list", json!({})).unwrap()["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["kind"] == "question")
        .expect("the server's notification")["id"]
        .as_u64()
        .unwrap();
    click(&shell, cx, format!("bell-n-{row}@server"));
    until(&shell, cx, "the bot's page with its card", |cx| {
        asks(&shell, cx).len() == 1
    });
    let ask = asks(&shell, cx)[0];
    until(&shell, cx, "the card", |cx| {
        has(cx, format!("ask-{ask}-question-0-option-0"))
    });
    settle(&shell, cx);
    click(&shell, cx, format!("ask-{ask}-question-0-option-0"));
    if !has(cx, format!("ask-{ask}-question-1-option-0")) {
        click(&shell, cx, format!("ask-{ask}-question-next"));
    }
    click(&shell, cx, format!("ask-{ask}-question-1-option-0"));
    click(&shell, cx, format!("ask-{ask}-answer-send"));

    // The answer reached the bot, on its machine.
    let answered = || {
        server
            .user
            .received_requests("session/prompt")
            .iter()
            .any(|r| {
                r["params"]["prompt"]
                    .to_string()
                    .contains("Which format first?")
            })
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    while !answered() {
        assert!(
            Instant::now() < deadline,
            "the answer never reached the bot"
        );
        step(&shell, cx);
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        !pc.user
            .received_requests("session/prompt")
            .iter()
            .any(|r| r["params"]["prompt"]
                .to_string()
                .contains("Which format first?")),
        "never on this machine"
    );
}

/// #2439: one of this machine is `window_bot_no_queue`'s, a session's `window_conversation`'s.
#[gpui_kit::test]
fn a_message_read_by_another_machines_bot_is_never_shown_in_both_places(cx: &mut TestAppContext) {
    use crate::remote::{Machine, pc_and_server_on};
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    set_up(&pc.user);
    set_up(&server.user);
    let id = bot(&server.user);
    server
        .user
        .call("bot.send", json!({"bot": id, "message": "long job"}))
        .unwrap();
    let (shell, cx) = window_signing(&pc, cx);
    let row = flottille_window::bots::bot_row_id(&id);
    until(&shell, cx, "the server's bot listed", |cx| {
        has(cx, row.clone())
    });
    settle(&shell, cx);
    click(&shell, cx, row);
    let reply = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        page(shell, cx)?;
        shell.read_with(cx, |shell, _| {
            // Kept under its row, by its id or by its machine's and its id.
            let there = flottille_window::model::elsewhere_id("server", &id);
            let kept = shell.reply_of(&there).or_else(|| shell.reply_of(&id));
            kept.cloned()
        })
    };
    until(&shell, cx, "its page, its long step on", |cx| {
        reply(&shell, cx).is_some_and(|reply| reply.read_with(cx, |r, _| r.is_running()))
    });
    let reply = reply(&shell, cx).unwrap();
    let field = reply.read_with(cx, |reply, _| reply.field().clone());
    field.update_in(cx, |field, window, cx| {
        field.set_value("status", window, cx)
    });
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
    let key = reply.read_with(cx, |reply, _| reply.pending()[0].key);

    let deadline = Instant::now() + Duration::from_secs(30);
    let mut after = 0;
    while after < 40 {
        step(&shell, cx);
        let over = has(
            cx,
            flottille_window::queued::queued_id(&format!("pending-{key}")),
        );
        let read = blocks(&shell, cx)
            .iter()
            .any(|b| matches!(b, Block::Message { text, .. } if text == "status"));
        assert!(!(over && read), "drawn in both places");
        assert!(over || read, "drawn nowhere");
        after += usize::from(read);
        assert!(Instant::now() < deadline, "never read");
        std::thread::sleep(Duration::from_millis(5));
    }
}

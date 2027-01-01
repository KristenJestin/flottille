//! What a bot or a session asks stands above the field (#2683): each kind answered there by mouse
//! and by keyboard, in one stack, the oldest first; the field stays the user's meanwhile; who asks
//! is named and opened from the card; a machine that is off keeps its card. On GPUI's test platform
//! in front of real daemons whose agents are the fake ACP agent, with throwaway users. No window
//! opens on a screen.

use std::time::Duration;

use flottille_window::Shell;
use flottille_window::session::SessionPage;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    ElementId, Entity, Focusable as _, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext,
    Window, px, size,
};
use serde_json::{Value, json};

use crate::common::User;
use crate::window_bot_rail::{
    add, bot, bounds_of, click, eventually, its_page, label, launched, present, settle, step, top,
    until, user, window,
};

/// A request held for the user, as the gate of its daemon keeps it.
struct Held<'a> {
    number: u64,
    agent: &'a str,
    tool: &'a str,
    call: Value,
    /// What it changes, in words, for an action.
    says: Value,
    /// The title and the button of what it does, and its kind.
    deed: (&'a str, &'a str, &'a str),
    at: u64,
}

impl<'a> Held<'a> {
    fn new(number: u64, agent: &'a str) -> Self {
        Held {
            number,
            agent,
            tool: "run",
            call: json!({"line": "git push -u origin maps"}),
            says: json!([]),
            deed: ("put_online", "Put this work online?", "Put it online"),
            at: 1_790_000_000_000 + number,
        }
    }

    fn keep(self, user: &User) {
        let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
        store.busy_timeout(Duration::from_secs(5)).unwrap();
        let (code, title, button) = self.deed;
        let deed = json!({"code": code, "undone": code == "put_online",
            "says": {"title": title, "does": "What it does, in a sentence.", "button": button}});
        let kind = if self.says == json!([]) {
            "call"
        } else {
            "action"
        };
        store
            .execute(
                "INSERT INTO approval_requests (number, agent, call_key, tool, arguments, shown, \
                 reasons, sensitive, identity, held_by, forwards, state, created_at, kind, says, \
                 deed) VALUES (?1, ?2, ?3, ?4, ?5, ?5, '[]', 0, ?3, 'user', '[]', 'pending', ?6, \
                 ?7, ?8, ?9)",
                rusqlite::params![
                    self.number,
                    self.agent,
                    format!("held-{}", self.number),
                    self.tool,
                    self.call.to_string(),
                    self.at,
                    kind,
                    self.says.to_string(),
                    deed.to_string()
                ],
            )
            .unwrap();
    }
}

fn waits(user: &User, number: u64) -> bool {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .iter()
        .any(|request| request["number"] == number)
}

fn entries_asked(user: &User) -> Vec<Value> {
    user.call("vault.asks", json!({})).unwrap()["asks"]
        .as_array()
        .unwrap()
        .clone()
}

/// The numbers of the questions of `agent` that wait for the user.
fn questions(user: &User, agent: &str) -> Vec<u64> {
    let tree = user.call("agent.tree", json!({"agent": agent})).unwrap();
    tree["agents"][0]["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|question| question["seq"].as_u64())
        .collect()
}

/// `id` is drawn above the field of the page, and nowhere in its rail.
fn above_the_field(cx: &mut VisualTestContext, id: &str) {
    let (card, field) = (bounds_of(cx, id.to_owned()), bounds_of(cx, "reply"));
    assert!(
        card.bottom() <= field.top() + px(0.5),
        "{id} {card:?} over {field:?}"
    );
    assert!(
        card.left() >= field.left() - px(0.5) && card.right() <= field.right() + px(0.5),
        "{id} {card:?} as wide as {field:?}"
    );
    cx.update(|window, _| {
        let rail = window.try_find("session-rail").is_some();
        assert!(
            !rail
                || window
                    .within("session-rail")
                    .try_find(id.to_owned())
                    .is_none()
        );
    });
}

/// The keyboard goes from stop to stop until the button `id` has the focus, and presses it.
fn press_by_keyboard(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    let ring = format!("{id}-focus-ring");
    let has_it = |cx: &mut VisualTestContext| {
        for _ in 0..12 {
            step(shell, cx);
        }
        gpui_design_system::seen::seen(ring.clone()).is_some_and(|shown| shown > 0.)
    };
    // The ring is for the keyboard: a key first says that it is what the user has in hand.
    let reached = (0..80).any(|_| {
        cx.simulate_keystrokes("tab");
        if has_it(cx) {
            return true;
        }
        cx.update(|window, cx| window.focus_next(cx));
        has_it(cx)
    });
    assert!(reached, "{id} is a stop of the keyboard");
    cx.simulate_keystrokes("enter");
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("enter").unwrap(),
    });
    settle(shell, cx);
}

/// What the field holds, and whether it has the focus.
fn field(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> (String, bool) {
    let field = page.read_with(cx, |page, cx| {
        page.reply().unwrap().read(cx).field().clone()
    });
    cx.update(|window, cx| {
        let field = field.read(cx);
        (
            field.value().to_string(),
            field.focus_handle(cx).is_focused(window),
        )
    })
}

#[gpui_kit::test]
fn each_kind_is_answered_above_the_field_by_mouse_and_by_keyboard(cx: &mut TestAppContext) {
    let user = user();
    // An entry its project sees gives it the `vault` tool.
    user.call(
        "vault.set",
        json!({"name": "zone-login", "secret": "an-invented-secret", "project": "app"}),
    )
    .unwrap();
    let (id, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);

    // A call, a deletion, and an action that changes the project: each twice, the one answered with
    // the mouse, the other with the keyboard.
    for (pair, by_hand) in [(0, true), (1, false)] {
        let first = pair * 3 + 1;
        Held::new(first, &id).keep(&user);
        Held {
            call: json!({"line": "rm -r out"}),
            deed: ("delete", "Delete 214 files?", "Delete them"),
            ..Held::new(first + 1, &id)
        }
        .keep(&user);
        Held {
            tool: "tasks",
            call: json!({"action": "add", "name": "maps"}),
            says: json!(["Add the task maps"]),
            deed: ("project", "Add a task to the project?", "Add it"),
            ..Held::new(first + 2, &id)
        }
        .keep(&user);
        page.update(cx, |page, cx| page.read_again(cx));
        for number in first..first + 3 {
            let allow = format!("allow-{number}");
            until(&shell, cx, "its card", |cx| present(cx, allow.clone()));
            settle(&shell, cx);
            above_the_field(cx, &format!("approval-{number}"));
            let deny = format!("deny-{number}");
            assert_eq!(label(cx, deny.clone()).as_deref(), Some("No"));
            match by_hand {
                true => click(&shell, cx, deny.clone()),
                false => press_by_keyboard(&shell, cx, &deny),
            }
            until(&shell, cx, "it leaves", |cx| !present(cx, deny.clone()));
            assert!(!waits(&user, number), "{number} answered");
        }
    }

    // A vault entry.
    for (name, by_hand) in [("staging-login", true), ("forge-login", false)] {
        let asked = mcp.call(
            "vault",
            json!({"action": "ask", "in_project": "app", "name": name, "why": "to sign in"}),
        );
        assert!(!asked.error, "{}", asked.text);
        let number = entries_asked(&user)[0]["ask"].as_u64().unwrap();
        let dismiss = format!("vault-ask-{number}-dismiss");
        until(&shell, cx, "its card", |cx| present(cx, dismiss.clone()));
        settle(&shell, cx);
        above_the_field(cx, &format!("vault-ask-{number}"));
        match by_hand {
            true => click(&shell, cx, dismiss.clone()),
            false => press_by_keyboard(&shell, cx, &dismiss),
        }
        until(&shell, cx, "it leaves", |cx| !present(cx, dismiss.clone()));
        assert!(entries_asked(&user).is_empty(), "{name} answered");
    }

    // A question: its answer written, then sent by the mouse, or by the keys alone.
    for by_hand in [true, false] {
        let asked = mcp.call("ask", json!({"question": "Make a new key?"}));
        assert!(!asked.error, "{}", asked.text);
        let seq = questions(&user, &id)[0];
        let send = format!("ask-{seq}-answer-send");
        until(&shell, cx, "its card", |cx| present(cx, send.clone()));
        settle(&shell, cx);
        above_the_field(cx, &format!("ask-{seq}-question-text"));
        let words = page.read_with(cx, |page, cx| {
            let card = page.ask_dock().read(cx).shown().unwrap();
            card.read(cx).field(0).clone()
        });
        let writes = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| words.read(cx).focus_handle(cx).is_focused(window))
        };
        match by_hand {
            true => cx.update(|window, cx| {
                let focus = words.read(cx).focus_handle(cx);
                window.focus(&focus, cx)
            }),
            false => {
                let reached = (0..120).any(|_| {
                    cx.update(|window, cx| window.focus_next(cx));
                    step(&shell, cx);
                    writes(cx)
                });
                assert!(reached, "its field is a stop of the keyboard");
            }
        }
        cx.simulate_input("Yes");
        settle(&shell, cx);
        match by_hand {
            true => click(&shell, cx, send.clone()),
            false => cx.simulate_keystrokes("ctrl-enter"),
        }
        until(&shell, cx, "it leaves", |cx| !present(cx, send.clone()));
        assert!(questions(&user, &id).is_empty());
    }
    until(&shell, cx, "the stack folded away", |cx| {
        !present(cx, "ask-dock")
    });
}

#[gpui_kit::test]
fn on_a_session_s_page_what_waits_is_in_one_place(cx: &mut TestAppContext) {
    let user = crate::window_shell_session::user();
    let (lead, mcp) = crate::window_shell_session::lead(&user);
    let (shell, cx) = crate::window_shell_session::open_session(&user, &lead, 1440., cx);
    let held = mcp.call("fs_read", json!({"path": ".env"}));
    assert!(held.text.contains("request #"), "{}", held.text);
    until(&shell, cx, "its card", |cx| present(cx, "allow-1"));
    settle(&shell, cx);
    above_the_field(cx, "approval-1");
    let said: Vec<String> = cx.update(|window, _| {
        window
            .within("session-page")
            .elements()
            .iter()
            .filter_map(|element| element.label().map(str::to_lowercase))
            .filter(|label| label.contains("waiting for you"))
            .collect()
    });
    assert!(said.is_empty(), "{said:?}");
    // In a narrow window too, with its rail away in its drawer.
    cx.simulate_resize(size(px(900.), px(800.)));
    settle(&shell, cx);
    above_the_field(cx, "approval-1");
    click(&shell, cx, "deny-1");
    until(&shell, cx, "it leaves", |cx| !present(cx, "ask-dock"));
}

#[gpui_kit::test]
fn the_field_stays_usable_while_a_card_comes(cx: &mut TestAppContext) {
    let user = user();
    let (id, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    click(&shell, cx, "reply-field");
    cx.simulate_input("Draw the");
    Held::new(1, &id).keep(&user);
    page.update(cx, |page, cx| page.read_again(cx));
    until(&shell, cx, "its card", |cx| present(cx, "allow-1"));
    let asked = mcp.call("ask", json!({"question": "Make a new key?"}));
    assert!(!asked.error, "{}", asked.text);
    let seq = questions(&user, &id)[0];
    until(&shell, cx, "the question's card", |cx| {
        present(cx, format!("ask-{seq}-question-text"))
    });
    settle(&shell, cx);
    cx.simulate_input(" maps");
    settle(&shell, cx);
    assert_eq!(field(&page, cx), ("Draw the maps".to_owned(), true));
    assert!(waits(&user, 1), "nothing typed answers a card");
    // A press on a card leaves the words where they are, and the user writes on.
    click(&shell, cx, "deny-1");
    cx.simulate_input(" first");
    settle(&shell, cx);
    assert_eq!(field(&page, cx), ("Draw the maps first".to_owned(), true));
}

#[gpui_kit::test]
fn what_is_answered_on_another_device_leaves_the_stack(cx: &mut TestAppContext) {
    let user = user();
    let (id, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    Held::new(1, &id).keep(&user);
    page.update(cx, |page, cx| page.read_again(cx));
    let asked = mcp.call("ask", json!({"question": "Make a new key?"}));
    assert!(!asked.error, "{}", asked.text);
    let seq = questions(&user, &id)[0];
    let question = format!("ask-{seq}-question-text");
    until(&shell, cx, "both cards", |cx| {
        present(cx, "allow-1") && present(cx, question.clone())
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, "ask-dock-count").as_deref(),
        Some("2 wait for you")
    );

    user.call("approval.deny", json!({"number": 1})).unwrap();
    until(&shell, cx, "the request leaves", |cx| {
        !present(cx, "allow-1")
    });
    settle(&shell, cx);
    assert!(present(cx, question.clone()) && !present(cx, "ask-dock-count"));
    user.call(
        "agent.answer",
        json!({"agent": id, "question": seq, "answers": [{"text": "Yes"}]}),
    )
    .unwrap();
    until(&shell, cx, "the question leaves", |cx| {
        !present(cx, "ask-dock")
    });
}

#[gpui_kit::test]
fn several_wait_in_one_stack_the_oldest_first_with_their_count(cx: &mut TestAppContext) {
    let user = user();
    let (id, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    let asked = mcp.call("ask", json!({"question": "Make a new key?"}));
    assert!(!asked.error, "{}", asked.text);
    let seq = questions(&user, &id)[0];
    // One asked before the question, one after it, listed the other way round.
    Held {
        at: 4_000_000_000_000,
        ..Held::new(1, &id)
    }
    .keep(&user);
    Held::new(2, &id).keep(&user);
    page.update(cx, |page, cx| page.read_again(cx));
    let question = format!("ask-{seq}-question-text");
    until(&shell, cx, "the three", |cx| {
        present(cx, "allow-1") && present(cx, "allow-2") && present(cx, question.clone())
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, "ask-dock-count").as_deref(),
        Some("3 wait for you")
    );
    let tops = ["approval-2", question.as_str(), "approval-1"].map(|id| top(cx, id.to_owned()));
    assert!(tops[0] < tops[1] && tops[1] < tops[2], "{tops:?}");

    // Ten more: they scroll, and the talk keeps its room.
    for number in 3..13 {
        Held::new(number, &id).keep(&user);
    }
    page.update(cx, |page, cx| page.read_again(cx));
    until(&shell, cx, "them all", |cx| present(cx, "allow-12"));
    for height in [1600., 800., 520.] {
        cx.simulate_resize(size(px(1400.), px(height)));
        settle(&shell, cx);
        let (stack, field) = (bounds_of(cx, "ask-dock"), bounds_of(cx, "reply"));
        let talk = stack.top() - bounds_of(cx, "session-header").bottom();
        assert!(talk >= px(120.), "{height}: {talk:?} of the talk in sight");
        assert!(stack.bottom() <= field.top() && field.bottom() <= px(height));
    }
}

#[gpui_kit::test]
fn a_led_session_and_an_agent_of_a_session_are_named_and_opened_from_their_card(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (id, mcp) = bot(&user);
    let task = add(&mcp, "Fix the login");
    let session = launched(&user, &mcp, task);
    user.call(
        "agent.send",
        json!({"agent": session, "message": "Check the login tests."}),
    )
    .unwrap();
    let agents = || {
        user.call("agent.tree", json!({"agent": session})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .clone()
    };
    eventually("its own agent", || {
        agents()
            .iter()
            .any(|agent| agent["agent"]["title"] == "Its tests")
    });
    let helper = agents()
        .iter()
        .find(|agent| agent["agent"]["title"] == "Its tests")
        .and_then(|agent| agent["agent"]["id"].as_str().map(str::to_owned))
        .unwrap();
    Held::new(1, &session).keep(&user);
    Held {
        call: json!({"line": "git push", "why": "The checks run online."}),
        ..Held::new(2, &helper)
    }
    .keep(&user);
    Held::new(3, &id).keep(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    until(&shell, cx, "the cards", |cx| {
        present(cx, "allow-1") && present(cx, "allow-2") && present(cx, "allow-3")
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, "approval-said-1").as_deref(),
        Some("The session “Login” asks")
    );
    assert_eq!(
        label(cx, "approval-said-2").as_deref(),
        Some("The agent “Its tests”, for “Login”, says: The checks run online.")
    );
    // The bot itself, on its own page, is not named for nothing.
    assert!(!present(cx, "approval-said-3") && !present(cx, "approval-asker-3"));

    // A session of the bot's opens over its page (#2685), on the one of its agents that asks.
    for (number, opens) in [(1, &session), (2, &helper)] {
        let name = ElementId::Name(format!("approval-asker-{number}").into());
        cx.update(|window, cx| window.click(name, cx));
        until(&shell, cx, "who asks, shown over the bot's page", |cx| {
            let front = shell.read_with(cx, |shell, cx| {
                shell.main().read(cx).session_page().cloned().unwrap()
            });
            front.read_with(cx, |front, _| {
                front.id() == session && front.shown() == opens
            })
        });
        settle(&shell, cx);
        let card = ElementId::Name(format!("allow-{number}").into());
        let said = ElementId::Name(format!("approval-said-{number}").into());
        cx.update(|window, _| {
            // Above its own field, and on its bot's page still, where it is named. On its own page
            // the session is not named, its agent is.
            for page in ["session-panel", "session-under"] {
                let card = window.within(page).find(card.clone()).bounds();
                // An agent of a session has no field of its own.
                if let Some(field) = window.within(page).try_find("reply") {
                    assert!(card.bottom() <= field.bounds().top() + px(0.5), "{page}");
                }
            }
            let named = |window: &mut Window, page: &'static str| {
                window.within(page).try_find(said.clone()).is_some()
            };
            assert!(named(window, "session-under"));
            assert_eq!(named(window, "session-panel"), number == 2);
            // What the bot itself asks is not its session's.
            let bots = window.within("session-panel").try_find("allow-3");
            assert!(bots.is_none());
        });
        cx.simulate_keystrokes("escape");
        until(&shell, cx, "the bot's page alone", |cx| {
            !present(cx, "session-panel")
        });
        settle(&shell, cx);
        assert!(page.read_with(cx, |page, _| page.shown() == id));
    }

    // Answered in the panel, it leaves the bot's page too.
    let name = ElementId::Name("approval-asker-1".into());
    cx.update(|window, cx| window.click(name, cx));
    until(&shell, cx, "the session over the bot's page", |cx| {
        present(cx, "session-panel")
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.within("session-panel").click("deny-1", cx));
    until(&shell, cx, "it leaves both", |cx| {
        cx.update(|window, _| {
            ["session-panel", "session-under"]
                .iter()
                .all(|page| window.within(*page).try_find("deny-1").is_none())
        })
    });
    assert!(!waits(&user, 1) && waits(&user, 2) && waits(&user, 3));
}

#[gpui_kit::test]
fn a_machine_that_goes_off_keeps_its_card_and_gives_it_back(cx: &mut TestAppContext) {
    let (_hub, pc, server, id) = crate::window_bot_tell::a_bot_on_the_server();
    server
        .user
        .call("bot.send", json!({"bot": id, "message": "status"}))
        .unwrap();
    let (shell, cx, page) = crate::window_bot_tell::its_page_on_the_pc(&pc, &id, cx);
    Held::new(1, &id).keep(&server.user);
    page.update(cx, |page, cx| page.read_again(cx));
    until(&shell, cx, "its card", |cx| present(cx, "deny-1"));
    settle(&shell, cx);
    assert!(!present(cx, "approval-off-1"));

    assert!(server.user.run(&["daemon", "stop"]).status.success());
    pc.wait_for("server", "offline");
    until(&shell, cx, "why it waits", |cx| {
        present(cx, "approval-off-1")
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, "approval-off-1").as_deref(),
        Some("server is off. You can answer when it is back.")
    );
    // The card says it, once.
    assert!(!present(cx, "bot-off"));
    for button in ["deny-1", "allow-1"] {
        click(&shell, cx, button);
        assert!(present(cx, button));
    }
    assert!(!present(cx, "approval-error-1"), "nothing was sent");

    server.user.status();
    pc.wait_for("server", "online");
    until(&shell, cx, "the line folds away", |cx| {
        !present(cx, "approval-off-1")
    });
    let back = shell.read_with(cx, |shell, cx| {
        (shell.toasts().read(cx).toasts()).any(|toast| toast.title() == "server is back")
    });
    assert!(back, "who still waits is said");
    assert!(waits(&server.user, 1));
    until(&shell, cx, "the answer there", |cx| {
        if present(cx, "deny-1") {
            cx.update(|window, cx| window.click("deny-1", cx));
        }
        !waits(&server.user, 1)
    });
}

#[gpui_kit::test]
fn a_card_says_what_it_does_by_its_icon_its_sign_and_its_button(cx: &mut TestAppContext) {
    let user = user();
    let (id, _mcp) = bot(&user);
    Held::new(1, &id).keep(&user);
    Held {
        deed: ("delete", "Delete 214 files?", "Delete them"),
        ..Held::new(2, &id)
    }
    .keep(&user);
    let (shell, cx) = window(&user, cx);
    its_page(&shell, cx);
    until(&shell, cx, "the cards", |cx| present(cx, "allow-2"));
    settle(&shell, cx);
    assert_eq!(label(cx, "allow-1").as_deref(), Some("Put it online"));
    assert_eq!(label(cx, "allow-2").as_deref(), Some("Delete them"));
    assert_eq!(
        label(cx, "approval-undone-1").as_deref(),
        Some("Can be undone")
    );
    assert!(!present(cx, "approval-undone-2"));
    for number in [1, 2] {
        assert!(!present(cx, format!("approval-class-{number}")));
    }
}

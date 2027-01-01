//! The form of a bot, made and changed (#2696, `docs/bots.md`, "New bot"): made with three clicks, its
//! name and its face drawn; the greeting of its page, which is Flottille's; what a form closed keeps;
//! a bot changed elsewhere meanwhile. On GPUI's test platform in front of a real daemon, or two with
//! their hub, each with its own temporary HOME and XDG folders. No window opens on a screen.

use crate::common;
use crate::remote::{Machine, pc_and_server_on};
use crate::window_bots::window_signing;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// The names a new bot is given, as the window's file has them.
fn names() -> Vec<&'static str> {
    let names = flottille_window::sentences::said("bot_form.names");
    names.split_whitespace().collect()
}

fn add_project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "first", "do": [{"say": "I would read the tickets."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    add_project(&user, "atlas");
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
    let connect: Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1400.), px(2000.)));
    (shell, cx)
}

fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

#[track_caller]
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

/// Drawn, and taller than nothing: not folded away.
fn shown(cx: &mut VisualTestContext, id: &str) -> bool {
    let id = ElementId::Name(id.to_owned().into());
    cx.update(|window, _| {
        window
            .try_find(id)
            .is_some_and(|found| f32::from(found.bounds().size.height) > 0.5)
    })
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = ElementId::Name(id.to_owned().into());
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

fn open_new_bot(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    until(shell, cx, "the Bots section", |cx| {
        cx.update(|window, _| {
            window
                .try_find(flottille_window::bots::new_bot_id())
                .is_some()
        })
    });
    // The bots are read: a name one has is not drawn.
    settle(shell, cx);
    click(shell, cx, flottille_window::bots::new_bot_id());
}

fn made(user: &User, name: &str, more: Value) -> String {
    let mut asked = json!({"name": name, "look": {"colour": "#4f8cf7"}});
    for (key, value) in more.as_object().unwrap() {
        asked[key] = value.clone();
    }
    let made = user.call("bot.create", asked).unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

fn bots(user: &User) -> Vec<Value> {
    let listed = user.call("bot.list", json!({})).unwrap();
    listed["bots"].as_array().unwrap().clone()
}

/// The name and the text of what it does in New bot.
fn new_bot_held(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (String, String) {
    shell.read_with(cx, |shell, cx| {
        let dialog = shell.new_bot_dialog().read(cx);
        (
            dialog.name_field().read(cx).value().to_string(),
            dialog.role_field().read(cx).value().to_string(),
        )
    })
}

/// The same in the settings of a bot.
fn settings_held(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (String, String) {
    shell.read_with(cx, |shell, cx| {
        let dialog = shell.bot_settings_dialog().read(cx);
        (
            dialog.name_field().read(cx).value().to_string(),
            dialog.role_field().read(cx).value().to_string(),
        )
    })
}

fn write(shell: &Entity<Shell>, cx: &mut VisualTestContext, field: &str, text: &str) {
    click(shell, cx, ElementId::Name(field.to_owned().into()));
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(text);
    settle(shell, cx);
}

#[track_caller]
fn open_settings(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) {
    until(shell, cx, "the bot listed", |cx| {
        shell.read_with(cx, |shell, _| {
            shell.snapshot().bots.iter().any(|bot| bot.id == id)
        })
    });
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(id, window, cx)
    });
    until(shell, cx, "its settings", |cx| {
        shell.read_with(cx, |shell, cx| {
            shell.bot_settings_dialog().read(cx).bot_id() == Some(id)
        })
    });
    settle(shell, cx);
}

fn close_settings(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, cx| {
        shell
            .bot_settings_dialog()
            .update(cx, |dialog, cx| dialog.close(cx))
    });
    settle(shell, cx);
}

fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |shell, cx| {
        let toasts = shell.toasts().read(cx);
        toasts.toasts().map(|t| t.title().to_string()).collect()
    })
}

// ── Made ──────────────────────────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn made_with_three_clicks_and_its_routine_is_the_first_it_offers(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    // One.
    open_new_bot(&shell, cx);
    let (name, role) = new_bot_held(&shell, cx);
    assert!(names().contains(&name.as_str()), "a name is drawn: {name}");
    assert_eq!(role, "");
    // Two: one of three examples, which fills what it does.
    for example in [
        "new-bot-example-0",
        "new-bot-example-1",
        "new-bot-example-2",
    ] {
        assert!(shown(cx, example), "{example}");
    }
    click(&shell, cx, "new-bot-example-2");
    let (_, role) = new_bot_held(&shell, cx);
    assert!(role.starts_with("Every Monday"), "{role}");
    assert!(!shown(cx, "new-bot-example-0"), "they fold away");
    // Three.
    click(&shell, cx, "new-bot-create");
    until(&shell, cx, "the bot made", |_| !bots(&user).is_empty());
    let bot = bots(&user)[0].clone();
    assert_eq!(bot["name"], json!(name));
    assert_eq!(bot["role"], json!(role));
    assert!(bot["look"]["face"]["head"].is_string(), "{bot:#}");

    // Its page says hello, and offers its routine first.
    until(&shell, cx, "its greeting", |cx| shown(cx, "bot-greeting"));
    let hello = label(cx, "bot-greeting").unwrap();
    assert!(
        hello.starts_with(&format!("Hello, I am {name}.")),
        "{hello}"
    );
    settle(&shell, cx);
    let first = label(cx, "bot-opening-0").unwrap();
    assert!(first.starts_with("Every Monday"), "{first}");
    assert!(shown(cx, "bot-opening-2") && !shown(cx, "bot-opening-3"));
}

/// A user whose programs offer two models, listed.
fn user_with_models() -> User {
    let user = User::with_fake_providers().with_env("FLOTTILLE_TEST_LIST_MODELS", "1");
    let script = json!({"models": ["opus", "haiku"], "efforts": ["low", "high"], "turns": []});
    user.provider_script("claude", script);
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    add_project(&user, "atlas");
    user
}

/// The models New bot would make a bot with.
fn models_asked(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Value {
    shell.read_with(cx, |shell, cx| {
        let dialog = shell.new_bot_dialog().read(cx);
        dialog.params(cx).unwrap()["models"].clone()
    })
}

#[gpui_kit::test]
fn new_bot_opens_on_what_was_chosen_for_a_new_bot_and_makes_it_so(cx: &mut TestAppContext) {
    let user = user_with_models();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the models listed", |cx| {
        shell.read_with(cx, |shell, _| {
            let claude = shell.providers().get("claude");
            claude.is_some_and(|claude| claude.models.is_some())
        })
    });
    // Nothing chosen: any model, and its helpers as its sessions.
    open_new_bot(&shell, cx);
    let none = models_asked(&shell, cx);
    assert_eq!(none["bot"], Value::Null, "{none}");
    assert_eq!(none["sessions_models"], json!([]), "{none}");
    assert_eq!(none["helpers_as_sessions"], true, "{none}");
    click(&shell, cx, "new-bot-dialog-close");

    let chosen = json!({"bot": "haiku", "bot_provider": "claude", "bot_effort": "high",
        "sessions": null, "helpers": null,
        "sessions_models": [
            {"provider": "claude", "model": "opus", "for": "Most of the work"},
            {"provider": "claude", "model": "haiku", "for": "Small tasks"}],
        "helpers_models": [{"provider": "claude", "model": "haiku"}]});
    user.call("bot.set_starts", json!({"models": chosen}))
        .unwrap();
    open_new_bot(&shell, cx);
    until(&shell, cx, "the models chosen for a new bot", |cx| {
        models_asked(&shell, cx)["bot"] == "haiku"
    });
    settle(&shell, cx);
    assert!(shown(cx, "new-bot-sessions-model-usual"));
    assert!(shown(cx, "new-bot-sessions-model-1"));
    assert!(shown(cx, "new-bot-helpers-model"));
    let asked = models_asked(&shell, cx);

    // It is no change of the form: closed, there is nothing to start over.
    click(&shell, cx, "new-bot-dialog-close");
    open_new_bot(&shell, cx);
    until(&shell, cx, "the same again", |cx| {
        models_asked(&shell, cx) == asked
    });
    settle(&shell, cx);
    assert!(!shown(cx, "new-bot-start-over"));

    click(&shell, cx, "new-bot-create");
    until(&shell, cx, "the bot made", |_| !bots(&user).is_empty());
    let id = bots(&user)[0]["id"].clone();
    let bot = user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["models"].clone();
    assert_eq!(bot["bot"], "haiku", "{bot}");
    assert_eq!(bot["bot_effort"], "high", "{bot}");
    for of in ["sessions_models", "helpers_models"] {
        let models = |from: &Value| -> Vec<(Value, String)> {
            let lines = from[of].as_array().unwrap().iter();
            lines
                .map(|line| {
                    let words = line["for"].as_str().unwrap_or_default();
                    (line["model"].clone(), words.to_owned())
                })
                .collect()
        };
        assert_eq!(models(&bot), models(&chosen), "{of}");
    }
}

#[gpui_kit::test]
fn a_name_is_drawn_that_no_bot_has_and_one_written_stays(cx: &mut TestAppContext) {
    let user = user();
    let names = names();
    let (free, taken) = names.split_last().unwrap();
    for name in taken {
        made(&user, name, json!({}));
    }
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bots listed", |cx| {
        shell.read_with(cx, |shell, _| shell.snapshot().bots.len() == taken.len())
    });
    open_new_bot(&shell, cx);
    assert_eq!(new_bot_held(&shell, cx).0, **free);
    write(&shell, cx, "new-bot-name", "Ada");
    click(&shell, cx, "new-bot-face-surprise");
    assert_eq!(new_bot_held(&shell, cx).0, "Ada", "the user's own");
}

// ── The greeting ──────────────────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn the_greeting_is_apart_from_its_messages_and_an_opening_is_the_user_s_own(
    cx: &mut TestAppContext,
) {
    use flottille_window::conversation::Block;
    let user = user();
    let id = made(&user, "Ada", json!({"scope": ["atlas"], "mode": "full"}));
    user.left_on(&id);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its greeting", |cx| shown(cx, "bot-greeting"));
    settle(&shell, cx);
    assert_eq!(
        label(cx, "bot-greeting").as_deref(),
        Some("Hello, I am Ada. I can work in atlas.\nWhere do we start?")
    );
    assert_eq!(
        label(cx, "bot-opening-0").as_deref(),
        Some("Tell me what you see in atlas")
    );
    let blocks = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            let page = shell.main().read(cx).session_page().unwrap().read(cx);
            page.conversation().read(cx).blocks().to_vec()
        })
    };
    assert!(matches!(
        blocks(cx).as_slice(),
        [Block::Greeting { offers: true, .. }]
    ));

    click(&shell, cx, "bot-opening-1");
    until(&shell, cx, "the bot read it", |cx| {
        let said = |block: &Block| matches!(block, Block::Message { from, text, .. } if from == "you" && text == "What would you do first?");
        blocks(cx).iter().any(said)
    });
    settle(&shell, cx);
    assert!(shown(cx, "bot-greeting"), "what it said stays");
    assert!(!shown(cx, "bot-opening-0"), "what it offered folds away");
    // What the agent was sent is the opening alone, never the greeting.
    let sent = std::fs::read_to_string(user.path("fake/received.jsonl")).unwrap();
    assert!(sent.contains("What would you do first?"));
    for word in [
        "Hello, I am Ada",
        "Where do we start",
        "Tell me what you see",
    ] {
        assert!(!sent.contains(word), "the agent was sent {word:?}");
    }
}

// ── What a form closed keeps ──────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn new_bot_closed_and_opened_again_keeps_its_text(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    assert!(!shown(cx, "new-bot-start-over"), "nothing of before");
    write(&shell, cx, "new-bot-role", "Keeps the garden.");
    let held = new_bot_held(&shell, cx);
    click(&shell, cx, "new-bot-mode-ask");
    click(&shell, cx, "new-bot-dialog-close");
    open_new_bot(&shell, cx);
    assert_eq!(new_bot_held(&shell, cx), held);
    // One may want a new one.
    click(&shell, cx, "new-bot-start-over");
    let (name, role) = new_bot_held(&shell, cx);
    assert!(names().contains(&name.as_str()));
    assert_eq!(role, "");
    assert!(!shown(cx, "new-bot-start-over"));

    // Nothing written: another bot the next time.
    click(&shell, cx, "new-bot-dialog-close");
    open_new_bot(&shell, cx);
    assert!(!shown(cx, "new-bot-start-over"));

    // Once it is made, nothing of it is kept.
    write(&shell, cx, "new-bot-role", "Keeps the garden.");
    click(&shell, cx, "new-bot-create");
    until(&shell, cx, "the bot made", |_| !bots(&user).is_empty());
    settle(&shell, cx);
    open_new_bot(&shell, cx);
    assert_eq!(new_bot_held(&shell, cx).1, "");
}

#[gpui_kit::test]
fn settings_closed_with_changes_say_so_and_are_found_again(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", json!({}));
    let grace = made(&user, "Grace", json!({}));
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &ada, cx);
    write(&shell, cx, "bot-settings-role", "Keeps the garden.");
    close_settings(&shell, cx);
    assert_eq!(toasts(&shell, cx), ["Ada's changes are not saved"]);
    // Another bot's, closed as they were: nothing is said of them.
    open_settings(&shell, &grace, cx);
    assert_eq!(
        settings_held(&shell, cx),
        ("Grace".to_owned(), String::new())
    );
    close_settings(&shell, cx);
    assert_eq!(toasts(&shell, cx).len(), 1);
    open_settings(&shell, &ada, cx);
    assert_eq!(
        settings_held(&shell, cx),
        ("Ada".to_owned(), "Keeps the garden.".to_owned())
    );
    // Undone, they are the bot's again.
    click(&shell, cx, "bot-settings-undo");
    assert_eq!(settings_held(&shell, cx).1, "");
}

// ── Changed elsewhere ─────────────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn a_bot_changed_elsewhere_while_its_settings_are_open_is_said_and_read_again(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = made(&user, "Ada", json!({}));
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    write(&shell, cx, "bot-settings-role", "Keeps the garden.");
    assert!(!shown(cx, "bot-settings-elsewhere"));
    user.call("bot.set", json!({"bot": id, "name": "Lovelace"}))
        .unwrap();
    until(&shell, cx, "it is said", |cx| {
        shown(cx, "bot-settings-elsewhere")
    });
    settle(&shell, cx);
    // What is being changed is left as it is.
    assert_eq!(
        settings_held(&shell, cx),
        ("Ada".to_owned(), "Keeps the garden.".to_owned())
    );
    click(&shell, cx, "bot-settings-read-again");
    assert_eq!(
        settings_held(&shell, cx),
        ("Lovelace".to_owned(), String::new())
    );
    assert!(!shown(cx, "bot-settings-elsewhere"));
    // Saved from here is no change of elsewhere.
    write(&shell, cx, "bot-settings-role", "Keeps the roses.");
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "saved", |_| {
        bots(&user)[0]["role"] == "Keeps the roses."
    });
    settle(&shell, cx);
    open_settings(&shell, &id, cx);
    assert!(!shown(cx, "bot-settings-elsewhere"));
}

#[gpui_kit::test]
fn settings_closed_then_the_bot_changed_on_its_own_machine_say_it_when_opened_again(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    add_project(&server.user, "atlas");
    let id = made(&server.user, "Ada", json!({}));
    let (shell, cx) = window_signing(&pc, cx);
    cx.simulate_resize(size(px(1400.), px(2000.)));
    open_settings(&shell, &id, cx);
    write(&shell, cx, "bot-settings-name", "Countess");
    close_settings(&shell, cx);
    server
        .user
        .call("bot.set", json!({"bot": id, "role": "Keeps the garden."}))
        .unwrap();
    open_settings(&shell, &id, cx);
    until(&shell, cx, "it is said", |cx| {
        shown(cx, "bot-settings-elsewhere")
    });
    assert_eq!(settings_held(&shell, cx).0, "Countess");
    // Saved as it is, what was changed there stays.
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "its name saved there", |_| {
        let bot = &bots(&server.user)[0];
        bot["name"] == "Countess" && bot["role"] == "Keeps the garden."
    });
}

//! The bots in the window (`docs/bots.md`, "In the window"): the Bots section heads the sidebar
//! above the projects, New bot makes one through `bot.create` with a name, a look and an empty
//! role, the window opens on the page it was left on, and a bot's page's "⋯" has no Stop or Start; a new bot's row
//! unfolds. On GPUI's test platform in front of a real daemon with its own temporary HOME and XDG
//! folders, a fake agent and a throwaway repository. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello from the bot."}]}
    ]}));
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
    cx.simulate_resize(size(px(1400.), px(1600.)));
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

fn present(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn top(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| f32::from(window.try_find(id).unwrap().bounds().origin.y))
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

/// A bot named `name` made through the daemon: its id.
fn made(user: &User, name: &str, opens: bool) -> String {
    let made = user.bot_opened(json!({"name": name, "look": {"colour": "#4f8cf7"}}), opens);
    made["bot"]["id"].as_str().unwrap().to_owned()
}

fn bots(user: &User) -> Vec<Value> {
    user.call("bot.list", json!({})).unwrap()["bots"]
        .as_array()
        .unwrap()
        .clone()
}

#[gpui_kit::test]
fn the_bots_section_sits_above_the_projects(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", false);
    let (shell, cx) = window(&user, cx);

    until(&shell, cx, "the bot's row", |cx| {
        present(cx, flottille_window::bots::bot_row_id(&id))
    });
    settle(&shell, cx);

    let bots = top(cx, flottille_window::bots::section_id());
    let projects = top(cx, "add-project");
    assert!(
        bots < projects,
        "the Bots section at {bots}, the projects at {projects}"
    );
    assert!(present(cx, flottille_window::bots::new_bot_id()));
    // Its state is its mark's to say: no word (#2112).
    assert!(!present(cx, flottille_window::bots::bot_state_id(&id)));
}

#[gpui_kit::test]
fn new_bot_makes_one_through_bot_create_with_a_name_a_face_and_an_empty_role(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the Bots section", |cx| {
        present(cx, flottille_window::bots::new_bot_id())
    });

    click(&shell, cx, flottille_window::bots::new_bot_id());
    assert!(shell.read_with(cx, |shell, cx| shell.new_bot_dialog().read(cx).is_open()));
    for field in [
        "new-bot-look-preview",
        "new-bot-name",
        "new-bot-face",
        "new-bot-role",
    ] {
        assert!(present(cx, field), "{field}");
    }
    let role = shell.read_with(cx, |shell, cx| {
        shell
            .new_bot_dialog()
            .read(cx)
            .role_field()
            .read(cx)
            .value()
            .to_string()
    });
    assert_eq!(role, "");
    click(&shell, cx, "new-bot-name");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Ada");
    settle(&shell, cx);
    click(&shell, cx, "new-bot-create");

    until(&shell, cx, "the bot made", |_| !bots(&user).is_empty());
    let made = bots(&user);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0]["name"], "Ada");
    assert_eq!(made[0]["role"], "");
    assert!(made[0]["look"]["face"]["head"].is_string(), "{}", made[0]);
    let id = made[0]["id"].as_str().unwrap().to_owned();
    until(&shell, cx, "its page open", |cx| {
        label(cx, "bot-title").as_deref() == Some("Ada")
    });
    assert!(present(cx, flottille_window::bots::bot_row_id(&id)));
}

#[gpui_kit::test]
fn the_window_opens_on_the_page_it_was_left_on(cx: &mut TestAppContext) {
    let user = user();
    let grace = made(&user, "Grace", false);
    made(&user, "Ada", true);

    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the page it was left on", |cx| {
        label(cx, "bot-title").as_deref() == Some("Ada")
    });
    assert!(present(cx, "bot-header"));
    // The button of its work (#2124), closed while it has nothing (#2682).
    assert!(present(cx, flottille_window::bots::rail_toggle_id()));

    // Another page opened is the one it is left on.
    shell.update_in(cx, |shell, window, cx| shell.open_bot(&grace, window, cx));
    let left = || user.call("window.get", json!({})).unwrap()["state"]["page"].clone();
    until(&shell, cx, "the page kept", |_| {
        left() == json!(format!("bot:{grace}"))
    });
    // A dialog over it is no page.
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(&grace, window, cx)
    });
    settle(&shell, cx);
    assert_eq!(left(), json!(format!("bot:{grace}")));
}

#[gpui_kit::test]
fn a_page_asked_before_the_one_it_was_left_on_stays(cx: &mut TestAppContext) {
    let user = user();
    let grace = made(&user, "Grace", false);
    made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.show_bot_page(&grace, window, cx)
    });
    until(&shell, cx, "the page asked", |cx| {
        label(cx, "bot-title").as_deref() == Some("Grace")
    });
    settle(&shell, cx);
    assert_eq!(label(cx, "bot-title").as_deref(), Some("Grace"));
}

#[gpui_kit::test]
fn the_bots_menu_has_no_stop_or_start(cx: &mut TestAppContext) {
    let user = user();
    made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));

    click(&shell, cx, flottille_window::bots::bot_menu_id());

    let entries: Vec<Option<String>> = [
        "bot-menu-sessions-label",
        "bot-menu-settings-label",
        "bot-menu-notebook-label",
        "bot-menu-routines-label",
        "bot-menu-memory-label",
        "bot-menu-done-label",
        "bot-menu-hide-label",
        "bot-menu-remove-label",
    ]
    .into_iter()
    .map(|id| label(cx, id))
    .collect();
    assert_eq!(
        entries,
        [
            Some("All its sessions".to_owned()),
            Some("Settings…".to_owned()),
            Some("Notebook".to_owned()),
            Some("Routines (0)".to_owned()),
            Some("Memory".to_owned()),
            Some("What was done".to_owned()),
            Some("Hide on this machine".to_owned()),
            Some("Remove bot…".to_owned())
        ]
    );
    for gone in ["session-stop", "session-end", "bot-stop", "bot-start"] {
        assert!(!present(cx, gone), "{gone}");
    }
}

/// Writes the notebook of the bot `id` as the bot does, with its `notebook` tool.
fn bot_writes_its_notebook(user: &User, id: &str, text: &str) {
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = common::mcp::server_of(user, opened);
    let mcp = common::mcp::Mcp::initialize(&url, &authorization);
    let written = mcp.call("notebook", json!({"action": "write", "text": text}));
    assert!(!written.error, "{}", written.text);
}

#[gpui_kit::test]
fn the_menus_notebook_opens_it_read_only_in_the_kits_dialog_and_nothing_of_it_is_on_the_page(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = made(&user, "Ada", true);
    bot_writes_its_notebook(&user, &id, "Waiting for the checks of #12.");
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);
    // Nothing of it is on the bot's page.
    assert!(!present(cx, "bot-notebook-text"));

    click(&shell, cx, flottille_window::bots::bot_menu_id());
    click(&shell, cx, flottille_window::bots::bot_notebook_entry_id());
    until(&shell, cx, "the notebook", |cx| {
        present(cx, "bot-notebook-text")
    });

    assert_eq!(
        label(cx, "bot-notebook-text").as_deref(),
        Some("Waiting for the checks of #12.")
    );
    assert!(shell.read_with(cx, |shell, cx| {
        shell.bot_notebook_dialog().read(cx).is_open()
    }));
    // Read only: no field to type in, no button that saves.
    for gone in ["bot-notebook-save", "bot-notebook-field"] {
        assert!(!present(cx, gone), "{gone}");
    }

    // It closes as the kit's modal does.
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert!(!shell.read_with(cx, |shell, cx| {
        shell.bot_notebook_dialog().read(cx).is_open()
    }));
    assert_eq!(
        user.call("bot.notebook", json!({"bot": id})).unwrap()["text"],
        "Waiting for the checks of #12."
    );
}

#[gpui_kit::test]
fn a_new_bots_row_unfolds_into_the_section(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the Bots section", |cx| {
        present(cx, flottille_window::bots::new_bot_id())
    });
    settle(&shell, cx);

    let id = made(&user, "Ada", false);
    let item = gpui_kit::ElementId::Name(format!("bot-item-{id}").into());
    until(&shell, cx, "its row", |cx| present(cx, item.clone()));
    let mut heights = Vec::new();
    for _ in 0..20 {
        heights.push(cx.update(|window, _| {
            window
                .try_find(item.clone())
                .map_or(0., |found| f32::from(found.bounds().size.height))
        }));
        step(&shell, cx);
    }
    let last = *heights.last().unwrap();
    assert!(last > 0.0, "{heights:?}");
    assert!(
        heights.iter().any(|height| *height < last),
        "it appeared at once: {heights:?}"
    );
}

/// The open page's conversation, as its blocks say it.
fn conversation(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |shell, cx| {
        shell
            .main()
            .read(cx)
            .session_page()
            .map(|page| format!("{:?}", page.read(cx).conversation().read(cx).blocks()))
            .unwrap_or_default()
    })
}

/// Sends `text` from the composer of the page of `row`.
fn send_from_composer(shell: &Entity<Shell>, row: &str, text: &str, cx: &mut VisualTestContext) {
    let reply = shell
        .read_with(cx, |shell, _| shell.reply_of(row).cloned())
        .expect("the page's composer");
    let field = reply.read_with(cx, |reply, _| reply.field().clone());
    field.update_in(cx, |field, window, cx| field.set_value(text, window, cx));
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
}

#[gpui_kit::test]
fn a_message_sent_to_the_bot_appears_on_its_page_with_its_answer(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);

    send_from_composer(&shell, &id, "hello", cx);

    until(&shell, cx, "the bot's answer on its page", |cx| {
        let said = conversation(&shell, cx);
        said.contains("hello") && said.contains("Hello from the bot.")
    });
}

#[gpui_kit::test]
fn the_bots_page_has_no_mode_model_or_compaction_control(cx: &mut TestAppContext) {
    let user = user();
    let session = user
        .call("agent.run", json!({"project": "app", "message": "hi"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let id = made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);

    for control in ["reply-mode", "reply-model", "reply-compact"] {
        assert!(!present(cx, control), "{control} on the bot's page");
    }
    assert!(!present(cx, "session-older-tools"));

    // A session's page has them: the ids are the composer's.
    shell.update_in(cx, |shell, window, cx| {
        shell.open(
            flottille_window::shell::Selection::Session(session),
            window,
            cx,
        )
    });
    until(&shell, cx, "the session's composer", |cx| {
        present(cx, "reply-mode")
    });
    assert!(present(cx, "reply-model"));
    let _ = id;
}

#[gpui_kit::test]
fn a_removed_bots_row_folds_away(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", false);
    let (shell, cx) = window(&user, cx);
    let item = gpui_kit::ElementId::Name(format!("bot-item-{id}").into());
    until(&shell, cx, "its row", |cx| present(cx, item.clone()));
    settle(&shell, cx);
    let height = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .try_find(item.clone())
                .map_or(0., |found| f32::from(found.bounds().size.height))
        })
    };
    let full = height(cx);
    assert!(full > 0.);

    user.call("bot.remove", json!({"bot": id})).unwrap();

    until(&shell, cx, "the row starts to go", |cx| height(cx) < full);
    let mut heights = Vec::new();
    for _ in 0..40 {
        heights.push(height(cx));
        step(&shell, cx);
    }
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it folds through its height: {heights:?}"
    );
    assert_eq!(heights.last(), Some(&0.), "it ends folded: {heights:?}");
}

/// A PNG of `side` px square.
fn png_file(user: &User, side: u32) -> std::path::PathBuf {
    let picture = image::RgbImage::from_pixel(side, side, image::Rgb([20, 120, 220]));
    let path = user.path("ada.png");
    picture.save(&path).unwrap();
    path
}

#[gpui_kit::test]
fn new_bot_takes_a_picture_for_its_look(cx: &mut TestAppContext) {
    let user = user();
    let picture = png_file(&user, 300);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the Bots section", |cx| {
        present(cx, flottille_window::bots::new_bot_id())
    });
    click(&shell, cx, flottille_window::bots::new_bot_id());
    click(&shell, cx, "new-bot-face-change");
    click(&shell, cx, "new-bot-look-kind-picture");
    assert!(present(cx, "new-bot-picture"), "the look offers a picture");
    let dialog = shell.read_with(cx, |shell, _| shell.new_bot_dialog().clone());
    dialog.update(cx, |dialog, cx| dialog.take_picture(&picture, cx));
    click(&shell, cx, "new-bot-name");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Ada");
    settle(&shell, cx);
    click(&shell, cx, "new-bot-create");

    until(&shell, cx, "the bot made", |_| !bots(&user).is_empty());
    let made = bots(&user);
    assert_eq!(made[0]["look"], json!({"picture": true}), "{}", made[0]);
    let shown = user
        .call("bot.show", json!({"bot": made[0]["id"]}))
        .unwrap();
    assert!(shown["bot"]["picture"].is_string());
}

#[gpui_kit::test]
fn the_settings_rename_a_bot_and_send_only_what_changed(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", true);
    user.call("bot.set", json!({"bot": id, "role": "Merge when green."}))
        .unwrap();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let started = |user: &User| {
        user.received()
            .iter()
            .filter(|record| record["started"] == true)
            .count()
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    while started(&user) == 0 {
        assert!(Instant::now() < deadline, "the bot never started");
        std::thread::sleep(Duration::from_millis(50));
    }
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);

    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(&id, window, cx)
    });
    until(&shell, cx, "the settings", |cx| {
        present(cx, "bot-settings-name")
    });
    click(&shell, cx, "bot-settings-name");
    let field = shell.read_with(cx, |shell, cx| {
        shell.bot_settings_dialog().read(cx).name_field().clone()
    });
    field.update_in(cx, |field, window, cx| field.set_value("Grace", window, cx));
    settle(&shell, cx);
    click(&shell, cx, "bot-settings-save");

    until(&shell, cx, "the bot renamed", |_| {
        bots(&user)[0]["name"] == "Grace"
    });
    assert_eq!(bots(&user)[0]["role"], "Merge when green.");
    // Only its name changed: its process was not let go for nothing.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(started(&user), 1);
}

/// Saves the settings of Ada, then opens those of Grace before the answer comes, whose name is
/// being changed: `saved` is what Ada is named. The window reads an answer only as it is stepped.
fn grace_s_settings_over_a_save_of_ada<'a>(
    user: &User,
    saved: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, String, &'a mut VisualTestContext) {
    let ada = made(user, "Ada", true);
    let grace = made(user, "Grace", false);
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);
    settings_opened(&shell, &ada, cx);
    let dialog = shell.read_with(cx, |shell, _| shell.bot_settings_dialog().clone());
    let name = dialog.read_with(cx, |dialog, _| dialog.name_field().clone());
    name.update_in(cx, |field, window, cx| field.set_value(saved, window, cx));
    settle(&shell, cx);
    cx.update(|window, cx| window.click("bot-settings-save", cx));

    let bot = shell.read_with(cx, |shell, _| shell.snapshot().bot(&grace).cloned());
    dialog.update_in(cx, |dialog, window, cx| {
        assert_eq!(dialog.bot_id(), Some(ada.as_str()), "the answer waits");
        dialog.close(cx);
        dialog.open(bot.unwrap(), vec!["app".to_owned()], window, cx);
    });
    let name = dialog.read_with(cx, |dialog, _| dialog.name_field().clone());
    name.update_in(cx, |field, window, cx| {
        field.set_value("Hopper", window, cx)
    });
    (shell, grace, cx)
}

/// What the settings open hold: their bot, the name written in them, and their refusal.
fn settings_held(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> (Option<String>, String, Option<String>) {
    shell.read_with(cx, |shell, cx| {
        let dialog = shell.bot_settings_dialog().read(cx);
        (
            dialog.bot_id().map(str::to_owned),
            dialog.name_field().read(cx).value().to_string(),
            dialog.error().map(str::to_owned),
        )
    })
}

#[gpui_kit::test]
fn an_answer_to_a_save_does_not_close_another_bot_s_settings(cx: &mut TestAppContext) {
    let user = user();
    let (shell, grace, cx) = grace_s_settings_over_a_save_of_ada(&user, "Lovelace", cx);
    until(&shell, cx, "the save answered", |cx| {
        shell.read_with(cx, |shell, _| {
            let mut bots = shell.snapshot().bots.iter();
            bots.any(|bot| bot.name == "Lovelace")
        })
    });
    assert_eq!(
        settings_held(&shell, cx),
        (Some(grace), "Hopper".to_owned(), None)
    );
}

#[gpui_kit::test]
fn a_save_refused_once_another_bot_s_settings_are_open_is_said_beside_them(
    cx: &mut TestAppContext,
) {
    let user = user();
    // Longer than a bot's name may be.
    let long = "Ada".repeat(100);
    let (shell, grace, cx) = grace_s_settings_over_a_save_of_ada(&user, &long, cx);
    until(&shell, cx, "the refusal said", |cx| {
        let said = toasts(&shell, cx);
        said.iter()
            .any(|toast| toast.starts_with("The bot was not changed"))
    });
    assert_eq!(
        settings_held(&shell, cx),
        (Some(grace), "Hopper".to_owned(), None)
    );
}

/// Asks New bot for a bot named `asked`, closes it, then opens it again before the answer comes and
/// writes "Grace" in it.
fn new_bot_over_a_creation<'a>(
    user: &User,
    asked: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the Bots section", |cx| {
        present(cx, flottille_window::bots::new_bot_id())
    });
    click(&shell, cx, flottille_window::bots::new_bot_id());
    let dialog = shell.read_with(cx, |shell, _| shell.new_bot_dialog().clone());
    let name = dialog.read_with(cx, |dialog, _| dialog.name_field().clone());
    name.update_in(cx, |field, window, cx| field.set_value(asked, window, cx));
    settle(&shell, cx);
    cx.update(|window, cx| window.click("new-bot-create", cx));

    dialog.update_in(cx, |dialog, window, cx| {
        assert!(dialog.is_open(), "the answer waits");
        dialog.close(cx);
        dialog.open(window, cx);
    });
    name.update_in(cx, |field, window, cx| field.set_value("Grace", window, cx));
    (shell, cx)
}

/// What New bot holds: whether it is open, the name written in it, and its refusal.
fn new_bot_held(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> (bool, String, Option<String>) {
    shell.read_with(cx, |shell, cx| {
        let dialog = shell.new_bot_dialog().read(cx);
        (
            dialog.is_open(),
            dialog.name_field().read(cx).value().to_string(),
            dialog.error().map(str::to_owned),
        )
    })
}

#[gpui_kit::test]
fn a_late_creation_does_not_close_a_new_bot_opened_since(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = new_bot_over_a_creation(&user, "Ada", cx);
    until(&shell, cx, "the bot made", |cx| {
        shell.read_with(cx, |shell, _| {
            let mut bots = shell.snapshot().bots.iter();
            bots.any(|bot| bot.name == "Ada")
        })
    });
    settle(&shell, cx);
    assert_eq!(
        new_bot_held(&shell, cx),
        (true, "Grace".to_owned(), None),
        "what was typed since stays"
    );
    assert!(
        !present(cx, "bot-header"),
        "Ada's page does not open under the form"
    );
}

#[gpui_kit::test]
fn a_refused_creation_whose_form_is_gone_is_said(cx: &mut TestAppContext) {
    let user = user();
    // Longer than a bot's name may be.
    let (shell, cx) = new_bot_over_a_creation(&user, &"Ada".repeat(100), cx);
    until(&shell, cx, "the refusal said", |cx| {
        let said = toasts(&shell, cx);
        said.iter()
            .any(|toast| toast.starts_with("The bot was not created"))
    });
    assert_eq!(new_bot_held(&shell, cx), (true, "Grace".to_owned(), None));
}

/// The window of `user` that signs as its device, for the requests to its other machines.
pub fn window_signing<'a>(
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
    cx.simulate_resize(size(px(1400.), px(1600.)));
    shell.update(cx, |shell, _| shell.sign_with(signer(machine)));
    (shell, cx)
}

/// What signs a request to another machine with the key of the user's device, as the binary does.
pub fn signer(machine: &crate::remote::Machine) -> flottille_window::link::Sign {
    let folder = machine.folder();
    Arc::new(move |target, request| {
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
    })
}

fn add_app(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

#[gpui_kit::test]
fn another_machines_bot_keeps_its_role_and_models_when_its_settings_are_saved(
    cx: &mut TestAppContext,
) {
    use crate::remote::{Machine, pc_and_server_on};
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    add_app(&pc.user);
    add_app(&server.user);
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "role": "Keep it short.",
                "models": {"sessions": "fake-large", "helpers": null}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let (shell, cx) = window_signing(&pc, cx);
    until(&shell, cx, "the server's bot listed", |cx| {
        present(cx, flottille_window::bots::bot_row_id(&id))
    });
    settle(&shell, cx);

    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(&id, window, cx)
    });
    let read = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            shell
                .bot_settings_dialog()
                .read(cx)
                .role_field()
                .read(cx)
                .value()
                == "Keep it short."
        })
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    while !read(cx) {
        assert!(
            Instant::now() < deadline,
            "its settings never read from its machine: {:?}",
            toasts(&shell, cx)
        );
        step(&shell, cx);
        std::thread::sleep(Duration::from_millis(25));
    }
    click(&shell, cx, "bot-settings-save");
    settle(&shell, cx);

    let shown = server.user.call("bot.show", json!({"bot": id})).unwrap()["bot"].clone();
    assert_eq!(shown["role"], "Keep it short.");
    assert_eq!(shown["models"]["sessions"], "fake-large");
}

#[gpui_kit::test]
fn new_bot_is_made_on_the_machine_chosen(cx: &mut TestAppContext) {
    use crate::remote::{Machine, pc_and_server_on};
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    add_app(&pc.user);
    add_app(&server.user);
    let (shell, cx) = window_signing(&pc, cx);
    until(&shell, cx, "the server among the machines", |cx| {
        shell.read_with(cx, |shell, cx| {
            shell.new_bot_dialog().read(cx).machines(cx).len() == 2
        })
    });
    click(&shell, cx, flottille_window::bots::new_bot_id());
    assert!(
        present(cx, "new-bot-machine"),
        "the dialog offers a machine"
    );
    let dialog = shell.read_with(cx, |shell, _| shell.new_bot_dialog().clone());
    dialog.update_in(cx, |dialog, window, cx| {
        dialog.choose_machine("server", window, cx)
    });
    click(&shell, cx, "new-bot-name");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Ada");
    settle(&shell, cx);
    click(&shell, cx, "new-bot-create");

    let made = || {
        server.user.call("bot.list", json!({})).unwrap()["bots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|bot| bot["name"] == "Ada" && bot["machine"].is_null())
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    while !made() {
        let error = dialog.read_with(cx, |dialog, _| dialog.error().map(str::to_owned));
        assert!(
            Instant::now() < deadline,
            "the bot never made on the server: {error:?} {:?}",
            toasts(&shell, cx)
        );
        step(&shell, cx);
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        !pc.user.call("bot.list", json!({})).unwrap()["bots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|bot| bot["machine"].is_null())
    );
}

/// A project named `name` of `user`, in a throwaway repository.
fn add_project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

/// Opens the settings of the bot `id` and waits until they are read from its machine.
fn settings_opened(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(id, window, cx)
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    while !shell.read_with(cx, |shell, cx| {
        shell.bot_settings_dialog().read(cx).is_open()
    }) {
        assert!(
            Instant::now() < deadline,
            "its settings never read from its machine: {:?}",
            toasts(shell, cx)
        );
        step(shell, cx);
        std::thread::sleep(Duration::from_millis(25));
    }
    settle(shell, cx);
}

#[gpui_kit::test]
fn the_settings_of_a_bot_on_another_machine_list_that_machines_projects(cx: &mut TestAppContext) {
    use crate::remote::{Machine, pc_and_server_on};
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    add_project(&pc.user, "desk");
    add_project(&server.user, "app");
    add_project(&server.user, "docs");
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let (shell, cx) = window_signing(&pc, cx);
    until(&shell, cx, "the server's bot listed", |cx| {
        present(cx, flottille_window::bots::bot_row_id(&id))
    });
    settle(&shell, cx);

    settings_opened(&shell, &id, cx);
    let mut projects = shell.read_with(cx, |shell, cx| {
        shell.bot_settings_dialog().read(cx).projects().to_vec()
    });
    projects.sort();
    assert_eq!(
        projects,
        ["app", "docs"],
        "the server's projects, not this machine's"
    );
}

/// A PNG of `side` px square whose every pixel differs: it does not compress.
fn noisy_png_file(user: &User, side: u32) -> std::path::PathBuf {
    let mut seed: u32 = 7;
    let picture = image::RgbImage::from_fn(side, side, |_, _| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [r, g, b, _] = seed.to_le_bytes();
        image::Rgb([r, g, b])
    });
    let path = user.path("large.png");
    picture.save(&path).unwrap();
    path
}

#[gpui_kit::test]
fn a_large_png_chosen_for_a_bot_on_another_machine_arrives_shrunk(cx: &mut TestAppContext) {
    use crate::remote::{Machine, pc_and_server_on};
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    add_project(&pc.user, "desk");
    add_project(&server.user, "app");
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let picture = noisy_png_file(&pc.user, 1400);
    assert!(
        std::fs::metadata(&picture).unwrap().len() > 2 << 20,
        "the picture is larger than a link's frame"
    );
    let (shell, cx) = window_signing(&pc, cx);
    until(&shell, cx, "the server's bot listed", |cx| {
        present(cx, flottille_window::bots::bot_row_id(&id))
    });
    settle(&shell, cx);

    settings_opened(&shell, &id, cx);
    let dialog = shell.read_with(cx, |shell, _| shell.bot_settings_dialog().clone());
    dialog.update(cx, |dialog, cx| dialog.take_picture(&picture, cx));
    click(&shell, cx, "bot-settings-save");

    let shown = || {
        server.user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["picture"]
            .as_str()
            .map(str::to_owned)
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    let data = loop {
        if let Some(data) = shown() {
            break data;
        }
        let error = dialog.read_with(cx, |dialog, _| dialog.error().map(str::to_owned));
        assert!(
            Instant::now() < deadline,
            "the picture never arrived on the server: {error:?} {:?}",
            toasts(&shell, cx)
        );
        step(&shell, cx);
        std::thread::sleep(Duration::from_millis(25));
    };
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .unwrap();
    let kept = image::load_from_memory(&bytes).unwrap();
    assert_eq!((kept.width(), kept.height()), (128, 128));
}

fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|toast| format!("{} {:?}", toast.title(), toast.second_line()))
            .collect()
    })
}

/// A second project, `site`, beside `app`.
fn add_site(user: &User) {
    let folder = user.path("work/site");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "site\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "site"}))
        .unwrap();
}

/// The settings of the bot `id`, open on its page.
fn open_settings(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) {
    until(shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(shell, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(id, window, cx)
    });
    until(shell, cx, "the settings", |cx| {
        present(cx, "bot-settings-scope-all")
    });
    settle(shell, cx);
}

fn ticked(cx: &mut VisualTestContext, id: &str) -> Option<bool> {
    let id = gpui_kit::ElementId::Name(id.to_owned().into());
    cx.update(|window, _| window.try_find(id).and_then(|found| found.selected()))
}

fn height(cx: &mut VisualTestContext, id: &str) -> f32 {
    let id = gpui_kit::ElementId::Name(id.to_owned().into());
    cx.update(|window, _| {
        window
            .try_find(id)
            .map_or(0., |found| f32::from(found.bounds().size.height))
    })
}

/// The height of the element `id`, 0 when it is not drawn.
fn scope_of(user: &User, id: &str) -> Value {
    user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["scope"].clone()
}

#[gpui_kit::test]
fn the_projects_unfold_when_it_works_in_some_alone_and_those_ticked_are_sent(
    cx: &mut TestAppContext,
) {
    let user = user();
    add_site(&user);
    let id = made(&user, "Ada", true);
    user.call("bot.set", json!({"bot": id, "scope": "all"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    assert_eq!(ticked(cx, "bot-settings-scope-all"), Some(true));
    assert_eq!(
        height(cx, "bot-settings-scope-list"),
        0.0,
        "folded: no list"
    );

    cx.update(|window, cx| window.click("bot-settings-scope-some", cx));
    let mut heights = Vec::new();
    for _ in 0..30 {
        step(&shell, cx);
        heights.push(height(cx, "bot-settings-scope-list"));
    }
    let open = *heights.last().unwrap();
    assert!(open > 0.0, "{heights:?}");
    assert!(
        heights.iter().any(|height| *height > 0.0 && *height < open),
        "it appeared at once: {heights:?}"
    );
    assert_eq!(ticked(cx, "bot-settings-scope-all"), Some(false));
    // Never none: it covers the first project.
    assert_eq!(ticked(cx, "bot-settings-scope-projects-app"), Some(true));
    assert_eq!(ticked(cx, "bot-settings-scope-projects-site"), Some(false));
    click(&shell, cx, "bot-settings-scope-projects-site");
    click(&shell, cx, "bot-settings-save");

    until(&shell, cx, "the scope kept", |_| {
        scope_of(&user, &id) == json!(["app", "site"])
    });
}

#[gpui_kit::test]
fn working_everywhere_folds_the_projects_away_and_sends_all(cx: &mut TestAppContext) {
    let user = user();
    add_site(&user);
    let id = made(&user, "Ada", true);
    user.call("bot.set", json!({"bot": id, "scope": ["site"]}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    assert_eq!(ticked(cx, "bot-settings-scope-projects-site"), Some(true));
    let open = height(cx, "bot-settings-scope-list");
    assert!(open > 0.0);

    cx.update(|window, cx| window.click("bot-settings-scope-all", cx));
    let mut heights = Vec::new();
    for _ in 0..30 {
        step(&shell, cx);
        heights.push(height(cx, "bot-settings-scope-list"));
    }
    assert_eq!(*heights.last().unwrap(), 0.0, "{heights:?}");
    assert!(
        heights.iter().any(|height| *height > 0.0 && *height < open),
        "it left at once: {heights:?}"
    );
    click(&shell, cx, "bot-settings-save");

    until(&shell, cx, "the scope kept", |_| {
        scope_of(&user, &id) == "all"
    });
    settle(&shell, cx);
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves at rest"
    );
}

#[gpui_kit::test]
fn the_settings_have_no_home_project_and_every_project_of_the_scope_can_be_left_out(
    cx: &mut TestAppContext,
) {
    let user = user();
    add_site(&user);
    let id = made(&user, "Ada", true);
    user.call("bot.set", json!({"bot": id, "scope": ["app", "site"]}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    assert!(!present(cx, "bot-settings-home"), "no Home project field");
    assert!(!present(cx, "bot-settings-home-field"));
    assert!(!present(cx, "bot-settings-scope-home"), "no line of a home");
    assert_eq!(ticked(cx, "bot-settings-scope-projects-app"), Some(true));
    assert_eq!(ticked(cx, "bot-settings-scope-projects-site"), Some(true));

    click(&shell, cx, "bot-settings-scope-projects-app");
    assert_eq!(ticked(cx, "bot-settings-scope-projects-app"), Some(false));
    click(&shell, cx, "bot-settings-save");

    until(&shell, cx, "the scope kept", |_| {
        scope_of(&user, &id) == json!(["site"])
    });
}

#[gpui_kit::test]
fn the_last_project_of_the_scope_cannot_be_removed_and_its_toast_says_why(cx: &mut TestAppContext) {
    let user = user();
    add_site(&user);
    let id = made(&user, "Ada", true);
    user.call("bot.set", json!({"bot": id, "scope": ["site"]}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);

    click(&shell, cx, "bot-settings-scope-projects-site");

    assert_eq!(
        ticked(cx, "bot-settings-scope-projects-site"),
        Some(true),
        "the last one stays"
    );
    let said = toasts(&shell, cx);
    assert!(
        said.iter()
            .any(|toast| toast.contains(flottille_window::bots::pick_a_project())),
        "{said:?}"
    );
    click(&shell, cx, "bot-settings-save");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(scope_of(&user, &id), json!(["site"]), "nothing changed");
}

#[gpui_kit::test]
fn the_removal_says_its_own_memory_goes_and_what_it_noted_in_projects_stays(
    cx: &mut TestAppContext,
) {
    let user = user();
    made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);
    click(&shell, cx, flottille_window::bots::bot_menu_id());
    click(&shell, cx, "bot-menu-remove");
    until(&shell, cx, "the confirmation", |cx| {
        present(cx, "bot-removal-sentence")
    });
    let said = label(cx, "bot-removal-sentence").unwrap_or_default();
    assert!(said.contains("its own memory"), "{said}");
    assert!(said.contains("noted in a project"), "{said}");
}

/// The colour the machine `name` (`None`: this one) is signed with, as the window shades it.
fn shade_of(
    shell: &Entity<Shell>,
    name: Option<&str>,
    cx: &mut VisualTestContext,
) -> gpui_kit::Hsla {
    shell.read_with(cx, |s, cx| {
        let read = s
            .machines()
            .read(cx)
            .machines()
            .expect("the machines are read");
        let choice = flottille_window::machines::choices(read)
            .into_iter()
            .find(|choice| choice.name.as_deref() == name)
            .expect("a machine of the list");
        flottille_window::machines::shade(&choice.colour)
    })
}

#[gpui_kit::test]
fn new_bot_shows_each_machine_with_its_icon_in_its_colour(cx: &mut TestAppContext) {
    use crate::remote::{Machine, pc_and_server_on};
    use gpui_design_system::seen::colour;
    let (_hub, pc, _server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    let (shell, cx) = window_signing(&pc, cx);
    // High enough for the whole form: its machines are at its end.
    cx.simulate_resize(size(px(1280.), px(2000.)));
    until(&shell, cx, "the server among the machines", |cx| {
        shell.read_with(cx, |shell, cx| {
            shell.new_bot_dialog().read(cx).machines(cx).len() == 2
        })
    });
    click(&shell, cx, flottille_window::bots::new_bot_id());
    assert_eq!(
        colour("new-bot-machine-here-leading"),
        Some(shade_of(&shell, None, cx)),
        "this machine, its icon in its colour"
    );
    assert_eq!(
        colour("new-bot-machine-server-leading"),
        Some(shade_of(&shell, Some("server"), cx)),
        "the server, its icon in its colour"
    );
    click(&shell, cx, "new-bot-machine-server");
    let dialog = shell.read_with(cx, |shell, _| shell.new_bot_dialog().clone());
    assert_eq!(
        dialog.read_with(cx, |dialog, _| dialog.machine().map(str::to_owned)),
        Some("server".to_owned())
    );
}

#[gpui_kit::test]
fn the_settings_show_the_bots_machine_with_its_icon_in_its_colour(cx: &mut TestAppContext) {
    use crate::remote::{Machine, pc_and_server_on};
    use flottille_window::face::seen::colour;
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    add_project(&server.user, "app");
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let (shell, cx) = window_signing(&pc, cx);
    until(&shell, cx, "the server's bot listed", |cx| {
        present(cx, flottille_window::bots::bot_row_id(&id))
    });
    settle(&shell, cx);
    settings_opened(&shell, &id, cx);
    click(&shell, cx, "bot-settings-more");
    assert_eq!(label(cx, "bot-settings-machine").as_deref(), Some("server"));
    assert_eq!(
        colour("bot-settings-machine-leading"),
        Some(shade_of(&shell, Some("server"), cx)),
        "the server, its icon in its colour"
    );
}

//! A bot's memory in the window (`docs/bots.md`, "In the window"; `docs/memory.md`, "A bot's
//! memory"): its own memory in its page's "⋯" → Memory, the same list and actions as a project's
//! Memory tab, holding its entries alone; and an entry a bot noted in a project's memory says
//! "noted by <bot>" in that project's tab. On GPUI's test platform in front of a real daemon with
//! its own temporary HOME and XDG folders, a fake agent and a throwaway repository. No window
//! opens on a screen.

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

/// What the writer's prompt starts with: the turns of the fake that play the writer match it.
const BATCH: &str = "File the notes of this batch";

fn user(turns: Value) -> User {
    let user = User::with_fake_agent();
    let mut all = vec![json!({"when": "hello", "do": [{"say": "Hello from the bot."}]})];
    all.extend(turns.as_array().unwrap().iter().cloned());
    user.fake_script(json!({"turns": all}));
    let config = user.path("config/flottille");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("memory.toml"),
        "[writer]\nprovider = \"claude\"\n",
    )
    .unwrap();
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
    cx.simulate_resize(size(px(1280.), px(1600.)));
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

/// Waits for the element to be drawn, then clicks it.
fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    until(shell, cx, &format!("{id} is drawn"), |cx| present(cx, id));
    settle(shell, cx);
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

/// Waits until the element's label holds `text`.
fn shows(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, text: &str) {
    until(shell, cx, &format!("{id} says {text}"), |cx| {
        label(cx, id).is_some_and(|said| said.contains(text))
    });
}

/// A bot named `name`, the default one, so that the window opens on its page: its id.
fn made(user: &User, name: &str) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": name, "look": {"colour": "#4f8cf7"}, "default": true}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

/// An entry the user writes, its id.
fn write(user: &User, params: Value) -> String {
    user.call("memory.write", params).unwrap()["entry"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn entry(user: &User, id: &str) -> Value {
    user.call("memory.show", json!({"id": id})).unwrap()["entry"].clone()
}

/// The window on the bot's page, its "⋯" → Memory open.
fn bots_memory<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);
    click(&shell, cx, "bot-menu");
    click(&shell, cx, "bot-menu-memory");
    until(&shell, cx, "its memory", |cx| {
        present(cx, "memory-entries-title")
    });
    (shell, cx)
}

#[gpui_kit::test]
fn the_bots_menu_memory_lists_its_own_entries_and_no_other(cx: &mut TestAppContext) {
    let user = user(json!([]));
    let ada = made(&user, "Ada");
    let own = write(
        &user,
        json!({"scope": "bot", "bot": ada, "type": "memo",
            "title": "Report to the user in three lines"}),
    );
    user.left_global("G-7Q2MXK4D", "Never squash by hand");
    let project = write(
        &user,
        json!({"scope": "project", "project": "app", "type": "memo",
            "title": "The staging database is reset on Mondays"}),
    );
    let (shell, cx) = bots_memory(&user, cx);

    let row = format!("memory-entry-{own}");
    shows(&shell, cx, &row, "Report to the user in three lines");
    shows(&shell, cx, &format!("{row}-line"), "You");
    for other in ["G-7Q2MXK4D", project.as_str()] {
        assert!(!present(cx, &format!("memory-entry-{other}")), "{other}");
    }
    assert!(present(cx, "bot-knows"));

    // The actions of the Memory tab: pinned from its row.
    click(&shell, cx, &row);
    shows(&shell, cx, &format!("{row}-pin"), "Pin");
    click(&shell, cx, &format!("{row}-pin"));
    until(&shell, cx, "it is pinned", |_| {
        entry(&user, &own)["pinned"] == true
    });

    // It closes as the panel does.
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert!(!present(cx, "bot-knows"));
}

#[gpui_kit::test]
fn a_note_of_what_it_knows_is_changed_then_removed(cx: &mut TestAppContext) {
    let user = user(json!([]));
    let ada = made(&user, "Ada");
    let id = write(
        &user,
        json!({"scope": "bot", "bot": ada, "type": "memo", "title": "Report in three lines"}),
    );
    let (shell, cx) = bots_memory(&user, cx);
    let row = format!("memory-entry-{id}");
    shows(&shell, cx, &row, "Report in three lines");

    click(&shell, cx, &row);
    shows(&shell, cx, &format!("{row}-edit"), "Edit");
    click(&shell, cx, &format!("{row}-edit"));
    until(&shell, cx, "its form", |cx| {
        present(cx, "memory-entry-form")
    });
    settle(&shell, cx);
    click(&shell, cx, "memory-form-title-box");
    cx.simulate_keystrokes("end");
    cx.simulate_input(" at most");
    settle(&shell, cx);
    click(&shell, cx, "memory-form-save");
    until(&shell, cx, "it is changed", |_| {
        entry(&user, &id)["title"] == "Report in three lines at most"
    });
    shows(&shell, cx, &row, "Report in three lines at most");

    click(&shell, cx, &format!("{row}-more"));
    click(&shell, cx, "memory-entry-remove");
    click(&shell, cx, "memory-remove-confirm-action");
    until(&shell, cx, "it is gone", |cx| !present(cx, &row));
    assert!(own_ids(&user, &ada).is_empty());
}

#[gpui_kit::test]
fn a_new_entry_from_the_bots_memory_is_of_its_own_memory(cx: &mut TestAppContext) {
    let user = user(json!([]));
    let ada = made(&user, "Ada");
    let (shell, cx) = bots_memory(&user, cx);
    click(&shell, cx, "memory-new");
    until(&shell, cx, "the dialog opens", |cx| {
        present(cx, "memory-entry-form")
    });
    click(&shell, cx, "memory-form-title-box");
    cx.simulate_input("Ask before closing a ticket");
    settle(&shell, cx);
    click(&shell, cx, "memory-form-save");
    let deadline = Instant::now() + Duration::from_secs(25);
    let id = loop {
        let listed = user.call("memory.list", json!({"bot": ada})).unwrap();
        if let Some(id) = listed["entries"][0]["id"].as_str() {
            break id.to_owned();
        }
        assert!(Instant::now() < deadline, "the entry is never written");
        std::thread::sleep(Duration::from_millis(50));
    };
    let written = entry(&user, &id);
    assert_eq!(written["scope"], "bot", "{written}");
    assert_eq!(written["by"], "user", "{written}");
    shows(
        &shell,
        cx,
        &format!("memory-entry-{id}"),
        "Ask before closing a ticket",
    );
}

/// What the bot was told of how the user wants the wiki of `app` written, one note each:
/// distinct enough that the writer finds none close to another.
const DOCS_WAY: [&str; 3] = [
    "The app wiki is written in French, in a wiki voice",
    "Rewrite borrowed text, never copy it",
    "Each draft waits for the user's validation",
];

/// The turns of a bot that notes `DOCS_WAY` when told `NOTE-DOCS`, and of a writer that files
/// each in the bot's own memory, scope left out; `failing`: its first run fails.
fn noting_docs(failing: bool) -> Value {
    let writes: Vec<Value> = DOCS_WAY
        .iter()
        .enumerate()
        .map(|(at, title)| {
            json!({"mcp": {"tool": "memory", "arguments": {"action": "write", "type": "lesson",
                "title": title, "notes": [format!("N-{}", at + 1)]}}})
        })
        .collect();
    let notes: Vec<Value> = DOCS_WAY
        .iter()
        .map(|text| {
            json!({"mcp": {"tool": "memory", "arguments": {"action": "note",
            "text": text}}})
        })
        .chain([json!({"say": "Noted the docs."})])
        .collect();
    let mut turns = Vec::new();
    if failing {
        turns.push(json!({"when": BATCH, "times": 1, "do": [],
            "error": "the model is overloaded"}));
    }
    turns.push(json!({"when": BATCH, "do": writes}));
    turns.push(json!({"when": "NOTE-DOCS", "do": notes}));
    Value::Array(turns)
}

/// The ids of the bot `id`'s own entries.
fn own_ids(user: &User, id: &str) -> Vec<String> {
    user.call("memory.list", json!({"bot": id})).unwrap()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["id"].as_str().map(str::to_owned))
        .collect()
}

#[gpui_kit::test]
fn the_bots_memory_page_lists_what_it_noted(cx: &mut TestAppContext) {
    let user = user(noting_docs(false));
    let ada = made(&user, "Ada");
    user.call("bot.send", json!({"bot": ada, "message": "NOTE-DOCS"}))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while own_ids(&user, &ada).len() < DOCS_WAY.len() {
        assert!(Instant::now() < deadline, "the notes are never filed");
        std::thread::sleep(Duration::from_millis(50));
    }
    let (shell, cx) = bots_memory(&user, cx);

    for id in own_ids(&user, &ada) {
        let title = entry(&user, &id)["title"].as_str().unwrap().to_owned();
        assert!(DOCS_WAY.contains(&title.as_str()), "{title}");
        shows(&shell, cx, &format!("memory-entry-{id}"), &title);
    }
    assert!(!present(cx, "memory-bot-notes-waiting"), "nothing waits");
}

#[gpui_kit::test]
fn with_the_writer_failing_the_bots_memory_page_shows_the_waiting_notes_and_the_failure(
    cx: &mut TestAppContext,
) {
    let user = user(noting_docs(true));
    let ada = made(&user, "Ada");
    user.call("bot.send", json!({"bot": ada, "message": "NOTE-DOCS"}))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !user.call("memory.notes", json!({})).unwrap()["projects"][""]["why"]
        .as_str()
        .is_some_and(|why| why.contains("overloaded"))
    {
        assert!(Instant::now() < deadline, "the batch never failed");
        std::thread::sleep(Duration::from_millis(50));
    }
    let (shell, cx) = bots_memory(&user, cx);

    shows(
        &shell,
        cx,
        "memory-bot-notes-waiting",
        "3 notes waiting to be filed",
    );
    shows(&shell, cx, "memory-bot-notes-why", "overloaded");
    // It says that it files every note waiting, not this bot's alone.
    assert_eq!(
        label(cx, "memory-bot-file-now-said").as_deref(),
        Some(flottille_window::memory::tab::FILE_NOW_ALL)
    );
    click(&shell, cx, "memory-bot-file-now");
    until(&shell, cx, "the notes are filed", |_| {
        own_ids(&user, &ada).len() == DOCS_WAY.len()
    });
    until(&shell, cx, "the line folds away", |cx| {
        !present(cx, "memory-bot-notes-waiting")
    });
    for id in own_ids(&user, &ada) {
        let title = entry(&user, &id)["title"].as_str().unwrap().to_owned();
        shows(&shell, cx, &format!("memory-entry-{id}"), &title);
    }
}

/// A window in front of `machine` that signs what it asks another machine, as the binary does.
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
    cx.simulate_resize(size(px(1280.), px(1600.)));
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
fn the_memory_of_a_bot_on_another_machine_is_listed_there_and_remove_takes_the_row_away(
    cx: &mut TestAppContext,
) {
    use crate::remote::{Machine, pc_and_server_on};
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    add_app(&pc.user);
    add_app(&server.user);
    let ada = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let own = write(
        &server.user,
        json!({"scope": "bot", "bot": ada, "type": "memo",
            "title": "Report to the user in three lines"}),
    );
    let (shell, cx) = window_signing(&pc, cx);
    until(&shell, cx, "the server's bot listed", |cx| {
        present(cx, &format!("bot-row-{ada}"))
    });
    settle(&shell, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_memory(&ada, window, cx)
    });

    // Read from the server, where the bot runs.
    let row = format!("memory-entry-{own}");
    shows(&shell, cx, &row, "Report to the user in three lines");

    click(&shell, cx, &row);
    click(&shell, cx, &format!("{row}-more"));
    click(&shell, cx, "memory-entry-remove");
    until(&shell, cx, "the confirmation", |cx| {
        present(cx, "memory-remove-confirm-action")
    });
    click(&shell, cx, "memory-remove-confirm-action");
    let deadline = Instant::now() + Duration::from_secs(25);
    while server.user.call("memory.show", json!({"id": own})).is_ok() {
        assert!(Instant::now() < deadline, "the entry is never removed");
        std::thread::sleep(Duration::from_millis(50));
    }
    // That machine's events never reach this window: the list is read again.
    until(&shell, cx, "its row folds away", |cx| {
        settle_once(cx);
        !present(cx, &row)
    });
}

fn settle_once(cx: &mut VisualTestContext) {
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

/// From the row `row` of a Memory tab, its Move dialog open.
fn open_move(shell: &Entity<Shell>, cx: &mut VisualTestContext, row: &str) {
    click(shell, cx, row);
    click(shell, cx, &format!("{row}-more"));
    click(shell, cx, "memory-entry-move");
    until(shell, cx, "the dialog opens", |cx| {
        present(cx, "memory-move-form")
    });
}

/// Waits until `id` is an entry of the bot `bot`'s own memory on `user`'s machine.
fn in_bots_memory(user: &User, bot: &str, id: &str) {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        let shown = user.call("memory.show", json!({"id": id}));
        if shown.is_ok_and(|shown| shown["entry"]["bot"] == bot) {
            return;
        }
        assert!(Instant::now() < deadline, "{id} never goes to {bot}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[gpui_kit::test]
fn a_project_entry_moved_into_a_bot_leaves_the_list_and_is_in_the_bots_memory(
    cx: &mut TestAppContext,
) {
    let user = user(json!([]));
    let ada = made(&user, "Ada");
    let id = write(
        &user,
        json!({"scope": "project", "project": "app", "type": "memo",
            "title": "Say the plan before a long task"}),
    );
    let (shell, cx) = window(&user, cx);
    click(&shell, cx, "project-app");
    click(&shell, cx, "project-tabs-memory");
    let row = format!("memory-entry-{id}");
    shows(&shell, cx, &row, "Say the plan before a long task");

    open_move(&shell, cx, &row);
    click(&shell, cx, "memory-move-to");
    // The bots under their look and name, beside the scope and the projects.
    let option = format!("memory-move-to-bot-{ada}");
    shows(&shell, cx, &option, "Ada");
    assert_eq!(
        gpui_design_system::seen::colour(format!("{option}-leading")),
        gpui_design_system::color::parse_hex("#4f8cf7"),
        "its look: a bot in its colour"
    );
    click(&shell, cx, &option);
    click(&shell, cx, "memory-move-save");
    in_bots_memory(&user, &ada, &id);
    until(&shell, cx, "the row folds away", |cx| {
        settle_once(cx);
        !present(cx, &row)
    });

    // It is in the bot's "⋯" → Memory.
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_memory(&ada, window, cx)
    });
    shows(&shell, cx, &row, "Say the plan before a long task");
}

#[gpui_kit::test]
fn a_project_entry_of_another_machine_moves_into_a_bot_of_that_machine(cx: &mut TestAppContext) {
    use crate::remote::{Machine, pc_and_server_on};
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    add_app(&pc.user);
    add_app(&server.user);
    let ada = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"icon": "search"}}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let id = write(
        &server.user,
        json!({"scope": "project", "project": "app", "type": "memo",
            "title": "The server's queue drains at night"}),
    );
    let (shell, cx) = window_signing(&pc, cx);
    until(&shell, cx, "the server's bot listed", |cx| {
        present(cx, &format!("bot-row-{ada}"))
    });
    settle(&shell, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.choose_machine_for(Some("server".to_owned()), "app", window, cx)
    });
    until(&shell, cx, "the server's page of app", |cx| {
        shell.read_with(cx, |s, cx| {
            s.machine_shown().as_deref() == Some("server")
                && s.main().read(cx).project_page().is_some()
        })
    });
    click(&shell, cx, "project-tabs-memory");
    let row = format!("memory-entry-{id}");
    shows(&shell, cx, &row, "The server's queue drains at night");

    open_move(&shell, cx, &row);
    click(&shell, cx, "memory-move-to");
    let option = format!("memory-move-to-bot-{ada}");
    shows(&shell, cx, &option, "Ada");
    click(&shell, cx, &option);
    click(&shell, cx, "memory-move-save");
    // Moved on the server, where the entry and the bot are.
    in_bots_memory(&server.user, &ada, &id);
    until(&shell, cx, "the row folds away", |cx| {
        settle_once(cx);
        !present(cx, &row)
    });

    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_memory(&ada, window, cx)
    });
    shows(&shell, cx, &row, "The server's queue drains at night");
}

/// The index of the block of the digest on the bot's page, once it is there.
fn digest_at(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<usize> {
    let page = shell.read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())?;
    page.read_with(cx, |page, cx| {
        page.conversation()
            .read(cx)
            .blocks()
            .iter()
            .position(|block| {
                matches!(block, flottille_window::conversation::Block::Notice { kind, .. }
                    if kind == "memory")
            })
    })
}

#[gpui_kit::test]
fn a_bot_s_page_does_not_show_the_memory_it_was_given(cx: &mut TestAppContext) {
    let user = user(json!([]));
    write(
        &user,
        json!({"scope": "project", "project": "app", "type": "memo",
            "title": "Releases go out on Thursdays"}),
    );
    let ada = made(&user, "Ada");
    user.call("bot.send", json!({"bot": ada, "message": "hello"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    until(&shell, cx, "the digest's block", |cx| {
        digest_at(&shell, cx).is_some()
    });
    settle(&shell, cx);
    let at = digest_at(&shell, cx).unwrap();
    let (summary, text) = (
        format!("row-{at}-notice-summary"),
        format!("row-{at}-notice-text"),
    );
    assert!(!present(cx, &summary), "it is the bot's work");
    // What stands first keeps the page's space above it.
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    let (list, first) = page.read_with(cx, |page, cx| {
        let conversation = page.conversation().read(cx);
        let first = conversation
            .blocks()
            .iter()
            .position(|block| {
                matches!(block, flottille_window::conversation::Block::Message { .. })
            })
            .unwrap();
        (conversation.viewport(), first)
    });
    let message = cx.update(|window, _| window.find(format!("row-{first}-said")).bounds());
    assert!(message.top() - list.top() >= px(24.), "{message:?}");

    // With its work shown, its line is there, folded.
    click(&shell, cx, "bot-menu");
    let work = flottille_window::bots::bot_work_entry_id();
    cx.update(|window, cx| window.click(work, cx));
    settle(&shell, cx);
    assert_eq!(
        label(cx, &summary).as_deref(),
        Some("Its memory, as it was given")
    );
    assert!(!present(cx, &text), "closed at first");

    // Unfolded, it is a list, with nothing of what was written for the model.
    click(&shell, cx, &format!("row-{at}-notice-toggle"));
    shows(
        &shell,
        cx,
        &text,
        "Its projects\n- app: Releases go out on Thursdays · memo · ",
    );
    let said = label(cx, &text).unwrap();
    for written in ["From Flottille's memory", "memory recall", "Your "] {
        assert!(!said.contains(written), "{said}");
    }

    // It ends with a link to its Memory.
    let link = format!("row-{at}-notice-memory");
    assert_eq!(label(cx, &link).as_deref(), Some("Open its memory"));
    click(&shell, cx, &link);
    assert!(present(cx, "bot-knows"));
}

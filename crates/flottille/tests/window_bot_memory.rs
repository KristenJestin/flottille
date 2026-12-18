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
    let global = write(
        &user,
        json!({"scope": "global", "type": "memo", "title": "Never squash by hand"}),
    );
    let project = write(
        &user,
        json!({"scope": "project", "project": "app", "type": "memo",
            "title": "The staging database is reset on Mondays"}),
    );
    let (shell, cx) = bots_memory(&user, cx);

    let row = format!("memory-entry-{own}");
    shows(&shell, cx, &row, "Report to the user in three lines");
    shows(&shell, cx, &format!("{row}-line"), "You");
    for other in [&global, &project] {
        assert!(!present(cx, &format!("memory-entry-{other}")), "{other}");
    }
    // Its own alone: no Scope filter.
    assert!(!present(cx, "memory-scope"));
    assert!(shell.read_with(cx, |shell, cx| shell.bot_memory_dialog().read(cx).is_open()));

    // The actions of the Memory tab: pinned from its row.
    click(&shell, cx, &row);
    shows(&shell, cx, &format!("{row}-pin"), "Pin");
    click(&shell, cx, &format!("{row}-pin"));
    until(&shell, cx, "it is pinned", |_| {
        entry(&user, &own)["pinned"] == true
    });

    // It closes as the kit's modal does.
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert!(!shell.read_with(cx, |shell, cx| shell.bot_memory_dialog().read(cx).is_open()));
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
    // Kept in the bot's memory: no choice of a project or global.
    assert!(!present(cx, "memory-form-scope"));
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

#[gpui_kit::test]
fn an_entry_a_bot_noted_in_a_project_says_noted_by_the_bot_in_its_memory_tab(
    cx: &mut TestAppContext,
) {
    let user = user(json!([
        {"when": BATCH, "do": [{"mcp": {"tool": "memory", "arguments": {"action": "write",
            "type": "lesson", "scope": "project", "project": "app",
            "title": "The app's release build needs the assets built first",
            "notes": ["N-1"]}}}]},
        {"when": "NOTE-APP", "do": [
            {"mcp": {"tool": "memory", "arguments": {"action": "note",
                "text": "Build the assets before the release build of app"}}},
            {"say": "Noted about app."}]}
    ]));
    let ada = made(&user, "Ada");
    user.call("bot.send", json!({"bot": ada, "message": "NOTE-APP"}))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let id = loop {
        let listed = user
            .call("memory.list", json!({"project": "app", "type": "lesson"}))
            .unwrap();
        if let Some(id) = listed["entries"][0]["id"].as_str() {
            break id.to_owned();
        }
        assert!(Instant::now() < deadline, "the entry is never filed");
        std::thread::sleep(Duration::from_millis(50));
    };
    let (shell, cx) = window(&user, cx);
    click(&shell, cx, "project-app");
    click(&shell, cx, "project-tabs-memory");
    let row = format!("memory-entry-{id}");
    shows(&shell, cx, &format!("{row}-line"), "noted by Ada");
}

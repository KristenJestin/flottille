//! What is coming for a bot, in the rail of its page (#2752; `docs/bots.md`, "What is coming"): a
//! section, open, the wakes it keeps by date, then "Comes back", its routines with their rhythm; a
//! wake is removed there, which asks first; nothing coming, no section. The same for a bot of
//! another machine. On GPUI's test platform in front of real daemons whose agents are the fake ACP
//! agent, with throwaway users. No window opens on a screen.

use crate::common;
use crate::remote::{Machine, pc_and_server_on};
use crate::window_bot_listens::{
    bot, click, label, present, settle, step, toasted, top, until, user, window, window_signing,
};

use common::User;
use common::mcp::Mcp;
use flottille_window::bot_tasks::AGENTS_HEADING;
use flottille_window::coming::{COMES_BACK, HEADING, REMOVAL, part_id};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};

fn done(mcp: &Mcp, tool: &str, args: Value) {
    let answer = mcp.call(tool, args);
    assert!(!answer.error, "{}", answer.text);
}

fn wake(mcp: &Mcp, minutes: u64, why: &str) {
    done(mcp, "wake", json!({"minutes": minutes, "why": why}));
}

fn coming(user: &User, part: &str) -> Vec<Value> {
    user.call("bot.coming", json!({"bot": "Ada"})).unwrap()[part]
        .as_array()
        .unwrap()
        .clone()
}

fn wakes(user: &User) -> Vec<Value> {
    coming(user, "wakes")
}

/// The wake kept for `why`, by its key.
fn key(user: &User, why: &str) -> String {
    let rows = wakes(user);
    let row = rows.iter().find(|row| row["why"] == why);
    let row = row.unwrap_or_else(|| panic!("{why} in {rows:#?}"));
    row["wake"].as_str().unwrap().to_owned()
}

fn count_is(cx: &mut VisualTestContext, count: &str) -> bool {
    label(cx, format!("{HEADING}-count")).as_deref() == Some(count)
}

#[gpui_kit::test]
fn the_bot_s_page_lists_its_wakes_by_date_then_what_comes_back(cx: &mut TestAppContext) {
    let user = user();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let (id, mcp) = bot(&user);
    user.call("bot.set", json!({"bot": id, "mode": "full"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's rail", |cx| {
        present(cx, AGENTS_HEADING)
    });
    settle(&shell, cx);
    assert!(!present(cx, HEADING), "nothing is coming: no section");

    // The furthest first: they are listed by date, whatever was asked before.
    wake(&mcp, 9 * 24 * 60, "the demo: read notes/demo.md");
    wake(&mcp, 1, "look at the export");
    done(
        &mcp,
        "routine",
        json!({"action": "create", "name": "Reviews", "prompt": "List the reviews",
            "schedule": "every day 07:00", "zone": "UTC", "project": "app"}),
    );
    until(&shell, cx, "the three counted", |cx| count_is(cx, "3"));
    settle(&shell, cx);

    assert_eq!(
        label(cx, format!("{HEADING}-title")).as_deref(),
        Some("Coming up")
    );
    assert!(top(cx, HEADING) > top(cx, AGENTS_HEADING));
    let mut tops = Vec::new();
    for why in ["look at the export", "the demo: read notes/demo.md"] {
        let key = key(&user, why);
        assert_eq!(label(cx, part_id(&key, "what")).as_deref(), Some(why));
        assert!(present(cx, part_id(&key, "remove")));
        tops.push(top(cx, part_id(&key, "row")));
    }
    assert_eq!(label(cx, COMES_BACK).as_deref(), Some("Comes back"));
    tops.push(top(cx, COMES_BACK));
    let routine = coming(&user, "routines")[0]["routine"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        label(cx, part_id(&routine, "what")).as_deref(),
        Some("Reviews")
    );
    let when = label(cx, part_id(&routine, "when")).unwrap();
    assert!(when.starts_with("every day, next on "), "{when}");
    assert!(!present(cx, part_id(&routine, "remove")));
    tops.push(top(cx, part_id(&routine, "row")));
    assert!(tops.is_sorted(), "{tops:?}");
}

#[gpui_kit::test]
fn a_wake_is_removed_from_the_bot_s_page_once_confirmed(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    wake(&mcp, 60, "call the plumber");
    wake(&mcp, 2880, "the demo");
    let (first, second) = (key(&user, "call the plumber"), key(&user, "the demo"));
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "both rows", |cx| {
        present(cx, part_id(&first, "row")) && present(cx, part_id(&second, "row"))
    });
    settle(&shell, cx);

    // Cancel keeps it.
    click(&shell, cx, part_id(&first, "remove"));
    assert!(present(cx, format!("{REMOVAL}-action")));
    assert!(!present(cx, COMES_BACK), "no routine");
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert_eq!(wakes(&user).len(), 2);

    // Confirmed, its row folds away and the other stays.
    click(&shell, cx, part_id(&first, "remove"));
    cx.update(|window, cx| window.click(format!("{REMOVAL}-action"), cx));
    until(&shell, cx, "one left", |cx| count_is(cx, "1"));
    assert!(present(cx, part_id(&first, "row")), "it is folding away");
    settle(&shell, cx);
    assert!(!present(cx, part_id(&first, "row")));
    toasted(&shell, cx, "Removed");
    assert_eq!(wakes(&user)[0]["why"], "the demo");

    // The last folds away with its section.
    click(&shell, cx, part_id(&second, "remove"));
    cx.update(|window, cx| window.click(format!("{REMOVAL}-action"), cx));
    until(&shell, cx, "none left", |_| wakes(&user).is_empty());
    until(&shell, cx, "the section gone", |cx| {
        step(&shell, cx);
        !present(cx, HEADING)
    });
    assert!(present(cx, AGENTS_HEADING), "the others stay");
}

#[gpui_kit::test]
fn what_is_coming_for_a_bot_of_another_machine_is_seen_and_removed_from_here(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(user()), user());
    let (ada, mcp) = bot(&server.user);
    wake(&mcp, 2880, "the demo");
    let key = key(&server.user, "the demo");
    let (shell, cx) = window_signing(&pc, cx);
    until(&shell, cx, "the server's bot", |cx| {
        shell.read_with(cx, |shell, _| shell.snapshot().bot(&ada).is_some())
    });
    shell.update_in(cx, |shell, window, cx| shell.open_bot(&ada, window, cx));

    until(&shell, cx, "its row", |cx| {
        present(cx, part_id(&key, "row"))
    });
    settle(&shell, cx);
    click(&shell, cx, part_id(&key, "remove"));
    cx.update(|window, cx| window.click(format!("{REMOVAL}-action"), cx));
    until(&shell, cx, "the section gone", |cx| !present(cx, HEADING));
    toasted(&shell, cx, "Removed");
    assert!(wakes(&server.user).is_empty());
}

//! What is coming for a bot, beside its talk (#2752, #2682; `docs/bots.md`, "What is coming"): the next
//! three of its wakes and its routines together, by their hour, then how many more, which opens them
//! all, in two parts, where a wake is read whole, changed and removed, which asks first; what came
//! late first; nothing coming, no section. The same for a bot of another machine. On GPUI's test
//! platform in front of real daemons whose agents are the fake ACP agent, with throwaway users. No
//! window opens on a screen.

use crate::common;
use crate::remote::{Machine, pc_and_server_on};
use crate::window_bot_listens::{
    bot, click, label, present, settle, step, task, top, until, user, window, window_signing,
};

use common::User;
use common::mcp::Mcp;
use flottille_window::bot_tasks::TASKS_HEADING;
use flottille_window::coming::{ALL, COMES_BACK, HEADING, MORE, REMOVAL, all_id, part_id};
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

/// Whether all that is coming is shown, over the page.
fn all_shown(cx: &mut VisualTestContext) -> bool {
    present(cx, format!("{ALL}-close"))
}

#[gpui_kit::test]
fn the_next_three_are_beside_the_talk_by_their_hour_then_how_many_more(cx: &mut TestAppContext) {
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
    task(&mcp);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's rail", |cx| {
        present(cx, TASKS_HEADING)
    });
    settle(&shell, cx);
    assert!(!present(cx, HEADING), "nothing is coming: no section");

    // The furthest first: they are listed by their hour, whatever was asked before.
    let demo = "The demo. Read notes/demo.md first.";
    wake(&mcp, 9 * 24 * 60, demo);
    wake(&mcp, 3 * 24 * 60, "Call Maya");
    wake(&mcp, 1, "Look at the export");
    done(
        &mcp,
        "routine",
        json!({"action": "create", "name": "Reviews", "prompt": "List the reviews",
            "schedule": "every day 07:00", "zone": "UTC", "project": "app"}),
    );
    let routine = coming(&user, "routines")[0]["routine"]
        .as_str()
        .unwrap()
        .to_owned();
    let (soon, later, last) = (
        key(&user, "Look at the export"),
        key(&user, "Call Maya"),
        key(&user, demo),
    );
    // Four are all there.
    let row = |key: &str| part_id(key, "row");
    until(&shell, cx, "the four", |cx| {
        [&soon, &routine, &later, &last]
            .iter()
            .all(|key| present(cx, row(key)))
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, format!("{HEADING}-title")).as_deref(),
        Some("Coming up")
    );
    assert!(top(cx, HEADING) > top(cx, TASKS_HEADING));
    // The wakes and the routine together, by their hour, each named by its first sentence.
    let named = [
        (&soon, "Look at the export"),
        (&routine, "Reviews"),
        (&later, "Call Maya"),
        (&last, "The demo"),
    ];
    let mut tops = Vec::new();
    for (key, name) in named {
        assert_eq!(label(cx, row(key)).as_deref(), Some(name));
        tops.push(top(cx, row(key)));
    }
    assert!(tops.is_sorted(), "{tops:?}");
    let when = label(cx, part_id(&soon, "when")).unwrap();
    assert!(
        when.starts_with("today ") || when.starts_with("tomorrow "),
        "{when}"
    );
    assert!(!present(cx, MORE));

    // A fifth: the next three, and the others counted.
    wake(&mcp, 5 * 24 * 60, "Water the plants");
    until(&shell, cx, "how many more", |cx| {
        label(cx, MORE).as_deref() == Some("2 more")
    });
    settle(&shell, cx);
    assert!(
        [&soon, &routine, &later]
            .iter()
            .all(|key| present(cx, row(key)))
    );
    assert!(!present(cx, row(&last)));

    // It opens them all: the dates, then what comes back with its rhythm.
    assert!(!all_shown(cx));
    click(&shell, cx, MORE);
    assert!(all_shown(cx));
    let plants = key(&user, "Water the plants");
    let mut tops: Vec<f32> = [&soon, &later, &plants, &last]
        .iter()
        .map(|key| top(cx, all_id(key, "row")))
        .collect();
    assert_eq!(label(cx, COMES_BACK).as_deref(), Some("Comes back"));
    tops.push(top(cx, COMES_BACK));
    tops.push(top(cx, all_id(&routine, "row")));
    assert!(tops.is_sorted(), "{tops:?}");
    let often = cx.update(|window, _| {
        let line = window.find(format!("{ALL}-{routine}-row-line"));
        line.label().map(str::to_owned)
    });
    assert!(
        often
            .as_deref()
            .is_some_and(|said| said.starts_with("every day, next on ")),
        "{often:?}"
    );
    // One opens on the rest of its text.
    assert!(!present(cx, all_id(&last, "rest")));
    click(&shell, cx, all_id(&last, "row"));
    assert_eq!(
        label(cx, all_id(&last, "rest")).as_deref(),
        Some("Read notes/demo.md first.")
    );
    assert!(present(cx, all_id(&last, "change")));
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert!(!all_shown(cx));
}

#[gpui_kit::test]
fn a_wake_is_removed_from_the_bot_s_page_once_confirmed(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    task(&mcp);
    wake(&mcp, 60, "call the plumber");
    wake(&mcp, 2880, "the demo");
    let (first, second) = (key(&user, "call the plumber"), key(&user, "the demo"));
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "both rows", |cx| {
        present(cx, part_id(&first, "row")) && present(cx, part_id(&second, "row"))
    });
    settle(&shell, cx);

    // A click on its line opens it among them all. Cancel keeps it.
    click(&shell, cx, part_id(&first, "row"));
    assert!(all_shown(cx));
    assert!(!present(cx, all_id(&second, "rest")));
    click(&shell, cx, all_id(&first, "remove"));
    assert!(present(cx, format!("{REMOVAL}-action")));
    assert!(!present(cx, COMES_BACK), "no routine");
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert_eq!(wakes(&user).len(), 2);

    // Confirmed, its rows fold away and the other stays.
    click(&shell, cx, all_id(&first, "remove"));
    cx.update(|window, cx| window.click(format!("{REMOVAL}-action"), cx));
    until(&shell, cx, "one left", |_| wakes(&user).len() == 1);
    until(&shell, cx, "its rows gone", |cx| {
        !present(cx, part_id(&first, "row")) && !present(cx, all_id(&first, "row"))
    });
    assert_eq!(wakes(&user)[0]["why"], "the demo");

    // The last folds away with its section.
    click(&shell, cx, all_id(&second, "row"));
    click(&shell, cx, all_id(&second, "remove"));
    cx.update(|window, cx| window.click(format!("{REMOVAL}-action"), cx));
    until(&shell, cx, "none left", |_| wakes(&user).is_empty());
    until(&shell, cx, "the section gone", |cx| {
        step(&shell, cx);
        !present(cx, HEADING)
    });
    assert_eq!(
        label(cx, "coming-none").as_deref(),
        Some("Nothing is planned.")
    );
    assert!(present(cx, TASKS_HEADING), "the others stay");
}

#[gpui_kit::test]
fn what_came_late_is_first_and_says_that_this_pc_was_off(cx: &mut TestAppContext) {
    let user = user().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({"turns": [
        {"when": "Woken by the timer", "do": [{"hold": "release"}, {"say": "Called."}]}
    ]}));
    let (_, mcp) = bot(&user);
    wake(&mcp, 5 * 24 * 60, "the demo");
    wake(&mcp, 60, "Call Maya. Her number is in notes.md.");
    let late = wakes(&user)[0].clone();
    // Nothing could wake it at its hour.
    user.call("test.advance", json!({"ms": 24 * 3_600_000}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    let line = part_id(late["wake"].as_str().unwrap(), "row");
    until(&shell, cx, "the late date", |cx| {
        present(cx, format!("{line}-line"))
    });
    settle(&shell, cx);
    assert_eq!(label(cx, line.clone()).as_deref(), Some("Call Maya"));
    let hour = jiff::Timestamp::from_millisecond(late["at"].as_i64().unwrap()).unwrap();
    let hour = hour
        .to_zoned(jiff::tz::TimeZone::system())
        .strftime("%H:%M");
    assert_eq!(
        label(cx, format!("{line}-line")),
        Some(format!("Doing it now: This PC was off at {hour}"))
    );
    assert!(top(cx, line.clone()) < top(cx, part_id(&key(&user, "the demo"), "row")));

    // Its turn over, it is no longer coming.
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    until(&shell, cx, "it is done", |cx| !present(cx, line.clone()));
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
    click(&shell, cx, part_id(&key, "row"));
    click(&shell, cx, all_id(&key, "remove"));
    cx.update(|window, cx| window.click(format!("{REMOVAL}-action"), cx));
    until(&shell, cx, "the section gone", |cx| !present(cx, HEADING));
    assert!(wakes(&server.user).is_empty());
}

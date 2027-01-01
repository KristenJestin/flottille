//! A bot's work on its page (#2682): a task goes from one group to another, folding in the one and
//! unfolding in the other; its sentence under it, as its machine says it; what was done lately; a bot
//! with nothing says so in one line, its work closed at first; and in the talk, the card of a date the
//! bot set, which one changes or removes there. What is coming beside the talk is in
//! `window_bot_coming.rs`. On GPUI's test platform in front of real daemons whose agents are the fake
//! ACP agent, with throwaway users. No window opens on a screen.

use crate::common;
use crate::window_bot_listens::{bot, click, label, present, settle, step, until, user, window};

use common::User;
use common::mcp::Mcp;
use flottille_window::Shell;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

const TASKS: &str = "rail-tasks-heading";
const LATELY: &str = "rail-lately-heading";
const TOGGLE: &str = "bot-rail-toggle";
const DAY: u64 = 24 * 3_600_000;

fn done(mcp: &Mcp, tool: &str, args: Value) -> String {
    let answer = mcp.call(tool, args);
    assert!(!answer.error, "{}", answer.text);
    answer.text
}

/// The bot's task `title`: its id.
fn add(mcp: &Mcp, title: &str) -> u64 {
    let said = done(mcp, "bot_task", json!({"action": "add", "title": title}));
    said.split_whitespace().nth(1).unwrap().parse().unwrap()
}

fn update(mcp: &Mcp, task: u64, change: Value) {
    let mut asked = json!({"action": "update", "task": task});
    for (key, value) in change.as_object().unwrap() {
        asked[key] = value.clone();
    }
    done(mcp, "bot_task", asked);
}

/// Where each element `id` of the window is, from the top down: its top and its height.
fn all(cx: &mut VisualTestContext, id: &str) -> Vec<(f32, f32)> {
    let id = id.to_owned();
    cx.update(|window, _| {
        let found = window.find_all(id);
        let place = |b: gpui_kit::Bounds<gpui_kit::Pixels>| {
            (f32::from(b.origin.y), f32::from(b.size.height))
        };
        found.iter().map(|found| place(found.bounds())).collect()
    })
}

fn now(user: &User) -> u64 {
    user.status();
    Timestamp::now().as_millisecond() as u64
}

/// `ms` on this machine's clocks, as `written` says a time.
fn on_the_clock(ms: u64, written: &str) -> String {
    let at = Timestamp::from_millisecond(ms as i64).unwrap();
    at.to_zoned(TimeZone::system())
        .strftime(written)
        .to_string()
}

/// A date in full, as a card says it.
fn in_full(ms: u64) -> String {
    on_the_clock(ms, "%A %-d %B, %H:%M")
}

fn wakes(user: &User) -> Vec<Value> {
    user.call("bot.coming", json!({"bot": "Ada"})).unwrap()["wakes"]
        .as_array()
        .unwrap()
        .clone()
}

// ── Its tasks ─────────────────────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn a_task_moves_from_one_group_to_another_folding_in_one_and_unfolding_in_the_other(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (_, mcp) = bot(&user);
    let first = add(&mcp, "Ship the export");
    update(&mcp, first, json!({"state": "in_progress"}));
    let moves = add(&mcp, "Fix the login");
    update(&mcp, moves, json!({"state": "in_progress"}));
    let waits = add(&mcp, "Pick the colours");
    update(&mcp, waits, json!({"state": "waiting_for_you"}));
    let (shell, cx) = window(&user, cx);
    let count = |cx: &mut VisualTestContext, group: &str| {
        label(cx, format!("rail-tasks-{group}-heading-count")).unwrap_or_default()
    };
    until(&shell, cx, "the tasks in their groups", |cx| {
        count(cx, "in-progress") == "2" && count(cx, "waiting-for-you") == "1"
    });
    settle(&shell, cx);
    let item = format!("bot-task-{moves}-item");
    let before = all(cx, &item);
    let full = before[0].1;
    assert_eq!(before.len(), 1);

    update(&mcp, moves, json!({"state": "waiting_for_you"}));
    until(&shell, cx, "its new group", |cx| {
        count(cx, "waiting-for-you") == "2"
    });
    // Both at once, over frames: the one above, where it comes, unfolds as the other folds away.
    let mut both = Vec::new();
    for _ in 0..40 {
        let drawn = all(cx, &item);
        if let [comes, leaves] = drawn[..] {
            both.push((comes.1, leaves.1));
        }
        step(&shell, cx);
    }
    assert!(both.len() > 4, "it is in both while it moves: {both:?}");
    assert!(
        both.windows(2)
            .all(|pair| pair[1].0 >= pair[0].0 && pair[1].1 <= pair[0].1),
        "{both:?}"
    );
    assert!(
        both.iter()
            .any(|(comes, leaves)| (1.0..full - 1.).contains(comes)
                && (1.0..full - 1.).contains(leaves)),
        "{both:?}"
    );
    // Then in the one alone, under its heading, and nothing slid over the page.
    let after = all(cx, &item);
    assert_eq!(after.len(), 1);
    assert!((after[0].1 - full).abs() < 1., "{after:?} was {full}");
    let heading = |cx: &mut VisualTestContext, group: &str| {
        all(cx, &format!("rail-tasks-{group}-heading"))[0].0
    };
    let (top, next) = (heading(cx, "waiting-for-you"), heading(cx, "in-progress"));
    assert!(top < after[0].0 && after[0].0 < next, "{after:?}");
    assert_eq!(count(cx, "in-progress"), "1");
    assert!(present(cx, format!("bot-task-{first}")));
}

#[gpui_kit::test]
fn a_task_unfolded_moves_with_its_sessions_and_the_last_of_a_group_takes_it_away(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (_, mcp) = bot(&user);
    let task = add(&mcp, "Fix the login");
    update(&mcp, task, json!({"state": "in_progress"}));
    let (shell, cx) = window(&user, cx);
    let line = format!("bot-task-{task}");
    until(&shell, cx, "its line", |cx| present(cx, line.clone()));
    settle(&shell, cx);
    click(&shell, cx, line.clone());
    let open = all(cx, &format!("bot-task-{task}-item"))[0].1;

    update(&mcp, task, json!({"state": "waiting_for_you"}));
    until(&shell, cx, "its new group", |cx| {
        present(cx, "rail-tasks-waiting-for-you-heading")
    });
    settle(&shell, cx);
    assert!(!present(cx, "rail-tasks-in-progress-heading"));
    let there = all(cx, &format!("bot-task-{task}-item"));
    assert_eq!(there.len(), 1);
    assert!((there[0].1 - open).abs() < 1., "still open: {there:?}");
}

#[gpui_kit::test]
fn under_a_task_its_sentence_is_the_one_its_machine_says(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let waits = add(&mcp, "Ship the export");
    update(
        &mcp,
        waits,
        json!({"waits_for": ["Maya"], "why": "review of #12"}),
    );
    let yours = add(&mcp, "Pick the colours");
    update(&mcp, yours, json!({"state": "waiting_for_you"}));
    let quiet = add(&mcp, "Fix the login");
    update(&mcp, quiet, json!({"state": "in_progress"}));
    let says = |task: u64| {
        let tasks = user.call("bot.tasks", json!({"bot": "Ada"})).unwrap();
        let open = tasks["open"].as_array().unwrap();
        let found = open.iter().find(|open| open["id"] == task).unwrap();
        found["doing"]["says"].as_str().map(str::to_owned)
    };
    let (shell, cx) = window(&user, cx);
    let under = |cx: &mut VisualTestContext, task: u64| label(cx, format!("bot-task-{task}-waits"));
    until(&shell, cx, "the sentence", |cx| under(cx, waits).is_some());
    settle(&shell, cx);
    assert_eq!(under(cx, waits), says(waits));
    assert!(says(waits).unwrap().contains(", since "));
    // Its group says already that it waits for the user; and nothing is sure of the last.
    assert_eq!(says(yours).as_deref(), Some("Waits for you"));
    assert_eq!(under(cx, yours), None);
    assert_eq!((says(quiet), under(cx, quiet)), (None, None));

    // It follows, with no reload.
    update(
        &mcp,
        waits,
        json!({"waits_for": ["Noor"], "why": "review of #12"}),
    );
    until(&shell, cx, "the other name", |cx| {
        under(cx, waits).is_some_and(|said| said.starts_with("Waits for Noor"))
    });
}

#[gpui_kit::test]
fn what_is_done_leaves_the_tasks_for_what_was_done_lately(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    add(&mcp, "Ship the export");
    let task = add(&mcp, "Fix the login");
    let dropped = add(&mcp, "Write the docs");
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its tasks", |cx| {
        label(cx, format!("{TASKS}-count")).as_deref() == Some("3")
    });
    settle(&shell, cx);
    assert!(!present(cx, LATELY), "nothing yet: no section");

    update(
        &mcp,
        dropped,
        json!({"state": "dropped", "reason": "not needed"}),
    );
    let proof = "https://forge.example/app/pull/7";
    update(&mcp, task, json!({"state": "done", "proof": proof}));
    until(&shell, cx, "the section", |cx| present(cx, LATELY));
    settle(&shell, cx);
    assert_eq!(
        label(cx, format!("{LATELY}-title")).as_deref(),
        Some("Done lately")
    );
    let line = format!("bot-lately-{task}");
    assert_eq!(label(cx, line.clone()).as_deref(), Some("Fix the login"));
    let when = label(cx, format!("{line}-when")).unwrap();
    assert!(when.contains(':'), "the hour of today: {when}");
    assert!(
        !present(cx, format!("bot-lately-{dropped}")),
        "a task dropped was not done"
    );
    assert!(all(cx, LATELY)[0].0 > all(cx, TASKS)[0].0);
}

// ── A bot with nothing ────────────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn a_bot_with_nothing_says_so_in_one_line(cx: &mut TestAppContext) {
    let user = user();
    let (id, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its page", |cx| present(cx, "bot-header"));
    // Closed from its first frame on: it never opens to close again.
    for _ in 0..60 {
        assert!(!present(cx, TASKS));
        step(&shell, cx);
    }
    // One can open it: a heading and one line, no section more.
    click(&shell, cx, TOGGLE);
    assert!(present(cx, TASKS));
    until(&shell, cx, "the line, once its work is read", |cx| {
        label(cx, "bot-tasks-none").as_deref() == Some("Nothing yet. What Ada works on shows here.")
    });
    for heading in ["lately", "agents", "coming", "sessions", "listens"] {
        assert!(!present(cx, format!("rail-{heading}-heading")), "{heading}");
    }
    // With something else to show, only its tasks are said to be none.
    done(&mcp, "wake", json!({"minutes": 60, "why": "the demo"}));
    until(&shell, cx, "the other words", |cx| {
        label(cx, "bot-tasks-none").as_deref() == Some("No open task.")
    });
    let state = user.call("window.get", json!({})).unwrap()["state"].clone();
    assert_eq!(state[format!("rail:{id}")], true, "the user's own choice");
}

#[gpui_kit::test]
fn its_work_opens_by_itself_with_the_first_it_has(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);
    assert!(!present(cx, TASKS));
    add(&mcp, "Ship the export");
    until(&shell, cx, "its work", |cx| present(cx, TASKS));
}

// ── A date it set, in the talk ────────────────────────────────────────────────────────────────

/// The one element that says `words`, by its id's last part `part`.
fn says(cx: &mut VisualTestContext, words: &str) -> usize {
    cx.update(|window, _| window.find_all_by_label(words).len())
}

/// The row of the talk that holds the card of a date.
fn card(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    let rows = shell.read_with(cx, |shell, cx| {
        let page = shell.main().read(cx).session_page().cloned().unwrap();
        page.read(cx).conversation().read(cx).rows().len()
    });
    (0..rows)
        .map(|at| format!("row-{at}-date"))
        .find(|id| present(cx, id.clone()))
        .expect("the card of a date")
}

#[gpui_kit::test]
fn a_date_the_bot_sets_is_a_card_in_the_talk_changed_and_removed_there(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);
    // Some minutes it leaves something are no date.
    done(&mcp, "wake", json!({"minutes": 20, "why": "the checks"}));
    let at = on_the_clock(now(&user) + 30 * DAY, "%Y-%m-%d 08:30");
    let why = "Prepare the meeting. Read notes-december.md, then write one page.";
    done(&mcp, "wake", json!({"at": at, "why": why}));
    let due = |user: &User| wakes(user)[1]["at"].as_u64().unwrap();
    let first = in_full(due(&user));
    until(&shell, cx, "the card", |cx| says(cx, &first) == 1);
    settle(&shell, cx);
    let id = card(&shell, cx);
    let part = |part: &str| format!("{id}-{part}");
    // In full, and the first sentence of its text alone.
    assert_eq!(label(cx, part("said")), Some(first));
    assert_eq!(
        label(cx, part("what")).as_deref(),
        Some("Prepare the meeting")
    );

    // Change: its text, its day and its hour, filled with what they are.
    click(&shell, cx, part("change"));
    assert!(present(cx, "coming-change-save"));
    let disabled = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.click("coming-change-save", cx));
        settle(&shell, cx);
        present(cx, "coming-change-save")
    };
    assert!(disabled(cx), "nothing changed: nothing to save");
    let write = |cx: &mut VisualTestContext, text: &str| {
        click(&shell, cx, "coming-change-hour");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(text);
        settle(&shell, cx);
    };
    write(cx, "noon");
    assert_eq!(
        label(cx, "coming-change-said").as_deref(),
        Some("Write the time like 8:30")
    );
    assert!(disabled(cx));
    write(cx, "9h45");
    click(&shell, cx, "coming-change-save");
    until(&shell, cx, "the hour changed", |_| {
        on_the_clock(due(&user), "%H:%M") == "09:45"
    });
    let second = in_full(due(&user));
    until(&shell, cx, "the card follows", |cx| {
        label(cx, part("said")) == Some(second.clone())
    });
    assert_eq!(wakes(&user)[1]["why"], why, "its text stays");
    settle(&shell, cx);
    assert!(!present(cx, "coming-change-save"));

    // Remove… asks first; then the card folds away.
    click(&shell, cx, part("remove"));
    assert_eq!(wakes(&user).len(), 2, "nothing is removed yet");
    cx.update(|window, cx| window.click("coming-removal-action", cx));
    until(&shell, cx, "it is removed", |_| wakes(&user).len() == 1);
    until(&shell, cx, "the card gone", |cx| !present(cx, id.clone()));
}

#[gpui_kit::test]
fn a_page_opened_later_has_the_card_of_a_date_to_come_and_none_of_one_gone(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (_, mcp) = bot(&user);
    for (days, why) in [(3, "Call Maya."), (4, "Call Noor.")] {
        let at = on_the_clock(now(&user) + days * DAY, "%Y-%m-%d 08:30");
        done(&mcp, "wake", json!({"at": at, "why": why}));
    }
    let gone = wakes(&user)[0].clone();
    user.call("wake.remove", json!({"wake": gone["wake"]}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    let kept = in_full(wakes(&user)[0]["at"].as_u64().unwrap());
    until(&shell, cx, "the card", |cx| says(cx, &kept) == 1);
    // There with the talk, never unfolding after it.
    let id = card(&shell, cx);
    let full = all(cx, &id)[0].1;
    settle(&shell, cx);
    assert_eq!(all(cx, &id)[0].1, full);
    let gone = in_full(gone["at"].as_u64().unwrap());
    assert_eq!(says(cx, &gone), 0);
}

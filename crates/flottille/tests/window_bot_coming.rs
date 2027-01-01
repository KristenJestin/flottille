//! What is coming for a bot, beside its talk (#2752, #2682; `docs/bots.md`, "What is coming"): the next
//! three of its wakes and its routines together, by their hour, then how many more, which opens them
//! all in the panel of what is behind it (#2690), where a wake is read whole, changed and removed,
//! which asks first, a routine is run, paused, changed and removed, and either is planned; what came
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
use flottille_window::bots::all_sessions::CLOSE;
use flottille_window::coming::{
    ALL, ALL_DATES, CHANGE, COMES_BACK, Coming, EMPTY, FIRST_PLAN, HEADING, MORE, PLAN,
    PLAN_BUTTON, REMOVAL, ROUTINE, ROUTINE_REMOVAL, all_id, part_id,
};
use flottille_window::shell::Shell;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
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

/// The project `app`, in which the bot's routines run.
fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

/// The day `ahead` of today, as the ids of a month write it.
fn day(ahead: i64) -> jiff::civil::Date {
    let today = jiff::Zoned::now().date();
    today.saturating_add(jiff::Span::new().days(ahead))
}

/// Chooses the day `day` on the month of `form`, the month of `from` being shown.
fn choose_day(
    shell: &Entity<Shell>,
    form: &str,
    from: jiff::civil::Date,
    day: jiff::civil::Date,
    cx: &mut VisualTestContext,
) {
    let months = |day: jiff::civil::Date| i32::from(day.year()) * 12 + i32::from(day.month());
    for _ in months(from)..months(day) {
        click(shell, cx, format!("{form}-day-after"));
    }
    click(shell, cx, format!("{form}-day-{day}"));
}

/// What is coming for the bot `id`, in the panel over its page.
fn open_coming(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_behind(id, flottille_window::bots::behind::Part::Coming, window, cx)
    });
    until(shell, cx, "what is coming", |cx| {
        present(cx, PLAN_BUTTON) || present(cx, FIRST_PLAN)
    });
    settle(shell, cx);
}

/// What the bot `id` of `user` was told in its prompts from `from` on.
fn told(user: &User, from: usize) -> String {
    let asked = user.received_requests("session/prompt");
    let asked = asked.iter().skip(from);
    asked
        .map(|asked| asked["params"]["prompt"].to_string())
        .collect()
}

/// Whether all that is coming is shown, over the page.
fn all_shown(cx: &mut VisualTestContext) -> bool {
    present(cx, ALL)
}

#[gpui_kit::test]
fn the_next_three_are_beside_the_talk_by_their_hour_then_how_many_more(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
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
    assert_eq!(
        label(cx, all_id("false-Every day", "rhythm")).as_deref(),
        Some("Every day")
    );
    // One opens on the rest of its text.
    assert!(!present(cx, all_id(&last, "rest")));
    click(&shell, cx, all_id(&last, "row"));
    assert_eq!(
        label(cx, all_id(&last, "rest")).as_deref(),
        Some("Read notes/demo.md first.")
    );
    assert!(present(cx, all_id(&last, "change")));
    // It is the tab Coming up of what is behind the bot.
    click(&shell, cx, "bot-behind-sessions");
    assert!(!all_shown(cx));
    click(&shell, cx, "bot-behind-coming");
    assert!(all_shown(cx));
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
    let none = label(cx, EMPTY).unwrap();
    assert!(
        none.starts_with("Nothing planned. Tell Ada a date"),
        "{none}"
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

/// A wake made, changed and removed by the user from the page of the bot `id` of `owner`, which is
/// told of each at its next turn, and woken by none.
fn planned_changed_removed(
    shell: &Entity<Shell>,
    owner: &User,
    id: &str,
    cx: &mut VisualTestContext,
) {
    open_coming(shell, id, cx);
    let before = owner.received_requests("session/prompt").len();
    click(shell, cx, FIRST_PLAN);
    // Nothing is written yet.
    click(shell, cx, format!("{PLAN}-save"));
    assert!(present(cx, format!("{PLAN}-save")));
    cx.simulate_input("Call Maya. Her number is in notes.md.");
    choose_day(shell, PLAN, day(1), day(40), cx);
    click(shell, cx, format!("{PLAN}-save"));
    until(shell, cx, "the wake", |_| !wakes(owner).is_empty());
    let made = wakes(owner).remove(0);
    assert_eq!(made["why"], "Call Maya. Her number is in notes.md.");
    let at = jiff::Timestamp::from_millisecond(made["at"].as_i64().unwrap()).unwrap();
    let at = at.to_zoned(jiff::tz::TimeZone::system());
    assert_eq!((at.date(), at.hour(), at.minute()), (day(40), 9, 0));
    let first = made["wake"].as_str().unwrap().to_owned();
    until(shell, cx, "its line", |cx| {
        present(cx, all_id(&first, "row"))
    });
    settle(shell, cx);
    assert!(!present(cx, format!("{PLAN}-save")));
    assert!(
        present(cx, all_id(&day(40).to_string(), "day")),
        "at its day"
    );

    // Another day.
    click(shell, cx, all_id(&first, "row"));
    click(shell, cx, all_id(&first, "change"));
    choose_day(shell, CHANGE, day(40), day(41), cx);
    click(shell, cx, format!("{CHANGE}-save"));
    until(shell, cx, "its new day", |cx| {
        present(cx, all_id(&day(41).to_string(), "day"))
            && !present(cx, all_id(&day(40).to_string(), "day"))
    });
    settle(shell, cx);

    click(shell, cx, all_id(&first, "remove"));
    let asked = label(cx, format!("{REMOVAL}-sentence")).unwrap_or_default();
    assert!(asked.contains("Call Maya"), "{asked}");
    click(shell, cx, format!("{REMOVAL}-action"));
    until(shell, cx, "none left", |_| wakes(owner).is_empty());

    assert_eq!(owner.received_requests("session/prompt").len(), before);
    owner
        .call("bot.send", json!({"bot": id, "message": "How are things?"}))
        .unwrap();
    until(shell, cx, "its next turn", |_| {
        told(owner, before).contains("How are things?")
    });
    let told = told(owner, before);
    for said in ["set you a wake", "changed your wake", "removed your wake"] {
        assert!(told.contains(said), "{said}: {told}");
    }
}

#[gpui_kit::test]
fn a_wake_the_user_makes_changes_and_removes_is_told_to_the_bot_at_its_next_turn(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (id, _mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot", |cx| {
        shell.read_with(cx, |shell, _| shell.snapshot().bot(&id).is_some())
    });
    planned_changed_removed(&shell, &user, &id, cx);
}

#[gpui_kit::test]
fn a_wake_made_changed_and_removed_for_a_bot_of_another_machine_is_told_to_it_there(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(user()), user());
    let (ada, _mcp) = bot(&server.user);
    let (shell, cx) = window_signing(&pc, cx);
    until(&shell, cx, "the server's bot", |cx| {
        shell.read_with(cx, |shell, _| shell.snapshot().bot(&ada).is_some())
    });
    shell.update_in(cx, |shell, window, cx| shell.open_bot(&ada, window, cx));
    until(&shell, cx, "its page", |cx| present(cx, "bot-header"));
    planned_changed_removed(&shell, &server.user, &ada, cx);
}

#[gpui_kit::test]
fn a_routine_planned_from_the_page_is_the_bots_and_wakes_it(cx: &mut TestAppContext) {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Count the pages", "do": [{"mcp": {"tool": "routine_result",
            "arguments": {"summary": "12 pages"}}}]},
        {"when": "", "do": [{"say": "Noted."}]}
    ]}));
    project(&user);
    let (id, _mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    open_coming(&shell, &id, cx);

    click(&shell, cx, FIRST_PLAN);
    click(&shell, cx, "coming-plan-way-regularly");
    let form = shell.read_with(cx, |shell, cx| {
        let page = shell.main().read(cx).under_page().unwrap();
        let dialogs = page.read(cx).coming_dialogs().unwrap().clone();
        dialogs.read(cx).routine_form().unwrap()
    });
    let write = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let form = form.read(cx);
            let (name, prompt) = (form.name_field().clone(), form.prompt_field().clone());
            name.update(cx, |field, cx| field.set_value("Pages", window, cx));
            prompt.update(cx, |field, cx| {
                field.set_value("Count the pages", window, cx)
            });
        })
    };
    write(cx);
    settle(&shell, cx);
    click(&shell, cx, format!("{PLAN}-save"));

    until(&shell, cx, "the routine", |_| {
        !coming(&user, "routines").is_empty()
    });
    let routine = coming(&user, "routines").remove(0);
    let key = routine["routine"].as_str().unwrap().to_owned();
    assert_eq!(routine["schedule"], "weekdays 08:00");
    until(&shell, cx, "its line", |cx| {
        present(cx, all_id(&key, "row"))
    });
    settle(&shell, cx);
    assert!(!present(cx, format!("{PLAN}-save")), "the form closed");

    // Run now, from its line: its result wakes the bot, and is among its last times.
    let before = user.received_requests("session/prompt").len();
    click(&shell, cx, all_id(&key, "row"));
    click(&shell, cx, all_id(&key, "run"));
    until(&shell, cx, "the bot woken", |_| {
        let told = told(&user, before);
        told.contains("Your routine") && told.contains("12 pages")
    });
    let run = user.call("routine.show", json!({"routine": key})).unwrap()["runs"][0]["id"].clone();
    let run = all_id(&key, &format!("run-{run}"));
    until(&shell, cx, "its run", |cx| {
        label(cx, run.clone()).as_deref() == Some("12 pages")
    });
    settle(&shell, cx);
    // It opens its session in the same panel, and the way back leads to what is coming.
    click(&shell, cx, run);
    until(&shell, cx, "its session", |cx| {
        present(cx, "session-panel-back")
    });
    settle(&shell, cx);
    click(&shell, cx, "session-panel-back");
    until(&shell, cx, "what is coming", all_shown);
}

#[gpui_kit::test]
fn a_routine_is_paused_changed_and_removed_from_its_line(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    let (id, _mcp) = bot(&user);
    for (name, when) in [("Reviews", "every day 07:00"), ("Late", "every day 18:00")] {
        user.call(
            "routine.add",
            json!({"name": name, "project": "app", "prompt": "List them", "schedule": when,
                "bot": id}),
        )
        .unwrap();
    }
    let keys = || -> Vec<String> {
        let routines = coming(&user, "routines");
        let ids = routines
            .iter()
            .map(|one| one["routine"].as_str().unwrap().to_owned());
        ids.collect()
    };
    let first = keys().remove(0);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    open_coming(&shell, &id, cx);
    until(&shell, cx, "its line", |cx| {
        present(cx, all_id(&first, "row"))
    });
    settle(&shell, cx);

    click(&shell, cx, all_id(&first, "row"));
    until(&shell, cx, "what it is asked", |cx| {
        label(cx, all_id(&first, "rest")).as_deref() == Some("List them")
    });
    settle(&shell, cx);
    click(&shell, cx, all_id(&first, "pause"));
    until(&shell, cx, "it is last", |_| keys().last() == Some(&first));
    until(&shell, cx, "it is said", |cx| {
        label(cx, all_id(&first, "line")).as_deref() == Some("Paused")
    });
    settle(&shell, cx);
    let other = keys().remove(0);
    assert!(top(cx, all_id(&other, "row")) < top(cx, all_id(&first, "row")));
    click(&shell, cx, all_id(&first, "pause"));
    until(&shell, cx, "it runs again", |_| {
        coming(&user, "routines")
            .iter()
            .all(|one| one["paused"] == false)
    });
    settle(&shell, cx);

    // Changed: the form opens with what it is now.
    click(&shell, cx, all_id(&first, "more"));
    click(&shell, cx, all_id(&first, "change"));
    until(&shell, cx, "its form", |cx| {
        present(cx, format!("{ROUTINE}-save"))
    });
    settle(&shell, cx);
    click(&shell, cx, "routine-rings-choice-never");
    click(&shell, cx, format!("{ROUTINE}-save"));
    until(&shell, cx, "it never rings", |_| {
        user.call("routine.show", json!({"routine": first}))
            .unwrap()["routine"]["rings"]
            == "never"
    });
    until(&shell, cx, "its line says so", |cx| {
        label(cx, all_id(&first, "rings")).as_deref() == Some("Never")
    });
    settle(&shell, cx);

    click(&shell, cx, all_id(&first, "more"));
    click(&shell, cx, all_id(&first, "remove"));
    click(&shell, cx, format!("{ROUTINE_REMOVAL}-action"));
    until(&shell, cx, "one left", |_| keys() == [other.clone()]);
    until(&shell, cx, "its line gone", |cx| {
        !present(cx, all_id(&first, "row"))
    });
    click(&shell, cx, CLOSE);
    assert!(!all_shown(cx));
}

/// From tomorrow: the last day of a month that has more days than the next, and a year ahead.
#[gpui_kit::test]
fn the_day_of_a_date_is_chosen_by_the_keyboard_alone(cx: &mut TestAppContext) {
    let user = user();
    let (id, _mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    open_coming(&shell, &id, cx);
    click(&shell, cx, FIRST_PLAN);
    cx.simulate_input("Call Maya");
    let days = format!("{PLAN}-day-days");
    let on_the_days = (0..8).any(|_| {
        cx.update(|window, cx| window.focus_next(cx));
        step(&shell, cx);
        cx.update(|window, _| window.find(days.clone()).focused()) == Some(true)
    });
    assert!(on_the_days, "the days take the keys");
    cx.simulate_keystrokes("right");
    settle(&shell, cx);
    let chosen = |cx: &mut VisualTestContext, day: jiff::civil::Date| {
        let id = format!("{PLAN}-day-{day}");
        cx.update(|window, _| window.try_find(id).and_then(|day| day.selected()))
    };
    assert_eq!(chosen(cx, day(2)), Some(true));
    // A year ahead at most, the hour included.
    let today = jiff::Zoned::now().date();
    let year = jiff::Span::new().years(1);
    let last = today.saturating_add(year).yesterday().unwrap();
    cx.simulate_keystrokes("shift-pagedown");
    settle(&shell, cx);
    assert_eq!(chosen(cx, last), Some(true), "{last}");
    cx.simulate_keystrokes("pagedown");
    settle(&shell, cx);
    assert_eq!(chosen(cx, last), Some(true), "no further");
    click(&shell, cx, format!("{PLAN}-save"));
    until(&shell, cx, "the wake", |_| wakes(&user).len() == 1);
}

#[gpui_kit::test]
fn of_thirty_dates_five_are_shown_then_all_and_of_none_what_to_say(cx: &mut TestAppContext) {
    let user = user();
    let (id, _mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    open_coming(&shell, &id, cx);
    assert!(present(cx, EMPTY) && present(cx, FIRST_PLAN));
    assert!(!present(cx, PLAN_BUTTON) && !present(cx, ALL_DATES));

    // More than one bot may keep: as its page reads them.
    let noon = |ahead: i64| {
        let at = day(ahead).at(12, 0, 0, 0);
        let at = at.to_zoned(jiff::tz::TimeZone::system()).unwrap();
        at.timestamp().as_millisecond()
    };
    let wakes: Vec<Value> = (1..=30)
        .map(|n| {
            json!({"wake": format!("w{n}"), "first": format!("w{n}"), "number": n, "at": noon(n * 3),
                "why": format!("Thing {n}. More of it.")})
        })
        .collect();
    let read = Coming::of(&json!({"late": [], "wakes": wakes, "routines": []}));
    let list = shell.read_with(cx, |shell, cx| {
        let page = shell.main().read(cx).under_page().unwrap();
        page.read(cx).coming().clone()
    });
    list.update(cx, |list, cx| list.set(read, cx));
    settle(&shell, cx);

    let row = |n: usize| all_id(&format!("w{n}"), "row");
    assert!(!present(cx, EMPTY) && present(cx, PLAN_BUTTON));
    assert!(present(cx, row(5)) && !present(cx, row(6)));
    assert_eq!(label(cx, ALL_DATES).as_deref(), Some("25 more dates"));
    click(&shell, cx, ALL_DATES);
    assert!(present(cx, row(30)) && !present(cx, ALL_DATES));
    // The name of a month is over its first day, and none over those of this one.
    let first = (1..=30)
        .map(|n| day(n * 3))
        .find(|at| at.month() != day(0).month())
        .unwrap();
    assert!(present(cx, all_id(&first.to_string(), "month")));

    let none = Coming::of(&json!({"late": [], "wakes": [], "routines": []}));
    list.update(cx, |list, cx| list.set(none, cx));
    settle(&shell, cx);
    assert!(present(cx, EMPTY) && !present(cx, row(1)));
}

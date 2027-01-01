//! The page of the settings (#2699, `docs/reference/gpui.md`, "A subject of the settings"): its
//! subjects in groups, the search that finds a setting and lights its line, one column in a narrow
//! page, and the way back. On GPUI's test platform in front of a real daemon in temporary folders, its providers the fake
//! ones. No window opens on a screen.

use crate::common::User;
use crate::remote::{Machine, pc_and_server_on};
use crate::window_any_machine::{self, click, present, runner, settle, step, until};

use std::sync::Arc;
use std::time::{Duration, Instant};

use flottille_window::Shell;
use flottille_window::settings::Reveal;
use flottille_window::settings::frame::{Frame, Framed, body};
use flottille_window::settings::subject::{LIT, Line, Subject, place};
use flottille_window::shell::Selection;
use gpui_design_system::Icon;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, Modifiers, MouseButton,
    NavigationDirection, ParentElement as _, Render, ScrollDelta, ScrollEvent, SharedString,
    Styled as _, TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_providers();
    user.provider_script(
        "claude",
        json!({"models": ["fake-small", "fake-large"], "efforts": ["low", "high"]}),
    );
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// A window of that size.
fn window<'a>(
    user: &User,
    (width, height): (f32, f32),
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| {
        flottille_window::init_with(env, cx);
    });
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(width), px(height)));
    until(&shell, cx, "the daemon is read", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).read())
    });
    (shell, cx)
}

const WIDE: (f32, f32) = (1440., 900.);

/// The settings opened from the top bar, once the providers are known.
fn open(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    click(shell, "settings", cx);
    until(shell, cx, "the providers are listed", |cx| {
        shell.read_with(cx, |s, cx| {
            let page = s.main().read(cx).settings_page();
            page.is_some_and(|page| page.read(cx).providers().known)
        })
    });
    settle(shell, cx);
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// Whether `id` is wholly inside what scrolls the subject.
fn in_sight(cx: &mut VisualTestContext, id: &str) -> bool {
    let id = id.to_owned();
    cx.update(|window, _| {
        let Some(found) = window.try_find(id) else {
            return false;
        };
        let (place, view) = (found.bounds(), window.find("settings-body").bounds());
        place.top() >= view.top() - px(1.) && place.bottom() <= view.bottom() + px(1.)
    })
}

fn subject(cx: &mut VisualTestContext) -> Option<String> {
    label(cx, "settings-subject-title")
}

fn press(direction: NavigationDirection, cx: &mut VisualTestContext) {
    let (at, button) = (point(px(700.), px(400.)), MouseButton::Navigate(direction));
    cx.simulate_mouse_down(at, button, Modifiers::default());
    cx.simulate_mouse_up(at, button, Modifiers::default());
}

fn selected(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Selection> {
    shell.read_with(cx, |s, _| s.selected().cloned())
}

#[gpui_kit::test]
fn a_link_to_a_setting_opens_its_line(cx: &mut TestAppContext) {
    let user = user();
    // Low enough for what the judge is told to be out of sight.
    let (shell, cx) = window(&user, (1440., 480.), cx);

    shell.update_in(cx, |s, window, cx| {
        s.open_settings_at(Reveal::Guidance, window, cx)
    });
    until(&shell, cx, "the line lights", |cx| {
        present(cx, "settings-place-judge-guidance-lit")
    });
    assert_eq!(subject(cx).as_deref(), Some("Approvals"));
    until(&shell, cx, "it is brought into sight", |cx| {
        cx.update(|window, _| {
            let place = window.find("settings-place-judge-guidance").bounds();
            let view = window.find("settings-body").bounds();
            place.top() >= view.top() - px(1.) && place.top() < view.center().y
        })
    });
    // It lights for a moment, and the setting beside it does not.
    assert!(!present(cx, "settings-place-judge-lit"));
    cx.executor().advance_clock(LIT);
    settle(&shell, cx);
    assert!(!present(cx, "settings-place-judge-guidance-lit"));

    // Another link, from the page itself.
    shell.update_in(cx, |s, window, cx| {
        s.open_settings_at(Reveal::Judge, window, cx)
    });
    settle(&shell, cx);
    assert!(present(cx, "settings-place-judge-lit"));
}

/// The user reads what is above the line a link leads to: the wheel moves the page, and nothing
/// takes it back.
#[gpui_kit::test]
fn the_wheel_ends_the_way_to_a_line(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, (1440., 480.), cx);
    shell.update_in(cx, |s, window, cx| {
        s.open_settings_at(Reveal::Guidance, window, cx)
    });
    let down = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let place = window.find("settings-place-judge-guidance").bounds();
            place.top() - window.find("settings-body").bounds().top()
        })
    };
    until(&shell, cx, "the line lights", |cx| {
        present(cx, "settings-place-judge-guidance-lit")
    });
    settle(&shell, cx);
    let there = down(cx);
    let over = cx.update(|window, _| window.find("settings-body").bounds().center());
    cx.simulate_event(ScrollEvent {
        position: over,
        delta: ScrollDelta::Pixels(point(px(0.), px(120.))),
        ..Default::default()
    });
    settle(&shell, cx);
    assert!(down(cx) > there + px(60.), "{there:?}, {:?}", down(cx));
}

/// A window started again by an update opens the page it was on, by its name.
#[gpui_kit::test]
fn a_window_started_again_opens_the_settings_where_they_were(cx: &mut TestAppContext) {
    let user = user();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let (shell, cx) = window(&user, WIDE, cx);
    let name = |cx: &mut VisualTestContext| shell.read_with(cx, |s, cx| s.page_name(cx));
    for (named, opens) in [
        ("settings:vault", "settings:vault"),
        ("project-settings:app/told", "project-settings:app/told"),
        // As a window of 0.7 named them: the tab by its place, the services a page of their own.
        ("settings:0", "settings:programs"),
        ("settings:7", "settings:usage"),
        ("settings:8", "settings:general"),
        ("project-settings:app", "project-settings:app/overview"),
        ("services", "settings:services"),
    ] {
        shell.update(cx, |shell, _| shell.reopen(named));
        until(&shell, cx, named, |cx| name(cx).as_deref() == Some(opens));
    }
}

#[gpui_kit::test]
fn back_by_mouse_and_by_keyboard_to_where_one_was(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, WIDE, cx);
    click(&shell, "services", cx);
    assert_eq!(selected(&shell, cx), Some(Selection::Settings));

    shell.update_in(cx, |s, window, cx| {
        s.open_settings_at(Reveal::Judge, window, cx)
    });
    settle(&shell, cx);
    click(&shell, "settings-subject-memory", cx);
    assert_eq!(subject(cx).as_deref(), Some("Memory"));

    // The mouse's button: the subject before, then the page the link was on.
    press(NavigationDirection::Back, cx);
    settle(&shell, cx);
    assert_eq!(subject(cx).as_deref(), Some("Approvals"));
    press(NavigationDirection::Back, cx);
    settle(&shell, cx);
    assert_eq!(selected(&shell, cx), Some(Selection::Settings));

    // The keys do the same, both ways.
    cx.simulate_keystrokes("alt-right alt-right");
    settle(&shell, cx);
    assert_eq!(subject(cx).as_deref(), Some("Memory"));
    cx.simulate_keystrokes("alt-left");
    settle(&shell, cx);
    assert_eq!(subject(cx).as_deref(), Some("Approvals"));
    cx.simulate_keystrokes("alt-left");
    settle(&shell, cx);
    assert_eq!(selected(&shell, cx), Some(Selection::Settings));
}

#[gpui_kit::test]
fn a_setting_found_lights_its_line(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, WIDE, cx);
    open(&shell, cx);
    let first = subject(cx);

    click(&shell, "settings-search", cx);
    cx.simulate_input("given");
    settle(&shell, cx);
    // What it found takes the place of the subjects, each with where it is.
    let hit = "settings-hit-memory-Given to a session at its start";
    assert_eq!(
        label(cx, hit).as_deref(),
        Some("Given to a session at its start")
    );
    assert_eq!(label(cx, &format!("{hit}-line")).as_deref(), Some("Memory"));
    assert!(!present(cx, "settings-subject-memory"));

    cx.simulate_keystrokes("enter");
    settle(&shell, cx);
    assert_eq!(subject(cx).as_deref(), Some("Memory"));
    assert!(present(cx, "settings-place-memory-given-lit"));
    assert!(in_sight(cx, "settings-place-memory-given"));
    // The subjects are back, the field is empty, and the keys still answer.
    assert!(present(cx, "settings-subject-memory"));
    cx.simulate_keystrokes("alt-left");
    settle(&shell, cx);
    assert_eq!(subject(cx), first);
}

#[gpui_kit::test]
fn a_setting_found_by_ctrl_k_opens_the_page_and_lights_its_line(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, WIDE, cx);
    cx.simulate_keystrokes("ctrl-k");
    settle(&shell, cx);
    cx.simulate_input("given");
    settle(&shell, cx);
    cx.simulate_keystrokes("enter");
    settle(&shell, cx);
    assert_eq!(selected(&shell, cx), Some(Selection::Settings));
    assert_eq!(subject(cx).as_deref(), Some("Memory"));
    assert!(present(cx, "settings-place-memory-given-lit"));
    assert!(in_sight(cx, "settings-place-memory-given"));

    // A subject alone lights nothing.
    cx.simulate_keystrokes("ctrl-k");
    settle(&shell, cx);
    cx.simulate_input("approvals");
    settle(&shell, cx);
    cx.simulate_keystrokes("enter");
    settle(&shell, cx);
    assert_eq!(subject(cx).as_deref(), Some("Approvals"));
    assert!(!present(cx, "settings-place-judge-lit"));
}

#[gpui_kit::test]
fn the_arrows_go_through_what_the_search_found_and_through_the_subjects(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, WIDE, cx);
    open(&shell, cx);

    click(&shell, "settings-search", cx);
    cx.simulate_input("memory");
    settle(&shell, cx);
    let marked = |cx: &mut VisualTestContext, id: &str| {
        let id = id.to_owned();
        cx.update(|window, _| window.find(id).selected())
    };
    let first = "settings-hit-memory-Keep what was learned";
    assert_eq!(marked(cx, first), Some(true));
    cx.simulate_keystrokes("down");
    settle(&shell, cx);
    assert_eq!(marked(cx, first), Some(false));

    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Settings),
        "Escape only cleared the field"
    );
    assert!(present(cx, "settings-subject-approvals"));
}

#[gpui_kit::test]
fn a_search_that_finds_nothing_says_so(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, WIDE, cx);
    open(&shell, cx);
    click(&shell, "settings-search", cx);
    cx.simulate_input("zzzz");
    settle(&shell, cx);
    assert_eq!(
        label(cx, "settings-none").as_deref(),
        Some("No setting by that name.")
    );
}

#[gpui_kit::test]
fn a_subject_turned_off_says_it_at_its_right(cx: &mut TestAppContext) {
    let user = user();
    user.call("memory.set", json!({"on": false})).unwrap();
    let (shell, cx) = window(&user, WIDE, cx);
    open(&shell, cx);

    // Said in the list, before the subject is opened.
    assert_ne!(subject(cx).as_deref(), Some("Memory"));
    until(&shell, cx, "the memory says it is off", |cx| {
        label(cx, "settings-subject-memory-off").as_deref() == Some("Off")
    });
    let (off, row) = cx.update(|window, _| {
        (
            window.find("settings-subject-memory-off").bounds(),
            window.find("settings-subject-memory").bounds(),
        )
    });
    assert!(off.left() > row.center().x && off.right() <= row.right());
    assert!(!present(cx, "settings-subject-approvals-off"));

    click(&shell, "settings-subject-memory", cx);
    click(&shell, "memory-on", cx);
    until(&shell, cx, "it is on again", |cx| {
        !present(cx, "settings-subject-memory-off")
    });
}

#[gpui_kit::test]
fn a_narrow_page_has_one_column(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, (1000., 800.), cx);
    open(&shell, cx);

    // The list alone, then the subject alone, under its own name.
    assert!(present(cx, "settings-subject-memory"));
    assert!(!present(cx, "settings-body"));
    click(&shell, "settings-subject-memory", cx);
    assert!(!present(cx, "settings-subject-memory"));
    assert!(present(cx, "settings-body"));
    assert_eq!(label(cx, "settings-title").as_deref(), Some("Memory"));

    // Its button leads back to the list, and so does the way back.
    click(&shell, "settings-back", cx);
    assert!(present(cx, "settings-subject-memory"));
    assert_eq!(label(cx, "settings-title").as_deref(), Some("Settings"));
    click(&shell, "settings-subject-approvals", cx);
    cx.simulate_keystrokes("alt-left alt-left");
    settle(&shell, cx);
    assert!(present(cx, "settings-subject-memory"));

    // Wide enough, both are there.
    cx.simulate_resize(size(px(1440.), px(800.)));
    settle(&shell, cx);
    assert!(present(cx, "settings-subject-memory") && present(cx, "settings-body"));
}

#[gpui_kit::test]
fn another_machine_s_settings_are_the_same_page(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(runner()), runner());
    server
        .user
        .call("memory.set", json!({"on": false}))
        .unwrap();
    let (shell, cx) = window_any_machine::window(&pc, cx);
    click(&shell, "settings", cx);
    click(&shell, "settings-subject-memory", cx);
    assert!(!present(cx, "settings-subject-memory-off"));

    click(&shell, "settings-machine", cx);
    click(&shell, "settings-machine-server", cx);
    // The subject stays, and what it says is that machine's.
    until(&shell, cx, "the server's memory is off", |cx| {
        present(cx, "settings-subject-memory-off")
    });
    assert_eq!(subject(cx).as_deref(), Some("Memory"));
    click(&shell, "memory-on", cx);
    until(&shell, cx, "it is turned on there", |_| {
        server.user.call("memory.settings", json!({})).unwrap()["on"] == true
    });

    // Back to this machine, then what every machine shares.
    cx.simulate_keystrokes("alt-left");
    settle(&shell, cx);
    assert_eq!(shell.read_with(cx, |s, _| s.machine_shown()), None);
    assert_eq!(subject(cx).as_deref(), Some("Memory"));
    click(&shell, "settings-machine", cx);
    click(&shell, "settings-machine-all", cx);
    until(&shell, cx, "All machines is shown", |cx| {
        present(cx, "all-sessions-title")
    });
    assert_eq!(subject(cx).as_deref(), Some("All machines"));
    assert!(!present(cx, "settings-subject-memory"));
}

#[gpui_kit::test]
fn the_usage_is_the_chosen_machine_s(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(runner()), runner());
    for (user, input) in [(&pc.user, 1_000), (&server.user, 7_000)] {
        user.call("daemon.status", json!({})).unwrap();
        let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
        store.busy_timeout(Duration::from_secs(10)).unwrap();
        let at = jiff::Timestamp::now().as_millisecond();
        store
            .execute(
                "INSERT INTO turn_usage (agent, session, project, provider, role, started_at, \
                 ended_at, stop_reason, input) \
                 VALUES ('s1', 's1', 'app', 'claude', 'lead', ?1, ?1, 'end_turn', ?2)",
                rusqlite::params![at, input],
            )
            .unwrap();
    }
    let (shell, cx) = window_any_machine::window(&pc, cx);
    click(&shell, "settings", cx);
    click(&shell, "settings-subject-usage", cx);
    until(&shell, cx, "this machine's usage", |cx| {
        label(cx, "used-total").as_deref() == Some("1k")
    });

    click(&shell, "settings-machine", cx);
    click(&shell, "settings-machine-server", cx);
    until(&shell, cx, "the server's usage", |cx| {
        label(cx, "used-total").as_deref() == Some("7k")
    });
}

/// Settings that are no machine's, as a project's will be: a setting under a fold, in a subject
/// inside another.
struct Kitchen {
    subject: &'static str,
    unfolded: bool,
}

static KITCHEN: [&Subject<Kitchen>; 3] = [&FOOD, &OVEN, &LATER];

static FOOD: Subject<Kitchen> = Subject::new("food", || "", Icon::Folder, || "Food", &[])
    .draw(|_, _, _| vec![div().child("bread").into_any_element()]);

static OVEN: Subject<Kitchen> =
    Subject::new("oven", || "Rooms", Icon::Clock, || "Oven", OVEN_LINES)
        .within("food")
        .waits(|page, _| page.unfolded.then(|| "1 to look at".into()))
        .draw(|page, _, _| {
            vec![
                place("heat", div().h(px(1200.))).into_any_element(),
                match page.unfolded {
                    true => place("timer", div().h(px(40.))).into_any_element(),
                    false => div().into_any_element(),
                },
            ]
        });

/// One that has nothing yet.
static LATER: Subject<Kitchen> =
    Subject::new("later", || "Rooms", Icon::Clock, || "Later", LATER_LINES);

const OVEN_LINES: &[Line<Kitchen>] = &[
    Line::new("heat", || "Heat"),
    Line::new("timer", || "Timer")
        .also(|| "alarm")
        .unfold(|page, cx| {
            page.unfolded = true;
            cx.notify();
        }),
];

const LATER_LINES: &[Line<Kitchen>] = &[Line::new("alarm", || "Smoke alarm")];

impl Render for Kitchen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        body(self, self.subject, window, cx)
    }
}

impl Framed for Kitchen {
    const KEY: &'static str = "kitchen";

    fn subjects() -> &'static [&'static Subject<Self>] {
        &KITCHEN
    }

    fn whose(&self) -> SharedString {
        "home".into()
    }

    fn show(&mut self, subject: &'static str, cx: &mut Context<Self>) {
        self.subject = subject;
        cx.notify();
    }

    fn first(&self, _: &mut Context<Self>) -> AnyElement {
        div().into_any_element()
    }

    fn trailing(_: &Entity<Self>, _: &mut Window, _: &mut App) -> Option<AnyElement> {
        None
    }
}

/// The page in the height of its window.
struct Around(Entity<Frame<Kitchen>>);

impl Render for Around {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

#[gpui_kit::test]
fn the_same_page_holds_settings_that_are_no_machine_s(cx: &mut TestAppContext) {
    let user = user();
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let (around, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|_| Kitchen {
            subject: "",
            unfolded: false,
        });
        Around(cx.new(|cx| Frame::new(page, window, cx)))
    });
    cx.simulate_resize(size(px(1200.), px(600.)));
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..60 {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.run_until_parked();
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
    };
    frames(cx);
    assert_eq!(label(cx, "kitchen-subject-title").as_deref(), Some("Food"));
    assert_eq!(label(cx, "kitchen-heading-1").as_deref(), Some("Rooms"));
    assert!(
        !present(cx, "kitchen-subject-later"),
        "it holds nothing yet"
    );

    // A link opens what folds its line, and brings it into sight.
    let page = around.read_with(cx, |around, _| around.0.clone());
    page.update_in(cx, |page, window, cx| {
        page.lead_to("oven", "timer", window, cx)
    });
    frames(cx);
    assert!(present(cx, "settings-place-timer-lit"));
    // What waits in a subject is on its row.
    assert_eq!(
        label(cx, "kitchen-subject-oven-waits").as_deref(),
        Some("1 to look at")
    );
    let (timer, view) = cx.update(|window, _| {
        (
            window.find("settings-place-timer").bounds(),
            window.find("kitchen-body").bounds(),
        )
    });
    assert!(timer.top() >= view.top() && timer.bottom() <= view.bottom());

    // The subject it is a part of is on its title, and leads there.
    page.update_in(cx, |page, window, cx| {
        page.go("food", window, cx);
        page.go("oven", window, cx);
    });
    frames(cx);
    cx.update(|window, cx| window.click("kitchen-outer", cx));
    frames(cx);
    assert_eq!(label(cx, "kitchen-subject-title").as_deref(), Some("Food"));
}

#[gpui_kit::test]
fn the_page_draws_no_frame_at_rest(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, WIDE, cx);
    shell.update_in(cx, |s, window, cx| {
        s.open_settings_at(Reveal::Guidance, window, cx)
    });
    until(&shell, cx, "the line lights", |cx| {
        present(cx, "settings-place-judge-guidance-lit")
    });
    // Until nothing is asked any more: what the daemon answers late has come.
    let (mut quiet, began) = (0, Instant::now());
    while quiet < 80 {
        assert!(
            began.elapsed() < Duration::from_secs(60),
            "the page never stopped asking for frames"
        );
        step(&shell, cx);
        let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        quiet = if asked == 0 { quiet + 1 } else { 0 };
        std::thread::sleep(Duration::from_millis(20));
    }
    cx.update(|window, _| window.reset_layout_stats());
    let mut asked = 0;
    for _ in 0..600 {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        asked += cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    let drawn = cx.update(|window, _| window.layout_stats().frames);
    assert_eq!((drawn, asked), (0, 0), "(frames drawn, frames asked)");
}

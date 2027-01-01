//! A bot's page (#2681): its header (its name, where it works, its "⋯"), its talk in a column of
//! 720 px with its living face beside the field, and its work at the right, over the talk or in a
//! bubble, by the size of the sheet itself. On GPUI's test platform in front of real daemons whose
//! agents are the fake ACP agent, with throwaway users. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_protocol::Event;
use flottille_window::Shell;
use flottille_window::face::seen::seen;
use flottille_window::session::SessionPage;
use flottille_window::session_link::SessionUpdate;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{Bounds, ElementId, Entity, Pixels, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// The header's button of its work, and the panel of its bubble.
const WORK: &str = "bot-rail-toggle";
const BUBBLE: &str = "bot-work-menu";
/// The headings of the work, wherever it stands.
const TASKS: &str = "rail-tasks-heading";
const COMING: &str = "rail-coming-heading";

fn add_project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "text\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Reading."}, {"hold": "release"}, {"say": "Done."}]},
        {"when": "ship it", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Merge the export now?"}}},
            {"say": "Asked."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    add_project(&user, "atlas");
    user
}

/// The bot `name`, whose look is a face, with `more` of `bot.create`: its id.
fn made(user: &User, name: &str, more: Value) -> String {
    let mut asked = json!({"name": name, "look": {"face": {"head": "dome", "colour": "teal"}}});
    for (key, value) in more.as_object().unwrap() {
        asked[key] = value.clone();
    }
    user.call("bot.create", asked).unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn ada(user: &User) -> String {
    made(user, "Ada", json!({"default": true}))
}

/// Ada, who has something to do: a date.
fn ada_with_a_date(user: &User) {
    let id = ada(user);
    user.call(
        "wake.add",
        json!({"agent": id, "minutes": 2880, "why": "Call Maya"}),
    )
    .unwrap();
}

fn window<'a>(
    user: &User,
    (width, height): (f32, f32),
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(width), px(height)));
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

/// Gives the page, what the list at the left leaves of the window, `wide` by `high`.
fn sheet(shell: &Entity<Shell>, cx: &mut VisualTestContext, wide: f32, high: f32) {
    cx.simulate_resize(size(px(wide), px(high)));
    // The list may open or close with the window: until its page has the size asked.
    let (mut width, mut height) = (wide, high);
    for _ in 0..4 {
        settle(shell, cx);
        let page = bounds(cx, "session-page").size;
        let lacks = (wide - f32::from(page.width), high - f32::from(page.height));
        if lacks == (0., 0.) {
            return;
        }
        (width, height) = (width + lacks.0, height + lacks.1);
        cx.simulate_resize(size(px(width), px(height)));
    }
    panic!("the page never was {wide} by {high}");
}

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn bounds(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Bounds<Pixels> {
    let id = id.into();
    cx.update(|window, _| window.find(id).bounds())
}

fn label(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// How many elements of the window say `words`, in either case.
fn said(cx: &mut VisualTestContext, words: &str) -> usize {
    let mut first = words.chars();
    let upper = first
        .next()
        .map(|c| c.to_uppercase().collect::<String>() + first.as_str())
        .unwrap_or_default();
    let lower = words.to_lowercase();
    cx.update(|window, _| {
        window.find_all_by_label(&lower).len() + window.find_all_by_label(&upper).len()
    })
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

fn face(id: &str) -> String {
    format!("bot-page-face-{id}")
}

/// Its page once its conversation is read, with nothing said yet.
fn its_empty_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    let page = its_page(shell, cx);
    until(shell, cx, "its conversation read", |cx| {
        present(cx, "bot-empty")
    });
    settle(shell, cx);
    page
}

/// The page of the bot, open at start as the default one.
fn its_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    until(shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(shell, cx);
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap()
}

/// What the bot has to do is read, its date among it. The page's own link reads it after its
/// conversation: until then the page stands as that of a bot with nothing, its work closed.
fn its_work_read(shell: &Entity<Shell>, page: &Entity<SessionPage>, cx: &mut VisualTestContext) {
    until(shell, cx, "its work read", |cx| {
        page.read_with(cx, |page, cx| {
            page.bot_task_list().read(cx).is_read() && !page.coming().read(cx).rows().is_empty()
        })
    });
    settle(shell, cx);
}

// ── The header ────────────────────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn the_header_says_its_name_where_it_works_and_its_menu(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", json!({"default": true, "scope": ["atlas"]}));
    let (shell, cx) = window(&user, (1440., 900.), cx);
    its_page(&shell, cx);

    let header = bounds(cx, "session-header");
    assert_eq!(header.size.height, px(64.));
    assert_eq!(label(cx, "bot-title").as_deref(), Some("Ada"));
    assert_eq!(label(cx, "bot-where").as_deref(), Some("atlas"));
    // Its name, then where it works, then its work and its "⋯" at the right.
    let at = ["bot-title", "bot-where", WORK, "bot-menu"].map(|id| bounds(cx, id).origin.x);
    assert!(at.windows(2).all(|pair| pair[0] < pair[1]), "{at:?}");
    // Its face is no longer there.
    assert!(bounds(cx, face(&id)).top() > header.bottom());
}

#[gpui_kit::test]
fn where_it_works_leads_to_its_projects_and_to_its_settings(cx: &mut TestAppContext) {
    let user = user();
    add_project(&user, "garden");
    made(
        &user,
        "Ada",
        json!({"default": true, "scope": ["atlas", "garden"]}),
    );
    let (shell, cx) = window(&user, (1440., 900.), cx);
    its_page(&shell, cx);
    assert_eq!(label(cx, "bot-where").as_deref(), Some("atlas, garden"));

    click(&shell, cx, "bot-where");
    assert!(present(cx, "bot-where-menu"));
    assert_eq!(
        label(cx, "bot-where-title").as_deref(),
        Some("Where Ada works")
    );
    assert!(present(cx, "bot-where-project-atlas"));
    // What changes it: its settings.
    click(&shell, cx, "bot-where-change");
    until(&shell, cx, "its settings", |cx| {
        shell.read_with(cx, |shell, cx| {
            shell.bot_settings_dialog().read(cx).is_open()
        })
    });
    assert!(!present(cx, "bot-where-menu"), "the bubble left");
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);

    // A project of it: its page.
    click(&shell, cx, "bot-where");
    click(&shell, cx, "bot-where-project-garden");
    until(&shell, cx, "the project's page", |cx| {
        shell.read_with(cx, |shell, cx| {
            let page = shell.main().read(cx).project_page().cloned();
            page.is_some_and(|page| page.read(cx).name() == "garden")
        })
    });
}

#[gpui_kit::test]
fn a_bot_of_every_project_says_so(cx: &mut TestAppContext) {
    let user = user();
    ada(&user);
    let (shell, cx) = window(&user, (1440., 900.), cx);
    its_page(&shell, cx);
    assert_eq!(label(cx, "bot-where").as_deref(), Some("All projects"));
}

// ── The talk and the face ─────────────────────────────────────────────────────────────────────

/// The field, the talk and the face as the drawing has them in a talk `(left, width)` wide.
fn drawn_as(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, left: f32, wide: f32) {
    settle(shell, cx);
    let page = bounds(cx, "session-page").left();
    let field = bounds(cx, "reply");
    assert!(
        (f32::from(field.left() - page) - left).abs() <= 1.,
        "the field is at {left}: {field:?} in a page at {page:?}"
    );
    assert!(
        (f32::from(field.size.width) - wide).abs() <= 1.,
        "the field is {wide} px wide: {field:?}"
    );
    // The talk is in the same column.
    let talk = bounds(cx, "bot-empty");
    assert!((talk.left() - field.left()).abs() <= px(1.), "{talk:?}");
    assert!(talk.right() <= field.right() + px(1.), "{talk:?}");
    // The face, at its left, its foot by the field's.
    let face = bounds(cx, face(id));
    let (side, away) = if wide > 260. { (84., 98.) } else { (68., 78.) };
    assert_eq!(face.size, size(px(side), px(side)));
    assert!((face.left() - (field.left() - px(away))).abs() <= px(1.));
    assert!(face.right() < field.left(), "{face:?} beside {field:?}");
    assert!((face.bottom() - (field.bottom() - px(2.))).abs() <= px(1.));
    assert!(face.left() >= page, "in the page: {face:?}");
}

#[gpui_kit::test]
fn the_talk_is_720_wide_with_its_face_beside_the_field(cx: &mut TestAppContext) {
    let user = user();
    let id = ada(&user);
    let (shell, cx) = window(&user, (1240., 900.), cx);
    its_empty_page(&shell, cx);
    // The column in its middle.
    sheet(&shell, cx, 968., 900.);
    drawn_as(&shell, cx, &id, 124., 720.);
    // The face keeps its room, the column gives.
    sheet(&shell, cx, 700., 900.);
    drawn_as(&shell, cx, &id, 112., 564.);
    // A smaller face, closer.
    sheet(&shell, cx, 360., 900.);
    drawn_as(&shell, cx, &id, 88., 260.);
}

#[gpui_kit::test]
fn only_the_open_bot_s_face_moves(cx: &mut TestAppContext) {
    let user = user();
    let open = ada(&user);
    let other = made(&user, "Bo", json!({}));
    let (shell, cx) = window(&user, (1440., 900.), cx);
    its_page(&shell, cx);
    cx.update(|window, _| window.activate_window());
    settle(&shell, cx);
    // Every drawing a face builds is a pose of its own.
    let built = |id: String| seen(format!("{id}-builds")).expect("the face was drawn");
    let row = |id: &str| format!("bot-row-face-{id}");
    let before = [face(&open), row(&open), row(&other)].map(built);
    // Fifteen seconds: a face awake blinks and acts several times.
    for _ in 0..950 {
        step(&shell, cx);
    }
    let after = [face(&open), row(&open), row(&other)].map(built);
    assert!(after[0] > before[0] + 5., "it lives: {before:?} {after:?}");
    assert_eq!(after[1..], before[1..], "the others are pictures");

    // They change with its state all the same.
    assert_eq!(label(cx, row(&other)).as_deref(), Some("Awake"));
    user.call("bot.send", json!({"bot": other, "message": "hello"}))
        .unwrap();
    until(&shell, cx, "the picture of a bot at work", |cx| {
        label(cx, row(&other)).as_deref() == Some("Busy")
    });
    settle(&shell, cx);
    settle(&shell, cx);
    let changed = built(row(&other));
    assert!(changed > after[2], "it changed");
    for _ in 0..300 {
        step(&shell, cx);
    }
    assert_eq!(built(row(&other)), changed, "then it is a picture again");
    std::fs::write(user.path("fake").join("release"), "").unwrap();
}

// ── Its state, said once ──────────────────────────────────────────────────────────────────────

/// The words of a state no page of a bot writes: its face says it.
fn no_word_of_a_state(cx: &mut VisualTestContext) {
    for word in ["idle", "at rest", "working", "running", "waiting"] {
        assert_eq!(said(cx, word), 0, "{word}");
    }
}

#[gpui_kit::test]
fn at_rest_its_state_is_said_once(cx: &mut TestAppContext) {
    let user = user();
    let id = ada(&user);
    let (shell, cx) = window(&user, (1440., 900.), cx);
    its_page(&shell, cx);
    assert_eq!(label(cx, face(&id)).as_deref(), Some("Awake"));
    no_word_of_a_state(cx);
    assert!(!present(cx, "reply-stop") && !present(cx, "bot-off"));
}

#[gpui_kit::test]
fn working_its_state_is_said_once_and_stop_takes_the_place_of_send(cx: &mut TestAppContext) {
    let user = user();
    let id = ada(&user);
    let (shell, cx) = window(&user, (1440., 900.), cx);
    its_page(&shell, cx);
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    until(&shell, cx, "its face busy", |cx| {
        label(cx, face(&id)).as_deref() == Some("Busy") && present(cx, "reply-stop")
    });
    settle(&shell, cx);
    no_word_of_a_state(cx);
    assert!(!present(cx, "reply-send"), "Stop took its place");
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    until(&shell, cx, "Send again", |cx| {
        present(cx, "reply-send") && !present(cx, "reply-stop")
    });
}

#[gpui_kit::test]
fn asking_its_state_is_said_once(cx: &mut TestAppContext) {
    let user = user();
    let id = ada(&user);
    let (shell, cx) = window(&user, (1440., 900.), cx);
    its_page(&shell, cx);
    user.call("bot.send", json!({"bot": id, "message": "ship it"}))
        .unwrap();
    until(&shell, cx, "its face asking, its card there", |cx| {
        label(cx, face(&id)).as_deref() == Some("Asking a question") && present(cx, "ask-dock")
    });
    settle(&shell, cx);
    no_word_of_a_state(cx);
    // On its page its face and its card, on its row the dot, and nothing more.
    assert_eq!(said(cx, "needs you"), 1, "by its row's dot");
    assert_eq!(said(cx, "waiting for you"), 0);
    // Its card is over the field, the face where it was.
    let (card, field) = (bounds(cx, "ask-dock"), bounds(cx, "reply"));
    assert!(card.bottom() <= field.top());
    assert!(card.left() >= field.left() && card.right() <= field.right());
    assert!((bounds(cx, face(&id)).bottom() - (field.bottom() - px(2.))).abs() <= px(1.));
}

#[gpui_kit::test]
fn offline_its_state_is_said_once_over_the_field(cx: &mut TestAppContext) {
    use crate::remote::{Machine, pc_and_server_on};
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    add_project(&pc.user, "atlas");
    add_project(&server.user, "atlas");
    let id = made(
        &server.user,
        "Ada",
        json!({"default": true, "scope": ["atlas"]}),
    );
    let (shell, cx) = crate::window_bot_conversation::window_signing(&pc, cx);
    cx.simulate_resize(size(px(1440.), px(900.)));
    until(&shell, cx, "the server's bot", |cx| {
        shell.read_with(cx, |shell, _| {
            shell.snapshot().bots.iter().any(|bot| bot.id == id)
        })
    });
    shell.update_in(cx, |shell, window, cx| shell.open_bot(&id, window, cx));
    its_page(&shell, cx);
    // Machines are one: where it works is read on its machine.
    until(&shell, cx, "where it works", |cx| {
        label(cx, "bot-where").as_deref() == Some("atlas")
    });
    let mark = flottille_window::bots::bot_page_machine_id(&id);
    assert_eq!(label(cx, mark.clone()).as_deref(), Some("server"));

    assert!(server.user.run(&["daemon", "stop"]).status.success());
    pc.wait_for("server", "offline");
    until(&shell, cx, "the card over the field", |cx| {
        present(cx, "bot-off")
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, "bot-off").as_deref(),
        Some("server is off, and Ada lives there")
    );
    let (card, field) = (bounds(cx, "bot-off"), bounds(cx, "reply"));
    assert!(card.bottom() <= field.top() && card.left() == field.left());
    // The header names the machine, and leaves its state to the card.
    assert_eq!(label(cx, mark).as_deref(), Some("server"));
    assert_eq!(label(cx, face(&id)).as_deref(), Some("Offline"));
    // Its way to the machines.
    click(&shell, cx, "bot-off-machines");
    until(&shell, cx, "the settings", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
}

// ── Its work, by the size of the sheet ────────────────────────────────────────────────────────

#[gpui_kit::test]
fn a_wide_sheet_has_its_work_at_the_right(cx: &mut TestAppContext) {
    let user = user();
    ada_with_a_date(&user);
    let (shell, cx) = window(&user, (1440., 900.), cx);
    let page = its_page(&shell, cx);
    its_work_read(&shell, &page, cx);
    // The least that has it there.
    sheet(&shell, cx, 1080., 900.);
    let (page, work, field) = (
        bounds(cx, "session-page"),
        bounds(cx, "session-rail"),
        bounds(cx, "reply"),
    );
    assert_eq!(page.size.width, px(1080.));
    assert!((work.right() - page.right()).abs() <= px(1.), "{work:?}");
    assert!(work.left() >= field.right(), "{work:?} after {field:?}");
    // Under the header, which goes over the whole page.
    assert!(work.top() >= bounds(cx, "session-header").bottom());
    assert_eq!(bounds(cx, "session-header").size.width, page.size.width);
    assert!(present(cx, TASKS) && present(cx, COMING));
}

#[gpui_kit::test]
fn a_tall_sheet_has_it_over_the_talk(cx: &mut TestAppContext) {
    let user = user();
    ada_with_a_date(&user);
    let (shell, cx) = window(&user, (1240., 1300.), cx);
    let page = its_empty_page(&shell, cx);
    its_work_read(&shell, &page, cx);
    sheet(&shell, cx, 968., 1300.);
    let (work, field) = (bounds(cx, "session-rail"), bounds(cx, "reply"));
    assert!(work.top() >= bounds(cx, "session-header").bottom());
    assert!(
        work.bottom() < bounds(cx, "bot-empty").top(),
        "over the talk"
    );
    assert!(work.size.width > field.size.width, "as wide as the page");
    assert!(
        work.size.height < px(300.),
        "as tall as what it holds: {work:?}"
    );
    // Its parts are beside each other.
    let (tasks, coming) = (bounds(cx, TASKS), bounds(cx, COMING));
    assert_eq!(tasks.top(), coming.top());
    assert!(tasks.right() <= coming.left());

    // Its button folds it away over frames, and gives it back.
    let full = work.size.height;
    cx.update(|window, cx| window.click(WORK, cx));
    let mut heights = Vec::new();
    for _ in 0..40 {
        step(&shell, cx);
        let shown = present(cx, "session-rail");
        heights.push(if shown {
            bounds(cx, "bot-work-over").size.height
        } else {
            px(0.)
        });
    }
    assert!(
        heights.iter().any(|h| *h > px(0.) && *h < full),
        "{heights:?}"
    );
    assert_eq!(heights.last(), Some(&px(0.)));
    click(&shell, cx, WORK);
    assert_eq!(bounds(cx, "session-rail").size.height, full);
}

#[gpui_kit::test]
fn any_other_sheet_has_it_in_a_bubble(cx: &mut TestAppContext) {
    let user = user();
    ada_with_a_date(&user);
    let (shell, cx) = window(&user, (1240., 900.), cx);
    let page = its_page(&shell, cx);
    its_work_read(&shell, &page, cx);
    sheet(&shell, cx, 968., 900.);
    assert!(!present(cx, "session-rail") && !present(cx, TASKS));
    let field = bounds(cx, "reply");

    click(&shell, cx, WORK);
    assert!(present(cx, TASKS) && present(cx, COMING));
    let (bubble, button) = (bounds(cx, BUBBLE), bounds(cx, WORK));
    assert!(bubble.top() >= button.bottom(), "under its button");
    assert!(
        (bubble.right() - button.right()).abs() <= px(8.),
        "{bubble:?}"
    );
    assert!(bubble.size.width > px(330.) && bubble.size.width < px(360.));
    assert!(bubble.bottom() < px(900.));
    assert_eq!(bounds(cx, "reply"), field, "nothing of the page moved");
    // The session's drawer is no part of a bot's page.
    assert!(!page.read_with(cx, |page, cx| page.drawer().read(cx).is_open()));
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert!(!present(cx, TASKS), "Escape closes it");
}

#[gpui_kit::test]
fn the_sheet_s_own_size_chooses_the_place_of_its_work(cx: &mut TestAppContext) {
    let user = user();
    ada_with_a_date(&user);
    let (shell, cx) = window(&user, (1440., 900.), cx);
    let page = its_page(&shell, cx);
    its_work_read(&shell, &page, cx);
    let mut place = |wide: f32, high: f32| {
        sheet(&shell, cx, wide, high);
        // In a bubble, it is not there until it is asked.
        present(cx, "session-rail").then(|| {
            let (work, field) = (bounds(cx, "session-rail"), bounds(cx, "reply"));
            work.left() >= field.right()
        })
    };
    assert_eq!(place(1079., 900.), None);
    assert_eq!(place(1080., 900.), Some(true));
    assert_eq!(place(1079., 1179.), None);
    assert_eq!(place(1079., 1180.), Some(false));
    assert_eq!(place(1080., 1180.), Some(true));
    // Too narrow for three parts beside each other.
    assert_eq!(place(560., 1180.), None);
}

/// What the window leaves the sheet, its gap with the edges left out, is what its work goes by.
#[gpui_kit::test]
fn the_gap_round_the_sheet_is_no_room_of_its_work(cx: &mut TestAppContext) {
    let user = user();
    ada_with_a_date(&user);
    let (shell, cx) = window(&user, (1440., 900.), cx);
    let page = its_page(&shell, cx);
    its_work_read(&shell, &page, cx);
    let mut place = |wide: f32, high: f32| {
        cx.simulate_resize(size(px(wide), px(high)));
        settle(&shell, cx);
        let sheet = bounds(cx, "session-page").size;
        assert_eq!(sheet, size(px(wide - 272. - 8.), px(high - 16.)));
        present(cx, "session-rail").then(|| {
            let (work, field) = (bounds(cx, "session-rail"), bounds(cx, "reply"));
            work.left() >= field.right()
        })
    };
    assert_eq!(place(1360., 900.), Some(true));
    assert_eq!(place(1359., 900.), None);
    assert_eq!(place(1359., 1196.), Some(false));
    assert_eq!(place(1359., 1195.), None);
}

// ── A long talk ───────────────────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn a_long_talk_keeps_its_budget_when_scrolled(cx: &mut TestAppContext) {
    const MESSAGES: u64 = 600;
    let user = user();
    ada(&user);
    let (shell, cx) = window(&user, (1440., 900.), cx);
    let page = its_empty_page(&shell, cx);
    page.update(cx, |page, cx| {
        let token = page.token().unwrap();
        for n in 0..MESSAGES {
            let text = format!("Message {n}. {}", "What it did, in a few words. ".repeat(6));
            let event = Event {
                seq: 1_000 + n,
                at: 1_790_000_000_000 + n * 1_000,
                name: "agent.told".into(),
                data: json!({"text": text}),
            };
            page.apply(token, SessionUpdate::Live(event), cx);
        }
    });
    settle(&shell, cx);
    settle(&shell, cx);
    let counts = |cx: &mut VisualTestContext| {
        let reads = shell.read_with(cx, |shell, _| {
            let snapshots = &shell.seen().snapshots;
            snapshots.load(std::sync::atomic::Ordering::SeqCst)
        });
        page.read_with(cx, |page, cx| {
            let talk = page.conversation().read(cx);
            (reads, page.histories(), talk.walked())
        })
    };
    let rows = page.read_with(cx, |page, cx| page.conversation().read(cx).rows().len());
    assert!(rows as u64 >= MESSAGES, "{rows}");
    // The first message in sight.
    let first = |cx: &mut VisualTestContext| {
        (0..rows)
            .find(|at| present(cx, format!("row-{at}-said")))
            .unwrap()
    };
    let bottom = first(cx);
    let renders = |cx: &mut VisualTestContext| {
        page.read_with(cx, |page, cx| {
            (page.renders(), page.conversation().read(cx).renders())
        })
    };
    let (before, built) = (counts(cx), renders(cx));

    let at = bounds(cx, "session-column").center();
    let (mut spent, mut slowest, wheels) = (Duration::ZERO, Duration::ZERO, 150);
    for _ in 0..wheels {
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: at,
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(240.))),
            ..Default::default()
        });
        let began = Instant::now();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        let took = began.elapsed();
        spent += took;
        slowest = slowest.max(took);
    }
    println!(
        "{rows} messages, {wheels} wheels: {:?} a frame, the slowest {slowest:?}",
        spent / wheels
    );
    // A wheel builds the page once and its talk twice at most, as before #2681.
    let after = renders(cx);
    let wheels = wheels as usize;
    assert!(
        after.0 - built.0 <= wheels && after.1 - built.1 <= 2 * wheels,
        "page and talk built {built:?}, then {after:?}"
    );
    let top = first(cx);
    assert!(top + 200 < bottom, "it scrolled: from {bottom} to {top}");
    // Nothing is read and no row is gone over.
    assert_eq!(counts(cx), before);
}

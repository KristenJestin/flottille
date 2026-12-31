//! The list at the left closed to its faces (#2680): by its edge, by Ctrl B or in a narrow window,
//! kept over a restart; what each of its lines still says; and what opens beside its buttons. On
//! GPUI's test platform in front of a real daemon with its own temporary HOME and XDG folders, the
//! fake agent and throwaway repositories. No window opens on a screen.

use std::time::{Duration, Instant};

use flottille_protocol::usage_limits::AccountLine;
use flottille_window::Shell;
use flottille_window::bots::{
    bot_row_avatar_id, bot_row_id, bot_row_tip_id, bot_row_when_id, new_bot_id,
};
use flottille_window::link::Update;
use flottille_window::shell::Selection;
use flottille_window::state::AgentState;
use flottille_window::tree::{
    PROJECTS_HEADING, Part, SESSIONS_HEADING, edge_id, ended_id, project_id, projects_menu_id,
    session_id, session_menu_id, session_rename_id,
};
use gpui_kit::test::{ClickOptions, TestWindowExt};
use gpui_kit::{
    Bounds, ElementId, Entity, MouseButton, Pixels, TestAppContext, VisualTestContext, px, size,
};
use serde_json::json;

use crate::common::User;
use crate::window_list::{
    bot, bounds, click, eventually, filled, label, present, project, settle, started, step,
    tools_of, until, user, window,
};

/// The width of the list closed, the line at its right left out.
const CLOSED: Pixels = px(76. - 1.);
const OPEN: Pixels = px(272. - 1.);

fn width(cx: &mut VisualTestContext) -> Pixels {
    bounds(cx, "sidebar").size.width
}

/// Lets what comes 500 ms after the pointer rests come too.
fn rest(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    settle(shell, cx);
    settle(shell, cx);
}

/// What the tooltip of `id` says once the pointer rests on it.
fn tip(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: ElementId) -> Option<String> {
    let of = id.clone();
    cx.update(|window, cx| window.hover(of, cx));
    rest(shell, cx);
    label(cx, ElementId::Name(format!("{id}-tooltip").into()))
}

/// The window of `user`, 1280 px wide, with its bot and its session, the list closed by Ctrl B.
fn closed<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
    (bot, session): (&str, &str),
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx, (1280., 900.));
    until(&shell, cx, "its rows", |cx| {
        present(cx, session_id(session)) && present(cx, bot_row_id(bot))
    });
    settle(&shell, cx);
    cx.simulate_keystrokes("ctrl-b");
    settle(&shell, cx);
    assert_eq!(width(cx), CLOSED);
    (shell, cx)
}

#[gpui_kit::test]
fn the_edge_closes_the_list_to_its_faces_and_opens_it(cx: &mut TestAppContext) {
    let user = user();
    let ada = bot(&user, "Ada");
    let id = started(&user, "app", "hello");
    let (shell, cx) = window(&user, cx, (1280., 900.));
    until(&shell, cx, "its rows", |cx| {
        present(cx, session_id(&id)) && present(cx, bot_row_id(&ada))
    });
    settle(&shell, cx);
    assert_eq!(width(cx), OPEN);
    let page = bounds(cx, bot_row_avatar_id(&ada));
    assert_eq!(
        label(cx, edge_id()).as_deref(),
        Some("Close the list (Ctrl B)")
    );

    click(&shell, cx, edge_id());
    assert_eq!(width(cx), CLOSED);
    // The faces keep their column, the words are gone, a button stands for each section.
    let face = bounds(cx, bot_row_avatar_id(&ada));
    assert_eq!((face.left(), face.size), (page.left(), page.size));
    assert!(!present(cx, bot_row_when_id(&ada)));
    for gone in [
        ElementId::from(SESSIONS_HEADING),
        PROJECTS_HEADING.into(),
        session_id(&id),
        project_id("app"),
    ] {
        assert!(!present(cx, gone.clone()), "{gone}");
    }
    let list = bounds(cx, "sidebar");
    let mut above = px(0.);
    for id in [
        new_bot_id(),
        "top-search".into(),
        bot_row_id(&ada),
        Part::Sessions.button_id(),
        Part::Projects.button_id(),
        "settings".into(),
        "machines".into(),
        "services".into(),
    ] {
        let at = bounds(cx, id.clone());
        assert!(at.top() >= above, "{id} under what is before it: {at:?}");
        assert!(at.left() >= list.left() && at.right() <= list.right());
        assert!((at.center().x - px(38.)).abs() <= px(1.), "{id}: {at:?}");
        above = at.bottom();
    }
    assert!(above <= px(900.));

    assert_eq!(
        label(cx, edge_id()).as_deref(),
        Some("Open the list (Ctrl B)")
    );
    click(&shell, cx, edge_id());
    assert_eq!(width(cx), OPEN);
    assert!(present(cx, session_id(&id)) && present(cx, project_id("app")));
    assert!(present(cx, SESSIONS_HEADING) && present(cx, PROJECTS_HEADING));
    assert!(!present(cx, Part::Sessions.button_id()));
}

#[gpui_kit::test]
fn ctrl_b_closes_the_list_and_opens_it_wherever_the_focus_is(cx: &mut TestAppContext) {
    let user = user();
    let ada = bot(&user, "Ada");
    let id = started(&user, "app", "hello");
    let (shell, cx) = closed(&user, cx, (&ada, &id));
    cx.simulate_keystrokes("ctrl-b");
    settle(&shell, cx);
    assert_eq!(width(cx), OPEN);

    // In a composer, whose words stay.
    click(&shell, cx, session_id(&id));
    click(&shell, cx, "reply-field");
    cx.simulate_input("half a word");
    cx.simulate_keystrokes("ctrl-b");
    settle(&shell, cx);
    assert_eq!(width(cx), CLOSED);
    let reply = shell.read_with(cx, |s, _| s.reply_of(&id).cloned().expect("its composer"));
    let words = reply.read_with(cx, |reply, cx| reply.field().read(cx).value().to_string());
    assert_eq!(words, "half a word");

    // An open dialog keeps the keys.
    click(&shell, cx, new_bot_id());
    cx.simulate_keystrokes("ctrl-b");
    settle(&shell, cx);
    assert_eq!(width(cx), CLOSED);
}

#[gpui_kit::test]
fn the_closed_list_is_kept_over_a_restart_and_by_a_window_of_before(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    let user = user();
    let ada = bot(&user, "Ada");
    let id = started(&user, "app", "hello");
    let kept = || user.call("window.get", json!({})).unwrap()["state"]["list-closed"].clone();
    let (_, _cx) = closed(&user, first, (&ada, &id));
    eventually("the daemon keeps it", || kept() == true);

    // A window of before 0.8 writes its folds whole: it knows nothing of this and erases nothing.
    user.call(
        "window.set",
        json!({"key": "sidebar", "value": {"projects": {"app": false}}}),
    )
    .unwrap();
    user.call("daemon.stop", json!({})).unwrap();
    eventually("the daemon is gone", || {
        !user.path("runtime/flottille/daemon.sock").exists()
    });

    // Closed from the first frame that has a row, with nothing that moves.
    let (shell, cx) = window(&user, second, (1280., 900.));
    until(&shell, cx, "the bot's row", |cx| {
        present(cx, bot_row_id(&ada))
    });
    assert_eq!(width(cx), CLOSED);
    assert!(!present(cx, session_id(&id)));
    for _ in 0..40 {
        step(&shell, cx);
        assert_eq!(width(cx), CLOSED);
        assert!(!present(cx, SESSIONS_HEADING));
        assert_eq!(bounds(cx, Part::Sessions.button_id()).left(), px(10.));
    }

    cx.simulate_keystrokes("ctrl-b");
    settle(&shell, cx);
    assert_eq!(width(cx), OPEN);
    eventually("the daemon forgets it", || kept().is_null());
}

#[gpui_kit::test]
fn under_760_px_the_list_closes_by_itself_and_opens_again_with_room(cx: &mut TestAppContext) {
    let user = user();
    let ada = bot(&user, "Ada");
    let id = started(&user, "app", "hello");
    let (shell, cx) = window(&user, cx, (760., 900.));
    until(&shell, cx, "its rows", |cx| {
        present(cx, session_id(&id)) && present(cx, bot_row_id(&ada))
    });
    settle(&shell, cx);
    assert_eq!(width(cx), px(236. - 1.));

    cx.simulate_resize(size(px(740.), px(900.)));
    settle(&shell, cx);
    assert_eq!(width(cx), CLOSED);
    assert!(present(cx, bot_row_id(&ada)));
    // There is no room for it open: no edge, and Ctrl B does nothing.
    assert!(!present(cx, edge_id()));
    cx.simulate_keystrokes("ctrl-b");
    settle(&shell, cx);
    assert_eq!(width(cx), CLOSED);

    cx.simulate_resize(size(px(1280.), px(900.)));
    settle(&shell, cx);
    assert_eq!(width(cx), OPEN, "it was not the user's choice");
    let kept = user.call("window.get", json!({})).unwrap()["state"]["list-closed"].clone();
    assert!(kept.is_null());

    // Closed by hand, it stays so whatever the room.
    cx.simulate_keystrokes("ctrl-b");
    settle(&shell, cx);
    cx.simulate_resize(size(px(740.), px(900.)));
    settle(&shell, cx);
    cx.simulate_resize(size(px(1280.), px(900.)));
    settle(&shell, cx);
    assert_eq!(width(cx), CLOSED);
}

#[gpui_kit::test]
fn its_words_fade_first_then_what_stands_for_them_comes_as_its_width_moves(
    cx: &mut TestAppContext,
) {
    let user = user();
    let ada = bot(&user, "Ada");
    let id = started(&user, "app", "hello");
    let (shell, cx) = window(&user, cx, (1280., 900.));
    until(&shell, cx, "its rows", |cx| {
        present(cx, session_id(&id)) && present(cx, bot_row_id(&ada))
    });
    settle(&shell, cx);

    // The frames of 16 ms from the key on: the width, whether the words are there, whether what
    // stands for them is.
    let frames = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("ctrl-b");
        let mut frames = Vec::new();
        for _ in 0..24 {
            frames.push((
                width(cx),
                present(cx, SESSIONS_HEADING),
                present(cx, Part::Sessions.button_id()),
            ));
            step(&shell, cx);
        }
        frames
    };
    for (from, to) in [(OPEN, CLOSED), (CLOSED, OPEN)] {
        let seen = frames(cx);
        let widths = seen.iter().map(|(width, ..)| *width).collect::<Vec<_>>();
        let sorted = widths.windows(2).all(|pair| match to < from {
            true => pair[1] <= pair[0],
            false => pair[1] >= pair[0],
        });
        assert!(sorted, "it goes one way: {widths:?}");
        let between = widths.iter().filter(|w| **w != from && **w != to).count();
        assert!((12..=18).contains(&between), "280 ms: {widths:?}");
        assert_eq!(*widths.last().unwrap(), to);
        // What leaves is gone before the width has arrived, and what comes starts after it left.
        let (leaves, comes): (Vec<bool>, Vec<bool>) = seen
            .iter()
            .map(|(_, words, marks)| match to < from {
                true => (*words, *marks),
                false => (*marks, *words),
            })
            .unzip();
        let gone = leaves.iter().position(|there| !there).expect("it leaves");
        let came = comes.iter().position(|there| *there).expect("it comes");
        assert!((5..=11).contains(&gone), "140 ms: {leaves:?}");
        assert!((4..=8).contains(&came), "after 90 ms: {comes:?}");
        assert!(leaves[gone..].iter().all(|there| !there));
    }
}

#[gpui_kit::test]
fn what_waits_what_is_new_and_what_works_still_show_on_a_closed_line(cx: &mut TestAppContext) {
    let user = user();
    let (ada, bea) = (bot(&user, "Ada"), bot(&user, "Bea"));
    let id = started(&user, "app", "hello");
    let _bea = tools_of(&user, &bea);
    let (shell, cx) = closed(&user, cx, (&ada, &id));

    // A question of a bot's is the dot on the corner of its face, where its last words had it.
    user.call("bot.send", json!({"bot": ada, "message": "ask me"}))
        .unwrap();
    let mark = |bot: &str| ElementId::Name(format!("bot-row-{bot}-mark").into());
    let unread = |bot: &str| ElementId::Name(format!("bot-row-{bot}-unread").into());
    until(&shell, cx, "it waits", |cx| present(cx, mark(&ada)));
    settle(&shell, cx);
    let on_the_corner = |cx: &mut VisualTestContext, dot: ElementId, bot: &str| {
        let (dot, face): (Bounds<Pixels>, _) = (bounds(cx, dot), bounds(cx, bot_row_id(bot)));
        assert!(face.contains(&dot.center()), "{dot:?} in {face:?}");
        assert!(dot.center().x > face.center().x + px(15.), "{dot:?}");
        assert!(dot.center().y < face.top() + px(16.), "{dot:?}");
    };
    on_the_corner(cx, mark(&ada), &ada);

    // Something new is a dot too.
    user.call("bot.send", json!({"bot": bea, "message": "report"}))
        .unwrap();
    until(&shell, cx, "it said something", |cx| {
        present(cx, unread(&bea))
    });
    settle(&shell, cx);
    on_the_corner(cx, unread(&bea), &bea);

    // The user's own sessions say it together, the strongest of it.
    let says = |cx: &mut VisualTestContext| label(cx, Part::Sessions.button_id());
    let dot = ElementId::Name(format!("{}-dot", Part::Sessions.button_id()).into());
    let shows = |cx: &mut VisualTestContext, mark: Option<AgentState>| {
        let read = shell.read_with(cx, |s, _| {
            let mut read = s.snapshot().clone();
            let own = read.sessions.iter_mut().find(|session| session.id == id);
            own.expect("the session").mark = mark;
            read
        });
        shell.read_with(cx, |s, _| s.send_update(Update::Snapshot(read, 0)));
        settle(&shell, cx);
    };
    shows(cx, Some(AgentState::Running));
    assert_eq!(says(cx).as_deref(), Some("Your sessions · 1 works"));
    assert!(present(cx, dot.clone()));
    shows(cx, Some(AgentState::NeedsYou));
    assert_eq!(says(cx).as_deref(), Some("Your sessions · 1 needs you"));
    assert!(present(cx, dot.clone()));
    shows(cx, None);
    assert_eq!(says(cx).as_deref(), Some("Your sessions"));
    assert!(!present(cx, dot));
}

#[gpui_kit::test]
fn each_closed_line_says_its_name_to_a_screen_reader_and_in_a_tooltip(cx: &mut TestAppContext) {
    let user = user();
    let ada = bot(&user, "Ada");
    let id = started(&user, "app", "hello");
    let (shell, cx) = closed(&user, cx, (&ada, &id));
    let named = [
        (new_bot_id(), "New bot"),
        (Part::Sessions.button_id(), "Your sessions"),
        (Part::Projects.button_id(), "Projects"),
        ("settings".into(), "Settings"),
        ("machines".into(), "Machines"),
        ("services".into(), "Services"),
    ];
    for (id, name) in named {
        assert_eq!(label(cx, id.clone()).as_deref(), Some(name));
        assert_eq!(tip(&shell, cx, id).as_deref(), Some(name));
    }
    assert_eq!(label(cx, "top-search").as_deref(), Some("Search"));
    assert_eq!(label(cx, bot_row_id(&ada)).as_deref(), Some("Ada"));
    let of = bot_row_tip_id(&ada);
    assert_eq!(tip(&shell, cx, of.clone()).as_deref(), Some("Ada"));

    // Open, its name is on the line: no tooltip repeats it.
    cx.simulate_keystrokes("ctrl-b");
    settle(&shell, cx);
    assert_eq!(tip(&shell, cx, of), None);
}

#[gpui_kit::test]
fn the_sessions_open_beside_their_button_and_one_opens_its_page(cx: &mut TestAppContext) {
    let user = user();
    let ada = bot(&user, "Ada");
    let id = started(&user, "app", "hello");
    let over = started(&user, "app", "an old one");
    user.call("agent.stop", json!({"agent": over})).unwrap();
    let (shell, cx) = closed(&user, cx, (&ada, &id));
    let open = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            s.sidebar().read(cx).panel_is_open(Part::Sessions, cx)
        })
    };

    click(&shell, cx, Part::Sessions.button_id());
    assert!(open(cx));
    let (button, panel) = (
        bounds(cx, Part::Sessions.button_id()),
        bounds(cx, Part::Sessions.panel_id()),
    );
    assert_eq!(panel.left() - button.right(), px(10.), "beside it");
    assert_eq!(button.top() - panel.top(), px(6.));
    assert!(panel.contains(&bounds(cx, session_id(&id)).center()));
    assert!(
        panel.contains(&bounds(cx, ended_id()).center()),
        "the ended ones too"
    );
    assert_eq!(bounds(cx, session_id(&id)).size.height, px(34.));

    // Escape closes it, and so does a session one goes to.
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert!(!open(cx) && !present(cx, session_id(&id)));
    click(&shell, cx, Part::Sessions.button_id());
    click(&shell, cx, session_id(&id));
    assert!(!open(cx));
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Session(id))
    );

    click(&shell, cx, Part::Sessions.button_id());
    click(&shell, cx, "new-session");
    assert!(!open(cx));
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Project("app".into()))
    );
}

#[gpui_kit::test]
fn the_projects_open_beside_their_icon_with_all_they_offer(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let ada = bot(&user, "Ada");
    let id = started(&user, "app", "hello");
    let (shell, cx) = closed(&user, cx, (&ada, &id));

    click(&shell, cx, Part::Projects.button_id());
    let panel = bounds(cx, Part::Projects.panel_id());
    for id in [
        project_id("app"),
        project_id("atlas"),
        projects_menu_id(),
        "add-project".into(),
    ] {
        assert!(panel.contains(&bounds(cx, id.clone()).center()), "{id}");
    }
    click(&shell, cx, project_id("atlas"));
    assert!(!present(cx, project_id("atlas")), "it closed");
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Project("atlas".into()))
    );

    // A dialog asked from it takes its place.
    click(&shell, cx, Part::Projects.button_id());
    click(&shell, cx, "add-project");
    assert!(shell.read_with(cx, |s, cx| s.add_project_form().read(cx).is_open()));
    assert!(!present(cx, Part::Projects.panel_id()));
}

#[gpui_kit::test]
fn a_session_s_menu_opens_over_its_panel_and_its_dialog_takes_the_panel_s_place(
    cx: &mut TestAppContext,
) {
    let user = user();
    let ada = bot(&user, "Ada");
    let id = started(&user, "app", "hello");
    let (shell, cx) = closed(&user, cx, (&ada, &id));
    click(&shell, cx, Part::Sessions.button_id());
    cx.update(|window, cx| {
        window.click_with_options(
            session_id(&id),
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        )
    });
    settle(&shell, cx);
    let menu = ElementId::Name(format!("{}-menu", session_menu_id(&id)).into());
    assert!(present(cx, menu) && present(cx, session_id(&id)));
    click(&shell, cx, session_rename_id(&id));
    settle(&shell, cx);
    assert_eq!(
        shell.read_with(cx, |s, cx| s.modal_stack(cx)),
        [flottille_window::rename::RENAME]
    );
    assert!(!present(cx, session_id(&id)), "the panel closed");
}

#[gpui_kit::test]
fn a_usage_limit_has_its_button_in_the_closed_list(cx: &mut TestAppContext) {
    let user = user();
    let ada = bot(&user, "Ada");
    let id = started(&user, "app", "hello");
    let (shell, cx) = closed(&user, cx, (&ada, &id));
    assert!(!present(cx, Part::Limits.button_id()));
    let list = shell.read_with(cx, |s, _| s.sidebar().clone());
    list.update(cx, |list, cx| {
        list.set_limits(
            vec![AccountLine {
                key: "work".into(),
                title: "Claude · weekly limit".into(),
                who: "3 sessions resume".into(),
                when: "Sunday, 13:00".into(),
                places: Vec::new(),
            }],
            cx,
        )
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, Part::Limits.button_id()).as_deref(),
        Some("Claude · weekly limit: 3 sessions resume, Sunday, 13:00")
    );
    click(&shell, cx, Part::Limits.button_id());
    assert!(present(cx, "limit-line-card-work"));
}

/// What the 280 ms cost with 200 sessions and 40 projects, and what they draw again.
#[gpui_kit::test]
fn closing_a_list_of_two_hundred_sessions_draws_those_in_sight_and_only_while_they_fade(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = filled(&user, cx, (200, 40, 5));
    let renders = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            let own = s.sidebar().read(cx).own().read(cx);
            own.sessions()
                .map(|row| row.read(cx).renders())
                .sum::<usize>()
        })
    };
    for way in ["closing", "opening"] {
        let before = renders(cx);
        let mut slowest = Duration::ZERO;
        let began = Instant::now();
        cx.simulate_keystrokes("ctrl-b");
        let mut last = 0;
        for at in 0..20 {
            let (frame, drawn) = (Instant::now(), renders(cx));
            step(&shell, cx);
            slowest = slowest.max(frame.elapsed());
            let drawn = renders(cx) - drawn;
            assert!(drawn < 60, "{way}: {drawn} of 200 rows in frame {at}");
            if drawn > 0 {
                last = at;
            }
        }
        println!(
            "{way}: {} rows drawn, {:?} for 20 frames, {slowest:?} at most",
            renders(cx) - before,
            began.elapsed()
        );
        if way == "closing" {
            assert!(last < 11, "a row is drawn once its words are gone: {last}");
        }
        settle(&shell, cx);
    }
}

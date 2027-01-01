//! A session a bot launched opens over its bot's page (#2685): in a panel of 720 px at the right, the
//! bot's page beside it while it keeps its room, else under it; both live, one writing in either. On
//! GPUI's test platform in front of real daemons whose agents are the fake ACP agent, with throwaway
//! users. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_protocol::Event;
use flottille_window::Shell;
use flottille_window::model::elsewhere_id;
use flottille_window::session::SessionPage;
use flottille_window::session_link::SessionUpdate;
use flottille_window::shell::Selection;
use flottille_window::tree::session_id;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Bounds, ElementId, Entity, Focusable as _, Modifiers, MouseButton, NavigationDirection, Pixels,
    TestAppContext, VisualTestContext, point, px, size,
};
use serde_json::{Value, json};

/// The panel, and the page under it.
const PANEL: &str = "session-panel";
const UNDER: &str = "session-under";
/// The cross of the panel.
const CLOSE: &str = "session-panel-close";

fn turns(user: &User) {
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]},
        {"when": "Hello there.", "do": [{"say": "Hello."}]},
        {"when": "Try again.", "do": [{"say": "Tried."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

fn user() -> User {
    let user = User::with_fake_agent();
    turns(&user);
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn at_rest(user: &User, id: &str) -> bool {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
}

/// The default bot Ada, in Full, once it answered its first message: its id and its MCP session.
fn ada(user: &User) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"face": {"head": "dome", "colour": "teal"}},
                "mode": "full", "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "Hello there."}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || at_rest(user, &id));
    (id, Mcp::initialize(&url, &authorization))
}

/// The session `title` the bot launches, its first turn ended: its id.
fn launched(user: &User, mcp: &Mcp, title: &str) -> String {
    let added = mcp.call("bot_task", json!({"action": "add", "title": title}));
    assert!(!added.error, "{}", added.text);
    let task: u64 = (added.text["Task ".len()..].split_whitespace().next())
        .and_then(|task| task.parse().ok())
        .unwrap();
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task, "title": title, "brief": "Fix the login."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let listed = user.call("agent.list", json!({})).unwrap();
    let agents = listed["agents"].as_array().unwrap();
    let found = agents.iter().find(|agent| agent["title"] == title).unwrap();
    let id = found["id"].as_str().unwrap().to_owned();
    eventually("its first turn", || at_rest(user, &id));
    id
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

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn bounds(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Bounds<Pixels> {
    let id = id.into();
    cx.update(|window, _| window.find(id).bounds())
}

/// The bounds of `id` in the panel or in the page under it.
fn inside(cx: &mut VisualTestContext, scope: &'static str, id: &'static str) -> Bounds<Pixels> {
    cx.update(|window, _| window.within(scope).find(id).bounds())
}

fn has(cx: &mut VisualTestContext, scope: &'static str, id: &'static str) -> bool {
    cx.update(|window, _| window.within(scope).try_find(id).is_some())
}

fn label(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// The page shown, which is the panel's while there is one.
fn front(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |shell, cx| {
            shell.main().read(cx).session_page().cloned()
        })
        .expect("a page")
}

/// The ids of the page shown and of the one under it.
fn shown(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (Option<String>, Option<String>) {
    shell.read_with(cx, |shell, cx| {
        let main = shell.main().read(cx);
        let id = |page: &Entity<SessionPage>| page.read(cx).id().to_owned();
        (main.session_page().map(id), main.under_page().map(id))
    })
}

/// Both are drawn: the session `session` over the bot `bot`.
fn over(shell: &Entity<Shell>, cx: &mut VisualTestContext, session: &str, bot: &str) {
    until(shell, cx, "the session over its bot's page", |cx| {
        present(cx, PANEL) && present(cx, CLOSE)
    });
    settle(shell, cx);
    let both = (Some(session.to_owned()), Some(bot.to_owned()));
    assert_eq!(shown(shell, cx), both);
}

/// The bot's page alone.
fn alone(shell: &Entity<Shell>, cx: &mut VisualTestContext, bot: &str) {
    settle(shell, cx);
    settle(shell, cx);
    assert!(!present(cx, PANEL), "the panel is gone");
    assert_eq!(shown(shell, cx), (Some(bot.to_owned()), None));
    let on = shell.read_with(cx, |shell, _| shell.selected().cloned());
    assert_eq!(on, Some(Selection::Bot(bot.to_owned())));
}

/// Ada's page at start, the row of `session` in its work.
fn its_page(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    session: &str,
) -> Entity<SessionPage> {
    let row = session_id(session);
    until(shell, cx, "the bot's page and its session's row", |cx| {
        present(cx, "bot-header") && present(cx, row.clone())
    });
    settle(shell, cx);
    front(shell, cx)
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    step(shell, cx);
}

fn type_in(page: &Entity<SessionPage>, cx: &mut VisualTestContext, text: &str) {
    let reply = page.read_with(cx, |page, _| page.reply().cloned()).unwrap();
    let field = reply.read_with(cx, |reply, _| reply.field().clone());
    field.update_in(cx, |field, window, cx| field.set_value(text, window, cx));
}

fn typed(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> String {
    let reply = page.read_with(cx, |page, _| page.reply().cloned()).unwrap();
    reply.read_with(cx, |reply, cx| reply.field().read(cx).value().to_string())
}

fn focus_field(page: &Entity<SessionPage>, cx: &mut VisualTestContext) {
    let reply = page.read_with(cx, |page, _| page.reply().cloned()).unwrap();
    cx.update(|window, cx| {
        let focus = reply.read(cx).field().read(cx).focus_handle(cx);
        window.focus(&focus, cx)
    });
}

fn field_has_focus(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> bool {
    let reply = page.read_with(cx, |page, _| page.reply().cloned()).unwrap();
    cx.update(|window, cx| {
        let focus = reply.read(cx).field().read(cx).focus_handle(cx);
        focus.is_focused(window)
    })
}

/// The mouse's Back button, over the panel.
fn press_back(cx: &mut VisualTestContext) {
    let at = bounds(cx, PANEL).origin + point(px(200.), px(300.));
    let back = MouseButton::Navigate(NavigationDirection::Back);
    cx.simulate_mouse_down(at, back, Modifiers::default());
    cx.simulate_mouse_up(at, back, Modifiers::default());
}

// ── How to verify, of the issue ───────────────────────────────────────────────────────────────

fn piece(seq: u64) -> SessionUpdate {
    SessionUpdate::Live(Event {
        seq,
        at: 1_790_000_000_000 + seq,
        name: "agent.message".into(),
        data: json!({"text": "word ", "message_id": "streamed"}),
    })
}

#[gpui_kit::test]
fn two_talks_that_stream_together_keep_their_budget(cx: &mut TestAppContext) {
    const PIECES: u64 = 120;
    let user = user();
    let (bot, mcp) = ada(&user);
    let session = launched(&user, &mcp, "Login");
    let (shell, cx) = window(&user, (1920., 1000.), cx);
    let under = its_page(&shell, cx, &session);
    click(&shell, cx, session_id(&session));
    over(&shell, cx, &session, &bot);
    let panel = front(&shell, cx);
    until(&shell, cx, "both conversations read", |cx| {
        [&under, &panel].iter().all(|page| {
            page.read_with(cx, |page, cx| {
                !page.conversation().read(cx).rows().is_empty()
            })
        })
    });
    // The pointer leaves the row: no hover is counted.
    cx.simulate_mouse_move(point(px(2.), px(998.)), None, Modifiers::default());
    settle(&shell, cx);

    // How many times each page and each talk is built while `writes` are written to, a piece a
    // frame, and how long the frames take.
    let builds = |page: &Entity<SessionPage>, cx: &mut VisualTestContext| {
        page.read_with(cx, |page, cx| {
            [page.renders(), page.conversation().read(cx).renders()]
        })
    };
    let mut seq = 1_000_000;
    let mut stream = |writes: &[&Entity<SessionPage>], cx: &mut VisualTestContext| {
        // Its first piece brings a row in, which unfolds.
        let mut write = |cx: &mut VisualTestContext| {
            for page in writes {
                seq += 1;
                page.update(cx, |page, cx| {
                    let token = page.token().unwrap();
                    page.apply(token, piece(seq), cx)
                });
            }
        };
        write(cx);
        settle(&shell, cx);
        let before = [builds(&under, cx), builds(&panel, cx)];
        let mut spent = Duration::ZERO;
        for _ in 0..PIECES {
            let began = Instant::now();
            write(cx);
            cx.executor().advance_clock(Duration::from_millis(34));
            cx.run_until_parked();
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
            spent += began.elapsed();
        }
        let after = [builds(&under, cx), builds(&panel, cx)];
        let built: Vec<[usize; 2]> = (before.iter().zip(after))
            .map(|(before, after)| [after[0] - before[0], after[1] - before[1]])
            .collect();
        (built, spent / PIECES as u32)
    };
    // A first time for each: a message that starts is drawn otherwise than one that goes on.
    stream(&[&under, &panel], cx);
    let (bot_alone, bot_took) = stream(&[&under], cx);
    let (session_alone, session_took) = stream(&[&panel], cx);
    let (both, took) = stream(&[&under, &panel], cx);
    println!(
        "{PIECES} pieces, the page then its talk built: the bot {bot_alone:?} ({bot_took:?} a \
         piece), its session {session_alone:?} ({session_took:?}), both {both:?} ({took:?})"
    );
    for (name, page) in [("under", &under), ("panel", &panel)] {
        let blocks = page.read_with(cx, |page, cx| {
            format!("{:?}", page.conversation().read(cx).blocks())
        });
        let blocks: String = blocks.chars().take(1500).collect();
        println!("DIAG {name} {blocks}");
    }
    println!("DIAG state {}", user.call("agent.list", json!({})).unwrap());
    assert!(
        bot_alone[0][1] > 0 && session_alone[1][1] > 0,
        "they stream"
    );
    // What one writes has nothing of the other drawn again.
    assert_eq!(
        bot_alone[1],
        [0, 0],
        "the session's page, while the bot writes"
    );
    assert_eq!(
        session_alone[0],
        [0, 0],
        "the bot's page, while its session writes"
    );
    // Together they are twice one, no more: no page is built for what either writes, and a talk no
    // oftener than the one that is built the most alone (the bot's work is hidden: its talk is built
    // for the label that pulses, at the clock's pace).
    let one = bot_alone[0][1].max(session_alone[1][1]);
    assert_eq!([both[0][0], both[1][0]], [0, 0], "no page: {both:?}");
    assert!(
        both.iter().all(|[_, talk]| *talk <= one + 2),
        "{both:?}, and {one} alone"
    );
}

#[gpui_kit::test]
fn escape_and_back_close_the_panel_and_the_focus_comes_back_where_it_was(cx: &mut TestAppContext) {
    let user = user();
    let (bot, mcp) = ada(&user);
    let session = launched(&user, &mcp, "Login");
    let (shell, cx) = window(&user, (1920., 1000.), cx);
    let page = its_page(&shell, cx, &session);
    type Way = (&'static str, fn(&mut VisualTestContext));
    let ways: [Way; 4] = [
        ("Escape", |cx| cx.simulate_keystrokes("escape")),
        ("Back", press_back),
        ("Alt+Left", |cx| cx.simulate_keystrokes("alt-left")),
        ("its cross", |cx| {
            cx.update(|window, cx| window.click(CLOSE, cx))
        }),
    ];
    for (way, close) in ways {
        focus_field(&page, cx);
        step(&shell, cx);
        click(&shell, cx, session_id(&session));
        over(&shell, cx, &session, &bot);
        assert!(!field_has_focus(&page, cx), "the panel has the focus");

        close(cx);

        // It slides away: still drawn, narrower at each frame.
        let mut widths = Vec::new();
        for _ in 0..40 {
            step(&shell, cx);
            let wide = present(cx, PANEL).then(|| f32::from(bounds(cx, PANEL).size.width));
            widths.push(wide.unwrap_or(0.));
        }
        assert!(
            widths.iter().any(|wide| *wide > 0. && *wide < 720.),
            "{way}: {widths:?}"
        );
        alone(&shell, cx, &bot);
        assert!(
            front(&shell, cx) == page,
            "{way}: the very page that was under"
        );
        assert!(field_has_focus(&page, cx), "{way}: back in the bot's field");
    }
    // What the user went to under the panel meanwhile keeps the focus.
    shell.update_in(cx, |shell, window, cx| {
        window.focus(&shell.focus_handle(), cx)
    });
    click(&shell, cx, session_id(&session));
    over(&shell, cx, &session, &bot);
    focus_field(&page, cx);
    step(&shell, cx);
    cx.simulate_keystrokes("escape");
    alone(&shell, cx, &bot);
    assert!(field_has_focus(&page, cx), "the bot's field, left alone");
}

#[gpui_kit::test]
fn a_link_to_a_session_opens_its_bot_with_it(cx: &mut TestAppContext) {
    let user = user();
    let (bot, mcp) = ada(&user);
    let session = launched(&user, &mcp, "Login");
    let (shell, cx) = window(&user, (1440., 900.), cx);
    its_page(&shell, cx, &session);
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Project("app".into()), window, cx)
    });
    until(&shell, cx, "the project's page", |cx| {
        shell.read_with(cx, |shell, cx| {
            shell.main().read(cx).project_page().is_some()
        })
    });
    settle(&shell, cx);

    // As `flottille open`, a notification, the switcher and a card of a talk do.
    shell.update_in(cx, |shell, window, cx| {
        shell.show_session(&session, window, cx)
    });

    over(&shell, cx, &session, &bot);
    assert_eq!(label(cx, "session-panel-bot").as_deref(), Some("Ada"));
    let header = front(&shell, cx).read_with(cx, |page, _| page.header().to_owned());
    assert_eq!(label(cx, "session-title"), Some(header));
    // Back leaves the session for its bot, then goes where the user was.
    press_back(cx);
    alone(&shell, cx, &bot);
    cx.simulate_keystrokes("alt-left");
    settle(&shell, cx);
    let on = shell.read_with(cx, |shell, _| shell.selected().cloned());
    assert_eq!(on, Some(Selection::Project("app".into())));
    // And forward, to both again.
    cx.simulate_keystrokes("alt-right");
    settle(&shell, cx);
    cx.simulate_keystrokes("alt-right");
    over(&shell, cx, &session, &bot);
}

// ── What the two are together ─────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn one_writes_in_either_and_each_keeps_its_draft(cx: &mut TestAppContext) {
    let user = user();
    let (bot, mcp) = ada(&user);
    let session = launched(&user, &mcp, "Login");
    let (shell, cx) = window(&user, (1920., 1000.), cx);
    let under = its_page(&shell, cx, &session);
    click(&shell, cx, session_id(&session));
    over(&shell, cx, &session, &bot);
    let panel = front(&shell, cx);

    // A draft in each.
    type_in(&under, cx, "To the bot");
    type_in(&panel, cx, "To the session");
    settle(&shell, cx);
    cx.simulate_keystrokes("escape");
    alone(&shell, cx, &bot);
    assert_eq!(typed(&under, cx), "To the bot");
    click(&shell, cx, session_id(&session));
    over(&shell, cx, &session, &bot);
    assert!(front(&shell, cx) == panel, "its page was kept");
    assert_eq!(typed(&panel, cx), "To the session");

    // A message to each, and its answer in its own talk.
    let said = |page: &Entity<SessionPage>, text: &str, cx: &mut VisualTestContext| {
        page.read_with(cx, |page, cx| {
            let blocks = page.conversation().read(cx).blocks().to_vec();
            format!("{blocks:?}").matches(text).count()
        })
    };
    for page in [&under, &panel] {
        let other = if page == &under { &panel } else { &under };
        let (before, apart) = (said(page, "Tried.", cx), said(other, "Tried.", cx));
        type_in(page, cx, "Try again.");
        let reply = page.read_with(cx, |page, _| page.reply().cloned()).unwrap();
        reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
        until(&shell, cx, "its answer", |cx| {
            said(page, "Tried.", cx) > before
        });
        assert_eq!(said(other, "Tried.", cx), apart, "never in the other");
    }
    over(&shell, cx, &session, &bot);
}

#[gpui_kit::test]
fn the_panel_stands_at_the_right_of_the_bot_s_page_or_over_it(cx: &mut TestAppContext) {
    let user = user();
    let (bot, mcp) = ada(&user);
    let session = launched(&user, &mcp, "Login");
    let (shell, cx) = window(&user, (1920., 1000.), cx);
    its_page(&shell, cx, &session);
    assert!(present(cx, "session-rail"), "its work is beside its talk");
    let whole = bounds(cx, UNDER);

    // It slides in, the bot's page giving its room frame by frame.
    cx.update(|window, cx| window.click(session_id(&session), cx));
    let mut rooms = Vec::new();
    for _ in 0..40 {
        step(&shell, cx);
        rooms.push(bounds(cx, UNDER).size.width);
    }
    over(&shell, cx, &session, &bot);
    let (panel, under) = (bounds(cx, PANEL), bounds(cx, UNDER));
    assert_eq!(panel.size.width, px(720.));
    assert_eq!(panel.right(), whole.right());
    assert_eq!(under.right(), panel.left(), "beside each other");
    let between = |room: &Pixels| *room < whole.size.width && *room > under.size.width;
    assert!(rooms.iter().any(between), "{rooms:?}");
    // The work gives way first: to its bubble, then the talk keeps its face and its field.
    assert!(!has(cx, UNDER, "session-rail"));
    assert!(has(cx, UNDER, "bot-rail-toggle"));
    let (bot_s, its) = (inside(cx, UNDER, "reply"), inside(cx, PANEL, "reply"));
    assert!(bot_s.right() < panel.left() && its.left() > panel.left());

    // With less room the panel is over the page, which keeps its own.
    cx.simulate_resize(size(px(1440.), px(900.)));
    settle(&shell, cx);
    let (panel, under) = (bounds(cx, PANEL), bounds(cx, UNDER));
    assert_eq!(panel.size.width, px(720.));
    assert_eq!(under.right(), panel.right(), "over it: {under:?} {panel:?}");
    assert!(
        panel.left() - under.left() > px(300.),
        "the bot is still in sight"
    );
    assert!(has(cx, UNDER, "session-rail"), "its work is where it was");

    // In a narrow window it leaves the edge of the page in sight.
    cx.simulate_resize(size(px(700.), px(900.)));
    settle(&shell, cx);
    let (panel, under) = (bounds(cx, PANEL), bounds(cx, UNDER));
    assert!(panel.size.width < under.size.width, "{panel:?} {under:?}");
    assert!(
        panel.size.width > under.size.width * 0.9,
        "{panel:?} {under:?}"
    );
}

#[gpui_kit::test]
fn another_session_of_the_bot_takes_the_place_of_the_one_open(cx: &mut TestAppContext) {
    let user = user();
    let (bot, mcp) = ada(&user);
    let login = launched(&user, &mcp, "Login");
    let export = launched(&user, &mcp, "Export");
    let (shell, cx) = window(&user, (1440., 900.), cx);
    its_page(&shell, cx, &login);
    for session in [&login, &export] {
        shell.update_in(cx, |shell, window, cx| {
            shell.show_session(session, window, cx)
        });
        over(&shell, cx, session, &bot);
    }
    // Back closes the panel, whichever session is in it.
    press_back(cx);
    alone(&shell, cx, &bot);
}

#[gpui_kit::test]
fn a_session_of_the_user_s_opens_alone(cx: &mut TestAppContext) {
    let user = user();
    ada(&user);
    let asked = json!({"project": "app", "message": "Fix the login."});
    let ran = user.call("agent.run", asked).unwrap();
    let session = ran["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its first turn", || at_rest(&user, &session));
    let (shell, cx) = window(&user, (1440., 900.), cx);
    its_page(&shell, cx, &session);

    click(&shell, cx, session_id(&session));

    settle(&shell, cx);
    assert_eq!(shown(&shell, cx), (Some(session), None));
    assert!(!present(cx, PANEL) && !present(cx, CLOSE));
    assert!(present(cx, "session-rail"), "with its own rail");
    // Escape is none of its business.
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert!(present(cx, "session-header"));
}

/// Machines are one: a session of a bot of another machine opens the same, and both pages are in
/// front there, for what rings and what is read.
#[gpui_kit::test]
fn a_session_of_a_bot_of_another_machine_opens_the_same_and_both_are_in_front(
    cx: &mut TestAppContext,
) {
    use crate::remote::{Machine, pc_and_server_on};
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    turns(&pc.user);
    turns(&server.user);
    let (bot, mcp) = ada(&server.user);
    let session = launched(&server.user, &mcp, "Login");
    let (shell, cx) = crate::window_bot_conversation::window_signing(&pc, cx);
    cx.simulate_resize(size(px(1920.), px(1000.)));
    let row = elsewhere_id("server", &session);
    until(&shell, cx, "the server's bot and its session", |cx| {
        shell.read_with(cx, |shell, _| {
            shell.snapshot().bot(&bot).is_some() && shell.session(&row).is_some()
        })
    });
    cx.update(|window, _| window.activate_window());

    shell.update_in(cx, |shell, window, cx| shell.show_session(&row, window, cx));

    over(&shell, cx, &session, &bot);
    // The user is at it: any input says so.
    let middle = bounds(cx, PANEL).center();
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: middle,
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-20.))),
        ..Default::default()
    });
    let in_front = || {
        let status = server.user.call("notifications.status", json!({})).unwrap();
        let mut pages: Vec<Value> = status["elsewhere"].as_array().unwrap().clone();
        pages.sort_by_key(|page| page["session"] != session.as_str());
        pages
    };
    let page = |id: &str| json!({"machine": "pc", "session": id});
    until(&shell, cx, "the server knows both are in front", |_| {
        in_front() == [page(&session), page(&bot)]
    });
    cx.simulate_keystrokes("escape");
    alone(&shell, cx, &bot);
    until(&shell, cx, "the bot's page alone in front", |_| {
        in_front() == [page(&bot)]
    });
}

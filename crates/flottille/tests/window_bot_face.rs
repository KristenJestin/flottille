//! A face as a bot's look (#2026, `docs/bots.md`, "Its settings"): one of ten heads in a colour of
//! Flottille's palette or any colour picked in the custom swatch (#2064), drawn by the window's own face, whose expression follows the bot's state:
//! awake at rest, busy in a turn, unread while a message of it was not seen, asking while a question
//! waits, offline. Still in the
//! sidebar's rows, at 50 px, at 40 px on its page's header; chosen in New bot and in its settings;
//! changed from the command line, which the window follows. On GPUI's test platform in front of a
//! real daemon with its own temporary HOME and XDG folders, a fake agent and a throwaway
//! repository. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::bots::{Looks as _, page_face_id, row_face_id};
use flottille_window::face::Expression;
use flottille_window::face::seen::{colour, seen};
use flottille_window::link::Connect;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn user() -> User {
    set_up(User::with_fake_agent())
}

fn set_up(user: User) -> User {
    user.fake_script(json!({"turns": [
        // It answers the user with `tell` (#2048): no reminder wakes it again.
        {"when": "hello", "do": [{"say": "Reading."}, {"hold": "release"},
            {"mcp": {"tool": "tell", "arguments": {"text": "Done."}}}, {"say": "Done."}]},
        {"when": "ship it", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Merge the export pull request now?"}}},
            {"say": "Asked."}]}
    ]}));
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

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn side(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| f32::from(window.try_find(id).unwrap().bounds().size.width))
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

/// A bot named `name` with the face `head` in `colour`: its id.
fn made(user: &User, name: &str, head: &str, colour: &str, default: bool) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": name, "look": {"face": {"head": head, "colour": colour}},
                "default": default}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

/// The look of a face of the window with nothing chosen but its head and its colour.
fn plain(head: &str, colour: &str) -> Value {
    json!({"face": {"head": head, "colour": colour, "eyes": "round", "top": "none",
        "mark": "none", "temper": "calm"}})
}

fn bots(user: &User) -> Vec<Value> {
    user.call("bot.list", json!({})).unwrap()["bots"]
        .as_array()
        .unwrap()
        .clone()
}

/// The head a face drew, by its name.
fn head_drawn(id: ElementId) -> Option<&'static str> {
    let ElementId::Name(name) = id else {
        unreachable!()
    };
    let at = seen(format!("{name}-shape"))?;
    Some(flottille_window::face::Head::REDRAWN[at as usize].name())
}

fn head_colour(id: ElementId) -> Option<gpui_kit::Hsla> {
    let ElementId::Name(name) = id else {
        unreachable!()
    };
    colour(format!("{name}-head"))
}

fn near(a: gpui_kit::Hsla, b: gpui_kit::Hsla) -> bool {
    let (a, b) = (gpui_kit::Rgba::from(a), gpui_kit::Rgba::from(b));
    [(a.r, b.r), (a.g, b.g), (a.b, b.b)]
        .iter()
        .all(|(x, y)| (x - y).abs() < 0.01)
}

#[gpui_kit::test]
fn a_bot_made_with_a_face_shows_that_head_in_that_colour_in_its_row_and_on_its_page(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = made(&user, "Ada", "tall-pill", "teal", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its face in its row", |cx| {
        present(cx, row_face_id(&id))
    });
    until(&shell, cx, "its face on its page", |cx| {
        present(cx, page_face_id(&id))
    });
    settle(&shell, cx);

    let teal = flottille_window::machines::shade("teal");
    for face in [row_face_id(&id), page_face_id(&id)] {
        assert_eq!(head_drawn(face.clone()), Some("tall-pill"), "{face:?}");
        let drawn = head_colour(face.clone()).expect("a head painted");
        assert!(near(drawn, teal), "{face:?} in teal: {drawn:?}");
    }
    assert_eq!(side(cx, row_face_id(&id)), 50.0, "50 px in its row");
    assert_eq!(
        side(cx, page_face_id(&id)),
        40.0,
        "40 px in its page's header"
    );

    // `bot set --look` changes it, and the window follows what the command line set.
    let set = user.run(&["bot", "set", "Ada", "--look", "face:egg:purple"]);
    assert!(
        set.status.success(),
        "{}",
        String::from_utf8_lossy(&set.stderr)
    );
    until(&shell, cx, "the new head in its row", |_| {
        head_drawn(row_face_id(&id)) == Some("egg")
    });
    settle(&shell, cx);
    let purple = flottille_window::machines::shade("purple");
    for face in [row_face_id(&id), page_face_id(&id)] {
        assert_eq!(head_drawn(face.clone()), Some("egg"), "{face:?}");
        let drawn = head_colour(face.clone()).expect("a head painted");
        assert!(near(drawn, purple), "{face:?} in purple: {drawn:?}");
    }
}

/// How many outlines the face `id` drew.
fn outlines(id: ElementId) -> f32 {
    let ElementId::Name(name) = id else {
        unreachable!()
    };
    seen(format!("{name}-outlines")).unwrap_or_default()
}

#[gpui_kit::test]
fn a_bot_wears_what_its_look_says_in_its_row_and_on_its_page(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", "dome", "teal", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its face in its row and on its page", |cx| {
        present(cx, row_face_id(&id)) && present(cx, page_face_id(&id))
    });
    settle(&shell, cx);
    let plain = [row_face_id(&id), page_face_id(&id)].map(outlines);

    let set = user.run(&["bot", "set", "Ada", "--top", "cook", "--mark", "whiskers"]);
    assert!(
        set.status.success(),
        "{}",
        String::from_utf8_lossy(&set.stderr)
    );
    until(&shell, cx, "its hat in its row and on its page", |_| {
        outlines(row_face_id(&id)) > plain[0] && outlines(page_face_id(&id)) > plain[1]
    });

    let look = flottille_window::model::Bot::of(&bots(&user)[0])
        .unwrap()
        .look;
    let flottille_window::model::BotLook::Face { style, .. } = look else {
        panic!("a face: {look:?}")
    };
    assert_eq!(style.top.name(), "cook");
    assert_eq!(style.mark.name(), "whiskers");
}

/// The left, the top, the width and the height of `id`.
fn place(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> (f32, f32, f32, f32) {
    let id = id.into();
    cx.update(|window, _| {
        let b = window.try_find(id.clone());
        let b = b.unwrap_or_else(|| panic!("no {id:?}")).bounds();
        (
            f32::from(b.origin.x),
            f32::from(b.origin.y),
            f32::from(b.size.width),
            f32::from(b.size.height),
        )
    })
}

/// A PNG of 8 by 8 pixels, in base64.
fn png() -> String {
    use base64::Engine as _;
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([200, 40, 90]))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    base64::engine::general_purpose::STANDARD.encode(bytes.into_inner())
}

#[gpui_kit::test]
fn a_face_an_icon_and_a_picture_have_one_seat_in_a_row_that_keeps_its_height(
    cx: &mut TestAppContext,
) {
    let user = user();
    // The first is the default bot, whose row is the chosen one.
    let mut ids = vec![made(&user, "Ada", "tall-pill", "teal", true)];
    for (name, look, picture) in [
        (
            "Grace",
            json!({"icon": {"name": "bell", "colour": "orange"}}),
            None,
        ),
        ("Linus", json!({"picture": true}), Some(png())),
    ] {
        let mut asked = json!({"name": name, "look": look});
        if let Some(picture) = picture {
            asked["picture"] = json!(picture);
        }
        let made = user.call("bot.create", asked).unwrap();
        ids.push(made["bot"]["id"].as_str().unwrap().to_owned());
    }
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the three rows", |cx| {
        ids.iter()
            .all(|id| present(cx, flottille_window::bots::bot_row_id(id)))
    });
    settle(&shell, cx);

    for id in &ids {
        let row = place(cx, flottille_window::bots::bot_row_id(id));
        let avatar = place(cx, flottille_window::bots::bot_row_avatar_id(id));
        assert_eq!(row.3, 43., "the row keeps its height");
        assert_eq!((avatar.2, avatar.3), (42., 42.));
        let inset = [
            avatar.0 - row.0,
            avatar.1 - row.1,
            row.1 + row.3 - avatar.1 - avatar.3,
        ];
        assert_eq!(inset, [0., 0.5, 0.5], "in the middle of the row");
        // The title keeps the row's gap after it.
        let title = place(cx, format!("bot-row-{id}-title"));
        assert_eq!(title.0 - avatar.0 - avatar.2, 7., "the title's gap");
    }
}

#[gpui_kit::test]
fn a_narrow_sidebar_cuts_the_title_before_the_face(cx: &mut TestAppContext) {
    let user = user();
    let name = "The keeper of every export and import";
    let id = made(&user, name, "pill", "blue", false);
    let (shell, cx) = window(&user, cx);
    // The narrower of the two sidebars.
    cx.simulate_resize(size(px(1000.), px(900.)));
    until(&shell, cx, "its row", |cx| present(cx, row_face_id(&id)));
    settle(&shell, cx);
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.layout()),
        flottille_window::shell::Layout::Medium
    );

    let row = place(cx, flottille_window::bots::bot_row_id(&id));
    let face = place(cx, row_face_id(&id));
    let title = place(cx, format!("bot-row-{id}-title"));
    assert_eq!((face.2, face.3), (50., 50.), "the face is whole");
    assert!(
        title.0 + title.2 <= row.0 + row.2,
        "the title is cut within the row: {title:?} in {row:?}"
    );
}

#[gpui_kit::test]
fn its_expression_follows_its_state(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", "dome", "blue", false);
    let other = made(&user, "Grace", "egg", "green", false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its face", |cx| present(cx, row_face_id(&id)));
    let says = |cx: &mut VisualTestContext, id: &str| label(cx, row_face_id(id));

    // At rest: awake.
    assert_eq!(says(cx, &id).as_deref(), Some("Awake"));

    // In a turn: busy; at rest again once it ends.
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    until(&shell, cx, "busy in its turn", |cx| {
        says(cx, &id).as_deref() == Some("Busy")
    });
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    until(&shell, cx, "its message not seen after its turn", |cx| {
        says(cx, &id).as_deref() == Some("Has a message for you")
    });

    // A question waits for the user: asking.
    user.call("bot.send", json!({"bot": id, "message": "ship it"}))
        .unwrap();
    until(&shell, cx, "asking while its question waits", |cx| {
        says(cx, &id).as_deref() == Some("Asking a question")
    });

    // Its process killed: error, until it comes back by itself.
    user.call("bot.send", json!({"bot": other, "message": "hello"}))
        .unwrap();
    // Its turn ended, not only its answer told: what it tells comes before the turn's end.
    until(&shell, cx, "the other's turn over", |cx| {
        let ended = user
            .call("agent.show", json!({"agent": other}))
            .is_ok_and(|shown| {
                shown["agent"]["state"] == "idle"
                    && shown["events"].as_array().is_some_and(|events| {
                        events.iter().any(|e| e["name"] == "agent.turn_ended")
                    })
            });
        ended && says(cx, &other).as_deref() == Some("Has a message for you")
    });
    let pid = user
        .received()
        .iter()
        .rev()
        .find(|record| record["started"] == true)
        .and_then(|record| record["pid"].as_i64())
        .unwrap();
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    until(&shell, cx, "an error once its agent died", |cx| {
        says(cx, &other).as_deref() == Some("Error")
    });

    // A state not read yet: loading.
    assert_eq!(
        flottille_window::bots::face_expression(""),
        Expression::Loading
    );
}

#[gpui_kit::test]
fn an_at_rest_bots_face_is_the_awake_expression(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", "dome", "blue", false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its face", |cx| present(cx, row_face_id(&id)));
    assert_eq!(bots(&user)[0]["state"], "at_rest");
    assert_eq!(label(cx, row_face_id(&id)).as_deref(), Some("Awake"));
    assert_eq!(
        flottille_window::bots::face_expression("awake"),
        Expression::Awake
    );
}

/// 16 ms of the window, its link quiet: how many frames it drew.
fn quiet_step(cx: &mut VisualTestContext) -> u64 {
    cx.update(|window, _| window.reset_layout_stats());
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    cx.update(|window, _| window.layout_stats().frames)
}

/// The steps of `blinks` where a blink began.
fn blink_starts(blinks: &[f32]) -> Vec<usize> {
    (1..blinks.len())
        .filter(|&i| blinks[i] > 0.0 && blinks[i - 1] == 0.0)
        .collect()
}

#[gpui_kit::test]
fn bots_at_rest_live_out_of_step_with_no_frame_between_their_events(cx: &mut TestAppContext) {
    let user = user();
    let ids = [
        made(&user, "Ada", "dome", "blue", false),
        made(&user, "Grace", "tall-pill", "teal", false),
    ];
    let (shell, cx) = window(&user, cx);
    for id in &ids {
        until(&shell, cx, "its face", |cx| present(cx, row_face_id(id)));
    }
    for _ in 0..4 {
        settle(&shell, cx);
    }
    cx.update(|window, _| window.activate_window());
    settle(&shell, cx);
    // Twenty seconds of two bots at rest, the window's link quiet: their faces blink, each at
    // its own times, and are drawn only while one of them moves.
    let before = renders(&shell, cx);
    let names = ids.clone().map(|id| {
        let ElementId::Name(name) = row_face_id(&id) else {
            unreachable!()
        };
        name
    });
    // Watched for longer than it is judged: what a frame belongs to may have begun before the
    // twenty seconds (a double blink lasts 40 steps, a glance 49) or show after them.
    const AROUND: usize = 64;
    const JUDGED: std::ops::Range<usize> = AROUND..AROUND + 1250;
    let (mut frames, mut blinks, mut drawn) = (
        Vec::new(),
        [Vec::new(), Vec::new()],
        [Vec::new(), Vec::new()],
    );
    for _ in 0..JUDGED.end + AROUND {
        frames.push(quiet_step(cx));
        for ((blink, built), name) in blinks.iter_mut().zip(drawn.iter_mut()).zip(&names) {
            blink.push(seen(format!("{name}-blink")).unwrap_or(0.0));
            built.push(seen(format!("{name}-builds")).unwrap_or(0.0));
        }
    }
    let starts = blinks.each_ref().map(|b| blink_starts(b));
    assert!(
        starts.iter().all(|s| s.len() >= 2),
        "each bot at rest blinks: {starts:?}"
    );
    assert_ne!(starts[0], starts[1], "two bots never in step");
    // The steps where a face is drawn otherwise than the step before: its lids, its eyes or its
    // head moved, by however little. Its tilt alone does not say it: a glance close to where the
    // eyes were hardly turns the head.
    let moves = drawn.each_ref().map(|built| {
        (1..built.len())
            .filter(|&i| built[i] != built[i - 1])
            .collect::<Vec<usize>>()
    });
    // A frame is of a move: few draw the same face again (where a move starts).
    let total: u64 = frames[JUDGED].iter().sum();
    let moved: usize = moves.iter().map(Vec::len).sum();
    assert!(
        total * 2 <= moved as u64 * 3,
        "{total} frames for {moved} moves"
    );
    // At rest each moves about a third of the time, by its acts and its blinks: a face that never
    // stopped would be drawn on each of the thirty ticks of a second.
    assert!(total > 0, "the faces live");
    assert!(total < 600 * 9 / 10, "{total} frames in twenty seconds");
    assert_eq!(
        renders(&shell, cx),
        before,
        "(shell, Bots section) not rendered again for a face"
    );
}

#[gpui_kit::test]
fn new_bot_and_its_settings_choose_a_head_and_a_colour_of_the_palette(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the Bots section", |cx| {
        present(cx, flottille_window::bots::new_bot_id())
    });
    click(&shell, cx, flottille_window::bots::new_bot_id());
    assert!(
        present(cx, "new-bot-look-kind-face"),
        "the look offers a face"
    );
    assert!(!present(cx, "new-bot-face-preview"), "none chosen yet");
    // The kind, a tile and the swatches, clicked.
    click(&shell, cx, "new-bot-look-kind-face");
    click(&shell, cx, "new-bot-face-head-hexagon");
    click(&shell, cx, "new-bot-face-colour-orange");
    assert!(present(cx, "new-bot-face-preview"), "the face chosen shows");
    assert_eq!(head_drawn("new-bot-face-preview".into()), Some("hexagon"));
    let orange = flottille_window::machines::shade("orange");
    let drawn = head_colour("new-bot-face-preview".into()).unwrap();
    assert!(near(drawn, orange), "in orange: {drawn:?}");
    click(&shell, cx, "new-bot-name");
    cx.simulate_input("Ada");
    settle(&shell, cx);
    click(&shell, cx, "new-bot-create");
    until(&shell, cx, "the bot made", |_| !bots(&user).is_empty());
    let made = bots(&user);
    assert_eq!(made[0]["look"], plain("hexagon", "orange"), "{}", made[0]);
    let id = made[0]["id"].as_str().unwrap().to_owned();
    until(&shell, cx, "its row", |cx| {
        present(cx, flottille_window::bots::bot_row_id(&id))
    });

    // Its settings open on its face, and change its head alone, clicked.
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(&id, window, cx)
    });
    until(&shell, cx, "the settings", |cx| {
        present(cx, "bot-settings-face")
    });
    settle(&shell, cx);
    assert_eq!(
        head_drawn("bot-settings-face-preview".into()),
        Some("hexagon")
    );
    click(&shell, cx, "bot-settings-face-head-pill");
    assert_eq!(head_drawn("bot-settings-face-preview".into()), Some("pill"));
    // The toast that said the bot was made has gone from over the buttons.
    until(&shell, cx, "the toast gone", |cx| !present(cx, "toast-1"));
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "the new head saved", |_| {
        bots(&user)[0]["look"] == plain("pill", "orange")
    });
}

#[gpui_kit::test]
fn new_bot_and_its_settings_turn_a_mouth_on_and_off_and_the_preview_shows_it(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    // The mouth is under the grids of the face.
    cx.simulate_resize(size(px(1280.), px(2400.)));
    until(&shell, cx, "the Bots section", |cx| {
        present(cx, flottille_window::bots::new_bot_id())
    });
    click(&shell, cx, flottille_window::bots::new_bot_id());
    assert!(
        !present(cx, "new-bot-mouth"),
        "no mouth to give without a face"
    );
    click(&shell, cx, "new-bot-look-kind-face");
    click(&shell, cx, "new-bot-face-head-dome");
    assert!(present(cx, "new-bot-mouth"), "the mouth, beside the head");
    assert_eq!(
        seen("new-bot-face-preview-mouth"),
        Some(0.0),
        "none by default"
    );
    click(&shell, cx, "new-bot-mouth");
    assert_eq!(
        seen("new-bot-face-preview-mouth"),
        Some(1.0),
        "the preview shows it, grown in"
    );
    click(&shell, cx, "new-bot-name");
    cx.simulate_input("Ada");
    settle(&shell, cx);
    click(&shell, cx, "new-bot-create");
    until(&shell, cx, "the bot made", |_| !bots(&user).is_empty());
    assert_eq!(bots(&user)[0]["look"], {
        let mut look = plain("dome", "blue");
        look["face"]["mouth"] = true.into();
        look
    });
    let id = bots(&user)[0]["id"].as_str().unwrap().to_owned();
    until(&shell, cx, "its row", |cx| {
        present(cx, flottille_window::bots::bot_row_id(&id))
    });

    // Its settings open with the mouth on, and turn it off.
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(&id, window, cx)
    });
    until(&shell, cx, "the settings", |cx| {
        present(cx, "bot-settings-face")
    });
    settle(&shell, cx);
    assert!(present(cx, "bot-settings-mouth"), "the mouth, on");
    assert_eq!(seen("bot-settings-face-preview-mouth"), Some(1.0));
    click(&shell, cx, "bot-settings-mouth");
    assert_eq!(
        seen("bot-settings-face-preview-mouth"),
        Some(0.0),
        "the preview's mouth leaves"
    );
    // The toast that said the bot was made has gone from over the buttons.
    until(&shell, cx, "the toast gone", |cx| !present(cx, "toast-1"));
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "the mouth off saved", |_| {
        bots(&user)[0]["look"] == plain("dome", "blue")
    });
}

/// A PNG of `side` px square, in the user's folder: its path.
fn png_file(user: &User, side: u32) -> std::path::PathBuf {
    let path = user.path(&format!("avatar-{side}.png"));
    image::RgbaImage::from_pixel(side, side, image::Rgba([79, 140, 247, 255]))
        .save(&path)
        .unwrap();
    path
}

#[gpui_kit::test]
fn a_picture_chosen_takes_the_place_of_a_face(cx: &mut TestAppContext) {
    let user = user();
    let picture = png_file(&user, 64);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the Bots section", |cx| {
        present(cx, flottille_window::bots::new_bot_id())
    });
    click(&shell, cx, flottille_window::bots::new_bot_id());
    click(&shell, cx, "new-bot-look-kind-face");
    click(&shell, cx, "new-bot-face-head-egg");
    assert!(present(cx, "new-bot-face-preview"));

    let dialog = shell.read_with(cx, |shell, _| shell.new_bot_dialog().clone());
    dialog.update(cx, |dialog, cx| dialog.take_picture(&picture, cx));
    settle(&shell, cx);
    let chosen = dialog.update(cx, |dialog, _| dialog.look().clone());
    assert_eq!(chosen.face, 0, "the face picker says none");
    assert!(!present(cx, "new-bot-face-preview"), "the face folded away");
    click(&shell, cx, "new-bot-name");
    cx.simulate_input("Ada");
    settle(&shell, cx);
    click(&shell, cx, "new-bot-create");
    until(&shell, cx, "the bot made", |_| !bots(&user).is_empty());
    assert_eq!(bots(&user)[0]["look"], json!({"picture": true}));
}

#[gpui_kit::test]
fn the_faces_the_daemon_keeps_are_the_windows(_: &mut TestAppContext) {
    use flottille_window::face::Part;
    let families = flottille_core::bot::face_families();
    assert_eq!(families.len(), Part::ALL.len());
    for (family, names) in families {
        let part = Part::of(family).unwrap_or_else(|| panic!("no part {family}"));
        assert_eq!(part.pieces(), names, "{family}, in the same order");
    }
    assert_eq!(
        flottille_window::machines::COLOURS.map(|(key, _, _)| key),
        flottille_core::bot::FACE_COLOURS,
        "the palette is the swatches"
    );
}

#[gpui_kit::test]
fn a_message_seen_takes_the_unread_face_away_in_its_row_and_on_its_page(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", "circle", "red", false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its face", |cx| present(cx, row_face_id(&id)));
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    until(&shell, cx, "a message waits for the user", |cx| {
        label(cx, row_face_id(&id)).as_deref() == Some("Has a message for you")
    });
    // Its page opened, in front: seen.
    click(&shell, cx, flottille_window::bots::bot_row_id(&id));
    until(&shell, cx, "awake once it is seen", |cx| {
        label(cx, row_face_id(&id)).as_deref() == Some("Awake")
            && label(cx, page_face_id(&id)).as_deref() == Some("Awake")
    });
}

#[gpui_kit::test]
fn a_face_that_dozes_changes_alone_and_reads_nothing_again(cx: &mut TestAppContext) {
    let user = set_up(User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1"));
    let id = made(&user, "Ada", "circle", "red", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its page", |cx| present(cx, page_face_id(&id)));
    let reads = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            shell
                .seen()
                .snapshots
                .load(std::sync::atomic::Ordering::SeqCst)
        })
    };
    let both = |cx: &mut VisualTestContext, said: &str| {
        [row_face_id(&id), page_face_id(&id)]
            .into_iter()
            .all(|face| label(cx, face).as_deref() == Some(said))
    };
    until(&shell, cx, "awake", |cx| both(cx, "Awake"));
    for _ in 0..4 {
        settle(&shell, cx);
    }
    let before = reads(cx);
    user.call("test.advance", json!({"ms": 11 * 60_000}))
        .unwrap();
    until(&shell, cx, "asleep", |cx| both(cx, "Asleep"));
    settle(&shell, cx);
    assert_eq!(reads(cx), before, "no read of the shell for a face");
}

#[gpui_kit::test]
fn a_reaction_plays_on_each_face_of_its_bot(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", "circle", "red", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its page", |cx| present(cx, page_face_id(&id)));
    let shows = |face: ElementId| {
        let ElementId::Name(name) = face else {
            unreachable!()
        };
        seen(format!("{name}-shows")).map(|at| Expression::ALL[at as usize])
    };
    let opened = user.received_requests("session/new").len();
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = common::mcp::server_of(&user, opened);
    until(&shell, cx, "at rest", |_| {
        bots(&user)[0]["state"] == "at_rest"
    });
    let mcp = common::mcp::Mcp::initialize(&url, &authorization);
    let added = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "Fix the login"}),
    );
    let task: u64 = added.text["Task ".len()..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let done = mcp.call(
        "bot_task",
        json!({"action": "update", "task": task, "state": "done",
            "proof": "https://forge.example/app/pull/7"}),
    );
    assert!(!done.error, "{}", done.text);
    until(&shell, cx, "done on its row and its page", |_| {
        shows(row_face_id(&id)) == Some(Expression::Done)
            && shows(page_face_id(&id)) == Some(Expression::Done)
    });
    until(&shell, cx, "then its state again", |_| {
        shows(row_face_id(&id)) != Some(Expression::Done)
            && shows(page_face_id(&id)) != Some(Expression::Done)
    });
}

#[gpui_kit::test]
fn the_page_header_asks_while_a_question_of_its_bot_waits(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", "circle", "red", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its page", |cx| present(cx, page_face_id(&id)));
    assert_eq!(label(cx, page_face_id(&id)).as_deref(), Some("Awake"));
    user.call("bot.send", json!({"bot": id, "message": "ship it"}))
        .unwrap();
    until(&shell, cx, "its page's face asking", |cx| {
        label(cx, page_face_id(&id)).as_deref() == Some("Asking a question")
    });
}

/// How many times the shell and its Bots section were rendered.
fn renders(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (usize, usize) {
    shell.read_with(cx, |shell, cx| {
        (shell.renders(), shell.bots_section().read(cx).renders())
    })
}

/// What the face `id` was last drawn at: its blink, its tilt whatever its size (`gain`, how much
/// its size turns the head), how far its change is, and the expression it shows.
fn moment(id: ElementId, gain: f32) -> [f32; 4] {
    let ElementId::Name(name) = id else {
        unreachable!()
    };
    let read = |part: &str| seen(format!("{name}{part}")).expect("the face was drawn");
    [
        read("-blink"),
        read("-tilt") / gain,
        read(""),
        read("-shows"),
    ]
}

/// The bot's face in its row (50 px) and on its page (40 px).
fn both_moments(id: &str) -> [[f32; 4]; 2] {
    // How much each size turns the head (`gain` of `flottille-face`'s `model.rs`).
    [moment(row_face_id(id), 1.0), moment(page_face_id(id), 1.04)]
}

/// Whether two moments are one, but for the rounding of a size.
fn same(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
}

/// A minute of the bot `id`'s two faces, drawn the same at each step; how many steps they moved.
fn a_minute_together(id: &str, cx: &mut VisualTestContext) -> usize {
    let mut last = both_moments(id)[0];
    let mut moved = 0;
    for step in 0..3750 {
        quiet_step(cx);
        let [row, page] = both_moments(id);
        assert!(same(row, page), "step {step}: {row:?} and {page:?}");
        moved += usize::from(!same(row, last));
        last = row;
    }
    moved
}

#[gpui_kit::test]
fn the_faces_of_one_bot_do_the_same_at_the_same_moment(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", "dome", "blue", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its two faces", |cx| {
        present(cx, row_face_id(&id)) && present(cx, page_face_id(&id))
    });
    cx.update(|window, _| window.activate_window());
    for _ in 0..4 {
        settle(&shell, cx);
    }
    assert!(a_minute_together(&id, cx) > 100, "they live");

    // Its turn begins: both change together, from the first step of it to its end.
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let busy = Expression::ALL
        .iter()
        .position(|e| *e == Expression::Busy)
        .unwrap() as f32;
    until(&shell, cx, "busy", |_| {
        let [row, page] = both_moments(&id);
        assert!(same(row, page), "{row:?} and {page:?}");
        row[3] == busy
    });
    assert!(a_minute_together(&id, cx) > 600, "they talk to themselves");
}

#[gpui_kit::test]
fn a_face_that_comes_into_sight_joins_the_others_of_its_bot(cx: &mut TestAppContext) {
    let user = user();
    made(&user, "Grace", "tall-pill", "teal", true);
    let id = made(&user, "Ada", "dome", "blue", false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| present(cx, row_face_id(&id)));
    cx.update(|window, _| window.activate_window());
    for _ in 0..4 {
        settle(&shell, cx);
    }
    for _ in 0..1250 {
        quiet_step(cx);
    }
    // Its page opens: its face there is in the middle of what the row's does.
    click(&shell, cx, flottille_window::bots::bot_row_id(&id));
    until(&shell, cx, "its page", |cx| present(cx, page_face_id(&id)));
    let [row, page] = both_moments(&id);
    assert!(
        same(row, page),
        "from its first frame: {row:?} and {page:?}"
    );
    for _ in 0..4 {
        settle(&shell, cx);
    }
    assert!(a_minute_together(&id, cx) > 100, "they live");
}

#[gpui_kit::test]
fn two_bots_in_one_state_do_not_move_together(cx: &mut TestAppContext) {
    let user = user();
    let ids = [
        made(&user, "Ada", "dome", "blue", false),
        made(&user, "Grace", "dome", "blue", false),
    ];
    let (shell, cx) = window(&user, cx);
    for id in &ids {
        until(&shell, cx, "its face", |cx| present(cx, row_face_id(id)));
    }
    cx.update(|window, _| window.activate_window());
    for _ in 0..4 {
        settle(&shell, cx);
    }
    let mut blinks = [Vec::new(), Vec::new()];
    for _ in 0..3750 {
        quiet_step(cx);
        for (blinks, id) in blinks.iter_mut().zip(&ids) {
            blinks.push(moment(row_face_id(id), 1.058)[0]);
        }
    }
    let starts = blinks.each_ref().map(|blinks| blink_starts(blinks));
    assert!(
        starts.iter().all(|starts| starts.len() > 5),
        "each blinks: {starts:?}"
    );
    assert_ne!(starts[0], starts[1], "each at its own times");
}

#[gpui_kit::test]
fn a_sidebar_of_busy_faces_redraws_them_alone(cx: &mut TestAppContext) {
    let user = user();
    let ids = [
        made(&user, "Ada", "dome", "blue", false),
        made(&user, "Grace", "tall-pill", "teal", false),
        made(&user, "Linus", "tv", "orange", false),
    ];
    // Each in a turn that holds.
    for id in &ids {
        user.call("bot.send", json!({"bot": id, "message": "hello"}))
            .unwrap();
    }
    let (shell, cx) = window(&user, cx);
    for id in &ids {
        until(&shell, cx, "busy", |cx| {
            label(cx, row_face_id(id)).as_deref() == Some("Busy")
        });
    }
    for _ in 0..4 {
        settle(&shell, cx);
    }
    // Ten seconds of faces that talk to themselves, the window's link quiet: frames for them, and
    // neither the shell nor the section around them rendered again. They move nearly all the time
    // (92 % at 36 px in the prototype), so three of them are drawn on nearly every tick.
    let before = renders(&shell, cx);
    let mut frames = 0;
    let mut blinks = [0.0f32; 3];
    for _ in 0..625 {
        frames += quiet_step(cx);
        for (blink, id) in blinks.iter_mut().zip(&ids) {
            let ElementId::Name(name) = row_face_id(id) else {
                unreachable!()
            };
            *blink = blink.max(seen(format!("{name}-blink")).unwrap_or(0.0));
        }
    }
    assert!(
        blinks.iter().all(|b| *b > 0.5),
        "each face blinked: {blinks:?}"
    );
    assert!(frames > 0, "the faces live");
    assert_eq!(
        renders(&shell, cx),
        before,
        "(shell, Bots section) not rendered again for a face"
    );
}

fn pick_custom(shell: &Entity<Shell>, cx: &mut VisualTestContext, scope: &str, hex: &str) {
    click(shell, cx, format!("{scope}-colour-custom"));
    assert!(
        present(cx, format!("{scope}-colour-picker-hex-input")),
        "the custom swatch opens its picker"
    );
    click(shell, cx, format!("{scope}-colour-picker-hex-input"));
    cx.update(|window, cx| window.press("ctrl-a", cx));
    cx.update(|window, cx| window.input(hex, cx));
    settle(shell, cx);
    cx.update(|window, cx| window.press("escape", cx));
    settle(shell, cx);
}

fn chosen(cx: &mut VisualTestContext, id: &str) -> Option<bool> {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id).and_then(|found| found.selected()))
}

#[gpui_kit::test]
fn new_bot_and_its_settings_pick_a_custom_colour_for_a_face(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the Bots section", |cx| {
        present(cx, flottille_window::bots::new_bot_id())
    });
    click(&shell, cx, flottille_window::bots::new_bot_id());
    click(&shell, cx, "new-bot-look-kind-face");
    click(&shell, cx, "new-bot-face-head-egg");
    pick_custom(&shell, cx, "new-bot-face", "#12ab34");
    assert_eq!(chosen(cx, "new-bot-face-colour-custom"), Some(true));
    assert_eq!(chosen(cx, "new-bot-face-colour-blue"), Some(false));
    // The preview takes the colour's shade by the face's rule (too dark: lifted).
    let shade = flottille_window::bots::face_shade("#12ab34");
    assert!(
        !near(shade, gpui_design_system::color::hex(0x12ab34)),
        "#12ab34 is lifted by the rule"
    );
    let drawn = head_colour("new-bot-face-preview".into()).unwrap();
    assert!(near(drawn, shade), "{drawn:?} is {shade:?}");
    click(&shell, cx, "new-bot-name");
    cx.simulate_input("Ada");
    settle(&shell, cx);
    click(&shell, cx, "new-bot-create");
    until(&shell, cx, "the bot made", |_| !bots(&user).is_empty());
    assert_eq!(
        bots(&user)[0]["look"],
        plain("egg", "#12ab34"),
        "the hex is kept"
    );
    let id = bots(&user)[0]["id"].as_str().unwrap().to_owned();
    until(&shell, cx, "its row", |cx| present(cx, row_face_id(&id)));
    let drawn = head_colour(row_face_id(&id)).unwrap();
    assert!(near(drawn, shade), "its row: {drawn:?}");

    // Its settings open on the custom colour, and pick another.
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(&id, window, cx)
    });
    until(&shell, cx, "the settings", |cx| {
        present(cx, "bot-settings-face-colour-custom")
    });
    settle(&shell, cx);
    assert_eq!(chosen(cx, "bot-settings-face-colour-custom"), Some(true));
    until(&shell, cx, "the toast gone", |cx| !present(cx, "toast-1"));
    pick_custom(&shell, cx, "bot-settings-face", "#a0c4ff");
    let shade = flottille_window::bots::face_shade("#a0c4ff");
    let drawn = head_colour("bot-settings-face-preview".into()).unwrap();
    assert!(near(drawn, shade), "{drawn:?} is {shade:?}");
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "the new colour saved", |_| {
        bots(&user)[0]["look"] == plain("egg", "#a0c4ff")
    });
}

#[gpui_kit::test]
fn a_plain_colour_look_takes_a_custom_colour(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the Bots section", |cx| {
        present(cx, flottille_window::bots::new_bot_id())
    });
    click(&shell, cx, flottille_window::bots::new_bot_id());
    pick_custom(&shell, cx, "new-bot", "#7a3e9d");
    assert_eq!(chosen(cx, "new-bot-colour-custom"), Some(true));
    // A colour of the palette chosen: the custom one is not, and still holds its colour.
    click(&shell, cx, "new-bot-colour-teal");
    assert_eq!(chosen(cx, "new-bot-colour-custom"), Some(false));
    let held = gpui_design_system::seen::colour("new-bot-colour-custom-fill").unwrap();
    assert!(
        near(held, gpui_design_system::color::hex(0x7a3e9d)),
        "the custom swatch keeps #7a3e9d: {held:?}"
    );
    // A click on it chooses it again, and that is the look made.
    click(&shell, cx, "new-bot-colour-custom");
    cx.update(|window, cx| window.press("escape", cx));
    settle(&shell, cx);
    assert_eq!(chosen(cx, "new-bot-colour-custom"), Some(true));
    assert_eq!(chosen(cx, "new-bot-colour-teal"), Some(false));
    click(&shell, cx, "new-bot-name");
    cx.simulate_input("Ada");
    settle(&shell, cx);
    click(&shell, cx, "new-bot-create");
    until(&shell, cx, "the bot made", |_| !bots(&user).is_empty());
    assert_eq!(bots(&user)[0]["look"], json!({"colour": "#7a3e9d"}));
    let id = bots(&user)[0]["id"].as_str().unwrap().to_owned();
    until(&shell, cx, "its row", |cx| {
        present(cx, flottille_window::bots::bot_row_id(&id))
    });
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(&id, window, cx)
    });
    until(&shell, cx, "the settings", |cx| {
        present(cx, "bot-settings-colour-custom")
    });
    settle(&shell, cx);
    assert_eq!(chosen(cx, "bot-settings-colour-custom"), Some(true));
    // A colour of the palette chosen again: the custom one is not, and the look is the palette's.
    click(&shell, cx, "bot-settings-colour-teal");
    assert_eq!(chosen(cx, "bot-settings-colour-custom"), Some(false));
    until(&shell, cx, "the toast gone", |cx| !present(cx, "toast-1"));
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "the palette's colour saved", |_| {
        bots(&user)[0]["look"] == json!({"colour": "#39c5bb"})
    });
}

#[gpui_kit::test]
fn a_face_of_a_free_colour_draws_its_rules_shade_in_light_and_dark_themes(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", "egg", "#1a1a2e", false);
    let (shell, cx) = window(&user, cx);
    let shade = flottille_window::bots::face_shade("#1a1a2e");
    for shade_of_theme in ["dark", "light"] {
        user.call(
            "appearance.set",
            json!({"theme": "flottille", "shade": shade_of_theme}),
        )
        .unwrap();
        until(&shell, cx, "its row", |cx| present(cx, row_face_id(&id)));
        settle(&shell, cx);
        let drawn = head_colour(row_face_id(&id)).unwrap();
        assert!(
            near(drawn, shade),
            "{shade_of_theme}: {drawn:?} is {shade:?}"
        );
        let lightness = drawn.l;
        assert!(
            (0.44..=0.73).contains(&lightness),
            "{shade_of_theme}: a near-black colour is lifted to the palette's band: {lightness}"
        );
    }
}

#[gpui_kit::test]
fn an_icon_takes_a_custom_colour_in_the_rules_shade(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the Bots section", |cx| {
        present(cx, flottille_window::bots::new_bot_id())
    });
    click(&shell, cx, flottille_window::bots::new_bot_id());
    click(&shell, cx, "new-bot-look-kind-icon");
    pick_custom(&shell, cx, "new-bot", "#0a1f44");
    assert_eq!(chosen(cx, "new-bot-colour-custom"), Some(true));
    click(&shell, cx, "new-bot-name");
    cx.simulate_input("Ada");
    settle(&shell, cx);
    click(&shell, cx, "new-bot-create");
    until(&shell, cx, "the bot made", |_| !bots(&user).is_empty());
    assert_eq!(
        bots(&user)[0]["look"]["icon"]["colour"],
        json!("#0a1f44"),
        "{}",
        bots(&user)[0]
    );
}

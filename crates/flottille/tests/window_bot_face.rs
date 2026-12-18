//! A face as a bot's look (#2026, `docs/bots.md`, "Its settings"): one of ten heads in a colour of
//! Flottille's palette, drawn by the window's own face, whose expression follows the bot's state:
//! asleep at rest, thinking in a turn, asking while a question waits, offline. Still in the
//! sidebar's rows, at 22 px, alive on its page's header; chosen in New bot and in its settings;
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
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Reading."}, {"hold": "release"}, {"say": "Done."}]},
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
    Some(flottille_core::bot::FACE_HEADS[at as usize])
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
    let id = made(&user, "Ada", "cloud", "teal", true);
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
        assert_eq!(head_drawn(face.clone()), Some("cloud"), "{face:?}");
        let drawn = head_colour(face.clone()).expect("a head painted");
        assert!(near(drawn, teal), "{face:?} in teal: {drawn:?}");
    }
    assert_eq!(side(cx, row_face_id(&id)), 22.0, "22 px in its row");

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

#[gpui_kit::test]
fn its_expression_follows_its_state(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", "dome", "blue", false);
    let other = made(&user, "Grace", "bean", "green", false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its face", |cx| present(cx, row_face_id(&id)));
    let says = |cx: &mut VisualTestContext, id: &str| label(cx, row_face_id(id));

    // At rest: asleep.
    assert_eq!(says(cx, &id).as_deref(), Some("Asleep"));

    // In a turn: thinking; at rest again once it ends.
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    until(&shell, cx, "thinking in its turn", |cx| {
        says(cx, &id).as_deref() == Some("Thinking")
    });
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    until(&shell, cx, "asleep after its turn", |cx| {
        says(cx, &id).as_deref() == Some("Asleep")
    });

    // A question waits for the user: asking.
    user.call("bot.send", json!({"bot": id, "message": "ship it"}))
        .unwrap();
    until(&shell, cx, "asking while its question waits", |cx| {
        says(cx, &id).as_deref() == Some("Asking a question")
    });

    // Its process killed: offline, until it comes back by itself.
    user.call("bot.send", json!({"bot": other, "message": "hello"}))
        .unwrap();
    until(&shell, cx, "the other's turn over", |cx| {
        let answered = user
            .call("agent.show", json!({"agent": other}))
            .is_ok_and(|shown| shown.to_string().contains("Done."));
        answered && says(cx, &other).as_deref() == Some("Asleep")
    });
    let pid = user
        .received()
        .iter()
        .rev()
        .find(|record| record["started"] == true)
        .and_then(|record| record["pid"].as_i64())
        .unwrap();
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    until(&shell, cx, "offline once its agent died", |cx| {
        says(cx, &other).as_deref() == Some("Offline")
    });

    // A state not read yet: loading.
    assert_eq!(
        flottille_window::bots::face_expression("", false),
        Expression::Loading
    );
}

#[gpui_kit::test]
fn the_sidebar_is_at_rest_when_no_bot_changes(cx: &mut TestAppContext) {
    let user = user();
    let ids = [
        made(&user, "Ada", "dome", "blue", false),
        made(&user, "Grace", "cloud", "teal", false),
        made(&user, "Linus", "tv", "orange", false),
    ];
    let (shell, cx) = window(&user, cx);
    for id in &ids {
        until(&shell, cx, "its face", |cx| present(cx, row_face_id(id)));
    }
    settle(&shell, cx);
    for _ in 0..3 {
        settle(&shell, cx);
    }
    let mut asked = 0;
    for _ in 0..120 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        asked += cx.update(|window, cx| window.simulate_next_frame(cx));
    }
    assert_eq!(asked, 0, "no frame while no bot changes");
}

#[gpui_kit::test]
fn new_bot_and_its_settings_choose_a_head_and_a_colour_of_the_palette(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the Bots section", |cx| {
        present(cx, flottille_window::bots::new_bot_id())
    });
    click(&shell, cx, flottille_window::bots::new_bot_id());
    assert!(present(cx, "new-bot-face"), "the look offers a face");
    assert!(!present(cx, "new-bot-face-preview"), "none chosen yet");
    let dialog = shell.read_with(cx, |shell, _| shell.new_bot_dialog().clone());
    dialog.update(cx, |dialog, cx| {
        dialog.choose_face("hexagon", cx);
        dialog.choose_colour("orange", cx);
    });
    settle(&shell, cx);
    assert!(present(cx, "new-bot-face-preview"), "the face chosen shows");
    click(&shell, cx, "new-bot-name");
    cx.simulate_input("Ada");
    settle(&shell, cx);
    click(&shell, cx, "new-bot-create");
    until(&shell, cx, "the bot made", |_| !bots(&user).is_empty());
    let made = bots(&user);
    assert_eq!(
        made[0]["look"],
        json!({"face": {"head": "hexagon", "colour": "orange"}}),
        "{}",
        made[0]
    );
    let id = made[0]["id"].as_str().unwrap().to_owned();
    until(&shell, cx, "its row", |cx| {
        present(cx, flottille_window::bots::bot_row_id(&id))
    });

    // Its settings open on its face, and change its head alone.
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(&id, window, cx)
    });
    until(&shell, cx, "the settings", |cx| {
        shell.read_with(cx, |shell, cx| {
            shell.bot_settings_dialog().read(cx).is_open()
        })
    });
    settle(&shell, cx);
    let settings = shell.read_with(cx, |shell, _| shell.bot_settings_dialog().clone());
    let chosen = settings.update(cx, |settings, _| settings.look().clone());
    assert_eq!(
        (chosen.face, chosen.colour),
        (5, 2),
        "its settings open on its hexagon, in orange"
    );
    settings.update(cx, |settings, cx| settings.choose_face("pill", cx));
    settle(&shell, cx);
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "the new head saved", |_| {
        bots(&user)[0]["look"] == json!({"face": {"head": "pill", "colour": "orange"}})
    });
}

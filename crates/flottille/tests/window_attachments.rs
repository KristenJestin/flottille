//! The scenarios of #2120 in the window: the attachments of a message are one strip above the
//! field, scrolled sideways, whatever their number. On GPUI's test platform in front of a real
//! daemon whose agent is the fake ACP agent, with a throwaway user. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use flottille_window::session::Reply;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, Bounds, Entity, Image, ImageFormat, Pixels, Role, ScrollDelta, TestAppContext,
    VisualTestContext, point, px, size,
};
use serde_json::json;

/// The most a message carries.
const MOST: usize = 20;
const HEIGHT: f32 = 800.;

fn png() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_fn(8, 8, |x, y| {
        image::Rgb([(x * 30) as u8, (y * 30) as u8, 90])
    })
    .write_to(&mut out, image::ImageFormat::Png)
    .unwrap();
    out.into_inner()
}

/// A user with a session at rest in a throwaway project, whose agent takes images.
fn user() -> (User, String) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true, "turns": []}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/atlas");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "atlas\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "atlas"}))
        .unwrap();
    let answer = user
        .call(
            "agent.start",
            json!({"project": "atlas", "message": "hello"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let deadline = Instant::now() + Duration::from_secs(20);
    while user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] != "idle" {
        assert!(Instant::now() < deadline, "the first turn never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
    (user, id)
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        frame(cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// One frame of the window's clock.
fn frame(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

/// Lets every motion end.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..90 {
        frame(cx);
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

/// The session's composer, in a window under the kit's root, which moves the focus with Tab as
/// the real window's does.
fn composer<'a>(
    user: &User,
    lead: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Reply>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: Connect = Arc::new(user.connector());
    let mut built = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(|cx| Shell::new_polled(connect, window, cx));
        built = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    let shell = built.unwrap();
    cx.simulate_resize(size(px(1000.), px(HEIGHT)));
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(lead)).is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click(session_id(lead), cx));
    until(&shell, cx, "the session's composer is shown", |cx| {
        shell.read_with(cx, |s, _| s.reply_of(lead).is_some())
            && cx.update(|window, _| window.try_find("reply-field").is_some())
    });
    settle(cx);
    let reply = shell.read_with(cx, |s, _| s.reply_of(lead).cloned());
    (reply.unwrap(), cx)
}

fn attach(reply: &Entity<Reply>, count: usize, cx: &mut VisualTestContext) {
    for _ in 0..count {
        reply.update_in(cx, |reply, _, cx| {
            reply.attach(Image::from_bytes(ImageFormat::Png, png()), cx)
        });
    }
}

fn attached(reply: &Entity<Reply>, cx: &mut VisualTestContext) -> usize {
    reply.read_with(cx, |reply, _| reply.attachments().len())
}

fn bounds(id: &str, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.update(|window, _| window.find(id.to_owned()).bounds())
}

/// The thumbnail `at` is whole inside the strip.
fn in_sight(at: usize, cx: &mut VisualTestContext) -> bool {
    let strip = bounds("attachments", cx);
    let thumb = bounds(&format!("attachment-{at}"), cx);
    strip.left() <= thumb.left() && thumb.right() <= strip.right()
}

#[gpui_kit::test]
fn twenty_attachments_are_one_row_and_the_field_and_send_stay_in_sight(cx: &mut TestAppContext) {
    let (user, lead) = user();
    let (reply, cx) = composer(&user, &lead, cx);
    attach(&reply, 1, cx);
    settle(cx);
    let one = bounds("attachments", cx).size.height;

    for count in [9, MOST] {
        attach(&reply, count - attached(&reply, cx), cx);
        for _ in 0..30 {
            frame(cx);
            assert_eq!(
                bounds("attachments", cx).size.height,
                one,
                "{count} take the row one takes"
            );
        }
        settle(cx);
        assert_eq!(attached(&reply, cx), count);
        let row = bounds("attachment-0", cx).top();
        for at in 0..count {
            assert_eq!(bounds(&format!("attachment-{at}"), cx).top(), row, "{at}");
        }
        // Their chips say `Image 12` and no more: they fill a few lines of the field, not ten.
        let field = bounds("reply-field", cx).size.height;
        assert!(field <= px(120.), "{count} take {field:?} of the field");
        let (strip, field) = (bounds("attachments", cx), bounds("reply-field", cx));
        assert!(strip.bottom() <= field.top(), "above the field");
        assert!(field.bottom() <= px(HEIGHT), "the field is in sight");
        assert!(bounds("reply-send", cx).bottom() <= px(HEIGHT));
    }
}

#[gpui_kit::test]
fn the_strip_scrolls_to_what_is_attached_and_the_wheel_brings_the_first_back(
    cx: &mut TestAppContext,
) {
    let (user, lead) = user();
    let (reply, cx) = composer(&user, &lead, cx);
    attach(&reply, MOST - 1, cx);
    settle(cx);
    assert!(in_sight(MOST - 2, cx), "the last attached is in sight");
    assert!(!in_sight(0, cx), "the first is scrolled away");

    // Scrolled back, then one more: the strip glides to it.
    let wheel = |by: f32, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.scroll(
                "attachments",
                ScrollDelta::Pixels(point(px(0.), px(by))),
                cx,
            )
        });
        settle(cx);
    };
    wheel(3000., cx);
    assert!(in_sight(0, cx), "a mouse's wheel reaches the first");
    let before = bounds("attachment-0", cx).left();
    attach(&reply, 1, cx);
    let mut lefts = Vec::new();
    for _ in 0..40 {
        frame(cx);
        lefts.push(bounds("attachment-0", cx).left());
    }
    settle(cx);
    let after = bounds("attachment-0", cx).left();
    assert!(in_sight(MOST - 1, cx), "the new one is scrolled to");
    assert!(
        lefts.iter().any(|&left| after < left && left < before),
        "it glides: {before:?} to {after:?} by {lefts:?}"
    );
    wheel(3000., cx);
    wheel(-3000., cx);
    assert!(in_sight(MOST - 1, cx), "and the wheel reaches the last");
}

#[gpui_kit::test]
fn a_new_attachment_is_scrolled_to_when_a_frame_is_slow_to_come(cx: &mut TestAppContext) {
    let (user, lead) = user();
    let (reply, cx) = composer(&user, &lead, cx);
    attach(&reply, 9, cx);
    settle(cx);
    // Many pictures at once: the frame after the first takes longer than any motion.
    attach(&reply, MOST - 9, cx);
    for _ in 0..3 {
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(500));
    }
    settle(cx);
    assert!(in_sight(MOST - 1, cx), "the last attached is in sight");
}

#[gpui_kit::test]
fn removing_an_attachment_slides_the_others(cx: &mut TestAppContext) {
    let (user, lead) = user();
    let (reply, cx) = composer(&user, &lead, cx);
    attach(&reply, 3, cx);
    settle(cx);
    let (first, second) = (
        bounds("attachment-0", cx).left(),
        bounds("attachment-1", cx).left(),
    );
    cx.update(|window, cx| window.click("attachment-remove-0", cx));
    let mut lefts = Vec::new();
    for _ in 0..30 {
        frame(cx);
        lefts.push(bounds("attachment-0", cx).left());
    }
    assert!(
        lefts.iter().any(|&left| first < left && left < second),
        "it slides: {second:?} to {first:?} by {lefts:?}"
    );
    settle(cx);
    assert_eq!(bounds("attachment-0", cx).left(), first);
    assert_eq!(attached(&reply, cx), 2);
}

#[gpui_kit::test]
fn the_keys_reach_open_and_remove_every_attachment(cx: &mut TestAppContext) {
    let (user, lead) = user();
    let (reply, cx) = composer(&user, &lead, cx);
    attach(&reply, MOST, cx);
    settle(cx);
    cx.update(|window, cx| window.click("reply-field", cx));

    // From the field, back over the strip: the last one first.
    let press = |key: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.press(key, cx));
        settle(cx);
    };
    press("shift-tab", cx);
    press("delete", cx);
    assert_eq!(attached(&reply, cx), MOST - 1, "Delete removes it");
    // The focus is on the one before it: each step back shows the next, to the first.
    for at in (0..MOST - 2).rev() {
        press("shift-tab", cx);
        assert!(in_sight(at, cx), "{at} is brought into sight");
    }
    assert!(cx.update(|window, _| window.try_find("picture-modal").is_none()));
    press("enter", cx);
    assert!(
        cx.update(|window, _| window.try_find("picture-modal").is_some()),
        "Enter opens it large"
    );
}

#[gpui_kit::test]
fn the_last_attachment_removed_by_the_keys_gives_the_focus_back_to_the_field(
    cx: &mut TestAppContext,
) {
    let (user, lead) = user();
    let (reply, cx) = composer(&user, &lead, cx);
    attach(&reply, 2, cx);
    settle(cx);
    cx.update(|window, cx| window.click("reply-field", cx));
    for key in ["shift-tab", "delete", "delete"] {
        cx.update(|window, cx| window.press(key, cx));
        settle(cx);
    }
    assert_eq!(attached(&reply, cx), 0);
    cx.simulate_input("typed at once");
    let text = reply.read_with(cx, |reply, cx| reply.field().read(cx).value().to_string());
    assert!(text.contains("typed at once"), "{text:?}");
}

fn press(key: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.press(key, cx));
    settle(cx);
}

fn click(id: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click(id.to_owned(), cx));
    settle(cx);
}

fn picture_open(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.try_find("picture-modal").is_some())
}

fn text(reply: &Entity<Reply>, cx: &mut VisualTestContext) -> String {
    reply.read_with(cx, |reply, cx| reply.field().read(cx).value().to_string())
}

#[gpui_kit::test]
fn closing_the_large_picture_gives_the_focus_back_to_what_had_it(cx: &mut TestAppContext) {
    let (user, lead) = user();
    let (reply, cx) = composer(&user, &lead, cx);
    attach(&reply, 3, cx);
    settle(cx);
    click("reply-field", cx);

    // From the keys: the thumbnail it was opened from.
    press("shift-tab", cx);
    press("enter", cx);
    assert!(picture_open(cx));
    press("escape", cx);
    assert!(!picture_open(cx));
    // Delete is that thumbnail's: it has the focus again.
    let before = reply.read_with(cx, |reply, _| reply.attachments());
    press("delete", cx);
    let after = reply.read_with(cx, |reply, _| reply.attachments());
    assert_eq!(after.len(), 2, "Enter then Escape");
    assert!(after.iter().zip(&before).all(|(a, b)| Arc::ptr_eq(a, b)));

    // From the mouse: the field, whose text goes on.
    click("reply-field", cx);
    click("attachment-0", cx);
    assert!(picture_open(cx));
    press("escape", cx);
    assert!(!picture_open(cx));
    cx.simulate_input("typed at once");
    assert!(text(&reply, cx).contains("typed at once"));
}

#[gpui_kit::test]
fn the_focus_of_a_thumbnail_removed_by_its_button_goes_to_its_neighbour(cx: &mut TestAppContext) {
    let (user, lead) = user();
    let (reply, cx) = composer(&user, &lead, cx);
    attach(&reply, 2, cx);
    settle(cx);
    click("reply-field", cx);
    press("shift-tab", cx);
    click("attachment-remove-1", cx);
    assert_eq!(attached(&reply, cx), 1);
    // Delete is the neighbour's: it has the focus.
    press("delete", cx);
    assert_eq!(attached(&reply, cx), 0, "the one before the last");
    cx.simulate_input("typed at once");
    assert!(text(&reply, cx).contains("typed at once"), "then the field");
}

#[gpui_kit::test]
fn a_new_thumbnail_unfolds_from_nothing_and_the_ones_after_it_slide(cx: &mut TestAppContext) {
    let (user, lead) = user();
    let (reply, cx) = composer(&user, &lead, cx);
    attach(&reply, 2, cx);
    settle(cx);
    let (first, second) = (
        bounds("attachment-0", cx).left(),
        bounds("attachment-1", cx).left(),
    );
    // The caret before both chips: the new picture is the first, the others go after it.
    click("reply-field", cx);
    press("ctrl-home", cx);
    attach(&reply, 1, cx);
    let mut lefts = Vec::new();
    for _ in 0..40 {
        frame(cx);
        if cx.update(|window, _| window.try_find("attachment-2").is_some()) {
            lefts.push(bounds("attachment-1", cx).left());
        }
    }
    settle(cx);
    assert_eq!(bounds("attachment-1", cx).left(), second);
    assert!(
        lefts.first().is_some_and(|&left| left < first + px(20.)),
        "from nothing: {lefts:?}"
    );
    assert!(
        lefts.iter().any(|&left| first < left && left < second),
        "what is after it slides: {first:?} to {second:?} by {lefts:?}"
    );
    assert!(lefts.windows(2).all(|pair| pair[0] <= pair[1]), "{lefts:?}");
}

#[gpui_kit::test]
fn a_thumbnail_says_its_role_and_its_name_and_its_size_under_it_and_in_its_tooltip(
    cx: &mut TestAppContext,
) {
    let (user, lead) = user();
    let (reply, cx) = composer(&user, &lead, cx);
    attach(&reply, 1, cx);
    settle(cx);
    for (id, name) in [
        ("attachment-0", "Open image 1"),
        ("attachment-remove-0", "Remove the picture"),
    ] {
        let (role, label) = cx.update(|window, _| {
            let found = window.find(id);
            (found.role(), found.label().map(str::to_owned))
        });
        assert_eq!(role, Some(Role::Button), "{id}");
        assert_eq!(label.as_deref(), Some(name));
    }
    let (thumb, tile) = (bounds("attachment-0", cx), bounds("attachment-tile-0", cx));
    assert!(
        tile.size.height > thumb.size.height + px(20.),
        "two lines under it"
    );
    cx.update(|window, cx| window.hover("attachment-0", cx));
    settle(cx);
    assert!(
        cx.update(|window, _| window.try_find("attachment-tile-0-tooltip").is_some()),
        "its tooltip"
    );
}

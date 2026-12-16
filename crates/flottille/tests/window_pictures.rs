//! The scenarios of #353, a picture of the conversation opened large: a click on a thumbnail of a
//! message (or of the composer) opens it in the large modal, fitted to the window and never
//! scaled up, and the arrows go through the pictures of the message. On GPUI's test platform in
//! front of a real daemon whose agents are the fake ACP agent, with a throwaway user. No window
//! opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::link::Connect;
use flottille_window::session::{Reply, SessionPage};
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    ClipboardItem, Entity, Image, ImageFormat, TestAppContext, VisualTestContext, px, size,
};
use serde_json::{Value, json};

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([(x * 7) as u8, (y * 9) as u8, ((x + y) * 3) as u8])
    })
    .write_to(&mut out, image::ImageFormat::Png)
    .unwrap();
    out.into_inner()
}

fn base64_of(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn clipboard_png() -> ClipboardItem {
    ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, png(8, 8)))
}

/// A user whose fake agent takes images.
fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true, "turns": [
        {"when": "work briefly", "do": [{"wait": 1500}, {"say": "done"}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn state_of(user: &User, agent: &str) -> String {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Starts a session and waits until its first turn ended.
fn start(user: &User, project: &str, message: &str) -> String {
    let answer = user
        .call(
            "agent.start",
            json!({"project": project, "message": message}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || state_of(user, &id) == "idle");
    id
}

fn window<'a>(
    user: &User,
    connect: Connect,
    extent: (f32, f32),
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(extent.0), px(extent.1)));
    (shell, cx)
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
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..90 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

/// A few frames, as a window draws them after a change.
fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
}

fn open_session<'a>(
    user: &User,
    lead: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, Entity<Reply>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, Arc::new(user.connector()), (1280., 800.), cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(lead)).is_some())
    });
    // Its row unfolds into the tree: it is there to be clicked once it has.
    settle(cx);
    cx.update(|window, cx| window.click(session_id(lead), cx));
    until(
        &shell,
        cx,
        "the session's page shows its conversation",
        |cx| {
            page_of(&shell, cx).read_with(cx, |page, cx| {
                !page.conversation().read(cx).rows().is_empty() && !page.tree().is_empty()
            })
        },
    );
    settle(cx);
    let reply = shell
        .read_with(cx, |s, _| s.reply_of(lead).cloned())
        .expect("the session has a composer");
    (shell, reply, cx)
}

fn page_of(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .expect("a session's page is open")
}

fn blocks(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<Block> {
    page.read_with(cx, |page, cx| {
        page.conversation().read(cx).blocks().to_vec()
    })
}

/// Sends `pictures` (png bytes) in one message to the session, and waits until its bubble is
/// drawn with them read: the index of the block that holds them.
fn say_with_pictures(
    user: &User,
    lead: &str,
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    pictures: &[Vec<u8>],
) -> usize {
    let images: Vec<Value> = pictures
        .iter()
        .map(|bytes| json!({"mime": "image/png", "data": base64_of(bytes)}))
        .collect();
    user.call(
        "agent.send",
        json!({"agent": lead, "message": "look at these", "images": images}),
    )
    .unwrap();
    let page = page_of(shell, cx);
    let before = page.read_with(cx, |p, _| p.pictures_read());
    until(shell, cx, "the pictures are read", |cx| {
        page.read_with(cx, |p, _| p.pictures_read() == before + pictures.len())
            && blocks(&page, cx).iter().any(
                |b| matches!(b, Block::Message { images, .. } if images.len() == pictures.len()),
            )
    });
    settle(cx);
    blocks(&page, cx)
        .iter()
        .rposition(|b| matches!(b, Block::Message { images, .. } if images.len() == pictures.len()))
        .unwrap()
}

/// A picture of `width` × `height` pixels, as the size it is drawn at on this window: a pixel is
/// `1 / scale` of a point on a screen that scales.
fn points(width: f32, height: f32, cx: &mut VisualTestContext) -> (f32, f32) {
    let scale = cx.update(|window, _| window.scale_factor());
    (width / scale, height / scale)
}

fn has(id: impl Into<gpui_kit::ElementId>, cx: &mut VisualTestContext) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label_of(id: &'static str, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id)
            .map(|found| found.label().unwrap_or_default().to_owned())
    })
}

#[gpui_kit::test]
fn a_click_on_a_picture_opens_it_large_in_a_modal(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let lead = start(&user, "atlas", "hello");
    let (shell, _reply, cx) = open_session(&user, &lead, cx);
    let at = say_with_pictures(&user, &lead, &shell, cx, &[png(60, 40)]);
    assert!(
        !has("picture-modal", cx),
        "nothing is large before the click"
    );

    cx.update(|window, cx| window.click(format!("row-{at}-image-0"), cx));
    settle(cx);

    assert!(has("picture-modal", cx), "the picture opens in a modal");
    assert!(has("picture-modal-scrim", cx), "over the scrim");
    assert!(has("picture-large-0", cx), "its picture is drawn large");
    assert!(
        !has("picture-previous", cx) && !has("picture-next", cx),
        "one picture has no arrows"
    );
}

#[gpui_kit::test]
fn a_large_picture_fits_the_window_and_is_never_scaled_up(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let lead = start(&user, "atlas", "hello");
    let (shell, _reply, cx) = open_session(&user, &lead, cx);
    let at = say_with_pictures(&user, &lead, &shell, cx, &[png(2000, 1400)]);
    cx.update(|window, cx| window.click(format!("row-{at}-image-0"), cx));
    settle(cx);

    // Larger than the window: scaled down, its proportions kept, a margin kept in the dialog.
    let (dialog, picture) = cx.update(|window, _| {
        (
            window.find("picture-modal").bounds(),
            window.find("picture-large-0").bounds(),
        )
    });
    let (w, h) = (
        f32::from(picture.size.width),
        f32::from(picture.size.height),
    );
    let own = points(2000., 1400., cx);
    assert!(
        w < own.0 && h < own.1,
        "scaled down from {own:?}: {w} × {h}"
    );
    assert!(
        (w / h - 2000. / 1400.).abs() < 0.01,
        "proportions kept: {w} × {h}"
    );
    let margin = px(16.);
    assert!(
        picture.left() >= dialog.left() + margin
            && picture.right() <= dialog.right() - margin
            && picture.top() >= dialog.top() + margin
            && picture.bottom() <= dialog.bottom() - margin,
        "a margin around it: {picture:?} in {dialog:?}"
    );
    let (cx_of, cy_of) = (
        f32::from(picture.center().x - dialog.center().x),
        f32::from(picture.center().y - dialog.center().y),
    );
    assert!(
        cx_of.abs() < 1. && cy_of.abs() < 40.,
        "centred: {cx_of} {cy_of}"
    );

    // Smaller than the window: at its own size, never more.
    cx.simulate_keystrokes("escape");
    settle(cx);
    let small = say_with_pictures(&user, &lead, &shell, cx, &[png(60, 40), png(60, 40)]);
    cx.update(|window, cx| window.click(format!("row-{small}-image-0"), cx));
    settle(cx);
    let picture = cx.update(|window, _| window.find("picture-large-0").bounds());
    assert_eq!(
        (
            f32::from(picture.size.width),
            f32::from(picture.size.height)
        ),
        points(60., 40., cx),
        "its own size"
    );
}

#[gpui_kit::test]
fn a_click_outside_or_escape_closes_the_picture(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let lead = start(&user, "atlas", "hello");
    let (shell, _reply, cx) = open_session(&user, &lead, cx);
    let at = say_with_pictures(&user, &lead, &shell, cx, &[png(60, 40)]);

    cx.update(|window, cx| window.click(format!("row-{at}-image-0"), cx));
    settle(cx);
    assert!(has("picture-modal", cx));
    cx.update(|window, cx| {
        window.click_at("picture-modal-scrim", gpui_kit::point(px(3.), px(3.)), cx)
    });
    settle(cx);
    assert!(!has("picture-modal", cx), "a click outside closes it");

    cx.update(|window, cx| window.click(format!("row-{at}-image-0"), cx));
    settle(cx);
    assert!(has("picture-modal", cx));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!has("picture-modal", cx), "Escape closes it");

    cx.update(|window, cx| window.click(format!("row-{at}-image-0"), cx));
    settle(cx);
    cx.update(|window, cx| window.click("picture-modal-close", cx));
    settle(cx);
    assert!(!has("picture-modal", cx), "its close button closes it");
}

#[gpui_kit::test]
fn the_arrows_go_through_the_pictures_of_the_message(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let lead = start(&user, "atlas", "hello");
    let (shell, _reply, cx) = open_session(&user, &lead, cx);
    let at = say_with_pictures(
        &user,
        &lead,
        &shell,
        cx,
        &[png(60, 40), png(50, 30), png(40, 20)],
    );

    cx.update(|window, cx| window.click(format!("row-{at}-image-1"), cx));
    settle(cx);
    assert_eq!(
        label_of("picture-modal-sentence", cx).as_deref(),
        Some("2 of 3")
    );
    let size_of = |cx: &mut VisualTestContext, n: usize| {
        cx.update(|window, _| {
            let b = window.find(format!("picture-large-{n}")).bounds();
            (f32::from(b.size.width), f32::from(b.size.height))
        })
    };
    assert_eq!(
        size_of(cx, 1),
        points(50., 30., cx),
        "the second picture is the one shown"
    );

    cx.simulate_keystrokes("right");
    settle(cx);
    assert_eq!(
        label_of("picture-modal-sentence", cx).as_deref(),
        Some("3 of 3")
    );
    assert_eq!(size_of(cx, 2), points(40., 20., cx));
    assert!(!has("picture-large-1", cx), "the cross-fade is over");

    cx.update(|window, cx| window.click("picture-previous", cx));
    settle(cx);
    cx.update(|window, cx| window.click("picture-previous", cx));
    settle(cx);
    assert_eq!(
        label_of("picture-modal-sentence", cx).as_deref(),
        Some("1 of 3")
    );

    cx.simulate_keystrokes("left");
    settle(cx);
    assert_eq!(
        label_of("picture-modal-sentence", cx).as_deref(),
        Some("1 of 3"),
        "the first has no one before it"
    );
    cx.update(|window, cx| window.click("picture-next", cx));
    settle(cx);
    assert_eq!(
        label_of("picture-modal-sentence", cx).as_deref(),
        Some("2 of 3")
    );
}

#[gpui_kit::test]
fn an_attached_picture_in_the_composer_opens_large_too(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let lead = start(&user, "atlas", "hello");
    let (_shell, _reply, cx) = open_session(&user, &lead, cx);

    paste(clipboard_png(), cx);
    settle(cx);
    assert!(has("attachment-0", cx), "its thumbnail");
    cx.update(|window, cx| window.click("attachment-0", cx));
    settle(cx);

    assert!(has("picture-modal", cx), "the attached picture opens large");
    let picture = cx.update(|window, _| window.find("picture-large-0").bounds());
    assert_eq!(
        (
            f32::from(picture.size.width),
            f32::from(picture.size.height)
        ),
        points(8., 8., cx),
        "at its own size"
    );
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!has("picture-modal", cx), "Escape closes it");
}

/// The size of an element, in points.
fn size_of(id: &'static str, cx: &mut VisualTestContext) -> (f32, f32) {
    cx.update(|window, _| {
        let bounds = window.find(id).bounds();
        (f32::from(bounds.size.width), f32::from(bounds.size.height))
    })
}

/// Opens the `n`th picture of the message at `at`, and lets the dialog's entrance end.
fn open_picture(at: usize, n: usize, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click(format!("row-{at}-image-{n}"), cx));
    settle(cx);
}

#[gpui_kit::test]
fn a_small_picture_opens_in_a_dialog_its_size(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let lead = start(&user, "atlas", "hello");
    let (shell, _reply, cx) = open_session(&user, &lead, cx);
    let at = say_with_pictures(&user, &lead, &shell, cx, &[png(250, 160)]);
    open_picture(at, 0, cx);

    let own = points(250., 160., cx);
    assert_eq!(
        size_of("picture-stage", cx),
        own,
        "the body is the picture's size"
    );
    assert_eq!(size_of("picture-large-0", cx), own);
    let (dialog, window) = (
        size_of("picture-modal", cx),
        cx.update(|window, _| window.viewport_size()),
    );
    assert!(
        dialog.0 < f32::from(window.width) / 2. && dialog.1 < f32::from(window.height) / 2.,
        "the dialog wraps the picture, it is not the large modal: {dialog:?} in {window:?}"
    );
    assert!(
        dialog.0 >= own.0 && dialog.1 >= own.1,
        "and holds it: {dialog:?}"
    );
}

#[gpui_kit::test]
fn a_large_picture_is_scaled_down_to_fit_the_window(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let lead = start(&user, "atlas", "hello");
    let (shell, _reply, cx) = open_session(&user, &lead, cx);
    let at = say_with_pictures(&user, &lead, &shell, cx, &[png(2000, 1400)]);
    open_picture(at, 0, cx);

    let own = points(2000., 1400., cx);
    let picture = size_of("picture-large-0", cx);
    assert!(
        picture.0 < own.0 && picture.1 < own.1,
        "scaled down: {picture:?}"
    );
    assert!(
        (picture.0 / picture.1 - 2000. / 1400.).abs() < 0.01,
        "proportions kept"
    );
    assert_eq!(
        size_of("picture-stage", cx),
        picture,
        "the body is the picture"
    );
    let (dialog, window) = cx.update(|window, _| {
        (
            window.find("picture-modal").bounds(),
            window.viewport_size(),
        )
    });
    assert!(
        dialog.size.width <= window.width - px(48.)
            && dialog.size.height <= window.height - px(48.),
        "the dialog stays in the window, less its margins: {dialog:?} in {window:?}"
    );
}

#[gpui_kit::test]
fn going_to_another_picture_resizes_the_dialog_smoothly(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let lead = start(&user, "atlas", "hello");
    let (shell, _reply, cx) = open_session(&user, &lead, cx);
    let at = say_with_pictures(&user, &lead, &shell, cx, &[png(250, 160), png(600, 440)]);
    open_picture(at, 0, cx);
    let before = size_of("picture-modal", cx);

    cx.simulate_keystrokes("right");
    cx.executor().advance_clock(Duration::from_millis(60));
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let during = size_of("picture-modal", cx);
    assert!(asked > 0, "frames are asked while the dialog resizes");
    assert!(
        during.1 > before.1,
        "the dialog has begun to grow: {before:?} then {during:?}"
    );

    settle(cx);
    let after = size_of("picture-modal", cx);
    let target = points(440., 440., cx).1;
    assert!(
        during.1 < after.1 && after.1 > target,
        "and was not there yet: {during:?} then {after:?}"
    );
    assert_eq!(
        size_of("picture-stage", cx),
        points(600., 440., cx),
        "the second's size"
    );
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(asked, 0, "at rest after it");
}

#[gpui_kit::test]
fn the_zoom_steps_and_says_its_level(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let lead = start(&user, "atlas", "hello");
    let (shell, _reply, cx) = open_session(&user, &lead, cx);
    let at = say_with_pictures(&user, &lead, &shell, cx, &[png(2000, 1400)]);
    open_picture(at, 0, cx);
    let own = points(2000., 1400., cx);
    let said = |cx: &mut VisualTestContext| {
        label_of("picture-zoom-level", cx).filter(|words| !words.is_empty())
    };
    let fitted = size_of("picture-large-0", cx);
    let fit_said = format!("{} %", (fitted.0 / own.0 * 100.).round());

    assert_eq!(said(cx), Some(fit_said.clone()), "fit says its scale");
    assert_eq!(
        label_of("picture-zoom-in", cx).as_deref(),
        Some("Zoom in (+)")
    );
    assert_eq!(
        label_of("picture-zoom-out", cx).as_deref(),
        Some("Zoom out (\u{2212})")
    );

    cx.simulate_keystrokes("+");
    settle(cx);
    assert_eq!(said(cx).as_deref(), Some("100 %"));
    assert_eq!(size_of("picture-large-0", cx), own, "100 % is its own size");

    cx.simulate_keystrokes("+");
    settle(cx);
    assert_eq!(said(cx).as_deref(), Some("200 %"));
    assert_eq!(
        size_of("picture-large-0", cx),
        (own.0 * 2., own.1 * 2.),
        "200 % is twice its own size"
    );
    let window = cx.update(|window, _| window.viewport_size());
    let dialog = size_of("picture-modal", cx);
    assert!(
        dialog.0 <= f32::from(window.width) - 48. && dialog.1 <= f32::from(window.height) - 48.,
        "the dialog does not grow past the window: {dialog:?}"
    );

    cx.simulate_keystrokes("-");
    settle(cx);
    assert_eq!(said(cx).as_deref(), Some("100 %"), "the key - steps back");
    cx.update(|window, cx| window.click("picture-zoom-in", cx));
    settle(cx);
    assert_eq!(said(cx).as_deref(), Some("200 %"), "the button zooms in");
    cx.update(|window, cx| window.click("picture-zoom-in", cx));
    settle(cx);
    assert_eq!(said(cx).as_deref(), Some("400 %"));
    cx.update(|window, cx| window.click("picture-zoom-out", cx));
    settle(cx);
    assert_eq!(said(cx).as_deref(), Some("200 %"), "the button zooms out");

    cx.simulate_keystrokes("0");
    settle(cx);
    assert_eq!(said(cx), Some(fit_said.clone()), "0 is back to fit");
    let fit = size_of("picture-large-0", cx);
    assert!(
        fit.0 < own.0,
        "fit is smaller than its own size here: {fit:?}"
    );

    cx.update(|window, cx| window.double_click("picture-large-0", cx));
    settle(cx);
    assert_eq!(
        said(cx).as_deref(),
        Some("200 %"),
        "a double click zooms to 200 %"
    );
    cx.update(|window, cx| window.double_click("picture-large-0", cx));
    settle(cx);
    assert_eq!(said(cx), Some(fit_said), "and back to fit");
}

#[gpui_kit::test]
fn a_small_picture_zooms_from_its_own_size(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let lead = start(&user, "atlas", "hello");
    let (shell, _reply, cx) = open_session(&user, &lead, cx);
    let at = say_with_pictures(&user, &lead, &shell, cx, &[png(250, 160)]);
    open_picture(at, 0, cx);
    assert!(
        cx.update(|window, _| window.try_find("picture-zoom-out").is_some()),
        "the buttons are there"
    );

    cx.simulate_keystrokes("+");
    settle(cx);
    let own = points(250., 160., cx);
    assert_eq!(
        label_of("picture-zoom-level", cx).as_deref(),
        Some("200 %"),
        "fit already is 100 %: the first step is 200 %"
    );
    assert_eq!(size_of("picture-large-0", cx), (own.0 * 2., own.1 * 2.));
    assert_eq!(
        size_of("picture-stage", cx),
        (own.0 * 2., own.1 * 2.),
        "the dialog grows with it"
    );
}

#[gpui_kit::test]
fn a_zoomed_picture_is_panned_by_dragging(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let lead = start(&user, "atlas", "hello");
    let (shell, _reply, cx) = open_session(&user, &lead, cx);
    let at = say_with_pictures(&user, &lead, &shell, cx, &[png(2000, 1400)]);
    open_picture(at, 0, cx);
    cx.simulate_keystrokes("+");
    cx.simulate_keystrokes("+");
    settle(cx);

    let at_first = cx.update(|window, _| window.find("picture-large-0").bounds().origin);
    let stage = cx.update(|window, _| window.find("picture-stage").bounds());
    let from = stage.center();
    cx.update(|window, cx| window.drag(from, from - gpui_kit::point(px(120.), px(50.)), cx));
    settle(cx);
    let dragged = cx.update(|window, _| window.find("picture-large-0").bounds().origin);
    assert_eq!(
        (dragged.x - at_first.x, dragged.y - at_first.y),
        (px(-120.), px(-50.)),
        "the picture follows the pointer"
    );
    assert_eq!(
        cx.update(|window, _| window.find("picture-stage").bounds()),
        stage,
        "the dialog does not move"
    );

    cx.update(|window, cx| {
        window.scroll(
            "picture-stage",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-30.))),
            cx,
        )
    });
    settle(cx);
    let scrolled = cx.update(|window, _| window.find("picture-large-0").bounds().origin);
    assert!(
        scrolled.y < dragged.y,
        "the wheel scrolls it: {dragged:?} then {scrolled:?}"
    );
}

/// Whether a click on `id` leaves the picture as it is: the button is disabled.
fn inert(id: &'static str, cx: &mut VisualTestContext) -> bool {
    let before = (
        size_of("picture-large-0", cx),
        label_of("picture-zoom-level", cx),
    );
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
    let after = (
        size_of("picture-large-0", cx),
        label_of("picture-zoom-level", cx),
    );
    before == after
}

fn origin_of(id: &'static str, cx: &mut VisualTestContext) -> gpui_kit::Point<gpui_kit::Pixels> {
    cx.update(|window, _| window.find(id).bounds().origin)
}

fn close_enough(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 1. && (a.1 - b.1).abs() < 1.
}

/// A session showing a large picture (2000 × 1400 pixels) opened in the viewer: its size there.
fn large_opened<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (&'a mut VisualTestContext, (f32, f32)) {
    project(user, "atlas");
    let lead = start(user, "atlas", "hello");
    let (shell, _reply, cx) = open_session(user, &lead, cx);
    let at = say_with_pictures(user, &lead, &shell, cx, &[png(2000, 1400)]);
    open_picture(at, 0, cx);
    let fitted = size_of("picture-large-0", cx);
    (cx, fitted)
}

#[gpui_kit::test]
fn a_large_picture_opens_fitted_and_minus_is_disabled_only_there(cx: &mut TestAppContext) {
    let user = user();
    let (cx, fitted) = large_opened(&user, cx);
    let own = points(2000., 1400., cx);
    assert!(fitted.0 < own.0, "fitted, smaller than its own size");
    assert!(
        close_enough(size_of("picture-stage", cx), fitted),
        "the whole picture shows"
    );
    assert!(inert("picture-zoom-out", cx), "nothing below fitted");
    assert!(inert("picture-fit", cx), "it is fitted");
    assert_eq!(
        label_of("picture-fit", cx).as_deref(),
        Some("Fit"),
        "Fit has its words"
    );

    cx.update(|window, cx| window.click("picture-zoom-in", cx));
    settle(cx);
    cx.update(|window, cx| window.click("picture-zoom-out", cx));
    settle(cx);
    assert_eq!(size_of("picture-large-0", cx), fitted, "+ then − is fitted");
    assert!(inert("picture-zoom-out", cx), "− is disabled at fit");
}

#[gpui_kit::test]
fn ctrl_and_the_wheel_zoom_around_the_pointer(cx: &mut TestAppContext) {
    let user = user();
    let (cx, fitted) = large_opened(&user, cx);
    let wheel = |up: bool, at: gpui_kit::Point<gpui_kit::Pixels>, cx: &mut VisualTestContext| {
        let dy = if up { 10. } else { -10. };
        cx.simulate_event(gpui_kit::ScrollWheelEvent {
            position: at,
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(dy))),
            modifiers: gpui_kit::Modifiers::control(),
            ..Default::default()
        });
        settle(cx);
    };
    let centre = cx.update(|window, _| window.find("picture-stage").bounds().center());
    wheel(true, centre, cx);
    assert_eq!(
        label_of("picture-zoom-level", cx).as_deref(),
        Some("100 %"),
        "Ctrl and the wheel zoom in"
    );

    // Larger than the dialog on both sides after the next step: what is under the pointer can
    // stay under it.
    let stage = cx.update(|window, _| window.find("picture-stage").bounds());
    let pointer = stage.origin + gpui_kit::point(stage.size.width / 4., stage.size.height / 4.);
    let under = |cx: &mut VisualTestContext| {
        let picture = cx.update(|window, _| window.find("picture-large-0").bounds());
        (
            f32::from(pointer.x - picture.origin.x) / f32::from(picture.size.width),
            f32::from(pointer.y - picture.origin.y) / f32::from(picture.size.height),
        )
    };
    let before = under(cx);
    wheel(true, pointer, cx);
    assert_eq!(label_of("picture-zoom-level", cx).as_deref(), Some("200 %"));
    let after = under(cx);
    assert!(
        (after.0 - before.0).abs() < 0.005 && (after.1 - before.1).abs() < 0.005,
        "what was under the pointer stays under it: {before:?} then {after:?}"
    );

    wheel(false, pointer, cx);
    wheel(false, pointer, cx);
    assert_eq!(
        size_of("picture-large-0", cx),
        fitted,
        "and back out to fit"
    );
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(asked, 0, "at rest once it zoomed");
}

#[gpui_kit::test]
fn a_pinch_zooms_the_picture_and_never_below_fitted(cx: &mut TestAppContext) {
    let user = user();
    let (cx, fitted) = large_opened(&user, cx);
    let centre = cx.update(|window, _| window.find("picture-stage").bounds().center());

    cx.simulate_event(gpui_kit::PinchEvent {
        position: centre,
        delta: 0.5,
        ..Default::default()
    });
    settle(cx);
    let pinched = size_of("picture-large-0", cx);
    assert!(
        (pinched.0 / fitted.0 - 1.5).abs() < 0.01,
        "a pinch out of a half zooms by a half: {fitted:?} then {pinched:?}"
    );
    let own = points(2000., 1400., cx);
    assert_eq!(
        label_of("picture-zoom-level", cx),
        Some(format!("{} %", (pinched.0 / own.0 * 100.).round())),
        "the scale is said"
    );

    cx.simulate_event(gpui_kit::PinchEvent {
        position: centre,
        delta: -0.9,
        ..Default::default()
    });
    settle(cx);
    assert_eq!(
        size_of("picture-large-0", cx),
        fitted,
        "no smaller than fitted"
    );
    assert!(inert("picture-zoom-out", cx), "− is disabled at fit");
}

#[gpui_kit::test]
fn the_arrow_keys_pan_a_zoomed_picture_smoothly(cx: &mut TestAppContext) {
    let user = user();
    let (cx, _fitted) = large_opened(&user, cx);
    cx.simulate_keystrokes("+");
    cx.simulate_keystrokes("+");
    settle(cx);
    let before = origin_of("picture-large-0", cx);

    cx.simulate_keystrokes("down");
    cx.executor().advance_clock(Duration::from_millis(60));
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let during = origin_of("picture-large-0", cx);
    assert!(asked > 0, "frames are asked while it pans");
    settle(cx);
    let after = origin_of("picture-large-0", cx);
    assert!(
        after.y < during.y && during.y < before.y,
        "the picture eases up: {before:?}, {during:?}, {after:?}"
    );
    assert_eq!(after.x, before.x);

    cx.simulate_keystrokes("right");
    settle(cx);
    let right = origin_of("picture-large-0", cx);
    assert!(right.x < after.x, "→ pans it too: {after:?} then {right:?}");
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(asked, 0, "at rest once it glided");
}

#[gpui_kit::test]
fn fit_brings_back_the_whole_picture(cx: &mut TestAppContext) {
    let user = user();
    let (cx, fitted) = large_opened(&user, cx);
    cx.simulate_keystrokes("+");
    cx.simulate_keystrokes("+");
    settle(cx);
    let stage = cx.update(|window, _| window.find("picture-stage").bounds());
    let from = stage.center();
    cx.update(|window, cx| window.drag(from, from - gpui_kit::point(px(100.), px(80.)), cx));
    settle(cx);

    cx.update(|window, cx| window.click("picture-fit", cx));
    settle(cx);
    assert_eq!(size_of("picture-large-0", cx), fitted);
    assert!(close_enough(size_of("picture-stage", cx), fitted));
    assert!(inert("picture-fit", cx), "Fit is disabled at fit");
}

/// Pastes the clipboard in the reply's field, focused as a user would.
fn paste(item: ClipboardItem, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click("reply-field", cx));
    cx.write_to_clipboard(item);
    cx.simulate_keystrokes("ctrl-v");
    frames(cx);
}

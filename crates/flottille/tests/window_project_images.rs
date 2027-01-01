//! The scenarios of #501, pictures in the project page's composer: Attach, paste and drop work
//! there as they do in a session's composer, and the pictures go with the first message of the
//! session it starts. On GPUI's test platform in front of a real daemon whose agents are the fake
//! ACP agent, with a throwaway user. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::composer::Composer;
use flottille_window::link::Connect;
use flottille_window::shell::Selection;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    ClipboardItem, Entity, Image, ImageFormat, TestAppContext, VisualTestContext, px, size,
};
use serde_json::json;

fn png_of(width: u32, height: u32) -> Vec<u8> {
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

/// A user whose fake agent takes images, with the project `atlas` over a throwaway repository.
fn user() -> User {
    user_taking(true)
}

/// The same, whose fake agent takes images or not (`images`).
fn user_taking(images: bool) -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": images, "turns": [
        {"when": "work briefly", "do": [{"wait": 1500}, {"say": "done"}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/atlas");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "atlas\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "atlas"}))
        .unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn window<'a>(
    user: &User,
    connect: Connect,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(1000.)));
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

/// Lets every motion end, then draws: the window at rest.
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

/// `atlas`'s page, open in a window, and over it the dialog of a new session, with its composer.
fn open_atlas<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, Entity<Composer>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, Arc::new(user.connector()), cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("atlas".into()), window, cx)
    });
    until(&shell, cx, "the project's page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).project_page().is_some())
    });
    settle(cx);
    shell.update_in(cx, |s, window, cx| s.new_session_in("atlas", window, cx));
    settle(cx);
    let composer = shell
        .read_with(cx, |s, _| s.composer_of("atlas").cloned())
        .expect("atlas's page has a composer");
    (shell, composer, cx)
}

fn paste(item: ClipboardItem, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click("composer-field", cx));
    cx.write_to_clipboard(item);
    cx.simulate_keystrokes("ctrl-v");
    frames(cx);
}

fn attached(composer: &Entity<Composer>, cx: &mut VisualTestContext) -> Vec<Vec<u8>> {
    composer.read_with(cx, |c, _| {
        c.attachments().iter().map(|i| i.bytes.clone()).collect()
    })
}

fn has(id: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

/// The titles and second lines of the toasts the window shows, newest first.
fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|toast| {
                (
                    toast.title().to_owned(),
                    toast.second_line().unwrap_or_default().to_owned(),
                )
            })
            .collect()
    })
}

/// Types `text` in the composer's field, given the focus by a click as a user would.
fn type_task(text: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click("composer-field", cx));
    cx.simulate_input(text);
}

/// The image blocks of the first prompt the fake agent received, once it has.
fn first_prompt_images(user: &User) -> Vec<serde_json::Value> {
    eventually("the agent got its first prompt", || {
        !user.received_requests("session/prompt").is_empty()
    });
    user.received_requests("session/prompt")[0]["params"]["prompt"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|block| block["type"] == "image")
        .cloned()
        .collect()
}

#[gpui_kit::test]
fn an_image_attached_on_the_project_page_reaches_the_new_session_s_first_prompt(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, composer, cx) = open_atlas(&user, cx);
    let file = user.path("shot.png");
    std::fs::write(&file, png_of(8, 8)).unwrap();

    type_task("what is on this picture?", cx);
    composer.update_in(cx, |composer, _, cx| composer.attach_file(&file, cx));
    frames(cx);
    assert_eq!(attached(&composer, cx), vec![png_of(8, 8)]);
    assert!(has("attach", cx), "the Attach button is in the composer");
    cx.update(|window, cx| window.click("send", cx));

    let images = first_prompt_images(&user);
    assert_eq!(images.len(), 1, "the first prompt carries the picture");
    assert_eq!(images[0]["mimeType"], "image/png");
    assert_eq!(images[0]["data"], base64_of(&png_of(8, 8)));
    until(&shell, cx, "the composer let the picture go", |cx| {
        attached(&composer, cx).is_empty() && !composer.read_with(cx, |c, _| c.is_sending())
    });
    settle(cx);
    assert!(
        !has("attachment-0", cx),
        "the thumbnail folded away with the start"
    );
}

#[gpui_kit::test]
fn an_image_pasted_on_the_project_page_shows_its_thumbnail(cx: &mut TestAppContext) {
    let user = user();
    let (_shell, composer, cx) = open_atlas(&user, cx);

    paste(
        ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, png_of(8, 8))),
        cx,
    );
    settle(cx);

    assert_eq!(attached(&composer, cx), vec![png_of(8, 8)]);
    assert!(has("attachment-0", cx), "its thumbnail is drawn");
    assert!(
        has("attachment-remove-0", cx),
        "with its remove button on it"
    );
    assert_eq!(
        composer.read_with(cx, |c, cx| c.field().read(cx).value().to_string()),
        "Image 1",
        "the field took no text, only the picture's chip (#773)"
    );
}

/// #2132: any other file is attached too, and goes with the first message.
#[gpui_kit::test]
fn a_file_that_is_no_image_goes_with_the_first_message(cx: &mut TestAppContext) {
    let user = user();
    let (shell, composer, cx) = open_atlas(&user, cx);
    let text = user.path("notes.txt");
    std::fs::write(&text, "not a picture").unwrap();

    type_task("read this ", cx);
    composer.update_in(cx, |composer, _, cx| composer.attach_file(&text, cx));
    frames(cx);

    assert!(attached(&composer, cx).is_empty(), "it is no picture");
    assert!(toasts(&shell, cx).is_empty(), "nothing is refused");
    assert_eq!(
        composer.read_with(cx, |c, cx| c.field().read(cx).value().to_string()),
        "read this File 1"
    );
    settle(cx);
    cx.update(|window, cx| window.click("send", cx));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while user.received_requests("session/prompt").is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the agent never got its first message"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let prompt = user.received_requests("session/prompt")[0]["params"]["prompt"].to_string();
    assert!(
        prompt.contains("read this [File 1: notes.txt · 13 bytes · read it at "),
        "{prompt}"
    );
}

#[gpui_kit::test]
fn an_image_removed_before_sending_is_not_sent(cx: &mut TestAppContext) {
    let user = user();
    let (_shell, composer, cx) = open_atlas(&user, cx);

    type_task("compare these", cx);
    composer.update_in(cx, |composer, _, cx| {
        composer.attach(Image::from_bytes(ImageFormat::Png, png_of(8, 8)), cx);
        composer.attach(Image::from_bytes(ImageFormat::Png, png_of(9, 9)), cx);
    });
    settle(cx);
    assert_eq!(attached(&composer, cx).len(), 2);

    // The first one's remove button, as a user would press it.
    cx.update(|window, cx| window.click("attachment-remove-0", cx));
    settle(cx);
    assert_eq!(attached(&composer, cx), vec![png_of(9, 9)]);
    cx.update(|window, cx| window.click("send", cx));

    let images = first_prompt_images(&user);
    assert_eq!(images.len(), 1, "only the picture left is sent");
    assert_eq!(images[0]["data"], base64_of(&png_of(9, 9)));
    settle(cx);
}

#[gpui_kit::test]
fn a_picture_alone_starts_a_session(cx: &mut TestAppContext) {
    let user = user();
    let (shell, composer, cx) = open_atlas(&user, cx);

    composer.update_in(cx, |composer, _, cx| {
        composer.attach(Image::from_bytes(ImageFormat::Png, png_of(8, 8)), cx)
    });
    settle(cx);
    cx.update(|window, cx| window.click("send", cx));

    let images = first_prompt_images(&user);
    assert_eq!(images.len(), 1, "the first prompt carries the picture");
    until(&shell, cx, "the composer let the picture go", |cx| {
        attached(&composer, cx).is_empty() && !composer.read_with(cx, |c, _| c.is_sending())
    });
    settle(cx);
}

#[gpui_kit::test]
fn a_picture_for_a_provider_that_takes_none_is_a_toast_on_the_project_page(
    cx: &mut TestAppContext,
) {
    let user = user_taking(false);
    // A session of that provider has started: it said it takes no images.
    let started = user
        .call(
            "agent.start",
            json!({"project": "atlas", "message": "hello"}),
        )
        .unwrap();
    let first = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || {
        user.call("agent.show", json!({"agent": first})).unwrap()["agent"]["state"] == "idle"
    });
    let (shell, composer, cx) = open_atlas(&user, cx);
    until(
        &shell,
        cx,
        "the composer knows the provider takes none",
        |cx| composer.read_with(cx, |c, _| c.takes_images()) == Some(false),
    );
    let file = user.path("shot.png");
    std::fs::write(&file, png_of(8, 8)).unwrap();

    type_task("keep this text", cx);
    composer.update_in(cx, |composer, _, cx| composer.attach_file(&file, cx));
    frames(cx);

    assert!(attached(&composer, cx).is_empty(), "nothing is attached");
    assert_eq!(
        toasts(&shell, cx),
        [(
            "The picture was not attached".to_owned(),
            "This agent takes no images.".to_owned()
        )]
    );
    assert_eq!(
        composer.read_with(cx, |c, cx| c.field().read(cx).value().to_string()),
        "keep this text"
    );
    settle(cx);
}

/// #773 in the project page's composer: a picture pasted is a chip where the caret was, and the
/// first prompt reads it there.
#[gpui_kit::test]
fn a_picture_pasted_on_the_project_page_is_a_chip_where_it_was_put(cx: &mut TestAppContext) {
    let user = user();
    let (_shell, composer, cx) = open_atlas(&user, cx);

    type_task("compare ", cx);
    paste(
        ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, png_of(8, 8))),
        cx,
    );
    cx.simulate_input(" with the spec");
    settle(cx);
    let chips: Vec<String> = composer.read_with(cx, |c, cx| {
        c.tokens()
            .read(cx)
            .value(cx)
            .into_iter()
            .map(|piece| match piece {
                gpui_design_system::Piece::Text(text) => format!("text:{text}"),
                gpui_design_system::Piece::Token(token) => format!("chip:{}", token.look.label),
            })
            .collect()
    });
    assert_eq!(
        chips,
        ["text:compare ", "chip:Image 1", "text: with the spec"]
    );
    assert!(composer.read_with(cx, |c, cx| c.has_chip(0, cx)));
    cx.update(|window, cx| window.click("send", cx));

    eventually("the agent got its first prompt", || {
        !user.received_requests("session/prompt").is_empty()
    });
    let prompt = user.received_requests("session/prompt")[0]["params"]["prompt"].clone();
    let kinds: Vec<&str> = prompt
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["text", "image", "text"], "{prompt}");
    assert!(
        prompt[0]["text"]
            .as_str()
            .unwrap()
            .ends_with("compare [Image 1: image.png]"),
        "{prompt}"
    );
    assert!(
        prompt[2]["text"]
            .as_str()
            .unwrap()
            .starts_with(" with the spec"),
        "{prompt}"
    );
}

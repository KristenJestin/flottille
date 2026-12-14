//! The scenarios of #1733, a picture the agent writes in its message as `![alt](path)`: the
//! daemon checks it once the message ends and says it, and the window draws it at its place in
//! the reply, read with `agent.file` (`crate::window_tunnels` holds the session of another
//! machine). On GPUI's test platform in front of a real daemon whose agent is the fake ACP agent,
//! with a throwaway user. No window opens on a screen, and no address is fetched.

use crate::common;

use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::link::Connect;
use flottille_window::session::SessionPage;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

/// A picture, 1 pixel by 1.
const PNG: [u8; 70] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x64, 0x60, 0xf8, 0x5f,
    0x0f, 0x00, 0x02, 0x87, 0x01, 0x80, 0xeb, 0x47, 0xba, 0x92, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// A user whose agent says `said` when told `SAY`, with the project `app` holding the files
/// `prepare` makes.
fn user(said: &str, prepare: impl FnOnce(&std::path::Path)) -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "lead the work", "do": [{"say": "On it."}]},
        {"when": "SAY", "do": [{"say": said}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    prepare(&folder);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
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

/// A session of `app`, its first turn ended.
fn lead(user: &User) -> String {
    let id = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "lead the work"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the first turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    id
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
    cx.simulate_resize(size(px(1440.), px(900.)));
    (shell, cx)
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(Duration::from_millis(16));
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
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

fn has(id: &str, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

fn label(id: &str, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn height(id: &str, cx: &mut VisualTestContext) -> f32 {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .map_or(0., |found| f32::from(found.bounds().size.height))
    })
}

fn session_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .expect("a session's page is open")
}

fn open_session(shell: &Entity<Shell>, agent: &str, cx: &mut VisualTestContext) {
    until(shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(agent)).is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click(session_id(agent), cx));
    until(
        shell,
        cx,
        "the session's page shows its conversation",
        |cx| {
            session_page(shell, cx).read_with(cx, |page, cx| {
                page.id() == agent && !page.conversation().read(cx).rows().is_empty()
            })
        },
    );
    settle(cx);
}

/// The session's page open, and its agent told to say what it says.
fn said<'a>(user: &User, cx: &'a mut TestAppContext) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let agent = lead(user);
    let (shell, cx) = window(user, cx);
    open_session(&shell, &agent, cx);
    user.call("agent.send", json!({"agent": agent, "message": "SAY"}))
        .unwrap();
    (shell, cx)
}

/// The id of the part `part` of the picture `src` that `text` writes at its `nth` place: the
/// window keys a picture by where it is written.
fn id(text: &str, src: &str, nth: usize, part: &str) -> String {
    let end = text
        .match_indices(&format!("]({src})"))
        .nth(nth)
        .unwrap_or_else(|| panic!("{src} is not written {nth} times"))
        .0;
    let at = text[..end].rfind("![").unwrap();
    format!("picture-{src}-{at}-{part}")
}

/// The Markdown pieces of the reply that holds `words`: whether each is given the parser of
/// pictures.
fn parsers_of(shell: &Entity<Shell>, words: &str, cx: &mut VisualTestContext) -> Vec<bool> {
    let page = session_page(shell, cx);
    page.read_with(cx, |page, cx| {
        let view = page.conversation().read(cx);
        let at = view
            .blocks()
            .iter()
            .position(|block| matches!(block, Block::Text { text } if text.contains(words)))
            .expect("the reply is in the conversation");
        view.rows()[at]
            .read(cx)
            .pieces()
            .iter()
            .map(|piece| piece.read(cx).draws_pictures())
            .collect()
    })
}

/// Frames the window asks for with nothing moving: none at rest.
fn pending_frames(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| window.simulate_next_frame(cx))
}

const SHOWN: &str = "Here is the page:\n\n![The login page](shot.png)\n\nAll done.";

#[gpui_kit::test]
fn a_picture_of_the_place_written_in_the_message_is_shown_inline(cx: &mut TestAppContext) {
    let user = user(SHOWN, |folder| {
        std::fs::write(folder.join("shot.png"), PNG).unwrap();
    });
    let (shell, cx) = said(&user, cx);
    let part = |part: &str| id(SHOWN, "shot.png", 0, part);

    until(&shell, cx, "the picture is drawn", |cx| {
        has(&part("frame"), cx)
    });
    settle(cx);

    assert!(height(&part("frame"), cx) > 0., "it takes its room");
    assert!(has(&part("caption"), cx), "the alt text is its caption");
    let figure = label(&part("figure"), cx).expect("the figure is drawn");
    assert!(figure.contains("The login page"), "{figure}");
    assert_eq!(label(&part("line"), cx).as_deref(), Some("shot.png · 70 B"));
    assert!(!has(&part("refused"), cx));
    let page = session_page(&shell, cx);
    assert_eq!(
        page.read_with(cx, |page, cx| page.conversation().read(cx).pictures_drawn()),
        1
    );
    assert_eq!(pending_frames(cx), 0, "at rest once the picture is in");
}

#[gpui_kit::test]
fn a_reply_with_no_picture_is_parsed_once(cx: &mut TestAppContext) {
    let user = user(SHOWN, |folder| {
        std::fs::write(folder.join("shot.png"), PNG).unwrap();
    });
    let (shell, cx) = said(&user, cx);
    until(&shell, cx, "the picture is drawn", |cx| {
        has(&id(SHOWN, "shot.png", 0, "frame"), cx)
    });
    settle(cx);

    // The view parses a piece again, whole, when its parsers change: a reply that writes no
    // picture keeps the view's own, and is parsed once.
    assert_eq!(parsers_of(&shell, "On it.", cx), [false]);
    assert_eq!(parsers_of(&shell, "Here is the page", cx), [true]);
}

#[gpui_kit::test]
fn the_same_picture_twice_is_two_pictures(cx: &mut TestAppContext) {
    let text = "Before:\n\n![Before](shot.png)\n\nAfter:\n\n![After](shot.png)\n";
    let user = user(text, |folder| {
        std::fs::write(folder.join("shot.png"), PNG).unwrap();
    });
    let (shell, cx) = said(&user, cx);
    let (first, second) = (
        id(text, "shot.png", 0, "frame"),
        id(text, "shot.png", 1, "frame"),
    );
    assert_ne!(first, second);

    until(&shell, cx, "both are drawn", |cx| {
        has(&first, cx) && has(&second, cx)
    });
    settle(cx);

    assert!(height(&first, cx) > 0. && height(&second, cx) > 0.);
    assert_eq!(
        pending_frames(cx),
        0,
        "each has its own motion, and both settled"
    );
}

#[gpui_kit::test]
fn a_path_outside_the_place_a_link_an_executable_or_a_too_large_file_is_refused_with_the_reason(
    cx: &mut TestAppContext,
) {
    let text = "![a](../outside.png)\n\n![b](away.png)\n\n![c](run.png)\n\n![d](huge.png)\n";
    let user = user(text, |folder| {
        let outside = folder.parent().unwrap().join("outside.png");
        std::fs::write(&outside, PNG).unwrap();
        std::os::unix::fs::symlink(&outside, folder.join("away.png")).unwrap();
        std::fs::write(folder.join("run.png"), PNG).unwrap();
        std::fs::set_permissions(
            folder.join("run.png"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        std::fs::File::create(folder.join("huge.png"))
            .unwrap()
            .set_len(21 * 1024 * 1024)
            .unwrap();
    });
    let (shell, cx) = said(&user, cx);
    let sources = ["../outside.png", "away.png", "run.png", "huge.png"];

    until(&shell, cx, "the four are said", |cx| {
        sources
            .iter()
            .all(|src| has(&id(text, src, 0, "refused"), cx))
    });
    settle(cx);

    for (src, reason) in [
        ("../outside.png", "not inside"),
        ("away.png", "not inside"),
        ("run.png", "executable"),
        ("huge.png", "20 MiB"),
    ] {
        let said = label(&id(text, src, 0, "refused"), cx).unwrap_or_default();
        assert!(said.starts_with("Picture not shown: "), "{said}");
        assert!(said.contains(reason), "{src}: {said}");
        assert!(!has(&id(text, src, 0, "frame"), cx), "{src}");
    }
}

#[gpui_kit::test]
fn an_address_is_never_fetched(cx: &mut TestAppContext) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let sources = [
        format!("http://127.0.0.1:{port}/shot.png"),
        format!("//127.0.0.1:{port}/shot.png"),
        "data:image/png;base64,iVBORw0KGgo=".to_owned(),
    ];
    let text: String = sources
        .iter()
        .map(|src| format!("![A shot]({src})\n\n"))
        .collect();
    let user = user(&text, |_| {});
    let (shell, cx) = said(&user, cx);

    until(&shell, cx, "the addresses are said", |cx| {
        sources
            .iter()
            .all(|src| has(&id(&text, src, 0, "refused"), cx))
    });
    settle(cx);

    for src in &sources {
        let said = label(&id(&text, src, 0, "refused"), cx).unwrap();
        assert!(said.contains("never fetched"), "{said}");
        assert!(!has(&id(&text, src, 0, "frame"), cx));
    }
    assert!(
        listener.accept().is_err(),
        "nothing asked the address for the picture"
    );
}

#[gpui_kit::test]
fn a_click_opens_the_viewer(cx: &mut TestAppContext) {
    let text = "![The login page](shot.png)\n";
    let user = user(text, |folder| {
        std::fs::write(folder.join("shot.png"), PNG).unwrap();
    });
    let (shell, cx) = said(&user, cx);
    let frame = id(text, "shot.png", 0, "frame");
    until(&shell, cx, "the picture is drawn", |cx| has(&frame, cx));
    settle(cx);
    assert!(!has("picture-large-0", cx));

    cx.update(|window, cx| window.click(frame.clone(), cx));
    settle(cx);

    assert!(has("picture-large-0", cx), "the viewer shows the picture");
}

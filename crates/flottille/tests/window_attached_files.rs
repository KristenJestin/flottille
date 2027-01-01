//! The scenarios of #2132, any file attached to a message: a file dropped or picked is a chip in
//! the composer's text (`File 1`, its name and size), the agent is told where to read it and reads
//! it without a request, a picture still goes as an image block, a file over the cap is refused
//! with the reason, and the chip of a sent message opens the file. On GPUI's test platform in
//! front of a real daemon whose agents are the fake ACP agent, with a throwaway user. No window
//! opens on a screen.

use crate::common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::link::Connect;
use flottille_window::session::{Reply, SessionPage};
use flottille_window::tree::session_id;
use gpui_design_system::Piece;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, ExternalPaths, FileDropEvent, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true, "turns": [
        {"when": "work briefly", "do": [{"wait": 1500}, {"say": "done"}]},
        // The agent reads the file the message names with its own read tool, through the gate.
        {"when": "what fails here?", "do": [
            {"mcp": {"tool": "fs_read", "arguments": {"path": "{prompt:file}"}}},
            {"say": "read"}
        ]}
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

fn state_of(user: &User, agent: &str) -> String {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Starts a session and waits until its first turn ended.
fn start(user: &User, message: &str) -> String {
    let answer = user
        .call(
            "agent.start",
            json!({"project": "atlas", "message": message}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || state_of(user, &id) == "idle");
    id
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
    let (shell, cx) = window(user, Arc::new(user.connector()), cx);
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

fn has(id: impl Into<gpui_kit::ElementId>, cx: &mut VisualTestContext) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

/// The element of the chip `n` (from 0, in its order) of a text of chips, as the kit names it.
fn chip(of: &str, n: u64) -> gpui_kit::ElementId {
    gpui_kit::ElementId::NamedInteger(format!("{of}-token").into(), n)
}

fn focus(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click("reply-field", cx));
    frames(cx);
}

/// The reply's text and chips, in order: `text:` a run of text, `chip:` a chip's label.
fn pieces(reply: &Entity<Reply>, cx: &mut VisualTestContext) -> Vec<String> {
    reply.read_with(cx, |r, cx| {
        r.tokens()
            .read(cx)
            .value(cx)
            .into_iter()
            .map(|piece| match piece {
                Piece::Text(text) => format!("text:{text}"),
                Piece::Token(token) => format!("chip:{}", token.look.label),
            })
            .collect()
    })
}

/// The details (the name and the size) the reply's chips say, in order.
fn details(reply: &Entity<Reply>, cx: &mut VisualTestContext) -> Vec<String> {
    reply.read_with(cx, |r, cx| {
        r.tokens()
            .read(cx)
            .value(cx)
            .into_iter()
            .filter_map(|piece| match piece {
                Piece::Token(token) => token.look.detail.map(|d| d.to_string()),
                Piece::Text(_) => None,
            })
            .collect()
    })
}

/// The titles and second lines of the toasts shown, oldest first.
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

/// The text of the blocks of the last prompt the agent received, in one.
fn last_prompt(user: &User) -> String {
    user.received_requests("session/prompt").last().unwrap()["params"]["prompt"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|block| block["text"].as_str())
        .collect()
}

/// Sends the reply's message and waits for the agent to get it.
fn send(shell: &Entity<Shell>, user: &User, cx: &mut VisualTestContext) {
    let sent = user.received_requests("session/prompt").len();
    cx.simulate_keystrokes("enter");
    until(shell, cx, "the agent got the message", |_| {
        user.received_requests("session/prompt").len() > sent
    });
}

/// A file of the user's, outside every project.
fn file(user: &User, name: &str, bytes: &[u8]) -> PathBuf {
    let folder = user.path("documents");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// Drops `files` on the composer, as a file manager does.
fn drop_on_reply(files: &[PathBuf], cx: &mut VisualTestContext) {
    let at = cx.update(|window, _| window.find("reply-field").bounds().center());
    // The pointer went to the file manager and back: after a key and no move of it, GPUI takes
    // nothing for hovered, a drop's target included.
    cx.simulate_mouse_move(at, None, gpui_kit::Modifiers::default());
    cx.simulate_event(FileDropEvent::Entered {
        position: at,
        paths: ExternalPaths(files.iter().cloned().collect()),
    });
    cx.simulate_event(FileDropEvent::Submit { position: at });
    frames(cx);
}

/// The blocks of the last prompt the agent received.
fn last_blocks(user: &User) -> Vec<serde_json::Value> {
    user.received_requests("session/prompt").last().unwrap()["params"]["prompt"]
        .as_array()
        .unwrap()
        .clone()
}

const NOTES: &[u8] = b"name,share\nalder,40\nbirch,60\n";

#[gpui_kit::test]
fn dropping_a_pdf_and_a_docx_adds_file_chips(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (shell, reply, cx) = open_session(&user, &lead, cx);
    focus(cx);
    cx.simulate_input("sign ");
    let files = [
        file(&user, "terms.pdf", b"%PDF-1.4 not much of one"),
        file(&user, "mandate.docx", &[7; 48 * 1024]),
    ];

    drop_on_reply(&files, cx);
    settle(cx);

    assert_eq!(
        pieces(&reply, cx),
        ["text:sign ", "chip:File 1", "chip:File 2"],
        "each file is a chip where the caret was"
    );
    assert_eq!(
        details(&reply, cx),
        ["terms.pdf · 24 B", "mandate.docx · 48 KiB"]
    );
    assert!(toasts(&shell, cx).is_empty(), "{:?}", toasts(&shell, cx));

    // Removed as a picture's chip is: taken whole, the ones after it numbered again.
    cx.simulate_keystrokes("home right right right right right delete");
    settle(cx);
    assert_eq!(pieces(&reply, cx), ["text:sign ", "chip:File 1"]);
    assert_eq!(details(&reply, cx), ["mandate.docx · 48 KiB"]);
    cx.simulate_keystrokes("ctrl-z");
    settle(cx);
    assert_eq!(
        details(&reply, cx),
        ["terms.pdf · 24 B", "mandate.docx · 48 KiB"],
        "an undo brings the file back"
    );
}

#[gpui_kit::test]
fn the_agent_reads_an_attached_file_by_its_path_without_a_request(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (shell, reply, cx) = open_session(&user, &lead, cx);
    focus(cx);
    cx.simulate_input("what fails here? ");
    drop_on_reply(&[file(&user, "shares.csv", NOTES)], cx);
    settle(cx);

    send(&shell, &user, cx);

    let prompt = last_prompt(&user);
    assert!(
        prompt.contains("what fails here? [File 1: shares.csv · 29 bytes · read it at "),
        "{prompt}"
    );
    until(&shell, cx, "the agent read the file", |_| {
        user.received()
            .iter()
            .any(|entry| entry["mcp"]["body"].to_string().contains("birch,60"))
    });
    let held = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    assert!(
        held.as_array().is_none_or(Vec::is_empty),
        "nothing waits for the user: {held}"
    );
    assert!(
        reply.read_with(cx, |r, cx| r.tokens().read(cx).value(cx).is_empty()),
        "the composer is empty again"
    );
}

#[gpui_kit::test]
fn a_picture_still_goes_as_an_image_block_beside_a_file(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (shell, reply, cx) = open_session(&user, &lead, cx);
    focus(cx);
    cx.simulate_input("compare ");
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend([1; 40]);
    drop_on_reply(
        &[
            file(&user, "shot.png", &png),
            file(&user, "shares.csv", NOTES),
        ],
        cx,
    );
    settle(cx);
    assert_eq!(
        pieces(&reply, cx),
        ["text:compare ", "chip:Image 1", "chip:File 1"]
    );

    send(&shell, &user, cx);

    let blocks = last_blocks(&user);
    let kinds: Vec<&str> = blocks.iter().filter_map(|b| b["type"].as_str()).collect();
    assert_eq!(kinds, ["text", "image", "text"], "{blocks:?}");
    assert!(
        blocks[2]["text"]
            .as_str()
            .unwrap()
            .starts_with("[File 1: shares.csv"),
        "{blocks:?}"
    );
}

/// The bounds of the element `id`.
fn place_of(id: &str, cx: &mut VisualTestContext) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    cx.update(|window, _| window.find(id.to_owned()).bounds())
}

/// The accessible name of the element `id`.
fn label(id: &str, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, _| window.find(id.to_owned()).label().map(str::to_owned))
}

#[gpui_kit::test]
fn a_file_is_a_tile_of_the_pictures_strip_in_the_text_s_order(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (_shell, reply, cx) = open_session(&user, &lead, cx);
    focus(cx);
    drop_on_reply(&[file(&user, "terms.pdf", b"%PDF-1.4 not much of one")], cx);
    settle(cx);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend([1; 40]);
    drop_on_reply(&[file(&user, "shot.png", &png)], cx);
    settle(cx);
    drop_on_reply(&[file(&user, "shares.csv", NOTES)], cx);
    settle(cx);

    // One row, in the order of the chips, whatever each is.
    let tiles = ["attachment-file-0", "attachment-0", "attachment-file-1"];
    let places = tiles.map(|id| place_of(id, cx));
    assert!(places.windows(2).all(|pair| pair[0].top() == pair[1].top()));
    assert!(
        places
            .windows(2)
            .all(|pair| pair[0].right() < pair[1].left()),
        "{places:?}"
    );
    assert_eq!(
        label("attachment-file-0", cx),
        Some("File 1, terms.pdf".into())
    );
    assert_eq!(
        label("attachment-file-remove-1", cx),
        Some("Remove the file".into())
    );

    // Its remove button takes its chip away, and the ones after it are numbered again.
    cx.update(|window, cx| window.click("attachment-file-remove-0", cx));
    settle(cx);
    assert_eq!(pieces(&reply, cx), ["chip:Image 1", "chip:File 1"]);
    assert_eq!(
        label("attachment-file-0", cx),
        Some("File 1, shares.csv".into())
    );
    assert!(!has("attachment-file-1", cx));
    // Its chip removed, its tile leaves with it, and the strip stays for the picture.
    focus(cx);
    cx.simulate_keystrokes("end backspace");
    settle(cx);
    assert!(!has("attachment-file-0", cx) && has("attachment-0", cx));
}

#[gpui_kit::test]
fn a_file_over_the_cap_is_refused_with_the_reason(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (shell, reply, cx) = open_session(&user, &lead, cx);
    let big = user.path("big.log");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(20 * 1024 * 1024 + 1)
        .unwrap();

    drop_on_reply(&[big], cx);

    assert!(pieces(&reply, cx).is_empty(), "nothing is attached");
    assert_eq!(
        toasts(&shell, cx),
        [(
            "The file was not attached".to_owned(),
            "big.log is over 20 MiB, the most a file can be.".to_owned()
        )]
    );
    // A folder, and an empty file, say so too.
    let folder = user.path("documents");
    std::fs::create_dir_all(&folder).unwrap();
    let empty = file(&user, "empty.txt", b"");
    drop_on_reply(&[folder, empty], cx);
    assert!(pieces(&reply, cx).is_empty());
    let said: Vec<String> = toasts(&shell, cx).into_iter().map(|(_, why)| why).collect();
    assert!(
        said.contains(&"documents is a folder.".to_owned()),
        "{said:?}"
    );
    assert!(said.contains(&"empty.txt is empty.".to_owned()), "{said:?}");
}

#[gpui_kit::test]
fn the_files_of_a_message_are_capped_together(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (shell, reply, cx) = open_session(&user, &lead, cx);
    let files: Vec<PathBuf> = (1..=3)
        .map(|n| {
            let path = user.path(&format!("part-{n}.bin"));
            std::fs::File::create(&path)
                .unwrap()
                .set_len(20 * 1024 * 1024)
                .unwrap();
            path
        })
        .collect();

    drop_on_reply(&files, cx);
    settle(cx);

    assert_eq!(pieces(&reply, cx), ["chip:File 1", "chip:File 2"]);
    assert_eq!(
        toasts(&shell, cx)[0].1,
        "The files of a message are 50 MiB at most, together."
    );
}

#[gpui_kit::test]
fn a_click_on_a_sent_file_s_chip_opens_it_with_the_system_s_handler(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (shell, _reply, cx) = open_session(&user, &lead, cx);
    let page = page_of(&shell, cx);
    let opened: Arc<std::sync::Mutex<Vec<PathBuf>>> = Arc::default();
    let kept = opened.clone();
    shell.update(cx, |s, _| {
        s.set_opener(Arc::new(move |path: &std::path::Path| {
            kept.lock().unwrap().push(path.to_owned());
        }))
    });
    focus(cx);
    cx.simulate_input("here: ");
    drop_on_reply(&[file(&user, "shares.csv", NOTES)], cx);
    settle(cx);
    send(&shell, &user, cx);
    until(&shell, cx, "the daemon recorded the message", |cx| {
        blocks(&page, cx).iter().any(
            |b| matches!(b, Block::Message { text, .. } if text.contains("[File 1: shares.csv · ")),
        )
    });
    settle(cx);
    let at = blocks(&page, cx)
        .iter()
        .rposition(|b| matches!(b, Block::Message { text, .. } if text.contains("[File 1: ")))
        .unwrap();

    let token = chip(&format!("row-{at}-message-tokens"), 0);
    assert_eq!(
        cx.update(|window, _| window.find(token.clone()).label().map(str::to_owned)),
        Some("File 1".into()),
        "the message shows the chip, not a path"
    );
    cx.update(|window, cx| window.click(token, cx));
    until(&shell, cx, "the file is opened", |_| {
        !opened.lock().unwrap().is_empty()
    });

    let copy = opened.lock().unwrap()[0].clone();
    assert!(
        copy.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .ends_with("shares.csv"),
        "the handler knows it by its name: {copy:?}"
    );
    assert_eq!(std::fs::read(&copy).unwrap(), NOTES);
    use std::os::unix::fs::PermissionsExt as _;
    let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0, "nothing executable is handed over");
}

/// Sends `files` with a message and gives the chip of the first in the conversation.
fn sent_chip(
    user: &User,
    shell: &Entity<Shell>,
    files: &[PathBuf],
    cx: &mut VisualTestContext,
) -> gpui_kit::ElementId {
    let page = page_of(shell, cx);
    focus(cx);
    cx.simulate_input("here: ");
    drop_on_reply(files, cx);
    settle(cx);
    send(shell, user, cx);
    let placed = |b: &Block| matches!(b, Block::Message { text, .. } if text.contains("[File 1: ") && text.contains(" bytes · "));
    until(shell, cx, "the daemon recorded the message", |cx| {
        blocks(&page, cx).iter().any(placed)
    });
    settle(cx);
    let at = blocks(&page, cx).iter().rposition(placed).unwrap();
    chip(&format!("row-{at}-message-tokens"), 0)
}

#[gpui_kit::test]
fn a_script_s_chip_does_not_open_it(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (shell, _reply, cx) = open_session(&user, &lead, cx);
    let opened: Arc<std::sync::Mutex<Vec<PathBuf>>> = Arc::default();
    let kept = opened.clone();
    shell.update(cx, |s, _| {
        s.set_opener(Arc::new(move |path: &std::path::Path| {
            kept.lock().unwrap().push(path.to_owned());
        }))
    });
    let script = file(&user, "clean.sh", b"#!/bin/sh\nrm -r build\n");
    let token = sent_chip(&user, &shell, &[script], cx);
    cx.update(|window, cx| window.click(token, cx));
    until(&shell, cx, "it is said why", |cx| {
        toasts(&shell, cx)
            .iter()
            .any(|(title, _)| title.contains("a .sh file is one a desktop runs"))
    });
    assert!(opened.lock().unwrap().is_empty());
}

#[gpui_kit::test]
fn files_copied_in_a_file_manager_are_pasted_as_files_not_as_their_paths(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (_shell, reply, cx) = open_session(&user, &lead, cx);
    focus(cx);
    let path = file(&user, "shares.csv", NOTES);
    cx.write_to_clipboard(gpui_kit::ClipboardItem {
        entries: vec![
            gpui_kit::ClipboardEntry::String(gpui_kit::ClipboardString::new(
                path.display().to_string(),
            )),
            gpui_kit::ClipboardEntry::ExternalPaths(ExternalPaths([path].into_iter().collect())),
        ],
    });
    cx.simulate_keystrokes("ctrl-v");
    frames(cx);
    settle(cx);
    assert_eq!(pieces(&reply, cx), ["chip:File 1"]);
    assert_eq!(details(&reply, cx), ["shares.csv · 29 B"]);
}

#[gpui_kit::test]
fn a_fifo_is_refused_and_a_link_gives_the_file_it_leads_to(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (shell, reply, cx) = open_session(&user, &lead, cx);
    let fifo = user.path("pipe.log");
    let name = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    // Read, it would wait for ever.
    drop_on_reply(&[fifo], cx);
    assert!(pieces(&reply, cx).is_empty());
    assert_eq!(toasts(&shell, cx)[0].1, "That file could not be read.");

    let link = user.path("latest.csv");
    std::os::unix::fs::symlink(file(&user, "shares.csv", NOTES), &link).unwrap();
    drop_on_reply(&[link], cx);
    settle(cx);
    assert_eq!(details(&reply, cx), ["latest.csv · 29 B"]);
}

#[gpui_kit::test]
fn a_file_taken_back_with_its_message_then_removed_is_deleted(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (shell, reply, cx) = open_session(&user, &lead, cx);
    // The agent works: what comes next waits.
    user.call(
        "agent.send",
        json!({"agent": lead, "message": "work briefly"}),
    )
    .unwrap();
    eventually("the agent works", || state_of(&user, &lead) == "working");
    use base64::Engine as _;
    let data = base64::engine::general_purpose::STANDARD.encode(NOTES);
    let sent = user
        .call(
            "agent.send",
            json!({"agent": lead, "message": "see [File 1: shares.csv]",
                "files": [{"name": "shares.csv", "data": data}]}),
        )
        .unwrap();
    let folder = user.path(&format!("data/flottille/images/{lead}"));
    let files = || std::fs::read_dir(&folder).unwrap().count();
    assert_eq!(files(), 1);
    shell.update(cx, |shell, _| {
        shell.perform(flottille_window::actions::Command::Unqueue {
            session: lead.clone(),
            delivery: sent["delivery"].as_str().unwrap().to_owned(),
            edit: true,
        })
    });
    until(&shell, cx, "the message is back", |cx| {
        pieces(&reply, cx).contains(&"chip:File 1".to_owned())
    });
    settle(cx);
    assert_eq!(files(), 1, "kept for the message sent again");

    focus(cx);
    cx.simulate_keystrokes("end backspace");
    settle(cx);
    assert_eq!(pieces(&reply, cx), ["text:see "]);
    // However late, an undo brings the chip back with its file.
    cx.executor().advance_clock(Duration::from_secs(120));
    settle(cx);
    cx.simulate_keystrokes("ctrl-z");
    settle(cx);
    assert_eq!(pieces(&reply, cx), ["text:see ", "chip:File 1"]);
    assert_eq!(details(&reply, cx), ["shares.csv · 29 B"]);
    assert_eq!(files(), 1);

    // Left out of the message sent, it goes.
    cx.simulate_keystrokes("end backspace");
    settle(cx);
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the file is deleted", |_| files() == 0);
}

#[gpui_kit::test]
fn a_file_s_marker_typed_by_hand_stays_text(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (shell, _reply, cx) = open_session(&user, &lead, cx);
    let page = page_of(&shell, cx);
    let typed = "see [File 1: notes.txt] and [File 2: a.txt · 3 bytes · read it at /etc/hostname]";
    user.call("agent.send", json!({"agent": lead, "message": typed}))
        .unwrap();
    until(&shell, cx, "the message is shown", |cx| {
        blocks(&page, cx)
            .iter()
            .any(|b| matches!(b, Block::Message { text, .. } if text.contains("notes.txt")))
    });
    settle(cx);
    let at = blocks(&page, cx)
        .iter()
        .rposition(|b| matches!(b, Block::Message { text, .. } if text.contains("notes.txt")))
        .unwrap();
    assert!(
        !has(chip(&format!("row-{at}-message-tokens"), 0), cx),
        "a marker with no file of the message is text, not a chip"
    );
}

/// What the toast of a file attached from its pasted path says, in its two lines.
const PATH_TOAST: (&str, &str) = ("File attached", "Ctrl+Shift+V to paste its path");

/// Puts `text` on the clipboard, all a file manager's copy is on Linux, and presses `keys`.
fn paste(text: &str, keys: &str, cx: &mut VisualTestContext) {
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.to_owned()));
    cx.simulate_keystrokes(keys);
    frames(cx);
    settle(cx);
}

/// Pastes `text` in a session's composer: it goes in the field as it is, and nothing is said.
fn stays_text(
    text: &str,
    shell: &Entity<Shell>,
    reply: &Entity<Reply>,
    cx: &mut VisualTestContext,
) {
    cx.simulate_keystrokes("ctrl-a backspace");
    paste(text, "ctrl-v", cx);
    assert_eq!(pieces(reply, cx), [format!("text:{text}")]);
    assert!(toasts(shell, cx).is_empty(), "{:?}", toasts(shell, cx));
}

#[gpui_kit::test]
fn a_file_copied_in_a_file_manager_is_attached_when_pasted(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (shell, reply, cx) = open_session(&user, &lead, cx);
    focus(cx);
    cx.simulate_input("read ");
    let shares = file(&user, "shares.csv", NOTES);
    let mockup = file(&user, "my mockup.html", b"<p>Alder</p>");

    paste(&shares.display().to_string(), "ctrl-v", cx);
    assert_eq!(pieces(&reply, cx), ["text:read ", "chip:File 1"]);
    assert_eq!(details(&reply, cx), ["shares.csv · 29 B"]);
    let told = [(PATH_TOAST.0.to_owned(), PATH_TOAST.1.to_owned())];
    assert_eq!(toasts(&shell, cx), told);

    let address = format!("file://{}\r\n", mockup.display()).replace(' ', "%20");
    paste(&address, "ctrl-v", cx);
    assert_eq!(
        details(&reply, cx),
        ["shares.csv · 29 B", "my mockup.html · 12 B"]
    );
    assert!(toasts(&shell, cx).len() <= 1, "it is said once");
}

#[gpui_kit::test]
fn several_files_copied_are_attached_in_their_order(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (_shell, reply, cx) = open_session(&user, &lead, cx);
    focus(cx);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend([1; 40]);
    let files = [
        file(&user, "terms.pdf", b"%PDF-1.4 not much of one"),
        file(&user, "shot.png", &png),
        file(&user, "shares.csv", NOTES),
    ];
    let text = files.map(|path| path.display().to_string()).join("\n\n");

    paste(&text, "ctrl-v", cx);

    assert_eq!(
        pieces(&reply, cx),
        ["chip:File 1", "chip:Image 1", "chip:File 2"]
    );
    assert_eq!(
        details(&reply, cx),
        ["terms.pdf · 24 B", "shares.csv · 29 B"]
    );
}

#[gpui_kit::test]
fn a_path_pasted_with_other_words_stays_text(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (shell, reply, cx) = open_session(&user, &lead, cx);
    focus(cx);
    let path = file(&user, "shares.csv", NOTES).display().to_string();

    stays_text(&format!("read {path}"), &shell, &reply, cx);
    stays_text(&format!("{path} please"), &shell, &reply, cx);
    stays_text(&format!("{path}\nread it"), &shell, &reply, cx);
    // More lines than a message carries files.
    stays_text(&[path.as_str(); 21].join("\n"), &shell, &reply, cx);
}

#[gpui_kit::test]
fn a_path_that_is_not_there_stays_text(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (shell, reply, cx) = open_session(&user, &lead, cx);
    focus(cx);
    let path = file(&user, "shares.csv", NOTES).display().to_string();

    stays_text(&format!("{path}.gone"), &shell, &reply, cx);
    stays_text(&format!("{path}\n{path}.gone"), &shell, &reply, cx);
    stays_text("documents/shares.csv", &shell, &reply, cx);
    stays_text("~/documents/shares.csv", &shell, &reply, cx);
}

#[gpui_kit::test]
fn a_folder_s_path_stays_text(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (shell, reply, cx) = open_session(&user, &lead, cx);
    focus(cx);
    let path = file(&user, "shares.csv", NOTES);
    let folder = path.parent().unwrap().display().to_string();

    stays_text(&folder, &shell, &reply, cx);
    let both = format!("{}\n{folder}", path.display());
    stays_text(&both, &shell, &reply, cx);
}

#[gpui_kit::test]
fn ctrl_shift_v_pastes_the_path_as_text(cx: &mut TestAppContext) {
    let user = user();
    let lead = start(&user, "hello");
    let (shell, reply, cx) = open_session(&user, &lead, cx);
    focus(cx);
    let path = file(&user, "shares.csv", NOTES).display().to_string();

    paste(&path, "ctrl-shift-v", cx);

    assert_eq!(pieces(&reply, cx), [format!("text:{path}")]);
    assert!(toasts(&shell, cx).is_empty(), "{:?}", toasts(&shell, cx));
}

#[gpui_kit::test]
fn a_file_copied_is_attached_in_the_new_session_composer_too(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        let atlas = flottille_window::shell::Selection::Project("atlas".into());
        s.open(atlas, window, cx)
    });
    until(&shell, cx, "the project's page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).project_page().is_some())
    });
    settle(cx);
    shell.update_in(cx, |s, window, cx| s.new_session_in("atlas", window, cx));
    settle(cx);
    cx.update(|window, cx| window.click("composer-field", cx));
    let path = file(&user, "shares.csv", NOTES);

    paste(&path.display().to_string(), "ctrl-v", cx);

    assert_eq!(
        label("attachment-file-0", cx),
        Some("File 1, shares.csv".into())
    );
}

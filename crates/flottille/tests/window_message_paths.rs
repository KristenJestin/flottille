//! The scenarios of #1932, a path of a file the agent writes in its message: the daemon checks it
//! once the message ends and says it, and the window makes it a link where it is written, which
//! opens the file with the system's default handler (`crate::window_tunnels` holds the session of
//! another machine). On GPUI's test platform in front of a real daemon whose agent is the fake
//! ACP agent, with a throwaway user and its own opener. No window opens on a screen, and nothing
//! is opened on the machine.

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::link::Connect;
use flottille_window::session::SessionPage;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

/// What the window opened, in order.
type Opened = Arc<Mutex<Vec<PathBuf>>>;

/// A user with the project `app` at `home/work/app` and its workspace `w`, holding the files
/// `prepare` makes; its agent says what `say` writes of them when told `SAY`: the user, and the
/// message.
fn user(
    say: impl FnOnce(&Path, &Path) -> String,
    prepare: impl FnOnce(&Path, &Path),
) -> (User, String) {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("home/work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let workspace = user
        .call("workspace.create", json!({"project": "app", "name": "w"}))
        .unwrap();
    let workspace = PathBuf::from(workspace["folder"].as_str().unwrap());
    eventually("the workspace", || {
        user.call("workspace.show", json!({"project": "app", "name": "w"}))
            .unwrap()["state"]
            == "ready"
    });
    prepare(&folder, &workspace);
    let said = say(&folder, &workspace);
    user.fake_script(json!({"turns": [
        {"when": "lead the work", "do": [{"say": "On it."}]},
        {"when": "SAY", "do": [{"say": said}]}
    ]}));
    (user, said)
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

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
) -> (Entity<Shell>, &'a mut VisualTestContext, Opened) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1440.), px(900.)));
    let opened: Opened = Arc::default();
    let given = opened.clone();
    shell.update(cx, |s, _| {
        s.set_opener(Arc::new(move |path: &Path| {
            given.lock().unwrap().push(path.to_owned())
        }))
    });
    (shell, cx, opened)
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

/// Frames the window asks for with nothing moving: none at rest.
fn pending_frames(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| window.simulate_next_frame(cx))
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

/// The session's page open, and its agent told to say what it says, said.
fn said<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext, Opened) {
    let agent = lead(user);
    let (shell, cx, opened) = window(user, cx);
    open_session(&shell, &agent, cx);
    user.call("agent.send", json!({"agent": agent, "message": "SAY"}))
        .unwrap();
    eventually("the turn's end", || {
        user.call("agent.show", json!({"agent": agent})).unwrap()["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["name"] == "agent.turn_ended")
            .count()
            >= 2
    });
    (shell, cx, opened)
}

/// The id of the link of the path `src` that `text` writes first as `written` (its backticks
/// included for a code span): the window keys a link by where the message writes it.
fn link_id(text: &str, written: &str, src: &str) -> String {
    let at = text
        .find(written)
        .unwrap_or_else(|| panic!("{written} is not written"));
    format!("path-{src}-{at}")
}

/// Whether the pieces of the reply that holds `words` are given the plugin of paths.
fn plugins_of(shell: &Entity<Shell>, words: &str, cx: &mut VisualTestContext) -> Vec<bool> {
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
            .map(|piece| piece.read(cx).draws_paths())
            .collect()
    })
}

#[gpui_kit::test]
fn a_file_address_of_a_workspace_in_the_message_is_a_link_that_opens_the_file(
    cx: &mut TestAppContext,
) {
    let (user, text) = user(
        |_, workspace| {
            format!(
                "The report: file://{}/out/report.html, have a look.",
                workspace.display()
            )
        },
        |_, workspace| {
            std::fs::create_dir_all(workspace.join("out")).unwrap();
            std::fs::write(workspace.join("out/report.html"), "<h1>report</h1>").unwrap();
        },
    );
    let src = text
        .split_whitespace()
        .find(|word| word.starts_with("file://"))
        .unwrap()
        .trim_end_matches(',')
        .to_owned();
    let (shell, cx, opened) = said(&user, cx);
    let link = link_id(&text, &src, &src);

    until(&shell, cx, "the path is a link", |cx| has(&link, cx));
    settle(cx);
    assert_eq!(
        label(&link, cx).as_deref(),
        Some(format!("Open the file {src}").as_str())
    );
    assert_eq!(pending_frames(cx), 0, "at rest once the link is drawn");

    cx.update(|window, cx| window.click(link.clone(), cx));
    settle(cx);

    let opened = opened.lock().unwrap().clone();
    let real = user
        .call("workspace.show", json!({"project": "app", "name": "w"}))
        .unwrap()["folder"]
        .as_str()
        .map(|folder| std::fs::canonicalize(Path::new(folder).join("out/report.html")).unwrap())
        .unwrap();
    assert_eq!(
        opened,
        [real],
        "the system's handler is given the file itself"
    );
}

#[gpui_kit::test]
fn a_path_outside_the_place_or_that_does_not_exist_stays_text(cx: &mut TestAppContext) {
    let (user, text) = user(
        |folder, _| {
            format!(
                "See {}/outside.html and {}/missing.html.",
                folder.parent().unwrap().display(),
                folder.display()
            )
        },
        |folder, _| {
            std::fs::write(folder.parent().unwrap().join("outside.html"), "out").unwrap();
        },
    );
    let (shell, cx, opened) = said(&user, cx);
    until(&shell, cx, "the reply is drawn", |cx| {
        !plugins_of(&shell, "See ", cx).is_empty()
    });
    settle(cx);

    let words: Vec<&str> = text
        .split_whitespace()
        .filter(|word| word.starts_with('/'))
        .map(|word| word.trim_end_matches('.'))
        .collect();
    assert_eq!(words.len(), 2);
    for src in words {
        assert!(!has(&link_id(&text, src, src), cx), "{src} stays text");
    }
    assert_eq!(
        plugins_of(&shell, "See ", cx),
        [false],
        "a reply with no path said keeps the view's own parser"
    );
    assert!(opened.lock().unwrap().is_empty());
}

#[gpui_kit::test]
fn a_home_path_with_a_line_in_a_line_and_a_folder_in_a_code_span_are_links(
    cx: &mut TestAppContext,
) {
    let (user, text) = user(
        |_, _| "Look at ~/work/app/src/main.rs:12 then open `~/work/app/src`.".to_owned(),
        |folder, _| {
            std::fs::create_dir_all(folder.join("src")).unwrap();
            std::fs::write(folder.join("src/main.rs"), "fn main() {}\n").unwrap();
        },
    );
    let (shell, cx, opened) = said(&user, cx);
    let file = link_id(
        &text,
        "~/work/app/src/main.rs:12",
        "~/work/app/src/main.rs:12",
    );
    let folder = link_id(&text, "`~/work/app/src`", "~/work/app/src");

    until(&shell, cx, "both are links", |cx| {
        has(&file, cx) && has(&folder, cx)
    });
    settle(cx);
    assert_eq!(
        label(&folder, cx).as_deref(),
        Some("Open the folder ~/work/app/src")
    );

    cx.update(|window, cx| window.click(file.clone(), cx));
    settle(cx);
    cx.update(|window, cx| window.click(folder.clone(), cx));
    settle(cx);

    let home = std::fs::canonicalize(user.path("home/work/app/src")).unwrap();
    assert_eq!(
        *opened.lock().unwrap(),
        [home.join("main.rs"), home],
        "the file opens without its line, the folder in the file manager"
    );
}

#[gpui_kit::test]
fn the_link_fades_on_hover(cx: &mut TestAppContext) {
    let (user, text) = user(
        |folder, _| format!("Wrote {}/notes.md for you.", folder.display()),
        |folder, _| std::fs::write(folder.join("notes.md"), "# notes\n").unwrap(),
    );
    let src = text.split_whitespace().nth(1).unwrap().to_owned();
    let (shell, cx, _opened) = said(&user, cx);
    let link = link_id(&text, &src, &src);
    until(&shell, cx, "the path is a link", |cx| has(&link, cx));
    settle(cx);
    assert_eq!(pending_frames(cx), 0);

    let center = cx.update(|window, _| window.try_find(link.clone()).unwrap().bounds().center());
    cx.simulate_mouse_move(center, None, Default::default());
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    assert!(
        pending_frames(cx) > 0,
        "its ink fades over the hover's time, never at once"
    );
    settle(cx);
    assert_eq!(pending_frames(cx), 0, "and comes to rest");
}

#[gpui_kit::test]
fn a_reply_with_a_non_breaking_space_before_its_paths_draws_them_as_links(cx: &mut TestAppContext) {
    let (user, text) = user(
        |folder, _| {
            format!(
                "Le rapport\u{a0}: {f}/notes.md\u{202f}; et {f}/todo.md.",
                f = folder.display()
            )
        },
        |folder, _| {
            std::fs::write(folder.join("notes.md"), "# notes\n").unwrap();
            std::fs::write(folder.join("todo.md"), "# todo\n").unwrap();
        },
    );
    let folder = user.path("home/work/app");
    let (notes, todo) = (
        format!("{}/notes.md", folder.display()),
        format!("{}/todo.md", folder.display()),
    );
    let (shell, cx, opened) = said(&user, cx);
    let (first, second) = (link_id(&text, &notes, &notes), link_id(&text, &todo, &todo));

    until(&shell, cx, "both are links", |cx| {
        has(&first, cx) && has(&second, cx)
    });
    settle(cx);
    assert_eq!(pending_frames(cx), 0);

    cx.update(|window, cx| window.click(second.clone(), cx));
    settle(cx);
    assert_eq!(
        *opened.lock().unwrap(),
        [std::fs::canonicalize(folder.join("todo.md")).unwrap()]
    );
}

fn every_label(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, _| {
        window
            .elements()
            .into_iter()
            .filter_map(|element| element.label().map(str::to_owned))
            .collect()
    })
}

/// What the window showed in its folder, selected, rather than opened: a program.
fn faked_reveal(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Opened {
    let revealed: Opened = Arc::default();
    let given = revealed.clone();
    shell.update(cx, |s, _| {
        s.set_reveal(Arc::new(move |path: &Path| {
            given.lock().unwrap().push(path.to_owned())
        }))
    });
    revealed
}

#[gpui_kit::test]
fn a_markdown_link_to_a_file_of_the_place_opens_it_through_the_handler(cx: &mut TestAppContext) {
    let (user, text) = user(
        |folder, _| {
            format!(
                "See [the mock-up]({}/design/mock-up.html) now.",
                folder.display()
            )
        },
        |folder, _| {
            std::fs::create_dir_all(folder.join("design")).unwrap();
            std::fs::write(folder.join("design/mock-up.html"), "<p>mock-up</p>").unwrap();
        },
    );
    let folder = user.path("home/work/app");
    let src = format!("{}/design/mock-up.html", folder.display());
    let (shell, cx, opened) = said(&user, cx);
    let link = link_id(&text, "[the mock-up]", &src);

    until(
        &shell,
        cx,
        "the Markdown link is a link of the file",
        |cx| has(&link, cx),
    );
    settle(cx);
    assert_eq!(
        label(&link, cx).as_deref(),
        Some(format!("Open the file {src}").as_str())
    );
    assert_eq!(pending_frames(cx), 0, "at rest once the link is drawn");

    cx.update(|window, cx| window.click(link.clone(), cx));
    settle(cx);

    assert_eq!(
        *opened.lock().unwrap(),
        [std::fs::canonicalize(folder.join("design/mock-up.html")).unwrap()]
    );
}

#[gpui_kit::test]
fn a_markdown_link_to_a_refused_path_says_why_in_a_toast(cx: &mut TestAppContext) {
    let (user, text) = user(
        |folder, _| {
            format!(
                "See [the brief]({}/brief.md) first.",
                folder.parent().unwrap().display()
            )
        },
        |folder, _| std::fs::write(folder.parent().unwrap().join("brief.md"), "brief").unwrap(),
    );
    let src = format!("{}/brief.md", user.path("home/work").display());
    let (shell, cx, opened) = said(&user, cx);
    let link = link_id(&text, "[the brief]", &src);

    until(&shell, cx, "the refused link is drawn", |cx| has(&link, cx));
    settle(cx);
    cx.update(|window, cx| window.click(link.clone(), cx));
    settle(cx);

    assert!(opened.lock().unwrap().is_empty());
    let failures: Vec<String> = every_label(cx)
        .into_iter()
        .filter(|label| label.starts_with("Not opened"))
        .collect();
    assert!(
        failures
            .iter()
            .any(|label| label.ends_with("brief.md is outside what this agent may show")),
        "{:?}",
        every_label(cx)
    );
}

#[gpui_kit::test]
fn a_program_written_in_the_message_opens_its_folder_with_it_selected(cx: &mut TestAppContext) {
    let (user, text) = user(
        |folder, _| format!("Run {}/build.sh yourself.", folder.display()),
        |folder, _| std::fs::write(folder.join("build.sh"), "echo hi\n").unwrap(),
    );
    let folder = user.path("home/work/app");
    let src = format!("{}/build.sh", folder.display());
    let (shell, cx, opened) = said(&user, cx);
    let revealed = faked_reveal(&shell, cx);
    let link = link_id(&text, &src, &src);

    until(&shell, cx, "the program is a link", |cx| has(&link, cx));
    settle(cx);
    assert_eq!(
        label(&link, cx).as_deref(),
        Some(format!("Show {src} in its folder").as_str())
    );
    cx.update(|window, cx| window.click(link.clone(), cx));
    settle(cx);

    assert!(opened.lock().unwrap().is_empty(), "a program never opens");
    assert_eq!(
        *revealed.lock().unwrap(),
        [std::fs::canonicalize(folder.join("build.sh")).unwrap()]
    );
}

/// Clicks the start of the reply that writes `words`, where its first link is.
fn click_first_link(shell: &Entity<Shell>, words: &str, cx: &mut VisualTestContext) {
    let page = session_page(shell, cx);
    let at = |cx: &mut VisualTestContext| {
        page.read_with(cx, |page, cx| {
            page.conversation()
                .read(cx)
                .blocks()
                .iter()
                .position(|block| matches!(block, Block::Text { text } if text.contains(words)))
        })
    };
    until(shell, cx, "the reply is drawn", |cx| at(cx).is_some());
    settle(cx);
    let at = at(cx).unwrap();
    cx.update(|window, cx| {
        window.click_at(
            format!("row-{at}-text-region"),
            gpui_kit::point(px(4.), px(4.)),
            cx,
        )
    });
    settle(cx);
}

fn failures(cx: &mut VisualTestContext) -> Vec<String> {
    every_label(cx)
        .into_iter()
        .filter(|label| label.starts_with("Not opened"))
        .collect()
}

#[gpui_kit::test]
fn a_markdown_link_to_a_path_no_event_said_says_why_in_a_toast(cx: &mut TestAppContext) {
    let (user, _text) = user(
        |_, _| "[the notes](docs/notes.md) are ready.".to_owned(),
        |_, _| {},
    );
    let (shell, cx, opened) = said(&user, cx);

    click_first_link(&shell, "are ready", cx);

    assert!(opened.lock().unwrap().is_empty());
    assert!(
        failures(cx)
            .iter()
            .any(|label| label
                .contains("docs/notes.md is no web address nor a file this agent showed")),
        "{:?}",
        every_label(cx)
    );
}

#[gpui_kit::test]
fn a_markdown_link_of_another_scheme_says_why_in_a_toast(cx: &mut TestAppContext) {
    let (user, _text) = user(
        |_, _| "[write to us](mailto:team@example.org) any time.".to_owned(),
        |_, _| {},
    );
    let (shell, cx, opened) = said(&user, cx);

    click_first_link(&shell, "any time", cx);

    assert!(opened.lock().unwrap().is_empty());
    assert!(
        failures(cx)
            .iter()
            .any(|label| label
                .contains("mailto:team@example.org is no web address this window opens")),
        "{:?}",
        every_label(cx)
    );
}

#[gpui_kit::test]
fn a_markdown_link_to_an_html_file_opens_it_at_its_anchor(cx: &mut TestAppContext) {
    let (user, text) = user(
        |folder, _| {
            format!(
                "See [the second screen]({}/mock.html#screen-2).",
                folder.display()
            )
        },
        |folder, _| std::fs::write(folder.join("mock.html"), "<p id=screen-2>").unwrap(),
    );
    let folder = user.path("home/work/app");
    let src = format!("{}/mock.html#screen-2", folder.display());
    let (shell, cx, opened) = said(&user, cx);
    let link = link_id(&text, "[the second screen]", &src);

    until(&shell, cx, "the link is drawn", |cx| has(&link, cx));
    settle(cx);
    cx.update(|window, cx| window.click(link.clone(), cx));
    settle(cx);

    let real = std::fs::canonicalize(folder.join("mock.html")).unwrap();
    assert_eq!(
        *opened.lock().unwrap(),
        [PathBuf::from(format!("file://{}#screen-2", real.display()))]
    );
}

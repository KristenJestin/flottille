//! The documents in the window (`docs/documents.md`, "In the window"): the card of a version in
//! the conversation, the document beside it, its versions compared and restored, the rail's
//! Documents section. On GPUI's test platform in front of a real daemon whose agents are the fake
//! ACP agent, with a throwaway user. No window opens on a screen.

use crate::common;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::document_page::{self as page, block_id, title_row_id, version_id};
use flottille_window::document_send as sending;
use flottille_window::document_share as share;
use flottille_window::documents::{self, card_id, card_part, row_id, row_line_id};
use flottille_window::session::SessionPage;
use flottille_window::tree::session_id;
use flottille_window::written::{choice_id, keep_id, take_id};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Bounds, ElementId, Entity, EntityInputHandler as _, Modifiers, Pixels, TestAppContext,
    VisualTestContext, px, size,
};
use serde_json::{Value, json};

const WEEK: &str = "# The week in app\n\n14 to 18 December: two incidents closed.\n\n\
    ## What shipped\n\n- Sign-in keeps the page you asked for.\n- The export test is reliable.\n\n\
    ## The export\n\nThe test read the file before it was written.\n\n## Next week\n\n\
    1. Decide what happens to the old export.\n2. Write the notes.\n";

fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    set_up(&user);
    user
}

/// The project app, and what the agents answer.
fn set_up(user: &User) {
    user.fake_script(json!({"turns": [
        {"when": "[flottille:user]", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Here is the week."}}},
            {"say": "Answered."}]},
        {"when": "Start here.", "do": [{"say": "Started."}]}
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

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn idle(user: &User, agent: &str) {
    eventually("the end of its turn", || {
        user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] == "idle"
    });
}

/// The bot Ada, the default one, once it answered its first message: its id, its MCP session.
fn bot(user: &User) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    idle(user, &id);
    (id, Mcp::initialize(&url, &authorization))
}

fn document(mcp: &Mcp, arguments: Value) {
    let answer = mcp.call("document", arguments);
    assert!(!answer.error, "{}", answer.text);
}

/// Hands `text`: the document's id.
fn handed(user: &User, mcp: &Mcp, title: &str, kind: &str, text: &str) -> String {
    document(
        mcp,
        json!({"action": "hand", "title": title, "kind": kind, "text": text}),
    );
    let listed = user.call("document.list", json!({})).unwrap();
    listed["documents"][0]["id"].as_str().unwrap().to_owned()
}

fn change(mcp: &Mcp, id: &str, text: &str, changed: &str) {
    document(
        mcp,
        json!({"action": "change", "document": id, "text": text, "changed": changed}),
    );
}

fn window<'a>(
    user: &User,
    width: f32,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(width), px(900.)));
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
    mut check: impl FnMut(&mut VisualTestContext) -> bool,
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

fn found(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<Bounds<Pixels>> {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).map(|found| found.bounds()))
}

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    found(cx, id).is_some()
}

fn width(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> f32 {
    found(cx, id).map_or(0., |bounds| f32::from(bounds.size.width))
}

fn height(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> f32 {
    found(cx, id).map_or(0., |bounds| f32::from(bounds.size.height))
}

fn label(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// A click, and the frames it takes to settle.
fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

/// What `measure` is at each frame after `id` was clicked.
fn moving(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    id: impl Into<ElementId>,
    measure: impl Fn(&mut VisualTestContext) -> f32,
) -> Vec<f32> {
    let id = id.into();
    let mut seen = vec![measure(cx)];
    cx.update(|window, cx| window.click(id, cx));
    for _ in 0..30 {
        step(shell, cx);
        seen.push(measure(cx));
    }
    seen
}

/// It went from one end to the other through what is between, never back.
fn eased(seen: &[f32]) {
    let (first, last) = (seen[0], *seen.last().unwrap());
    assert!((first - last).abs() > 1., "nothing moved: {seen:?}");
    let up = last > first;
    let between = |at: &f32| (*at - first).abs() > 1. && (*at - last).abs() > 1.;
    assert!(seen.iter().filter(|at| between(at)).count() > 3, "{seen:?}");
    for pair in seen.windows(2) {
        let on = if up {
            pair[1] - pair[0]
        } else {
            pair[0] - pair[1]
        };
        assert!(on > -0.6, "it went back: {seen:?}");
    }
}

fn session_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |shell, cx| {
            shell.main().read(cx).session_page().cloned()
        })
        .expect("a session's page")
}

/// What is read of the document open, block by block.
fn lines(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    let page = session_page(shell, cx);
    page.read_with(cx, |page, cx| page.documents().read(cx).lines())
}

/// The bot's page, the card of `id` in its conversation.
fn on_its_page(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, version: u64) {
    let card = card_id(id, version);
    until(shell, cx, "the card", |cx| present(cx, card.clone()));
    settle(shell, cx);
}

/// Opens the document from its card's button, its text read.
fn opened(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, version: u64) {
    click(shell, cx, card_part(id, version, "open"));
    until(shell, cx, "its text", |cx| present(cx, block_id(0)));
    until(shell, cx, "its versions", |cx| {
        label(cx, page::SIDE_TOGGLE).is_some_and(|said| said.contains("Version"))
    });
    settle(shell, cx);
}

#[gpui_kit::test]
fn a_document_handed_is_a_card_that_opens_beside_the_conversation(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let (shell, cx) = window(&user, 1440., cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);

    let id = handed(&user, &mcp, "The week in app", "summary", WEEK);

    on_its_page(&shell, cx, &id, 1);
    assert_eq!(
        label(cx, card_part(&id, 1, "title")).as_deref(),
        Some("The week in app")
    );
    assert_eq!(
        label(cx, card_part(&id, 1, "kind")).as_deref(),
        Some("Summary · version 1")
    );
    assert_eq!(
        label(cx, card_part(&id, 1, "line")).as_deref(),
        Some("14 to 18 December: two incidents closed.")
    );
    assert!(!present(cx, card_part(&id, 1, "changes")), "the first one");
    // Under the message it comes with, as far as any two things of the conversation are.
    let page = session_page(&shell, cx);
    let said = page.read_with(cx, |page, cx| {
        let view = page.conversation().read(cx);
        view.blocks()
            .iter()
            .rposition(|block| matches!(block, Block::Text { text } if text == "Here is the week."))
    });
    let under = found(cx, format!("row-{}-meta", said.unwrap())).unwrap();
    let card = found(cx, card_id(&id, 1)).unwrap();
    let gap = f32::from(card.top() - under.top());
    assert!((16. ..=20.).contains(&gap), "{gap} under the message");
    let rail = width(cx, "session-rail");
    assert!(rail > 200., "the rail is a column: {rail}");

    // Its room eases open as the rail gives its own.
    let opening = moving(&shell, cx, card_part(&id, 1, "open"), |cx| {
        width(cx, "document-pane")
    });
    eased(&opening);
    until(&shell, cx, "its text", |cx| present(cx, block_id(0)));
    settle(&shell, cx);

    assert_eq!(width(cx, "session-rail"), 0.);
    let (talk, text) = (
        found(cx, "session-column").unwrap(),
        found(cx, "document-pane").unwrap(),
    );
    assert!(
        (380. ..=500.).contains(&f32::from(talk.size.width)),
        "the conversation stays: {talk:?}"
    );
    assert!(text.left() >= talk.right() - px(0.5), "{text:?} {talk:?}");
    assert!((f32::from(text.right()) - 1440.).abs() < 1., "{text:?}");
    let said = lines(&shell, cx);
    assert_eq!(said[0], "The week in app");
    assert_eq!(said[3], "Sign-in keeps the page you asked for.");

    // Closed, the page is as it was.
    let closing = moving(&shell, cx, page::CLOSE, |cx| width(cx, "document-pane"));
    eased(&closing);
    settle(&shell, cx);
    assert!(!present(cx, page::PAGE));
    assert_eq!(width(cx, "session-rail"), rail);
}

#[gpui_kit::test]
fn a_new_version_folds_the_card_before_and_says_what_changed(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, "The week in app", "summary", WEEK);
    let (shell, cx) = window(&user, 1440., cx);
    on_its_page(&shell, cx, &id, 1);
    let whole = height(cx, card_id(&id, 1));

    let next = WEEK.replace("before it was written", "too early");
    change(&mcp, &id, &next, "The export, shorter.");

    let second = card_id(&id, 2);
    until(&shell, cx, "the new card", |cx| present(cx, second.clone()));
    let mut heights = Vec::new();
    for _ in 0..40 {
        heights.push(height(cx, card_id(&id, 1)));
        step(&shell, cx);
    }
    let folded = height(cx, card_id(&id, 1));
    assert!(folded < whole * 0.6, "one line: {folded} of {whole}");
    assert!(
        heights.iter().any(|h| *h > folded + 2. && *h < whole - 2.),
        "it folds: {heights:?}"
    );
    assert_eq!(
        label(cx, card_part(&id, 2, "said")).as_deref(),
        Some("The export, shorter.")
    );

    click(&shell, cx, card_part(&id, 2, "changes"));

    until(&shell, cx, "what changed", |cx| present(cx, page::BAR));
    settle(&shell, cx);
    let said = lines(&shell, cx);
    assert!(
        said.contains(&"The test read the file [-before it was written.] [+too early.]".to_owned()),
        "{said:?}"
    );
    assert!(said.contains(&"# The week in app".to_owned()), "{said:?}");
}

#[gpui_kit::test]
fn two_versions_are_compared_and_one_is_restored(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, "The week in app", "summary", WEEK);
    let second = WEEK.replace("two incidents", "three incidents");
    change(&mcp, &id, &second, "The third incident.");
    let third = second.replace("2. Write the notes.\n", "");
    change(&mcp, &id, &third, "No notes this time.");
    let (shell, cx) = window(&user, 1760., cx);
    on_its_page(&shell, cx, &id, 3);
    opened(&shell, cx, &id, 3);
    assert_eq!(
        label(cx, version_id(1)).as_deref(),
        Some("Version 1 · Ada · now · First version")
    );

    // A version says what changed since the one before.
    click(&shell, cx, version_id(2));
    until(&shell, cx, "the comparison", |cx| present(cx, page::BAR));
    settle(&shell, cx);
    let said = lines(&shell, cx);
    assert_eq!(
        said[1], "14 to 18 December: [-two] [+three] incidents closed.",
        "{said:?}"
    );

    // The first has none before it: it is shown as it was, nothing marked in it.
    click(&shell, cx, version_id(1));
    until(&shell, cx, "the first version", |cx| {
        lines(&shell, cx)[1] == "14 to 18 December: two incidents closed."
    });
    settle(&shell, cx);
    assert!(present(cx, page::BAR) && !present(cx, page::FROM));
    click(&shell, cx, version_id(2));
    until(&shell, cx, "the comparison again", |cx| {
        present(cx, page::FROM)
    });

    // Any two of them: from the first to the last.
    click(&shell, cx, page::TO);
    click(&shell, cx, format!("{}-3", page::TO));
    click(&shell, cx, page::FROM);
    click(&shell, cx, format!("{}-1", page::FROM));
    let page = session_page(&shell, cx);
    until(&shell, cx, "the first with the last", |cx| {
        page.read_with(cx, |page, cx| {
            page.documents().read(cx).compared() == Some((Some(1), 3))
        })
    });
    let said = lines(&shell, cx);
    assert!(said.contains(&"[-Write the notes.]".to_owned()), "{said:?}");
    assert!(said[1].contains("[+three]"), "{said:?}");
    assert!(!present(cx, page::RESTORE), "the last is what it says");

    // Restored, it is a version more, the user's, and none is lost.
    click(&shell, cx, version_id(2));
    until(&shell, cx, "Restore", |cx| present(cx, page::RESTORE));
    settle(&shell, cx);
    click(&shell, cx, page::RESTORE);
    until(&shell, cx, "a fourth version", |cx| {
        present(cx, version_id(4))
    });
    settle(&shell, cx);
    assert!(!present(cx, page::BAR), "back to the text");
    assert_eq!(
        label(cx, version_id(4)).as_deref(),
        Some("Version 4 · You · now · Restored version 2")
    );
    let kept = user.call("document.show", json!({"document": id})).unwrap()["text"].clone();
    assert_eq!(kept, second.as_str());
    assert!(
        lines(&shell, cx).contains(&"Write the notes.".to_owned()),
        "its text again"
    );
}

#[gpui_kit::test]
fn a_late_restore_does_not_close_the_comparison_opened_since(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, "The week in app", "summary", WEEK);
    let second = WEEK.replace("two incidents", "three incidents");
    change(&mcp, &id, &second, "The third incident.");
    let third = second.replace("2. Write the notes.\n", "");
    change(&mcp, &id, &third, "No notes this time.");
    let (shell, cx) = window(&user, 1760., cx);
    on_its_page(&shell, cx, &id, 3);
    opened(&shell, cx, &id, 3);
    click(&shell, cx, version_id(2));
    until(&shell, cx, "Restore", |cx| present(cx, page::RESTORE));
    settle(&shell, cx);

    // Asked, and another comparison before it is answered.
    let documents = session_page(&shell, cx).read_with(cx, |page, _| page.documents().clone());
    cx.update(|window, cx| {
        window.click(page::RESTORE, cx);
        documents.update(cx, |documents, cx| documents.compare(Some(1), 3, cx));
    });

    until(&shell, cx, "a fourth version", |cx| {
        present(cx, version_id(4))
    });
    settle(&shell, cx);
    until(&shell, cx, "the comparison asked since", |cx| {
        documents.read_with(cx, |documents, _| documents.compared()) == Some((Some(1), 3))
    });
    assert!(present(cx, page::BAR), "it stays");
}

#[gpui_kit::test]
fn a_narrow_window_shows_the_document_alone_and_the_conversation_is_one_click_away(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (bot, mcp) = bot(&user);
    let id = handed(&user, &mcp, "The week in app", "summary", WEEK);
    let (shell, cx) = window(&user, 960., cx);
    on_its_page(&shell, cx, &id, 1);
    opened(&shell, cx, &id, 1);

    let column = found(cx, "session-column").unwrap();
    let pane = found(cx, "document-pane").unwrap();
    assert!(
        (f32::from(pane.size.width) - f32::from(column.size.width)).abs() < 1.,
        "it takes the page: {pane:?} {column:?}"
    );
    assert!(!present(cx, page::CLOSE), "the way back closes it");
    // The outline and the versions wait behind their button.
    assert!(!present(cx, page::SIDE_PANEL));
    click(&shell, cx, page::SIDE_TOGGLE);
    assert!(present(cx, version_id(1)));
    click(&shell, cx, page::SIDE_TOGGLE);
    assert!(!present(cx, page::SIDE_PANEL));

    // The bot says something out of sight: the way back says so.
    assert_eq!(width(cx, page::BACK_NEW), 0.);
    user.call("bot.send", json!({"bot": bot, "message": "And now?"}))
        .unwrap();
    until(&shell, cx, "the dot", |cx| width(cx, page::BACK_NEW) > 7.);

    click(&shell, cx, page::BACK);
    assert!(!present(cx, page::PAGE));
    assert!(present(cx, "bot-header"));
}

#[gpui_kit::test]
fn the_rail_lists_the_documents_folded(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let (shell, cx) = window(&user, 1440., cx);
    until(&shell, cx, "the section", |cx| {
        present(cx, documents::HEADING)
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, documents::NONE).as_deref(),
        Some("No document yet. Ask Ada for a summary, a plan or a note.")
    );

    let first = handed(&user, &mcp, "The week in app", "summary", WEEK);
    let second = handed(
        &user,
        &mcp,
        "A faster search",
        "plan",
        "# A faster search\n\nIn steps.\n",
    );
    change(&mcp, &first, &WEEK.replace("two", "three"), "Three.");

    until(&shell, cx, "both", |cx| {
        label(cx, "rail-documents-heading-count").as_deref() == Some("2")
            && present(cx, row_id(&first))
    });
    settle(&shell, cx);
    assert!(!present(cx, documents::NONE));
    // The last changed first, a line each: neither its versions nor its text.
    let (above, under) = (
        found(cx, row_id(&first)).unwrap(),
        found(cx, row_id(&second)).unwrap(),
    );
    assert!(above.bottom() <= under.top() + px(0.5));
    assert!(f32::from(above.size.height) < 60., "{above:?}");
    assert_eq!(
        label(cx, row_id(&second)).as_deref(),
        Some("A faster search · Plan · now")
    );
    assert!(present(cx, row_line_id(&second)));

    // The heading folds them; one opens as its card does.
    let folding = moving(&shell, cx, documents::HEADING, |cx| {
        height(cx, documents::AREA)
    });
    eased(&folding);
    click(&shell, cx, documents::HEADING);
    click(&shell, cx, row_id(&second));
    until(&shell, cx, "its text", |cx| present(cx, block_id(0)));
    assert_eq!(lines(&shell, cx)[0], "A faster search");

    // Removed by the command line, it leaves the rail and the page.
    user.call("document.remove", json!({"document": second}))
        .unwrap();
    until(&shell, cx, "it is gone", |cx| {
        !present(cx, page::PAGE) && !present(cx, row_id(&second))
    });
}

#[gpui_kit::test]
fn a_list_of_documents_longer_than_one_answer_is_whole_in_the_rail(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, "The week in app", "summary", WEEK);
    // 200 more made before it, each with 10,000 characters: twice what one answer holds.
    let mut db = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let writing = db.transaction().unwrap();
    for n in 1..=200 {
        let one = format!("d{n:03}");
        writing
            .execute(
                "INSERT INTO documents (id, agent, project, title, kind, known, created_at) \
                 SELECT ?1, agent, project, title, kind, known, created_at - ?2 FROM documents \
                 WHERE id = ?3",
                rusqlite::params![one, n, id],
            )
            .unwrap();
        writing
            .execute(
                "INSERT INTO document_versions SELECT ?1, number, writer, ?2, text, given, \
                 at - ?3 FROM document_versions WHERE document = ?4",
                rusqlite::params![one, "x".repeat(10_000), n, id],
            )
            .unwrap();
    }
    writing.commit().unwrap();

    let (shell, cx) = window(&user, 1440., cx);
    until(&shell, cx, "its documents", |cx| present(cx, row_id(&id)));
    let page = session_page(&shell, cx);
    page.read_with(cx, |page, cx| {
        let list = page.documents().read(cx).list().read(cx);
        assert_eq!(list.documents().len(), 201);
        assert_eq!(list.documents()[0].id, id, "the last changed first");
    });
}

#[gpui_kit::test]
fn a_session_s_document_is_in_its_rail_and_opens_beside_it(cx: &mut TestAppContext) {
    let user = user();
    let opened_before = user.received_requests("session/new").len();
    let session = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "Start here."}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (url, authorization) = server_of(&user, opened_before);
    idle(&user, &session);
    let mcp = Mcp::initialize(&url, &authorization);
    let (shell, cx) = window(&user, 1440., cx);
    until(&shell, cx, "the session", |cx| {
        present(cx, session_id(&session))
    });
    settle(&shell, cx);
    click(&shell, cx, session_id(&session));
    until(&shell, cx, "its page", |cx| {
        present(cx, "rail-agents-heading")
    });
    assert!(!present(cx, documents::HEADING), "it handed none");

    let id = handed(&user, &mcp, "The week in app", "summary", WEEK);

    until(&shell, cx, "its row", |cx| present(cx, row_id(&id)));
    settle(&shell, cx);
    click(&shell, cx, row_id(&id));
    until(&shell, cx, "its versions", |cx| {
        label(cx, page::SIDE_TOGGLE).is_some_and(|said| said.contains("Version 1"))
    });
    // Its rail is a drawer meanwhile, and its versions are the agent's.
    settle(&shell, cx);
    assert!(present(cx, "open-rail"));
    if !present(cx, version_id(1)) {
        click(&shell, cx, page::SIDE_TOGGLE);
    }
    assert_eq!(
        label(cx, version_id(1)).as_deref(),
        Some("Version 1 · The agent · now · First version")
    );
}

#[gpui_kit::test]
fn a_long_document_builds_what_is_in_sight_and_its_outline_leads_through_it(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (_, mcp) = bot(&user);
    let mut long = String::from("# A long plan\n\nIn many parts.\n");
    for part in 0..60 {
        long.push_str(&format!("\n## Part {part}\n"));
        for line in 0..5 {
            long.push_str(&format!(
                "\nLine {line} of part {part}, and what it says.\n"
            ));
        }
    }
    let id = handed(&user, &mcp, "A long plan", "plan", &long);
    let (shell, cx) = window(&user, 1760., cx);
    on_its_page(&shell, cx, &id, 1);
    opened(&shell, cx, &id, 1);

    assert_eq!(lines(&shell, cx).len(), 362);
    assert!(!present(cx, block_id(200)) && !present(cx, block_id(361)));
    assert!(present(cx, block_id(0)), "it opens at its start");

    // Part 2 is near: the text glides there.
    let at = 2 + 2 * 6;
    click(&shell, cx, title_row_id(at));
    let (title, text) = (
        found(cx, block_id(at)).unwrap(),
        found(cx, page::TEXT).unwrap(),
    );
    let under = f32::from(title.top() - text.top());
    assert!((20. ..60.).contains(&under), "{under} under the top");
    // The text's own title is out of sight: the header says it.
    assert_eq!(label(cx, page::TITLE).as_deref(), Some("A long plan"));
}

#[gpui_kit::test]
fn a_selection_goes_from_one_block_of_a_document_to_another(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, "The week in app", "summary", WEEK);
    let (shell, cx) = window(&user, 1760., cx);
    on_its_page(&shell, cx, &id, 1);
    opened(&shell, cx, &id, 1);

    let none = gpui_kit::Modifiers::default();
    let left = gpui_kit::MouseButton::Left;
    let (first, last) = (
        found(cx, block_id(1)).unwrap(),
        found(cx, block_id(2)).unwrap(),
    );
    let from = gpui_kit::point(first.left() + px(20.), first.center().y);
    let to = gpui_kit::point(last.left() + px(60.), last.center().y);
    cx.simulate_mouse_move(from, None, none);
    settle(&shell, cx);
    cx.simulate_mouse_down(from, left, none);
    for part in 1..=10 {
        cx.simulate_mouse_move(from + (to - from) * (part as f32 / 10.), left, none);
        step(&shell, cx);
    }
    cx.simulate_mouse_up(to, left, none);
    settle(&shell, cx);

    cx.simulate_keystrokes("ctrl-c");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    let selected = copied.unwrap_or_default();
    assert!(selected.contains("incidents closed."), "{selected:?}");
    assert!(selected.contains("What"), "{selected:?}");
}

#[gpui_kit::test]
fn a_version_handed_while_it_is_read_keeps_the_place(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, "The week in app", "summary", WEEK);
    let (shell, cx) = window(&user, 1760., cx);
    on_its_page(&shell, cx, &id, 1);
    opened(&shell, cx, &id, 1);

    change(
        &mcp,
        &id,
        &WEEK.replace("The test read", "The test had read"),
        "One word.",
    );

    until(&shell, cx, "the new words", |cx| {
        lines(&shell, cx)
            .iter()
            .any(|line| line.starts_with("The test had read"))
    });
    settle(&shell, cx);
    assert!(present(cx, version_id(2)));
    assert_eq!(
        label(cx, page::SIDE_TOGGLE).as_deref(),
        Some("Hide the outline and versions, Version 2")
    );
}

#[gpui_kit::test]
fn a_comparison_asked_of_one_document_is_never_drawn_on_another(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let first = handed(&user, &mcp, "The week in app", "summary", WEEK);
    change(&mcp, &first, &WEEK.replace("two", "three"), "Three.");
    let plan = "# A faster search\n\nIn steps.\n";
    let second = handed(&user, &mcp, "A faster search", "plan", plan);
    change(&mcp, &second, &plan.replace("steps", "two steps"), "Two.");
    let (shell, cx) = window(&user, 1760., cx);
    on_its_page(&shell, cx, &second, 2);
    opened(&shell, cx, &first, 2);

    // The other is opened before the answer.
    let page = session_page(&shell, cx);
    cx.update(|window, cx| window.click(version_id(2), cx));
    page.update(cx, |page, cx| {
        page.open_document(&second, documents::Showing::Text, cx)
    });

    until(&shell, cx, "the other's text", |cx| {
        lines(&shell, cx).first().map(String::as_str) == Some("A faster search")
    });
    for _ in 0..20 {
        settle(&shell, cx);
        std::thread::sleep(Duration::from_millis(10));
        assert!(!present(cx, page::BAR), "nothing is compared");
        assert_eq!(lines(&shell, cx), ["A faster search", "In two steps."]);
    }
}

#[gpui_kit::test]
fn a_comparison_shows_what_changed_in_no_word(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let before = "# Steps\n\nThe reason for it, first said here.\n\nSee the plan of the year.\n\n\
        What is left to do now.\n\n- [ ] Write it\n- [ ] Read it\n\n\
        | Project | Merged | Opened |\n|---|---|---|\n| app | 8 | 3 |\n";
    let after = "# Steps\n\nSee the plan of the year.\n\nWhat is left to do now.\n\n\
        The reason for it, first said here.\n\n- [x] Write it\n- [ ] Read it\n\n\
        | Project | Opened |\n|---|---|\n| app | 3 |\n";
    let id = handed(&user, &mcp, "Steps", "plan", before);
    change(&mcp, &id, after, "One step done.");
    let (shell, cx) = window(&user, 1440., cx);
    on_its_page(&shell, cx, &id, 2);
    click(&shell, cx, card_part(&id, 2, "changes"));
    until(&shell, cx, "what changed", |cx| present(cx, page::BAR));
    settle(&shell, cx);

    assert_eq!(
        lines(&shell, cx),
        [
            "# Steps",
            "See the plan of the year.",
            "What is left to do now.",
            "Moved: The reason for it, first said here.",
            "[ ] [x] Write it",
            "[ ] Read it",
            "Project | [-Merged] | Opened",
            "app | [-8] | 3",
        ]
    );
}

#[gpui_kit::test]
fn a_version_that_changes_above_and_below_keeps_the_line_being_read(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let mut long = String::from("# A long plan\n");
    for line in 0..200 {
        long.push_str(&format!("\nLine {line} of it, and what it says.\n"));
    }
    let id = handed(&user, &mcp, "A long plan", "plan", &long);
    let (shell, cx) = window(&user, 1440., cx);
    on_its_page(&shell, cx, &id, 1);
    opened(&shell, cx, &id, 1);
    let page = session_page(&shell, cx);
    let field = page.read_with(cx, |page, cx| {
        page.documents().read(cx).field().unwrap().clone()
    });
    let text = found(cx, page::TEXT).unwrap();
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: text.center(),
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-1500.))),
        ..Default::default()
    });
    settle(&shell, cx);
    let read = |cx: &mut VisualTestContext| {
        let (first, top) = field.read_with(cx, |field, _| {
            let first = field.first_in_sight();
            (first, field.top_of(first))
        });
        (lines(&shell, cx)[first].clone(), top)
    };
    let before = read(cx);
    assert!(before.0.starts_with("Line ") && before.0 != "Line 0 of it, and what it says.");

    let next = long
        .replace("\nLine 2 of it,", "\nOne more.\n\nThe second of it,")
        .replace("Line 150 of it", "The last but fifty of it");
    change(&mcp, &id, &next, "Two of them.");

    until(&shell, cx, "the new words", |cx| {
        lines(&shell, cx).contains(&"One more.".to_owned())
    });
    settle(&shell, cx);
    assert_eq!(read(cx), before);
    assert_eq!(lines(&shell, cx).len(), 202);
}

#[gpui_kit::test]
fn a_version_handed_while_the_text_is_on_its_way_is_the_one_shown(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, "The week in app", "summary", WEEK);
    let (shell, cx) = window(&user, 1760., cx);
    on_its_page(&shell, cx, &id, 1);

    cx.update(|window, cx| window.click(card_part(&id, 1, "open"), cx));
    change(&mcp, &id, &WEEK.replace("two", "three"), "Three.");

    until(&shell, cx, "the last version", |cx| {
        lines(&shell, cx).get(1).map(String::as_str)
            == Some("14 to 18 December: three incidents closed.")
            && present(cx, version_id(2))
    });
}

/// A click past the last word of the passage `at`, and `words` typed there.
fn written_after(shell: &Entity<Shell>, cx: &mut VisualTestContext, at: usize, words: &str) {
    let passage = found(cx, block_id(at)).unwrap();
    let place = gpui_kit::point(passage.right() - px(2.), passage.bottom() - px(8.));
    cx.simulate_click(place, Modifiers::default());
    step(shell, cx);
    cx.simulate_input(words);
    step(shell, cx);
}

fn text_of(user: &User, id: &str) -> String {
    let shown = user.call("document.show", json!({"document": id})).unwrap();
    shown["text"].as_str().unwrap().to_owned()
}

/// The user's correction is saved: its text, once the header says so.
fn saved(shell: &Entity<Shell>, cx: &mut VisualTestContext, user: &User, id: &str, text: &str) {
    until(shell, cx, "it is saved", |_| text_of(user, id) == text);
    until(shell, cx, "the word", |cx| {
        label(cx, page::STATUS).as_deref() == Some("Saved")
    });
}

/// The week open from its card, in a window with room for all of it.
fn week_open<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Mcp, String, Entity<Shell>, &'a mut VisualTestContext) {
    let (_, mcp) = bot(user);
    let id = handed(user, &mcp, "The week in app", "summary", WEEK);
    let (shell, cx) = window(user, 1760., cx);
    on_its_page(&shell, cx, &id, 1);
    opened(&shell, cx, &id, 1);
    (mcp, id, shell, cx)
}

#[gpui_kit::test]
fn the_text_is_corrected_in_place_and_saves_by_itself(cx: &mut TestAppContext) {
    let user = user();
    let (_, id, shell, cx) = week_open(&user, cx);
    assert_eq!(
        label(cx, page::STATUS).as_deref(),
        Some("Click the text to correct it")
    );

    written_after(&shell, cx, 1, " A calm week.");

    assert_eq!(label(cx, page::STATUS).as_deref(), Some("Saving…"));
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    saved(&shell, cx, &user, &id, &mine);
    until(&shell, cx, "its version", |cx| present(cx, version_id(2)));
    assert!(
        label(cx, version_id(2)).unwrap().contains(" · You · "),
        "the user's"
    );
    // Said over the composer until the next message takes it.
    until(&shell, cx, "what Ada reads", |cx| {
        label(cx, "session-corrections").as_deref()
            == Some("Ada reads your correction with your next message.")
    });

    // More of theirs goes in the same version; the word goes by itself.
    written_after(&shell, cx, 1, " Really.");
    let more = mine.replace("A calm week.", "A calm week. Really.");
    saved(&shell, cx, &user, &id, &more);
    until(&shell, cx, "nothing said", |cx| {
        label(cx, page::STATUS).is_none_or(|said| said.is_empty())
    });
    assert!(!present(cx, version_id(3)));
    assert!(present(cx, block_id(1)), "the text stays where it is");
}

#[gpui_kit::test]
fn the_line_in_the_margin_marks_what_the_user_corrected(cx: &mut TestAppContext) {
    let user = user();
    let (mcp, id, shell, cx) = week_open(&user, cx);
    let mark = |at: usize| format!("document-block-{at}-mark");
    assert!(!present(cx, mark(1)));

    written_after(&shell, cx, 1, " A calm week.");

    settle(&shell, cx);
    assert!(present(cx, mark(1)));
    assert!(!present(cx, mark(0)) && !present(cx, mark(3)));
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    saved(&shell, cx, &user, &id, &mine);
    settle(&shell, cx);
    assert!(present(cx, mark(1)), "it stays once it is saved");

    // Opened again, it is still marked.
    click(&shell, cx, page::CLOSE);
    opened(&shell, cx, &id, 1);
    until(&shell, cx, "the mark again", |cx| present(cx, mark(1)));

    // The agent's next version starts from there: nothing is corrected since.
    let next = WEEK.replace("The test read", "The test had read");
    change(&mcp, &id, &next, "One word.");
    until(&shell, cx, "its version", |cx| present(cx, version_id(3)));
    settle(&shell, cx);
    assert!(!present(cx, mark(1)));
    let said = lines(&shell, cx);
    assert!(said[1].ends_with("A calm week."), "{said:?}");
}

#[gpui_kit::test]
fn both_wrote_the_same_passage_the_user_keeps_or_takes(cx: &mut TestAppContext) {
    let user = user();
    let (mcp, id, shell, cx) = week_open(&user, cx);
    written_after(&shell, cx, 1, " A calm week.");
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    saved(&shell, cx, &user, &id, &mine);
    let last = found(cx, block_id(5)).unwrap().top();

    let its = WEEK.replace("two incidents closed.", "three incidents closed.");
    change(&mcp, &id, &its, "The third incident.");

    // The user's words stay, the others unfold under them.
    until(&shell, cx, "the choice", |cx| present(cx, choice_id(1)));
    let mut tops = Vec::new();
    for _ in 0..40 {
        tops.push(f32::from(found(cx, block_id(5)).unwrap().top()));
        step(&shell, cx);
    }
    eased(&tops);
    let choice = found(cx, choice_id(1)).unwrap();
    let passage = found(cx, block_id(1)).unwrap();
    assert!(choice.top() >= passage.bottom(), "{choice:?} {passage:?}");
    assert_eq!(
        label(cx, "document-choice-1-words").as_deref(),
        Some("14 to 18 December: three incidents closed.")
    );
    assert_eq!(
        label(cx, page::CHOICES).as_deref(),
        Some("You and Ada both changed 1 passage. Your words are kept.")
    );
    assert_eq!(text_of(&user, &id), mine);

    // Theirs kept, the card folds away and nothing else moves.
    click(&shell, cx, keep_id(1));
    until(&shell, cx, "it is settled", |_| {
        let shown = user.call("document.show", json!({"document": id})).unwrap();
        shown["choices"] == json!([])
    });
    settle(&shell, cx);
    assert!(!present(cx, choice_id(1)) && !present(cx, page::CHOICES));
    assert!((found(cx, block_id(5)).unwrap().top() - last).abs() < px(1.));

    // Another one, whose other words are taken.
    let again = its.replace("three incidents", "four incidents");
    change(&mcp, &id, &again, "And a fourth.");
    until(&shell, cx, "the second choice", |cx| {
        present(cx, choice_id(2))
    });
    settle(&shell, cx);
    click(&shell, cx, take_id(2));
    until(&shell, cx, "its words", |_| text_of(&user, &id) == again);
    until(&shell, cx, "them in the text", |cx| {
        lines(&shell, cx)[1].contains("four incidents")
    });
    settle(&shell, cx);
    assert!(!present(cx, choice_id(2)));
}

#[gpui_kit::test]
fn a_version_handed_while_the_user_writes_is_merged_with_it(cx: &mut TestAppContext) {
    let user = user();
    let (mcp, id, shell, cx) = week_open(&user, cx);

    // Typed, not saved yet, when the bot's comes.
    written_after(&shell, cx, 1, " A calm week.");
    change(
        &mcp,
        &id,
        &WEEK.replace("The test read", "The test had read"),
        "One word.",
    );

    let both = WEEK
        .replace("closed.", "closed. A calm week.")
        .replace("The test read", "The test had read");
    saved(&shell, cx, &user, &id, &both);
    until(&shell, cx, "both in the text", |cx| {
        let said = lines(&shell, cx);
        said[1].ends_with("A calm week.")
            && said.iter().any(|line| line.starts_with("The test had"))
    });
}

#[gpui_kit::test]
fn a_page_left_at_once_saves_what_was_written(cx: &mut TestAppContext) {
    let user = user();
    let (_, id, shell, cx) = week_open(&user, cx);
    written_after(&shell, cx, 1, " A calm week.");
    cx.update(|window, cx| window.click(page::CLOSE, cx));
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    until(&shell, cx, "it is saved", |_| text_of(&user, &id) == mine);
}

/// How a window's new connections reach its daemon.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Open,
    /// Nothing answers.
    Cut,
    /// A correction is made, its answer lost.
    Deaf,
}

type Ways = Arc<Mutex<Way>>;

/// A window on the documents' folder of `user`, whose connections go as the way says.
fn window_on<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Ways, Entity<Shell>, &'a mut VisualTestContext) {
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    let folder = user.path("corrections");
    cx.update(|cx| {
        flottille_window::init_with(env, cx);
        flottille_window::keep_corrections_in(folder, cx);
    });
    let (way, reached) = (Arc::new(Mutex::new(Way::Open)), user.connector());
    let now = way.clone();
    let connect: flottille_window::link::Connect = Arc::new(move || {
        let way = *now.lock().unwrap();
        match way {
            Way::Open => reached(),
            Way::Cut => Err(std::io::Error::other("nothing answers")),
            Way::Deaf => deaf(reached()?),
        }
    });
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1760.), px(900.)));
    (way, shell, cx)
}

/// A connection to `daemon` that ends as a correction is answered.
fn deaf(daemon: UnixStream) -> std::io::Result<UnixStream> {
    let (window, ours) = UnixStream::pair()?;
    std::thread::spawn(move || {
        let mut answers = BufReader::new(daemon.try_clone().unwrap());
        for line in BufReader::new(ours.try_clone().unwrap()).lines() {
            let Ok(line) = line else { break };
            writeln!(&daemon, "{line}").unwrap();
            let mut answer = String::new();
            answers.read_line(&mut answer).unwrap();
            if line.contains("document.edit") {
                break;
            }
            write!(&ours, "{answer}").unwrap();
        }
        ours.shutdown(std::net::Shutdown::Both).ok();
    });
    Ok(window)
}

/// The week open in such a window.
fn week_on<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Ways, String, Entity<Shell>, &'a mut VisualTestContext) {
    let (_, mcp) = bot(user);
    let id = handed(user, &mcp, "The week in app", "summary", WEEK);
    let (way, shell, cx) = window_on(user, cx);
    on_its_page(&shell, cx, &id, 1);
    opened(&shell, cx, &id, 1);
    (way, id, shell, cx)
}

/// The files of the words no machine took.
fn left_in_files(user: &User) -> Vec<String> {
    let files = std::fs::read_dir(user.path("corrections"));
    let files = files
        .into_iter()
        .flatten()
        .flatten()
        .map(|file| file.path());
    files
        .filter(|file| file.extension().is_some_and(|end| end == "md"))
        .map(|file| std::fs::read_to_string(file).unwrap())
        .collect()
}

fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |shell, cx| {
        let toasts = shell.toasts().read(cx).toasts();
        toasts.map(|toast| toast.title().to_owned()).collect()
    })
}

#[gpui_kit::test]
fn a_save_that_fails_is_tried_again_and_loses_nothing(cx: &mut TestAppContext) {
    let user = user();
    let (way, id, shell, cx) = week_on(&user, cx);

    *way.lock().unwrap() = Way::Cut;
    written_after(&shell, cx, 1, " A calm week.");
    until(&shell, cx, "it is said", |cx| {
        label(cx, page::STATUS).as_deref() == Some("Not saved, trying again")
    });
    assert_eq!(text_of(&user, &id), WEEK);

    // Closed and opened again meanwhile, the words are there, and more goes after them.
    click(&shell, cx, page::CLOSE);
    click(&shell, cx, card_part(&id, 1, "open"));
    until(&shell, cx, "the words", |cx| {
        let said = lines(&shell, cx);
        said.get(1)
            .is_some_and(|line| line.ends_with("A calm week."))
    });
    settle(&shell, cx);
    written_after(&shell, cx, 1, " Really.");

    *way.lock().unwrap() = Way::Open;
    let mine = WEEK.replace("closed.", "closed. A calm week. Really.");
    until(&shell, cx, "both are saved", |_| {
        text_of(&user, &id) == mine
    });
}

#[gpui_kit::test]
fn a_page_left_for_another_saves_what_was_written(cx: &mut TestAppContext) {
    let user = user();
    let (_, id, shell, cx) = week_open(&user, cx);
    let session = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "Start here."}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    until(&shell, cx, "the session", |cx| {
        present(cx, session_id(&session))
    });
    settle(&shell, cx);

    written_after(&shell, cx, 1, " A calm week.");
    cx.update(|window, cx| window.click(session_id(&session), cx));

    until(&shell, cx, "the other page", |cx| !present(cx, page::PAGE));
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    until(&shell, cx, "it is saved", |_| text_of(&user, &id) == mine);
}

#[gpui_kit::test]
fn a_window_closed_at_once_saves_what_was_written(cx: &mut TestAppContext) {
    let user = user();
    let (_, id, shell, cx) = week_open(&user, cx);
    written_after(&shell, cx, 1, " A calm week.");

    shell.update(cx, |shell, cx| shell.closing(cx));

    let mine = WEEK.replace("closed.", "closed. A calm week.");
    assert_eq!(text_of(&user, &id), mine);
}

#[gpui_kit::test]
fn what_is_undone_in_a_document_is_saved_as_it_was(cx: &mut TestAppContext) {
    let user = user();
    let (_, id, shell, cx) = week_open(&user, cx);
    written_after(&shell, cx, 1, " A calm week.");
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    saved(&shell, cx, &user, &id, &mine);
    settle(&shell, cx);

    // A word or a blank at a time.
    for _ in 0..6 {
        cx.simulate_keystrokes("ctrl-z");
    }

    until(&shell, cx, "it is as it was", |_| {
        text_of(&user, &id) == WEEK
    });
    settle(&shell, cx);
    assert!(!present(cx, "document-block-1-mark"), "nothing corrected");
}

#[gpui_kit::test]
fn a_passage_written_above_a_choice_leaves_it_under_its_own(cx: &mut TestAppContext) {
    let user = user();
    let (mcp, id, shell, cx) = week_open(&user, cx);
    written_after(&shell, cx, 3, " Always.");
    let mine = WEEK.replace("you asked for.", "you asked for. Always.");
    saved(&shell, cx, &user, &id, &mine);
    change(
        &mcp,
        &id,
        &WEEK.replace("the page you asked for.", "every page."),
        "Every page.",
    );
    until(&shell, cx, "the choice", |cx| present(cx, choice_id(1)));
    settle(&shell, cx);

    written_after(&shell, cx, 1, "");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("A calm week.");
    settle(&shell, cx);

    let said = lines(&shell, cx);
    assert_eq!(said[2], "A calm week.", "{said:?}");
    assert!(said[4].ends_with("Always."), "{said:?}");
    let (own, next) = (
        found(cx, block_id(4)).unwrap(),
        found(cx, block_id(5)).unwrap(),
    );
    let choice = found(cx, choice_id(1)).unwrap();
    assert!(choice.top() >= own.bottom(), "{choice:?} {own:?}");
    assert!(choice.bottom() <= next.top(), "{choice:?} {next:?}");
    // The bot's version has what was corrected before it: the new passage alone is since.
    assert!(present(cx, "document-block-2-mark"));
    assert!(!present(cx, "document-block-4-mark"));
}

#[gpui_kit::test]
fn a_passage_taken_out_then_changed_by_the_bot_is_shown_where_it_was(cx: &mut TestAppContext) {
    let user = user();
    let (mcp, id, shell, cx) = week_open(&user, cx);
    let line = "- Sign-in keeps the page you asked for.\n";
    assert!(WEEK.contains(line), "the week has it");
    let mine = WEEK.replace(line, "");
    user.call(
        "document.edit",
        json!({"document": id, "text": mine, "from": WEEK}),
    )
    .unwrap();
    until(&shell, cx, "it is gone", |cx| {
        let said = lines(&shell, cx);
        !said.iter().any(|line| line.starts_with("Sign-in"))
    });

    change(
        &mcp,
        &id,
        &WEEK.replace("the page you asked for.", "every page you asked for."),
        "Every page.",
    );

    until(&shell, cx, "the choice", |cx| present(cx, choice_id(1)));
    settle(&shell, cx);
    assert_eq!(
        label(cx, "document-choice-1-words").as_deref(),
        Some("Sign-in keeps every page you asked for.")
    );
    let (title, next) = (
        found(cx, block_id(2)).unwrap(),
        found(cx, block_id(3)).unwrap(),
    );
    let choice = found(cx, choice_id(1)).unwrap();
    assert!(choice.top() >= title.bottom() && choice.bottom() <= next.top());

    // Taken, it is back where it was.
    click(&shell, cx, take_id(1));
    until(&shell, cx, "its words", |cx| {
        lines(&shell, cx)[3] == "Sign-in keeps every page you asked for."
    });
}

#[gpui_kit::test]
fn a_correction_written_as_its_machine_goes_off_waits_and_is_merged_there(cx: &mut TestAppContext) {
    let away = week_there();
    let (pc, server, id) = (&away.pc, &away.server, away.id.clone());
    let (shell, cx) = on_ada_s_page(&away, cx);
    on_its_page(&shell, cx, &id, 1);
    opened(&shell, cx, &id, 1);

    off(&away);
    written_after(&shell, cx, 1, " A calm week.");
    until(&shell, cx, "it is kept here", |cx| {
        label(cx, page::STATUS).as_deref() == Some(KEPT)
    });

    server.user.status();
    pc.wait_for("server", "online");
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    until(&shell, cx, "it is merged there", |_| {
        text_of(&server.user, &id) == mine
    });
    until(&shell, cx, "its version", |cx| present(cx, version_id(2)));
    assert!(lines(&shell, cx)[1].ends_with("A calm week."), "it stays");
}

/// Each key and its frame in a text of 2,000 lines, said. A frame's 16 ms are held only in a build
/// for speed, which the CI does not make: run it there by hand when the text or its page changes.
/// They are the middle key's: on a runner some take longer, nearly all of it in the kit's field.
#[gpui_kit::test]
fn typing_in_a_document_of_two_thousand_lines_draws_no_slow_frame(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let mut long = String::from("# A long plan\n\nIn many parts.\n");
    let mut part = 0;
    while long.lines().count() < 2_000 {
        part += 1;
        long.push_str(&format!(
            "\n## Part {part}\n\nWhat it **says**, and [why](https://a.test/{part}).\n\n\
             - One step of part {part}\n- Another, of its own\n\n\
             | Project | Merged |\n|---|---|\n| app | {part} |\n"
        ));
    }
    let id = handed(&user, &mcp, "A long plan", "plan", &long);
    let (shell, cx) = window(&user, 1760., cx);
    on_its_page(&shell, cx, &id, 1);
    let start = Instant::now();
    opened(&shell, cx, &id, 1);
    println!("opened and settled in {:?}", start.elapsed());
    written_after(&shell, cx, 1, "");

    let (mut keys, mut after) = (Vec::new(), Vec::new());
    for _ in 0..60 {
        // The key, with the frame that shows it; then the one after, the header's word fading.
        let start = Instant::now();
        cx.simulate_input("x");
        keys.push(start.elapsed());
        let start = Instant::now();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        after.push(start.elapsed());
        step(&shell, cx);
    }
    keys.sort();
    after.sort();
    println!(
        "{} lines, {} bytes: a key and its frame {:?} (the longest {:?}), the frame after {:?}",
        long.lines().count(),
        long.len(),
        keys[30],
        keys[59],
        after[30]
    );
    let frame = Duration::from_millis(16);
    assert!(cfg!(debug_assertions) || (keys[30] < frame && after[30] < frame));
    let mine = long.replace("many parts.", &format!("many parts.{}", "x".repeat(60)));
    until(&shell, cx, "it is saved", |_| text_of(&user, &id) == mine);
}

#[gpui_kit::test]
fn a_version_that_comes_while_a_letter_is_composed_is_not_undone(cx: &mut TestAppContext) {
    let user = user();
    let (mcp, id, shell, cx) = week_open(&user, cx);
    written_after(&shell, cx, 1, "");
    let page = session_page(&shell, cx);
    let field = page.read_with(cx, |page, cx| {
        page.documents().read(cx).field().unwrap().clone()
    });
    // A dead key: the letter is not written yet.
    field.update_in(cx, |field, window, cx| {
        field.replace_and_mark_text_in_range(None, "´", None, window, cx)
    });
    step(&shell, cx);

    let next = WEEK.replace("The test read", "The test had read");
    change(&mcp, &id, &next, "One word.");
    until(&shell, cx, "its version", |cx| present(cx, version_id(2)));
    settle(&shell, cx);
    field.update_in(cx, |field, window, cx| {
        field.replace_text_in_range(None, "é", window, cx)
    });

    let both = next.replace("closed.", "closed.é");
    saved(&shell, cx, &user, &id, &both);
    until(&shell, cx, "both in the text", |cx| {
        let said = lines(&shell, cx);
        said[1].ends_with("closed.é") && said.iter().any(|line| line.starts_with("The test had"))
    });
}

#[gpui_kit::test]
fn a_correction_nothing_takes_is_left_in_a_file_the_next_window_says(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    let user = user();
    let (way, id, shell, cx) = week_on(&user, first);
    *way.lock().unwrap() = Way::Cut;
    written_after(&shell, cx, 1, " A calm week.");
    until(&shell, cx, "it is said", |cx| {
        label(cx, page::STATUS).as_deref() == Some("Not saved, trying again")
    });

    shell.update(cx, |shell, cx| shell.closing(cx));

    assert_eq!(text_of(&user, &id), WEEK);
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    assert_eq!(left_in_files(&user), [mine]);

    let (_, shell, cx) = window_on(&user, second);
    let said = "Your last words in “The week in app” were not saved";
    assert_eq!(toasts(&shell, cx), [said]);
}

#[gpui_kit::test]
fn a_document_removed_leaves_the_words_not_saved_in_a_file(cx: &mut TestAppContext) {
    let user = user();
    let (way, id, shell, cx) = week_on(&user, cx);
    *way.lock().unwrap() = Way::Cut;
    written_after(&shell, cx, 1, " A calm week.");
    until(&shell, cx, "it is said", |cx| {
        label(cx, page::STATUS).as_deref() == Some("Not saved, trying again")
    });

    user.call("document.remove", json!({"document": id}))
        .unwrap();

    until(&shell, cx, "where the words are", |cx| {
        let said = "“The week in app” was removed".to_owned();
        toasts(&shell, cx).contains(&said)
    });
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    assert_eq!(left_in_files(&user), [mine]);
    until(&shell, cx, "its page closes", |cx| !present(cx, page::PAGE));
}

#[gpui_kit::test]
fn words_undone_after_an_answer_lost_do_not_come_back(cx: &mut TestAppContext) {
    let user = user();
    let (way, id, shell, cx) = week_on(&user, cx);
    *way.lock().unwrap() = Way::Deaf;
    written_after(&shell, cx, 1, " A calm week.");
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    until(&shell, cx, "made, but not known to be", |cx| {
        text_of(&user, &id) == mine
            && label(cx, page::STATUS).as_deref() == Some("Not saved, trying again")
    });

    for _ in 0..6 {
        cx.simulate_keystrokes("ctrl-z");
    }
    *way.lock().unwrap() = Way::Open;

    until(&shell, cx, "it is as it was", |_| {
        text_of(&user, &id) == WEEK
    });
    settle(&shell, cx);
    assert_eq!(
        lines(&shell, cx)[1],
        "14 to 18 December: two incidents closed."
    );
}

#[gpui_kit::test]
fn a_version_that_came_while_words_were_typed_then_undone_is_shown(cx: &mut TestAppContext) {
    let user = user();
    let (mcp, id, shell, cx) = week_open(&user, cx);
    written_after(&shell, cx, 1, "x");
    let next = WEEK.replace("The test read", "The test had read");
    change(&mcp, &id, &next, "One word.");
    // Typing goes on, so that nothing of it is saved.
    let deadline = Instant::now() + Duration::from_secs(20);
    while !present(cx, version_id(2)) {
        assert!(Instant::now() < deadline, "its version never came");
        cx.simulate_input("x");
        step(&shell, cx);
        std::thread::sleep(Duration::from_millis(10));
    }
    step(&shell, cx);
    assert!(lines(&shell, cx)[1].ends_with('x'));

    cx.simulate_keystrokes("ctrl-z");

    until(&shell, cx, "the version's words", |cx| {
        let said = lines(&shell, cx);
        said[1].ends_with("closed.") && said.iter().any(|line| line.starts_with("The test had"))
    });
    assert_eq!(text_of(&user, &id), next);
}

#[gpui_kit::test]
fn a_page_come_back_to_has_what_was_saved_and_handed_meanwhile(cx: &mut TestAppContext) {
    let user = user();
    let (ada, _) = bot(&user);
    let before = user.received_requests("session/new").len();
    let started = json!({"project": "app", "message": "Start here."});
    let session = user.call("agent.run", started).unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (url, authorization) = server_of(&user, before);
    idle(&user, &session);
    let mcp = Mcp::initialize(&url, &authorization);
    let id = handed(&user, &mcp, "The week in app", "summary", WEEK);
    let (shell, cx) = window(&user, 1760., cx);
    until(&shell, cx, "the session", |cx| {
        present(cx, session_id(&session))
    });
    settle(&shell, cx);
    click(&shell, cx, session_id(&session));
    until(&shell, cx, "its document", |cx| present(cx, row_id(&id)));
    settle(&shell, cx);
    click(&shell, cx, row_id(&id));
    until(&shell, cx, "its text", |cx| present(cx, block_id(1)));
    settle(&shell, cx);
    written_after(&shell, cx, 1, " A calm week.");
    shell.update_in(cx, |shell, window, cx| shell.open_bot(&ada, window, cx));
    until(&shell, cx, "the other page", |cx| !present(cx, page::PAGE));
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    until(&shell, cx, "it is saved", |_| text_of(&user, &id) == mine);
    let next = WEEK.replace("The test read", "The test had read");
    change(&mcp, &id, &next, "One word.");
    settle(&shell, cx);

    cx.update(|window, cx| window.click(session_id(&session), cx));

    until(&shell, cx, "both", |cx| {
        let said = lines(&shell, cx);
        said.get(1)
            .is_some_and(|line| line.ends_with("A calm week."))
            && said.iter().any(|line| line.starts_with("The test had"))
    });
    settle(&shell, cx);
    let shown = label(cx, page::STATUS).unwrap_or_default();
    assert!(!shown.starts_with("Saving"), "{shown}");
}

#[gpui_kit::test]
fn of_two_presses_on_a_choice_the_first_counts_and_each_choice_waits_for_the_other(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (mcp, id, shell, cx) = week_open(&user, cx);
    written_after(&shell, cx, 1, " A calm week.");
    written_after(&shell, cx, 4, " Always.");
    let mine = WEEK
        .replace("closed.", "closed. A calm week.")
        .replace("is reliable.", "is reliable. Always.");
    saved(&shell, cx, &user, &id, &mine);
    let its = WEEK
        .replace("two incidents", "three incidents")
        .replace("is reliable.", "never fails.");
    change(&mcp, &id, &its, "Both.");
    until(&shell, cx, "the choices", |cx| {
        present(cx, choice_id(1)) && present(cx, choice_id(2))
    });
    settle(&shell, cx);

    cx.update(|window, cx| {
        window.click(keep_id(1), cx);
        window.click(take_id(1), cx);
        window.click(take_id(2), cx);
    });

    let settled = its.replace(
        "three incidents closed.",
        "two incidents closed. A calm week.",
    );
    until(&shell, cx, "one kept, one taken", |_| {
        text_of(&user, &id) == settled
    });
    until(&shell, cx, "the words taken", |cx| {
        lines(&shell, cx)[4].ends_with("never fails.")
    });
    settle(&shell, cx);
    assert!(!present(cx, choice_id(1)) && !present(cx, choice_id(2)));
    assert!(toasts(&shell, cx).is_empty(), "{:?}", toasts(&shell, cx));
}

/// The header of a document whose correction waits here for the server.
const KEPT: &str = "Kept here until server is back";

/// pc, whose window it is, and the server, whose bot Ada handed the week.
struct There {
    hub: crate::remote::TestHub,
    pc: crate::remote::Machine,
    server: crate::remote::Machine,
    ada: String,
    mcp: Mcp,
    id: String,
}

fn week_there() -> There {
    week_between(User::with_fake_agent(), User::with_fake_agent())
}

/// [`week_there`], between the machines of these users.
fn week_between(pc: User, server: User) -> There {
    use crate::remote::{Machine, pc_and_server_on};
    let (hub, pc, server) = pc_and_server_on(Machine::of(pc), server);
    set_up(&pc.user);
    set_up(&server.user);
    let (ada, mcp) = bot(&server.user);
    let id = handed(&server.user, &mcp, "The week in app", "summary", WEEK);
    let there = There {
        hub,
        pc,
        server,
        ada,
        mcp,
        id,
    };
    copied(&there, |shown| shown["text"] == WEEK);
    there
}

/// pc keeps a last copy that is so.
fn copied(there: &There, is: impl Fn(&Value) -> bool) {
    let asked = json!({"document": there.id});
    eventually("pc's copy", || {
        let shown = there.pc.user.call("document.show", asked.clone());
        shown.is_ok_and(|shown| is(&shown))
    });
}

/// The server's daemon stops.
fn off(there: &There) {
    let stopped = there.server.user.run(&["daemon", "stop"]);
    assert!(stopped.status.success(), "{}", there.server.log());
    there.pc.wait_for("server", "offline");
}

/// The two no longer reach each other, while the server goes on.
fn cut(there: &mut There) {
    there.hub.stop();
    there.pc.wait_for("server", "offline");
}

/// pc's window, on the page of the server's Ada.
fn on_ada_s_page<'a>(
    there: &There,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    on_ada_s_page_by(there, Arc::new(there.pc.user.connector()), cx)
}

fn on_ada_s_page_by<'a>(
    there: &There,
    connect: flottille_window::link::Connect,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = crate::window_bot_conversation::window_signing_by(&there.pc, connect, cx);
    cx.simulate_resize(size(px(1760.), px(900.)));
    until(&shell, cx, "the server's bot", |cx| {
        shell.read_with(cx, |shell, _| {
            shell.snapshot().bots.iter().any(|bot| bot.id == there.ada)
        })
    });
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot(&there.ada, window, cx)
    });
    until(&shell, cx, "her page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);
    (shell, cx)
}

/// Opens the document from the rail, its text read.
fn opened_from_the_rail(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    until(shell, cx, "its row", |cx| present(cx, row_id(id)));
    settle(shell, cx);
    click(shell, cx, row_id(id));
    until(shell, cx, "its text", |cx| present(cx, block_id(1)));
    settle(shell, cx);
}

/// The line over the text says why it is a last copy.
fn is_a_copy(shell: &Entity<Shell>, cx: &mut VisualTestContext, why: &str) {
    until(shell, cx, "the line of a last copy", |cx| {
        present(cx, page::COPY)
    });
    settle(shell, cx);
    let said = label(cx, page::COPY).unwrap();
    assert!(
        said.starts_with(why)
            && said.contains(": this is its last copy, from ")
            && said.ends_with('.'),
        "{said}"
    );
}

/// The page is the document's own again.
fn is_its_own(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    until(shell, cx, "the line folds away", |cx| {
        !present(cx, page::COPY)
    });
}

#[gpui_kit::test]
fn a_document_of_a_machine_that_is_off_opens_from_its_last_copy(cx: &mut TestAppContext) {
    let there = week_there();
    off(&there);
    // A window that never saw its machine on.
    let (shell, cx) = on_ada_s_page(&there, cx);
    let id = &there.id;

    opened_from_the_rail(&shell, cx, id);

    is_a_copy(&shell, cx, "server is offline since ");
    let said = lines(&shell, cx);
    assert_eq!(said[0], "The week in app");
    assert_eq!(said[3], "Sign-in keeps the page you asked for.");
    let side = label(cx, page::SIDE_TOGGLE).unwrap();
    assert!(side.contains("Version 1"), "{side}");
    assert!(toasts(&shell, cx).is_empty(), "{:?}", toasts(&shell, cx));

    // Back, the line folds away, and what is read stays.
    let line = height(cx, page::COPY);
    there.server.user.status();
    there.pc.wait_for("server", "online");
    let mut heights = Vec::new();
    until(&shell, cx, "the line folds away", |cx| {
        heights.push(height(cx, "document-copy-shown"));
        !present(cx, page::COPY)
    });
    assert!(
        heights.iter().any(|h| *h > 1. && *h < line - 1.),
        "it folds: {heights:?}"
    );
    until(&shell, cx, "its version", |cx| present(cx, version_id(1)));
    assert_eq!(lines(&shell, cx), said);
}

#[gpui_kit::test]
fn a_document_of_a_session_whose_machine_is_off_opens_from_its_card(cx: &mut TestAppContext) {
    let mut there = week_there();
    let server = &there.server.user;
    let before = server.received_requests("session/new").len();
    let started = json!({"project": "app", "message": "Start here."});
    let session = server.call("agent.run", started).unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (url, authorization) = server_of(server, before);
    idle(server, &session);
    let mcp = Mcp::initialize(&url, &authorization);
    let plan = "# Plan\n\nWe ship it on Friday.\n";
    there.id = handed(server, &mcp, "Plan", "plan", plan);
    copied(&there, |shown| shown["text"] == plan);
    let asked = json!({"machine": "server", "session": session});
    eventually("pc's ghost of the session", || {
        let ghost = there.pc.user.call("remote.ghost", asked.clone());
        ghost.is_ok_and(|ghost| ghost.to_string().contains("agent.document_handed"))
    });
    off(&there);
    let (shell, cx) = crate::window_bot_conversation::window_signing(&there.pc, cx);
    cx.simulate_resize(size(px(1760.), px(900.)));
    let row = flottille_window::model::elsewhere_id("server", &session);
    until(&shell, cx, "its row", |cx| present(cx, session_id(&row)));
    settle(&shell, cx);
    click(&shell, cx, session_id(&row));
    on_its_page(&shell, cx, &there.id, 1);

    click(&shell, cx, card_part(&there.id, 1, "open"));

    until(&shell, cx, "its text", |cx| present(cx, block_id(1)));
    is_a_copy(&shell, cx, "server is offline since ");
    // The line is still once it is there: nothing is drawn, nor asked.
    for _ in 0..200 {
        step(&shell, cx);
    }
    cx.update(|window, _| window.reset_layout_stats());
    for _ in 0..200 {
        step(&shell, cx);
    }
    let drawn = cx.update(|window, _| window.layout_stats().frames);
    assert_eq!(drawn, 0, "frames at rest");
    written_after(&shell, cx, 1, " Or Monday.");
    until(&shell, cx, "it waits", |cx| {
        label(cx, page::STATUS).as_deref() == Some(KEPT)
    });
}

#[gpui_kit::test]
fn what_is_written_in_it_waits_and_is_merged_once_it_is_back(cx: &mut TestAppContext) {
    let mut there = week_there();
    cut(&mut there);
    let (shell, cx) = on_ada_s_page(&there, cx);
    let id = there.id.clone();
    opened_from_the_rail(&shell, cx, &id);
    // pc is the one cut from the others: nothing is known of the server.
    is_a_copy(&shell, cx, "server is not reachable");

    written_after(&shell, cx, 1, " A calm week.");

    until(&shell, cx, "the header says it", |cx| {
        label(cx, page::STATUS).as_deref() == Some(KEPT)
    });
    // More of it, from what waits already.
    cx.simulate_input(" Really.");
    let mine = WEEK.replace("closed.", "closed. A calm week. Really.");
    copied(&there, |shown| shown["document"]["waiting"] == 1);
    until(&shell, cx, "both wait, as one", |_| {
        let asked = json!({"document": id});
        let shown = there.pc.user.call("document.show", asked).unwrap();
        shown["document"]["waiting"] == 1 && shown["text"] == mine.as_str()
    });
    until(&shell, cx, "the header says it again", |cx| {
        label(cx, page::STATUS).as_deref() == Some(KEPT)
    });
    assert_eq!(text_of(&there.server.user, &id), WEEK);
    // Meanwhile, the bot hands another version there.
    let next = WEEK.replace("The test read", "The test had read");
    change(&there.mcp, &id, &next, "One word.");

    there.hub.start_again();

    let both = mine.replace("The test read", "The test had read");
    until(&shell, cx, "it is merged there", |_| {
        text_of(&there.server.user, &id) == both
    });
    is_its_own(&shell, cx);
    until(&shell, cx, "both in the text", |cx| {
        let said = lines(&shell, cx);
        said[1].ends_with("A calm week. Really.")
            && said.iter().any(|line| line.starts_with("The test had"))
    });
    until(&shell, cx, "nothing waits any more", |cx| {
        label(cx, page::STATUS).is_none_or(|said| said.is_empty())
    });
    // The caret is where it was.
    cx.simulate_input("!");
    let more = both.replace("Really.", "Really.!");
    until(&shell, cx, "it goes on there", |_| {
        text_of(&there.server.user, &id) == more
    });
}

#[gpui_kit::test]
fn the_machine_back_while_the_user_types_loses_nothing(cx: &mut TestAppContext) {
    let mut there = week_there();
    let (shell, cx) = on_ada_s_page(&there, cx);
    let id = there.id.clone();
    on_its_page(&shell, cx, &id, 1);
    opened(&shell, cx, &id, 1);
    written_after(&shell, cx, 1, " ");
    let mut typed = String::from(" ");

    // It goes off as the page is open: said once it is for good, the text as it was.
    cut(&mut there);
    until(&shell, cx, "the window knows it", |cx| {
        present(cx, "bot-off")
    });
    assert!(
        !present(cx, page::COPY),
        "a link just lost is waited for a moment"
    );
    let mut heights = Vec::new();
    until(&shell, cx, "the line unfolds", |cx| {
        heights.push(height(cx, "document-copy-shown"));
        let full = heights.last().copied().unwrap_or_default();
        full > 20. && heights.iter().rev().take(3).all(|h| *h == full)
    });
    let full = *heights.last().unwrap();
    assert!(
        heights.iter().any(|h| *h > 1. && *h < full - 1.),
        "it unfolds: {heights:?}"
    );
    cx.simulate_input("a");
    typed.push('a');
    until(&shell, cx, "it waits", |cx| {
        label(cx, page::STATUS).as_deref() == Some(KEPT)
    });
    let next = WEEK.replace("The test read", "The test had read");
    change(&there.mcp, &id, &next, "One word.");

    there.hub.start_again();
    // Typing goes on through it, with pauses long enough to be sent and none.
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut turn = 0;
    // On the screen all along, never a frame without it.
    let on_screen = |cx: &mut VisualTestContext, typed: &str| {
        let said = lines(&shell, cx)[1].clone();
        assert!(
            said.ends_with(&format!("closed.{typed}")),
            "{typed}: {said}"
        );
    };
    while present(cx, page::COPY) || turn < 12 {
        assert!(Instant::now() < deadline, "its machine never came back");
        let letter = (b'b' + (turn % 20) as u8) as char;
        cx.simulate_input(&letter.to_string());
        typed.push(letter);
        turn += 1;
        for _ in 0..if turn % 3 == 0 { 45 } else { 6 } {
            step(&shell, cx);
            on_screen(cx, &typed);
        }
    }

    let all = next.replace("closed.", &format!("closed.{typed}"));
    until(&shell, cx, "all of it is there", |cx| {
        on_screen(cx, &typed);
        text_of(&there.server.user, &id) == all
    });
    until(&shell, cx, "and in the text", |cx| {
        let said = lines(&shell, cx);
        said[1].ends_with(&typed) && said.iter().any(|line| line.starts_with("The test had"))
    });
    let shown = there
        .server
        .user
        .call("document.show", json!({"document": id}))
        .unwrap();
    assert_eq!(shown["choices"], json!([]), "nothing is left to choose");
    let bad = toasts(&shell, cx);
    assert!(bad.is_empty(), "{bad:?}");
}

#[gpui_kit::test]
fn its_versions_say_that_they_are_on_its_machine(cx: &mut TestAppContext) {
    let there = week_there();
    let id = there.id.clone();
    let next = WEEK.replace("The test read", "The test had read");
    change(&there.mcp, &id, &next, "One word.");
    copied(&there, |shown| shown["text"] == next.as_str());
    let (shell, cx) = on_ada_s_page(&there, cx);
    on_its_page(&shell, cx, &id, 2);
    off(&there);
    until(&shell, cx, "the window knows it", |cx| {
        present(cx, "bot-off")
    });

    click(&shell, cx, card_part(&id, 2, "changes"));

    // Its text, and why not what changed, which is no failure.
    until(&shell, cx, "its text", |cx| present(cx, block_id(1)));
    is_a_copy(&shell, cx, "server is offline since ");
    assert!(!present(cx, page::BAR));
    let why = label(cx, "document-versions-away").unwrap_or_default();
    assert!(
        why.starts_with("server is offline since ")
            && why.ends_with(", and the versions of this document are there alone."),
        "{why}"
    );
    assert_eq!(toasts(&shell, cx), ["Its versions are on server"]);
    assert!(!present(cx, version_id(1)) && !present(cx, version_id(2)));

    there.server.user.status();
    there.pc.wait_for("server", "online");
    until(&shell, cx, "its versions", |cx| {
        present(cx, version_id(2)) && !present(cx, "document-versions-away")
    });
    click(&shell, cx, version_id(2));
    until(&shell, cx, "what changed", |cx| present(cx, page::BAR));
}

#[gpui_kit::test]
fn a_choice_made_while_its_machine_is_off_waits_for_it(cx: &mut TestAppContext) {
    let mut there = week_there();
    let id = there.id.clone();
    let mine = WEEK.replace("two incidents", "2 incidents");
    let edit = json!({"document": id, "text": mine});
    there.server.user.call("document.edit", edit).unwrap();
    let its = WEEK.replace("two incidents", "three incidents");
    change(&there.mcp, &id, &its, "The third incident.");
    copied(&there, |shown| shown["choices"][0]["id"] == 1);
    let (shell, cx) = on_ada_s_page(&there, cx);
    on_its_page(&shell, cx, &id, 3);
    opened(&shell, cx, &id, 3);
    until(&shell, cx, "the choice", |cx| present(cx, choice_id(1)));
    cut(&mut there);
    is_a_copy(&shell, cx, "server is not reachable");

    click(&shell, cx, take_id(1));

    until(&shell, cx, "its words, here", |cx| {
        lines(&shell, cx)[1].contains("three incidents")
            && label(cx, page::STATUS).as_deref() == Some(KEPT)
    });
    assert_eq!(text_of(&there.server.user, &id), mine);

    there.hub.start_again();
    until(&shell, cx, "it is chosen there", |_| {
        text_of(&there.server.user, &id) == its
    });
    is_its_own(&shell, cx);
    settle(&shell, cx);
    assert!(lines(&shell, cx)[1].contains("three incidents"));
    assert!(!present(cx, choice_id(1)));
}

#[gpui_kit::test]
fn a_version_restored_while_its_machine_is_off_waits_for_it(cx: &mut TestAppContext) {
    let mut there = week_there();
    let id = there.id.clone();
    let next = WEEK.replace("two incidents", "three incidents");
    change(&there.mcp, &id, &next, "The third incident.");
    copied(&there, |shown| shown["text"] == next.as_str());
    let (shell, cx) = on_ada_s_page(&there, cx);
    on_its_page(&shell, cx, &id, 2);
    opened(&shell, cx, &id, 2);
    click(&shell, cx, version_id(1));
    until(&shell, cx, "the first version", |cx| {
        present(cx, page::RESTORE)
    });
    cut(&mut there);
    is_a_copy(&shell, cx, "server is not reachable");

    click(&shell, cx, page::RESTORE);

    until(&shell, cx, "it is said", |cx| {
        toasts(&shell, cx) == ["Version 1 goes back once server has it"]
            && label(cx, page::STATUS).as_deref() == Some(KEPT)
    });
    assert!(lines(&shell, cx)[1].contains("three incidents"));

    there.hub.start_again();
    until(&shell, cx, "it is restored there", |_| {
        text_of(&there.server.user, &id) == WEEK
    });
    is_its_own(&shell, cx);
    until(&shell, cx, "then here", |cx| {
        lines(&shell, cx)[1].contains("two incidents")
    });
}

#[gpui_kit::test]
fn a_document_removed_there_while_a_correction_waits_leaves_its_words_in_a_file(
    cx: &mut TestAppContext,
) {
    let mut there = week_there();
    let id = there.id.clone();
    cut(&mut there);
    let (shell, cx) = on_ada_s_page(&there, cx);
    opened_from_the_rail(&shell, cx, &id);
    written_after(&shell, cx, 1, " A calm week.");
    until(&shell, cx, "it waits", |cx| {
        label(cx, page::STATUS).as_deref() == Some(KEPT)
    });
    let removed = json!({"document": id});
    let server = &there.server.user;
    server.call("document.remove", removed).unwrap();

    there.hub.start_again();

    until(&shell, cx, "its page closes", |cx| !present(cx, page::PAGE));
    let mut said = String::new();
    until(&shell, cx, "the notice of its words", |_| {
        let inbox = there.pc.user.call("inbox.list", json!({})).unwrap();
        let entries = inbox["entries"].as_array().unwrap().clone();
        let entry = entries.iter().find(|entry| entry["kind"] == "dropped");
        said = entry.map_or(String::new(), |entry| {
            entry["text"].as_str().unwrap().to_owned()
        });
        !said.is_empty()
    });
    let (_, file) = said.split_once("Your text is in ").unwrap();
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    let kept = std::fs::read_to_string(file.trim_end_matches('.')).unwrap();
    assert_eq!(kept, mine);
    let read = "The document could not be read".to_owned();
    assert!(!toasts(&shell, cx).contains(&read));
}

#[gpui_kit::test]
fn a_window_closed_while_a_correction_waits_shows_it_as_it_opens_again(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    let there = week_there();
    let id = there.id.clone();
    off(&there);
    let (shell, cx) = on_ada_s_page(&there, first);
    opened_from_the_rail(&shell, cx, &id);
    written_after(&shell, cx, 1, " A calm week.");
    // Closed before it paused.
    shell.update(cx, |shell, cx| shell.closing(cx));
    copied(&there, |shown| shown["document"]["waiting"] == 1);

    let (shell, cx) = on_ada_s_page(&there, second);
    opened_from_the_rail(&shell, cx, &id);

    is_a_copy(&shell, cx, "server is offline since ");
    assert!(lines(&shell, cx)[1].ends_with("A calm week."));
    assert_eq!(label(cx, page::STATUS).as_deref(), Some(KEPT));
    assert!(toasts(&shell, cx).is_empty(), "{:?}", toasts(&shell, cx));

    there.server.user.status();
    there.pc.wait_for("server", "online");
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    until(&shell, cx, "it is merged there", |_| {
        text_of(&there.server.user, &id) == mine
    });
    is_its_own(&shell, cx);
}

/// What the connections of a window go through.
#[derive(Default)]
struct Wire {
    /// What another machine says a document is does not come yet.
    held: std::sync::atomic::AtomicBool,
    /// A correction is made, its answer lost.
    deaf: std::sync::atomic::AtomicBool,
    /// How many times a document was read.
    reads: std::sync::atomic::AtomicUsize,
}

fn through(wire: &Arc<Wire>, user: &User) -> flottille_window::link::Connect {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let (wire, reached) = (wire.clone(), user.connector());
    Arc::new(move || {
        let daemon = reached()?;
        let (window, ours) = UnixStream::pair()?;
        let shows = Arc::new(AtomicBool::new(false));
        let edits = Arc::new(AtomicBool::new(false));
        let (mut to, mut from) = (daemon.try_clone()?, ours.try_clone()?);
        let (asked, show, edit) = (BufReader::new(ours), shows.clone(), edits.clone());
        let there = wire.clone();
        std::thread::spawn(move || {
            for line in asked.lines().map_while(Result::ok) {
                if line.contains("document.show") {
                    there.reads.fetch_add(1, SeqCst);
                    show.store(line.contains("\"machine\""), SeqCst);
                }
                edit.store(line.contains("document.edit"), SeqCst);
                if writeln!(to, "{line}").is_err() {
                    break;
                }
            }
            to.shutdown(std::net::Shutdown::Both).ok();
        });
        let wire = wire.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(daemon).lines().map_while(Result::ok) {
                if edits.load(SeqCst) && wire.deaf.load(SeqCst) {
                    break;
                }
                while shows.load(SeqCst) && wire.held.load(SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                if writeln!(from, "{line}").is_err() {
                    break;
                }
            }
            from.shutdown(std::net::Shutdown::Both).ok();
        });
        Ok(window)
    })
}

/// The window hears that the server is off since now, or that it is on.
fn hears(cx: &mut VisualTestContext, off: bool) {
    use flottille_window::machines::{Machine, Machines, Unreached};
    let machine = Machine {
        name: "server".into(),
        fingerprint: String::new(),
        state: if off { "offline" } else { "online" }.into(),
        since: Some(flottille_window::shell::now_ms()),
        reason: None,
        role: None,
        linked: !off,
        projects: None,
        version: None,
        behind: None,
    };
    let machines = Machines {
        machines: vec![machine],
        ..Default::default()
    };
    cx.update(|_, cx| cx.set_global(Unreached::of(&machines)));
}

#[gpui_kit::test]
fn a_machine_back_just_before_its_copy_was_to_be_read_leaves_no_line(cx: &mut TestAppContext) {
    use std::sync::atomic::Ordering::SeqCst;
    let there = week_there();
    let id = there.id.clone();
    let wire = Arc::new(Wire::default());
    let (shell, cx) = on_ada_s_page_by(&there, through(&wire, &there.pc.user), cx);
    on_its_page(&shell, cx, &id, 1);
    opened(&shell, cx, &id, 1);

    hears(cx, true);
    // 2.7 of the 3 seconds.
    for _ in 0..170 {
        step(&shell, cx);
    }
    assert!(!present(cx, page::COPY));
    wire.held.store(true, SeqCst);
    hears(cx, false);

    // Past the 3 seconds, its text still on its way.
    for _ in 0..80 {
        step(&shell, cx);
        assert!(!present(cx, page::COPY), "it is back");
    }
    wire.held.store(false, SeqCst);
    // What it says is read, now and after.
    let next = WEEK.replace("The test read", "The test had read");
    change(&there.mcp, &id, &next, "One word.");
    until(&shell, cx, "its version", |cx| {
        let said = lines(&shell, cx);
        said.iter().any(|line| line.starts_with("The test had")) && present(cx, version_id(2))
    });
    assert!(!present(cx, page::COPY));
}

#[gpui_kit::test]
fn words_saved_as_their_copy_is_on_its_way_stay_when_the_machine_goes_off(cx: &mut TestAppContext) {
    let pc = User::with_fake_agent();
    let held = pc.path("held-copy");
    let pc = pc.with_env("FLOTTILLE_TEST_HELD_COPY_FILE", held.to_str().unwrap());
    let mut there = week_between(pc, User::with_fake_agent());
    let id = there.id.clone();
    let (shell, cx) = on_ada_s_page(&there, cx);
    on_its_page(&shell, cx, &id, 1);
    opened(&shell, cx, &id, 1);
    // pc is slow to keep the next copy.
    std::fs::write(&held, "").unwrap();
    written_after(&shell, cx, 1, " A calm week.");
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    saved(&shell, cx, &there.server.user, &id, &mine);
    cut(&mut there);
    is_a_copy(&shell, cx, "server is not reachable");
    assert!(lines(&shell, cx)[1].ends_with("A calm week."));

    // Read afresh, the copy says them too, and that they are there.
    click(&shell, cx, page::CLOSE);
    click(&shell, cx, card_part(&id, 1, "open"));
    is_a_copy(&shell, cx, "server is not reachable");
    assert!(lines(&shell, cx)[1].ends_with("A calm week."));
    assert_ne!(label(cx, page::STATUS).as_deref(), Some(KEPT));
    // Written over, they are no choice against the user's own.
    written_after(&shell, cx, 1, " Really.");
    until(&shell, cx, "it waits", |cx| {
        label(cx, page::STATUS).as_deref() == Some(KEPT)
    });
    std::fs::remove_file(&held).unwrap();
    there.hub.start_again();

    let more = mine.replace("A calm week.", "A calm week. Really.");
    until(&shell, cx, "all of it is there", |_| {
        text_of(&there.server.user, &id) == more
    });
    is_its_own(&shell, cx);
    settle(&shell, cx);
    assert!(lines(&shell, cx)[1].ends_with("A calm week. Really."));
    assert!(!present(cx, choice_id(1)));
}

#[gpui_kit::test]
fn a_correction_sent_again_as_its_machine_goes_off_is_no_choice(cx: &mut TestAppContext) {
    use std::sync::atomic::Ordering::SeqCst;
    let mut there = week_there();
    let id = there.id.clone();
    let wire = Arc::new(Wire::default());
    let (shell, cx) = on_ada_s_page_by(&there, through(&wire, &there.pc.user), cx);
    on_its_page(&shell, cx, &id, 1);
    opened(&shell, cx, &id, 1);
    wire.deaf.store(true, SeqCst);
    written_after(&shell, cx, 1, " A calm week.");
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    until(&shell, cx, "made, but not known to be", |cx| {
        text_of(&there.server.user, &id) == mine
            && label(cx, page::STATUS).as_deref() == Some("Not saved, trying again")
    });

    cut(&mut there);
    cx.simulate_input(" Really.");
    wire.deaf.store(false, SeqCst);
    let more = mine.replace("A calm week.", "A calm week. Really.");
    until(&shell, cx, "both wait", |cx| {
        let asked = json!({"document": id});
        let shown = there.pc.user.call("document.show", asked).unwrap();
        shown["text"] == more.as_str() && label(cx, page::STATUS).as_deref() == Some(KEPT)
    });
    there.hub.start_again();

    is_its_own(&shell, cx);
    until(&shell, cx, "all of it is there", |_| {
        text_of(&there.server.user, &id) == more
    });
    settle(&shell, cx);
    assert!(!present(cx, choice_id(1)));
    let shown = json!({"document": id});
    let shown = there.server.user.call("document.show", shown).unwrap();
    assert_eq!(shown["choices"], json!([]));
}

/// What waited was dropped: said, and never that it is saved.
fn is_refused(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    until(shell, cx, "what was dropped is said", |cx| {
        assert_ne!(label(cx, page::STATUS).as_deref(), Some("Saved"));
        let said = "Not made on server".to_owned();
        toasts(shell, cx).contains(&said)
    });
    is_its_own(shell, cx);
    for _ in 0..40 {
        step(shell, cx);
        assert_ne!(label(cx, page::STATUS).as_deref(), Some("Saved"));
    }
    let shown = label(cx, page::STATUS).unwrap_or_default();
    assert!(shown.is_empty(), "{shown}");
}

#[gpui_kit::test]
fn a_correction_its_machine_refuses_is_never_said_saved(cx: &mut TestAppContext) {
    let mut there = week_there();
    let id = there.id.clone();
    let (shell, cx) = on_ada_s_page(&there, cx);
    on_its_page(&shell, cx, &id, 1);
    opened(&shell, cx, &id, 1);
    cut(&mut there);
    is_a_copy(&shell, cx, "server is not reachable");
    // More passages than a document holds, from another client of pc's.
    let long = format!("{WEEK}\n{}", "One.\n\n".repeat(2_100));
    let edit = json!({"document": id, "from": WEEK, "text": long});
    let device = there.pc.device();
    let kept = crate::remote::signed(&device, "1", "server", "document.edit", edit);
    assert!(there.pc.raw(&kept)["result"]["waits"].is_string());
    until(&shell, cx, "the header says it", |cx| {
        label(cx, page::STATUS).as_deref() == Some(KEPT) && lines(&shell, cx).len() > 2_000
    });

    there.hub.start_again();

    is_refused(&shell, cx);
    let where_it_is = shell.read_with(cx, |shell, cx| {
        let toasts = shell.toasts().read(cx).toasts();
        let mut said = toasts.filter_map(|toast| toast.second_line().map(str::to_owned));
        said.find(|said| said.contains("Your text is in "))
    });
    assert!(where_it_is.is_some(), "the file is said");
    until(&shell, cx, "the text is its machine's", |cx| {
        lines(&shell, cx).len() < 100
    });
}

#[gpui_kit::test]
fn a_version_its_machine_does_not_restore_is_never_said_saved(cx: &mut TestAppContext) {
    let mut there = week_there();
    let id = there.id.clone();
    let next = WEEK.replace("two incidents", "three incidents");
    change(&there.mcp, &id, &next, "The third incident.");
    copied(&there, |shown| shown["text"] == next.as_str());
    let (shell, cx) = on_ada_s_page(&there, cx);
    on_its_page(&shell, cx, &id, 2);
    opened(&shell, cx, &id, 2);
    click(&shell, cx, version_id(1));
    until(&shell, cx, "the first version", |cx| {
        present(cx, page::RESTORE)
    });
    cut(&mut there);
    is_a_copy(&shell, cx, "server is not reachable");
    click(&shell, cx, page::RESTORE);
    until(&shell, cx, "it waits", |cx| {
        label(cx, page::STATUS).as_deref() == Some(KEPT)
    });
    // It says there meanwhile what the first version said: nothing is left to restore.
    let edit = json!({"document": id, "text": WEEK});
    there.server.user.call("document.edit", edit).unwrap();

    there.hub.start_again();

    is_refused(&shell, cx);
}

#[gpui_kit::test]
fn a_choice_its_machine_no_longer_has_is_never_said_saved(cx: &mut TestAppContext) {
    let mut there = week_there();
    let id = there.id.clone();
    let mine = WEEK.replace("two incidents", "2 incidents");
    let edit = json!({"document": id, "text": mine});
    there.server.user.call("document.edit", edit).unwrap();
    let its = WEEK.replace("two incidents", "three incidents");
    change(&there.mcp, &id, &its, "The third incident.");
    copied(&there, |shown| shown["choices"][0]["id"] == 1);
    let (shell, cx) = on_ada_s_page(&there, cx);
    on_its_page(&shell, cx, &id, 3);
    opened(&shell, cx, &id, 3);
    until(&shell, cx, "the choice", |cx| present(cx, choice_id(1)));
    cut(&mut there);
    is_a_copy(&shell, cx, "server is not reachable");
    click(&shell, cx, take_id(1));
    until(&shell, cx, "it waits", |cx| {
        label(cx, page::STATUS).as_deref() == Some(KEPT)
    });
    // Theirs was kept there meanwhile.
    let kept = json!({"document": id, "choice": 1, "take": false});
    there.server.user.call("document.choose", kept).unwrap();

    there.hub.start_again();

    is_refused(&shell, cx);
    until(&shell, cx, "the text is its machine's", |cx| {
        lines(&shell, cx)[1].contains("2 incidents")
    });
}

#[gpui_kit::test]
fn a_document_opened_as_its_machine_is_back_has_what_still_waits(cx: &mut TestAppContext) {
    let server = User::with_fake_agent();
    let held = server.path("held-document");
    let server = server.with_env("FLOTTILLE_TEST_HELD_DOCUMENT_FILE", held.to_str().unwrap());
    let mut there = week_between(User::with_fake_agent(), server);
    let id = there.id.clone();
    cut(&mut there);
    let mine = WEEK.replace("closed.", "closed. A calm week.");
    let edit = json!({"document": id, "from": WEEK, "text": mine});
    let device = there.pc.device();
    let kept = crate::remote::signed(&device, "1", "server", "document.edit", edit);
    assert!(there.pc.raw(&kept)["result"]["waits"].is_string());
    // The server is on, and slow to take it.
    std::fs::write(&held, "").unwrap();
    there.hub.start_again();
    there.pc.wait_for("server", "online");
    let (shell, cx) = on_ada_s_page(&there, cx);
    on_its_page(&shell, cx, &id, 1);
    assert_eq!(text_of(&there.server.user, &id), WEEK);

    click(&shell, cx, card_part(&id, 1, "open"));

    until(&shell, cx, "its text", |cx| present(cx, block_id(1)));
    assert!(lines(&shell, cx)[1].ends_with("A calm week."));
    assert!(!present(cx, page::COPY), "its machine is on");
    std::fs::remove_file(&held).unwrap();
    until(&shell, cx, "it is there", |cx| {
        assert!(lines(&shell, cx)[1].ends_with("A calm week."));
        text_of(&there.server.user, &id) == mine && present(cx, version_id(2))
    });
}

#[gpui_kit::test]
fn a_bot_s_page_whose_machine_is_off_says_no_failure(cx: &mut TestAppContext) {
    let there = week_there();
    let (shell, cx) = on_ada_s_page(&there, cx);
    on_its_page(&shell, cx, &there.id, 1);
    off(&there);
    until(&shell, cx, "the window knows it", |cx| {
        present(cx, "bot-off")
    });
    // Its page tries again, many times.
    let tries = Instant::now() + Duration::from_secs(8);
    while Instant::now() < tries {
        step(&shell, cx);
        assert!(!present(cx, "session-behind"));
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[gpui_kit::test]
fn a_copy_that_changes_while_a_letter_is_composed_loses_nothing(cx: &mut TestAppContext) {
    let mut there = week_there();
    let id = there.id.clone();
    cut(&mut there);
    let (shell, cx) = on_ada_s_page(&there, cx);
    opened_from_the_rail(&shell, cx, &id);
    written_after(&shell, cx, 1, "");
    let page = session_page(&shell, cx);
    let field = page.read_with(cx, |page, cx| {
        page.documents().read(cx).field().unwrap().clone()
    });
    field.update_in(cx, |field, window, cx| {
        field.replace_and_mark_text_in_range(None, "´", None, window, cx)
    });
    step(&shell, cx);

    // Another client of pc's writes in it.
    let other = WEEK.replace("The test read", "The test had read");
    let edit = json!({"document": id, "from": WEEK, "text": other});
    let device = there.pc.device();
    let kept = crate::remote::signed(&device, "1", "server", "document.edit", edit);
    assert!(there.pc.raw(&kept)["result"]["waits"].is_string());
    settle(&shell, cx);
    field.update_in(cx, |field, window, cx| {
        field.replace_text_in_range(None, "é", window, cx)
    });

    let both = other.replace("closed.", "closed.é");
    until(&shell, cx, "both in the text", |cx| {
        let said = lines(&shell, cx);
        said[1].ends_with("closed.é") && said.iter().any(|line| line.starts_with("The test had"))
    });
    copied(&there, |shown| shown["text"] == both.as_str());
    there.hub.start_again();
    until(&shell, cx, "both are there", |_| {
        text_of(&there.server.user, &id) == both
    });
    is_its_own(&shell, cx);
}

#[gpui_kit::test]
fn two_windows_on_a_last_copy_show_what_each_writes(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    let mut there = week_there();
    let id = there.id.clone();
    cut(&mut there);
    let (one, first) = on_ada_s_page(&there, first);
    opened_from_the_rail(&one, first, &id);
    let (two, second) = on_ada_s_page(&there, second);
    opened_from_the_rail(&two, second, &id);

    written_after(&one, first, 1, " A calm week.");
    until(&one, first, "it waits", |cx| {
        label(cx, page::STATUS).as_deref() == Some(KEPT)
    });
    until(
        &two,
        second,
        "the other shows it, and that it waits",
        |cx| {
            lines(&two, cx)[1].ends_with("A calm week.")
                && label(cx, page::STATUS).as_deref() == Some(KEPT)
        },
    );
    written_after(&two, second, 4, " Always.");
    until(&one, first, "and the first what the other wrote", |cx| {
        lines(&one, cx)[4].ends_with("Always.")
    });

    there.hub.start_again();

    let all = WEEK
        .replace("closed.", "closed. A calm week.")
        .replace("is reliable.", "is reliable. Always.");
    for (shell, cx) in [(&one, first), (&two, second)] {
        until(shell, cx, "all of it is there", |_| {
            text_of(&there.server.user, &id) == all
        });
        is_its_own(shell, cx);
        let said = lines(shell, cx);
        assert!(said[1].ends_with("A calm week.") && said[4].ends_with("Always."));
        assert!(!present(cx, choice_id(1)));
    }
}

#[gpui_kit::test]
fn a_document_back_on_its_machine_is_not_read_again_and_again(cx: &mut TestAppContext) {
    use std::sync::atomic::Ordering::SeqCst;
    let mut there = week_there();
    let id = there.id.clone();
    cut(&mut there);
    let wire = Arc::new(Wire::default());
    let (shell, cx) = on_ada_s_page_by(&there, through(&wire, &there.pc.user), cx);
    opened_from_the_rail(&shell, cx, &id);
    written_after(&shell, cx, 1, " A calm week.");
    until(&shell, cx, "it waits", |cx| {
        label(cx, page::STATUS).as_deref() == Some(KEPT)
    });
    // Off, its copy is read when it changes, not each while.
    settle(&shell, cx);
    let none_more = |cx: &mut VisualTestContext| {
        let before = wire.reads.load(SeqCst);
        // 12 seconds of the window's clock, more than twice what it is asked again after.
        for _ in 0..750 {
            step(&shell, cx);
        }
        assert_eq!(wire.reads.load(SeqCst), before);
    };
    none_more(cx);

    there.hub.start_again();
    is_its_own(&shell, cx);
    until(&shell, cx, "its version", |cx| present(cx, version_id(2)));
    settle(&shell, cx);

    none_more(cx);
}

/// A session of `user`'s project that handed the week, closed since: its id and the document's.
fn closed_week(user: &User) -> (String, String) {
    let before = user.received_requests("session/new").len();
    let started = json!({"project": "app", "message": "Start here."});
    let session = user.call("agent.run", started).unwrap()["agent"]["id"].clone();
    let session = session.as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, before);
    idle(user, &session);
    let mcp = Mcp::initialize(&url, &authorization);
    let id = handed(user, &mcp, "The week in app", "summary", WEEK);
    user.call("agent.stop", json!({"agent": session})).unwrap();
    eventually("its end", || {
        let shown = user.call("agent.show", json!({"agent": session})).unwrap();
        shown["agent"]["state"] == "ended"
    });
    (session, id)
}

/// The page of the project app, its closed sessions' document `id` listed.
fn on_app_s_page(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    until(shell, cx, "the project", |cx| {
        shell.read_with(cx, |shell, _| !shell.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |shell, window, cx| {
        let app = flottille_window::shell::Selection::Project("app".into());
        shell.open(app, window, cx)
    });
    let row = flottille_window::project::documents::row_id(id);
    until(shell, cx, "its document", |cx| present(cx, row.clone()));
    settle(shell, cx);
}

/// Share's entry `entry` is chosen.
fn shares(shell: &Entity<Shell>, cx: &mut VisualTestContext, entry: &'static str) {
    click(shell, cx, share::SHARE);
    assert!(present(cx, entry), "{entry} is in Share");
    click(shell, cx, entry);
    assert!(!present(cx, entry), "Share closes");
}

#[gpui_kit::test]
fn a_document_is_copied_and_saved_where_the_user_says(cx: &mut TestAppContext) {
    let user = user();
    let (way, _, shell, cx) = week_on(&user, cx);
    // What is typed and not saved yet is in what leaves.
    *way.lock().unwrap() = Way::Cut;
    written_after(&shell, cx, 1, " A calm week.");
    let mine = WEEK.replace("closed.", "closed. A calm week.");

    shares(&shell, cx, share::COPY);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(mine.as_str()));
    let said = "Copied as Markdown".to_owned();
    assert!(toasts(&shell, cx).contains(&said));

    let file = user.path("the-week-in-app.md");
    shares(&shell, cx, share::SAVE);
    let to = file.clone();
    cx.simulate_new_path_selection(move |_| Some(to));
    until(&shell, cx, "the file", |cx| {
        toasts(&shell, cx).contains(&"Saved the-week-in-app.md".to_owned())
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), mine);

    // Chosen again, the file there stays until the user says it goes.
    std::fs::write(&file, "Theirs.").unwrap();
    for confirmed in [false, true] {
        shares(&shell, cx, share::SAVE);
        let to = file.clone();
        cx.simulate_new_path_selection(move |_| Some(to));
        let cancel = format!("{}-cancel", share::REPLACE);
        until(&shell, cx, "the question", |cx| present(cx, cancel.clone()));
        settle(&shell, cx);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "Theirs.");
        match confirmed {
            false => click(&shell, cx, cancel),
            true => click(&shell, cx, format!("{}-action", share::REPLACE)),
        }
    }
    until(&shell, cx, "it is replaced", |_| {
        std::fs::read_to_string(&file).unwrap() == mine
    });

    // Closed without a choice, nothing is written nor said.
    std::fs::remove_file(&file).unwrap();
    shares(&shell, cx, share::SAVE);
    cx.simulate_new_path_selection(|_| None);
    settle(&shell, cx);
    assert!(!file.exists());
}

/// Selects the passages `from` to `to` of the text with the mouse.
fn selects(shell: &Entity<Shell>, cx: &mut VisualTestContext, from: usize, to: usize) {
    let left = gpui_kit::MouseButton::Left;
    let (first, last) = (
        found(cx, block_id(from)).unwrap(),
        found(cx, block_id(to)).unwrap(),
    );
    let from = gpui_kit::point(first.left() + px(1.), first.top() + px(8.));
    let to = gpui_kit::point(last.right() - px(2.), last.bottom() - px(8.));
    let none = Modifiers::default();
    cx.simulate_mouse_move(from, None, none);
    cx.simulate_mouse_down(from, left, none);
    cx.simulate_mouse_move(to, left, none);
    step(shell, cx);
    assert!(!present(cx, share::ASK), "the pointer still selects");
    cx.simulate_mouse_up(to, left, none);
    settle(shell, cx);
}

#[gpui_kit::test]
fn a_passage_selected_goes_to_the_bot_as_a_quote(cx: &mut TestAppContext) {
    let user = user();
    let (_, id, shell, cx) = week_open(&user, cx);
    assert!(!present(cx, share::ASK));

    selects(&shell, cx, 1, 1);

    let button = format!("{}-button", share::ASK);
    assert_eq!(
        label(cx, button.clone()).as_deref(),
        Some("Ask Ada about this")
    );
    let (ask, words) = (
        found(cx, button.clone()).unwrap(),
        found(cx, block_id(1)).unwrap(),
    );
    assert!(ask.bottom() <= words.top() + px(8.), "{ask:?} {words:?}");
    click(&shell, cx, button.clone());

    let quote = "14 to 18 December: two incidents closed.\n\n\
        From the document «The week in app», version 1.";
    let reply = session_page(&shell, cx).read_with(cx, |page, _| page.reply().cloned().unwrap());
    let quoted = reply.read_with(cx, |reply, cx| reply.quoted(cx));
    assert_eq!(quoted.len(), 1);
    assert_eq!(quoted[0].text, quote);
    assert!(!present(cx, button.clone()), "nothing is selected any more");
    assert!(present(cx, page::PAGE), "it stays beside the conversation");
    assert_eq!(text_of(&user, &id), WEEK, "the text is as it was");

    // The caret is in the composer: the message is what is typed after the quote.
    cx.simulate_input("Which ones?");
    settle(&shell, cx);
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "what Ada reads", |_| {
        let prompts = user.received_requests("session/prompt");
        prompts.last().unwrap().to_string().contains("Which ones?")
    });
    let read = user.received_requests("session/prompt");
    let read = read.last().unwrap().to_string();
    assert!(
        read.contains("> 14 to 18 December: two incidents closed."),
        "{read}"
    );
    assert!(
        read.contains("> From the document «The week in app», version 1."),
        "{read}"
    );
}

#[gpui_kit::test]
fn a_passage_of_a_document_over_the_conversation_leads_to_the_composer(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, "The week in app", "summary", WEEK);
    let (shell, cx) = window(&user, 900., cx);
    on_its_page(&shell, cx, &id, 1);
    click(&shell, cx, card_part(&id, 1, "open"));
    until(&shell, cx, "its text", |cx| present(cx, block_id(1)));
    settle(&shell, cx);
    selects(&shell, cx, 1, 1);

    cx.simulate_keystrokes("ctrl-shift-q");
    settle(&shell, cx);

    assert!(!present(cx, page::PAGE), "the conversation is there");
    let reply = session_page(&shell, cx).read_with(cx, |page, _| page.reply().cloned().unwrap());
    assert_eq!(reply.read_with(cx, |reply, cx| reply.quoted(cx)).len(), 1);
}

#[gpui_kit::test]
fn the_search_finds_a_document_first(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, "The week in app", "summary", WEEK);
    let started = json!({"project": "app", "message": "Start here."});
    let session = user.call("agent.run", started).unwrap()["agent"]["id"].clone();
    user.call(
        "agent.rename",
        json!({"agent": session, "title": "The week of the tests"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, 1440., cx);
    until(&shell, cx, "what there is", |cx| {
        shell.read_with(cx, |shell, _| {
            let read = shell.snapshot();
            let named = |s: &flottille_window::model::Session| s.title == "The week of the tests";
            !read.documents.is_empty() && read.sessions.iter().any(named)
        })
    });

    let search = |cx: &mut VisualTestContext, words: &str| {
        cx.simulate_keystrokes("ctrl-k");
        settle(&shell, cx);
        cx.simulate_input(words);
        settle(&shell, cx);
        let switcher = shell.read_with(cx, |shell, _| shell.switcher().clone());
        switcher.read_with(cx, |switcher, _| {
            (switcher.said(), switcher.marked_title().map(str::to_owned))
        })
    };
    let (said, marked) = search(cx, "the week");
    assert_eq!(said[0].0, "Documents");
    assert_eq!(said[0].1, ["The week in app"]);
    assert_eq!(said[1].0, "Sessions");
    assert_eq!(marked.as_deref(), Some("The week in app"));
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    // By what it is about, its kind and who handed it.
    let (said, _) = search(cx, "incidents summary ada");
    assert_eq!(
        said[0],
        ("Documents".into(), vec!["The week in app".into()])
    );

    cx.simulate_keystrokes("enter");

    until(&shell, cx, "its text", |cx| present(cx, block_id(1)));
    assert!(present(cx, "bot-header"), "on Ada's page");
    let page = session_page(&shell, cx);
    let open = page.read_with(cx, |page, cx| {
        page.documents().read(cx).open_id().map(str::to_owned)
    });
    assert_eq!(open, Some(id));
}

#[gpui_kit::test]
fn the_documents_of_a_closed_session_are_in_its_project_and_the_user_removes_one(
    cx: &mut TestAppContext,
) {
    use flottille_window::project::documents as closed;
    let user = user();
    let (session, id) = closed_week(&user);
    let (shell, cx) = window(&user, 1760., cx);
    on_app_s_page(&shell, cx, &id);

    // It opens on the page of its session, to be read and corrected.
    click(&shell, cx, closed::row_id(&id));
    until(&shell, cx, "its text", |cx| present(cx, block_id(1)));
    let page = session_page(&shell, cx);
    assert_eq!(page.read_with(cx, |page, _| page.id().to_owned()), session);
    selects(&shell, cx, 1, 1);
    let ask = format!("{}-button", share::ASK);
    assert!(!present(cx, ask), "there is nobody to ask");

    on_app_s_page(&shell, cx, &id);
    let menu = format!("project-document-{id}-menu");
    let remove = format!("project-document-{id}-remove");
    let (cancel, action) = (
        format!("{}-cancel", share::REMOVAL),
        format!("{}-action", share::REMOVAL),
    );
    click(&shell, cx, menu.clone());
    click(&shell, cx, remove.clone());
    click(&shell, cx, cancel);
    assert!(present(cx, closed::row_id(&id)), "it stays");
    click(&shell, cx, menu);
    click(&shell, cx, remove);
    let whole = height(cx, closed::SECTION);
    let mut heights = Vec::new();
    cx.update(|window, cx| window.click(action, cx));
    until(&shell, cx, "it goes", |cx| {
        heights.push(height(cx, "project-documents-shown"));
        !present(cx, closed::SECTION)
    });

    assert!(
        heights.iter().any(|h| *h > 1. && *h < whole - 1.),
        "it folds away: {heights:?}"
    );
    let listed = user.call("document.list", json!({})).unwrap();
    assert_eq!(listed["documents"], json!([]));
    let said = "Removed The week in app".to_owned();
    assert!(
        toasts(&shell, cx).contains(&said),
        "{:?}",
        toasts(&shell, cx)
    );
}

#[gpui_kit::test]
fn a_document_of_an_open_session_is_removed_from_its_rail(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, "The week in app", "summary", WEEK);
    let (shell, cx) = window(&user, 1440., cx);
    on_its_page(&shell, cx, &id, 1);
    until(&shell, cx, "its row", |cx| present(cx, row_id(&id)));
    let row = found(cx, row_id(&id)).unwrap();
    cx.simulate_mouse_down(
        row.center(),
        gpui_kit::MouseButton::Right,
        Modifiers::default(),
    );
    settle(&shell, cx);

    click(&shell, cx, format!("rail-document-{id}-remove"));
    click(&shell, cx, format!("{}-action", share::REMOVAL));

    until(&shell, cx, "its row goes", |cx| !present(cx, row_id(&id)));
    assert!(present(cx, card_id(&id, 1)), "its card stays");
    let listed = user.call("document.list", json!({})).unwrap();
    assert_eq!(listed["documents"], json!([]));
}

#[gpui_kit::test]
fn a_document_of_a_closed_session_of_another_machine_is_the_same(cx: &mut TestAppContext) {
    let there = week_there();
    // The same project on both: one row, one page.
    for user in [&there.pc.user, &there.server.user] {
        let origin = ["remote", "add", "origin", "https://forge.test/team/app.git"];
        user.git(&user.path("work/app"), &origin);
    }
    let (_, id) = closed_week(&there.server.user);
    let said = |key: &str| {
        let listed = there.pc.user.call("document.list", json!({})).unwrap();
        let listed = listed["documents"].as_array().unwrap().clone();
        let found = listed.into_iter().find(|one| one["id"] == id.as_str());
        found.map_or(Value::Null, |found| found[key].clone())
    };
    eventually("its session closed there", || said("closed") == true);
    off(&there);
    let (shell, cx) = crate::window_bot_conversation::window_signing(&there.pc, cx);
    cx.simulate_resize(size(px(1760.), px(900.)));
    on_app_s_page(&shell, cx, &id);

    // Off, it opens from its last copy, and stays: it is removed there.
    let menu = format!("project-document-{id}-menu");
    let remove = format!("project-document-{id}-remove");
    click(&shell, cx, menu.clone());
    click(&shell, cx, remove.clone());
    let why = label(cx, format!("{}-refused", share::REMOVAL)).unwrap();
    assert!(why.starts_with("server is offline since "), "{why}");
    click(&shell, cx, format!("{}-cancel", share::REMOVAL));
    click(
        &shell,
        cx,
        flottille_window::project::documents::row_id(&id),
    );
    until(&shell, cx, "its text", |cx| present(cx, block_id(1)));
    is_a_copy(&shell, cx, "server is offline since ");

    // Back, the same is asked of it.
    there.server.user.status();
    there.pc.wait_for("server", "online");
    is_its_own(&shell, cx);
    on_app_s_page(&shell, cx, &id);
    click(&shell, cx, menu);
    click(&shell, cx, remove);
    click(&shell, cx, format!("{}-action", share::REMOVAL));
    until(&shell, cx, "it is gone there", |_| {
        let asked = json!({"document": id});
        there.server.user.call("document.show", asked).is_err()
    });
}

/// A user whose project app has the issue 21, the issue 5 closed and the pull request 12 of
/// `acme/app` on the fake `gh`, read by a round.
fn user_on_github(more: Value) -> User {
    let user = User::with_fake_agent()
        .with_fake_gh()
        .with_fetcher()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    set_up(&user);
    let folder = user.path("work/app");
    let origin = ["remote", "add", "origin", "git@github.com:acme/app.git"];
    user.git(&folder, &origin);
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [{"path": ".",
            "forge": {"kind": "github", "repository": "acme/app"}}],
            "tracker": {"kind": "github", "repository": "."}}),
    )
    .unwrap();
    let issue = |number: u64, title: &str, state: &str| {
        json!({"number": number, "title": title, "state": state, "body": "",
            "url": format!("https://github.com/acme/app/issues/{number}"),
            "author": {"login": "other"}, "assignees": [], "labels": [], "comments": [],
            "updatedAt": "2026-10-01T10:00:00Z"})
    };
    let mut script = json!({
        "issues": {"acme/app": {"21": issue(21, "Keep the old export?", "OPEN"),
            "5": issue(5, "Users land on the home page", "CLOSED")}},
        "pulls": {"acme/app": {"feature-12": {"number": 12, "title": "The export waits",
            "state": "OPEN", "isDraft": false, "headRefName": "feature-12", "baseRefName": "main",
            "headRefOid": "0123456789abcdef0123456789abcdef01234567",
            "url": "https://github.com/acme/app/pull/12", "author": {"login": "someone"},
            "assignees": [], "labels": [], "updatedAt": "2026-10-01T10:00:00Z",
            "mergeable": "MERGEABLE", "reviewDecision": "", "statusCheckRollup": [],
            "comments": [], "reviews": []}}}
    });
    for (key, value) in more.as_object().unwrap() {
        script[key] = value.clone();
    }
    user.gh_script(script);
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    user
}

/// The texts `gh` was asked to post as comments, each after `issue <n>` or `pr <n>`.
fn commented(user: &User) -> Vec<String> {
    let calls = user.gh_received().into_iter().filter_map(|call| {
        let args: Vec<String> = serde_json::from_value(call["args"].clone()).unwrap();
        let body = args.iter().position(|arg| arg == "--body")?;
        (args[1] == "comment").then(|| format!("{} {}: {}", args[0], args[2], args[body + 1]))
    });
    calls.collect()
}

/// The dialog that shows what goes, its text read.
fn shows_what_goes(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    until(shell, cx, "the exact text", |cx| present(cx, sending::TEXT));
    settle(shell, cx);
    label(cx, sending::TEXT).unwrap()
}

fn found_there(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |shell, cx| shell.document_send().read(cx).said())
}

#[gpui_kit::test]
fn a_document_is_sent_to_a_ticket_once_its_exact_text_was_confirmed(cx: &mut TestAppContext) {
    let user = user_on_github(json!({}));
    let (_, _, shell, cx) = week_open(&user, cx);

    shares(&shell, cx, share::SEND);
    // One project: no choice is shown.
    until(&shell, cx, "its tickets", |cx| {
        found_there(&shell, cx).len() > 1
    });
    assert_eq!(
        found_there(&shell, cx),
        [
            "Tickets",
            "#21 Keep the old export?",
            "#5 Users land on the home page",
            "Pull requests",
            "#12 The export waits"
        ]
    );
    cx.simulate_input("old export");
    settle(&shell, cx);
    assert_eq!(
        found_there(&shell, cx),
        ["Tickets", "#21 Keep the old export?"]
    );
    cx.simulate_keystrokes("enter");

    let exact = shows_what_goes(&shell, cx);
    assert_eq!(exact, WEEK.trim_end());
    assert!(commented(&user).is_empty(), "nothing goes before the click");
    // Left, nothing goes.
    click(&shell, cx, format!("{}-cancel", sending::CONFIRM));
    assert!(!present(cx, sending::TEXT));
    assert!(commented(&user).is_empty());

    shares(&shell, cx, share::SEND);
    let ticket = sending::item_key("ticket", ".", "21");
    until(&shell, cx, "the ticket", |cx| {
        present(cx, sending::row_id(&ticket))
    });
    settle(&shell, cx);
    click(&shell, cx, sending::row_id(&ticket));
    let exact = shows_what_goes(&shell, cx);
    click(&shell, cx, sending::POST);
    until(&shell, cx, "it is said", |cx| {
        toasts(&shell, cx).contains(&"Sent to #21".to_owned())
    });
    settle(&shell, cx);
    assert!(!present(cx, sending::TEXT), "the dialog closes");
    assert_eq!(commented(&user), [format!("issue 21: {exact}")]);
}

#[gpui_kit::test]
fn a_document_is_sent_to_a_pull_request(cx: &mut TestAppContext) {
    let user = user_on_github(json!({}));
    let (_, _, shell, cx) = week_open(&user, cx);
    shares(&shell, cx, share::SEND);
    let pull = sending::item_key("pull", ".", "12");
    until(&shell, cx, "the pull request", |cx| {
        present(cx, sending::row_id(&pull))
    });
    cx.simulate_input("12");
    settle(&shell, cx);
    cx.simulate_keystrokes("enter");
    let exact = shows_what_goes(&shell, cx);
    click(&shell, cx, sending::POST);
    until(&shell, cx, "it is sent", |_| !commented(&user).is_empty());
    assert_eq!(commented(&user), [format!("pr 12: {exact}")]);
}

#[gpui_kit::test]
fn a_text_too_long_for_its_ticket_is_said_before_it_is_sent(cx: &mut TestAppContext) {
    let user = user_on_github(json!({}));
    let (_, mcp) = bot(&user);
    let paragraph = "One more line of the week, as long as any.\n\n";
    let long = format!("# The week in app\n\n{}", paragraph.repeat(1_600));
    let id = handed(&user, &mcp, "The week in app", "summary", &long);
    let (shell, cx) = window(&user, 1760., cx);
    on_its_page(&shell, cx, &id, 1);
    opened(&shell, cx, &id, 1);
    shares(&shell, cx, share::SEND);
    let ticket = sending::item_key("ticket", ".", "21");
    until(&shell, cx, "the ticket", |cx| {
        present(cx, sending::row_id(&ticket))
    });
    settle(&shell, cx);
    click(&shell, cx, sending::row_id(&ticket));
    until(&shell, cx, "why", |cx| present(cx, sending::PROBLEM));
    settle(&shell, cx);

    let why = label(cx, sending::PROBLEM).unwrap();
    assert!(why.contains("holds 65,536 at most"), "{why}");
    assert!(why.contains("Save it as Markdown"), "{why}");
    assert!(!present(cx, sending::POST), "it cannot be sent");
    let file = user.path("week.md");
    let to = file.clone();
    click(&shell, cx, sending::SAVE);
    cx.simulate_new_path_selection(move |_| Some(to));
    until(&shell, cx, "the file", |_| file.exists());
    assert!(commented(&user).is_empty());
}

#[gpui_kit::test]
fn a_comment_that_may_have_been_sent_is_not_sent_again(cx: &mut TestAppContext) {
    let lost = json!({"step_fail": {"acme/app": {"comment": "HTTP 502: Bad Gateway"}}});
    let user = user_on_github(lost);
    let (_, _, shell, cx) = week_open(&user, cx);
    shares(&shell, cx, share::SEND);
    let pull = sending::item_key("pull", ".", "12");
    until(&shell, cx, "the pull request", |cx| {
        present(cx, sending::row_id(&pull))
    });
    settle(&shell, cx);
    click(&shell, cx, sending::row_id(&pull));
    shows_what_goes(&shell, cx);
    click(&shell, cx, sending::POST);
    until(&shell, cx, "what is known", |cx| {
        present(cx, sending::PROBLEM)
    });
    settle(&shell, cx);

    let said = label(cx, sending::PROBLEM).unwrap();
    assert!(said.starts_with("It may have been sent"), "{said}");
    assert!(
        !present(cx, sending::POST),
        "it is looked at, not sent again"
    );
    assert!(present(cx, sending::LOOK));
    assert_eq!(commented(&user).len(), 1);
}

#[gpui_kit::test]
fn a_bot_s_document_asks_for_its_project_first(cx: &mut TestAppContext) {
    let user = user_on_github(json!({}));
    let other = user.path("work/site");
    user.git_init(&other);
    std::fs::write(other.join("README.md"), "site\n").unwrap();
    user.git(&other, &["add", "README.md"]);
    user.git(&other, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": other, "name": "site"}))
        .unwrap();
    let (_, _, shell, cx) = week_open(&user, cx);

    shares(&shell, cx, share::SEND);
    settle(&shell, cx);
    assert_eq!(found_there(&shell, cx), ["Projects", "app", "site"]);
    click(&shell, cx, sending::row_id(&sending::project_key("app")));
    until(&shell, cx, "its tickets", |cx| {
        found_there(&shell, cx).contains(&"#21 Keep the old export?".to_owned())
    });
}

/// Asks Ada about the passage `at` of the text, in a message sent.
fn asks_about(shell: &Entity<Shell>, cx: &mut VisualTestContext, at: usize) {
    selects(shell, cx, at, at);
    click(shell, cx, format!("{}-button", share::ASK));
    cx.simulate_input("Which ones?");
    settle(shell, cx);
    cx.simulate_keystrokes("enter");
    settle(shell, cx);
}

/// The chip of the only quote of the messages sent, once one is.
fn quoted_chip(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> ElementId {
    let mut chip = None;
    until(shell, cx, "the chip of the message sent", |cx| {
        chip = (0..40)
            .map(|at| ElementId::NamedInteger(format!("row-{at}-message-tokens-token").into(), 0))
            .find(|id| present(cx, id.clone()));
        chip.is_some()
    });
    settle(shell, cx);
    chip.unwrap()
}

#[gpui_kit::test]
fn a_passage_quoted_leads_back_to_its_document(cx: &mut TestAppContext) {
    let user = user();
    let (mcp, id, shell, cx) = week_open(&user, cx);
    asks_about(&shell, cx, 6);
    let chip = quoted_chip(&shell, cx);
    click(&shell, cx, page::CLOSE);
    assert!(!present(cx, page::PAGE));

    click(&shell, cx, chip.clone());
    until(&shell, cx, "the document", |cx| present(cx, block_id(6)));
    settle(&shell, cx);
    assert!(toasts(&shell, cx).is_empty());

    // Written otherwise since: it opens, and says so.
    let other = WEEK.replace(
        "The test read the file before it was written.",
        "It is settled.",
    );
    change(&mcp, &id, &other, "The export");
    until(&shell, cx, "the new text", |cx| {
        lines(&shell, cx).contains(&"It is settled.".to_owned())
    });
    click(&shell, cx, chip.clone());
    until(&shell, cx, "what is said", |cx| {
        toasts(&shell, cx).contains(&"That passage changed since".to_owned())
    });
    assert!(present(cx, page::PAGE));

    // Gone: nothing opens.
    user.call("document.remove", json!({"document": id}))
        .unwrap();
    until(&shell, cx, "it is gone", |cx| !present(cx, page::PAGE));
    settle(&shell, cx);
    click(&shell, cx, chip);
    until(&shell, cx, "what is said", |cx| {
        toasts(&shell, cx).contains(&"That document is no longer here".to_owned())
    });
    assert!(!present(cx, page::PAGE));
}

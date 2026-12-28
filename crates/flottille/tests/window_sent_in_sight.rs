//! A message sent is in sight at once, and what is written after it is followed (#2613), wherever
//! the conversation was scrolled: on a bot's page, whose last items are its work folded away, and on
//! a session's. A reader who sends nothing is left where they are. On GPUI's test platform in front
//! of a real daemon whose agents are the fake ACP agent, with a throwaway user, the text larger than
//! the default. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::queued::queued_id;
use flottille_window::session::{Reply, SessionPage};
use flottille_window::to_end::TO_END;
use flottille_window::tree::session_id;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// The bot's answer to "status".
const ANSWER: &str = "The export is merged.";

/// What an agent said, of many heights.
fn said(n: usize) -> String {
    let lines = ["The export moved on, and its tests with it."; 9];
    format!("Report {n}.\n\n{}", lines[..=n % 9].join("\n\n"))
}

fn user() -> User {
    let user = User::with_fake_agent();
    let tell = |text: String| json!({"mcp": {"tool": "tell", "arguments": {"text": text}}});
    // What it tells, each after some work, then a long stretch of work and what ends its turn.
    let mut day: Vec<Value> = Vec::new();
    for n in 0..16 {
        day.push(json!({"think": format!("Thought {n}.")}));
        day.push(tell(said(n)));
    }
    day.push(json!({"say": "Told."}));
    let mut work: Vec<Value> = Vec::new();
    for n in 0..600 {
        work.push(json!({"say": format!("Step {n}.")}));
        work.push(json!({"think": format!("Thought {n}.")}));
    }
    work.extend(day.clone());
    let talk: Vec<Value> = (0..16)
        .flat_map(|n| {
            [
                json!({"think": format!("Thought {n}.")}),
                json!({"say": said(n)}),
            ]
        })
        .collect();
    user.fake_script(json!({"turns": [
        {"when": "a long day", "do": day},
        {"when": "a year of work", "do": work},
        {"when": "talk a while", "do": talk},
        {"when": "wait for me", "do": [{"hold": "release"}, {"say": "Waited."}]},
        {"when": "status", "do": [tell(ANSWER.into()), {"say": "Told."}]},
        {"when": "how is it", "do": [{"say": ANSWER}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/app.git");
    let remote = remote.to_str().unwrap();
    user.git(&user.path(""), &["init", "--quiet", "--bare", remote]);
    user.git(&folder, &["remote", "add", "origin", remote]);
    user.git(&folder, &["push", "--quiet", "origin", "main"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

/// Waits for the turn that `message` started to end.
fn at_rest(user: &User, id: &str, message: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        let prompts = user.received_requests("session/prompt");
        if prompts.iter().any(|p| p.to_string().contains(message))
            && shown["agent"]["state"] == "idle"
        {
            return;
        }
        assert!(Instant::now() < deadline, "its turn never ended");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The bot Ada, the default one, whose conversation holds what `message` led to: its id.
fn bot(user: &User, message: &str) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"face": {"head": "dome", "colour": "blue"}},
                "mode": "full", "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    user.call("bot.send", json!({"bot": id, "message": message}))
        .unwrap();
    at_rest(user, &id, message);
    id
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| {
        window.set_rem_size(px(20.));
        Shell::new_polled(connect, window, cx)
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    (shell, cx)
}

fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    frame(cx);
}

/// A frame, without asking the daemon anything.
fn frame(cx: &mut VisualTestContext) {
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

fn present(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

/// The page open, once what was said last is read.
fn page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    let open = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
    };
    until(shell, cx, "the last report", |cx| {
        open(cx).is_some_and(|page| row_of(&page, &said(15), cx).is_some())
    });
    settle(shell, cx);
    open(cx).unwrap()
}

/// The last row that says `text`.
fn row_of(page: &Entity<SessionPage>, text: &str, cx: &mut VisualTestContext) -> Option<usize> {
    page.read_with(cx, |page, cx| {
        let blocks = page.conversation().read(cx).blocks();
        blocks.iter().rposition(|b| match b {
            Block::Text { text: said } | Block::Message { text: said, .. } => said == text,
            _ => false,
        })
    })
}

/// Whether the element is drawn whole inside the conversation's list.
fn in_sight(
    page: &Entity<SessionPage>,
    id: impl Into<gpui_kit::ElementId>,
    cx: &mut VisualTestContext,
) -> bool {
    let id = id.into();
    let list = page.read_with(cx, |page, cx| page.conversation().read(cx).viewport());
    let found = cx.update(|window, _| window.try_find(id).map(|found| found.bounds()));
    found.is_some_and(|b| b.top() >= list.top() - px(1.) && b.bottom() <= list.bottom() + px(1.))
}

fn following(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> bool {
    page.read_with(cx, |page, cx| page.conversation().read(cx).is_following())
}

fn offset(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> f32 {
    page.read_with(cx, |page, cx| {
        f32::from(page.conversation().read(cx).scroll_offset())
    })
}

/// Turns the wheel over the conversation, up when `by` is positive.
fn wheel(shell: &Entity<Shell>, page: &Entity<SessionPage>, by: f32, cx: &mut VisualTestContext) {
    let list = page.read_with(cx, |page, cx| page.conversation().read(cx).viewport());
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: list.center(),
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(by))),
        ..Default::default()
    });
    settle(shell, cx);
}

/// Writes `text` in the composer of `id` and sends it: the key it is drawn under.
fn send(shell: &Entity<Shell>, id: &str, text: &str, cx: &mut VisualTestContext) -> u64 {
    let reply: Entity<Reply> = shell
        .read_with(cx, |shell, _| shell.reply_of(id).cloned())
        .expect("the page's composer");
    let field = reply.read_with(cx, |reply, _| reply.field().clone());
    field.update_in(cx, |field, window, cx| field.set_value(text, window, cx));
    frame(cx);
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
    reply.read_with(cx, |reply, _| {
        reply.pending().last().expect("it is being sent").key
    })
}

/// The scroll to the end has the time it takes, and nothing of the daemon's answer.
fn glided(cx: &mut VisualTestContext) {
    for _ in 0..30 {
        frame(cx);
    }
}

/// Sends `text` to the bot: it is in sight at once, then the bot's answer is.
fn sent_and_answered(
    shell: &Entity<Shell>,
    page: &Entity<SessionPage>,
    id: &str,
    text: &str,
    cx: &mut VisualTestContext,
) {
    let key = send(shell, id, text, cx);
    glided(cx);
    assert!(
        in_sight(page, format!("pending-{key}-message"), cx),
        "the message sent is out of sight"
    );
    until(shell, cx, "its answer", |cx| {
        row_of(page, ANSWER, cx).is_some()
    });
    settle(shell, cx);
    let at = row_of(page, ANSWER, cx).unwrap();
    assert!(
        in_sight(page, format!("row-{at}-text"), cx),
        "its answer is out of sight"
    );
    assert!(following(page, cx));
}

#[gpui_kit::test]
fn a_message_sent_as_a_bot_s_page_opens_is_in_sight(cx: &mut TestAppContext) {
    let user = user();
    let id = bot(&user, "a long day");
    let (shell, cx) = window(&user, cx);
    let page = page(&shell, cx);
    assert!(following(&page, cx), "it opens on its end and follows it");

    sent_and_answered(&shell, &page, &id, "status", cx);
}

#[gpui_kit::test]
fn a_message_sent_to_a_bot_is_brought_in_sight_and_its_answer_followed(cx: &mut TestAppContext) {
    let user = user();
    let id = bot(&user, "a long day");
    let (shell, cx) = window(&user, cx);
    let page = page(&shell, cx);
    // A little up, and back at the end: nothing says that the end is not followed.
    wheel(&shell, &page, 60., cx);
    wheel(&shell, &page, -400., cx);
    assert!(!present(cx, TO_END), "the end is in sight");

    sent_and_answered(&shell, &page, &id, "status", cx);
}

#[gpui_kit::test]
fn a_bot_s_page_scrolled_back_to_its_end_follows_it(cx: &mut TestAppContext) {
    let user = user();
    let id = bot(&user, "a long day");
    let (shell, cx) = window(&user, cx);
    let page = page(&shell, cx);
    wheel(&shell, &page, 60., cx);
    assert!(!following(&page, cx));
    wheel(&shell, &page, -400., cx);
    assert!(following(&page, cx), "back at its end, it follows it");

    // An answer that comes by itself is in sight.
    user.call("bot.send", json!({"bot": id, "message": "status"}))
        .unwrap();
    until(&shell, cx, "its answer", |cx| {
        row_of(&page, ANSWER, cx).is_some()
    });
    settle(&shell, cx);
    let at = row_of(&page, ANSWER, cx).unwrap();
    assert!(in_sight(&page, format!("row-{at}-text"), cx));
}

#[gpui_kit::test]
fn earlier_messages_that_arrive_leave_a_bot_s_page_on_its_end(cx: &mut TestAppContext) {
    let user = user();
    let id = bot(&user, "a year of work");
    let (shell, cx) = window(&user, cx);
    let page = page(&shell, cx);
    let oldest = |cx: &mut VisualTestContext| {
        page.read_with(cx, |page, cx| page.conversation().read(cx).seq_of(0))
    };
    assert!(page.read_with(cx, |page, cx| page.conversation().read(cx).has_earlier()));
    assert!(following(&page, cx));

    let before = oldest(cx);
    page.update(cx, |page, cx| page.show_earlier(cx));
    until(&shell, cx, "the page before", |cx| oldest(cx) < before);
    settle(&shell, cx);

    assert!(following(&page, cx), "it still follows its end");
    sent_and_answered(&shell, &page, &id, "status", cx);
}

#[gpui_kit::test]
fn a_message_sent_from_a_bot_s_page_scrolled_up_glides_to_the_end(cx: &mut TestAppContext) {
    let user = user();
    let id = bot(&user, "a long day");
    let (shell, cx) = window(&user, cx);
    let page = page(&shell, cx);
    wheel(&shell, &page, 900., cx);
    assert!(present(cx, TO_END));
    let from = offset(&page, cx);

    let key = send(&shell, &id, "status", cx);
    let mut way = vec![from];
    for _ in 0..30 {
        frame(cx);
        way.push(offset(&page, cx));
    }
    let to = *way.last().unwrap();
    assert!(to > from + 500., "{way:?}");
    assert!(
        way.iter().any(|at| *at > from + 50. && *at < to - 50.),
        "it scrolls, never a jump: {way:?}"
    );
    assert!(in_sight(&page, format!("pending-{key}-message"), cx));
    assert!(!present(cx, TO_END));
    assert!(following(&page, cx));
}

/// The session `id` of the project app, once its first turn, `message`, has ended.
fn session(user: &User, message: &str) -> String {
    user.call(
        "workspace.create",
        json!({"project": "app", "name": "w", "offline": true}),
    )
    .unwrap();
    let run = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "w", "message": message}),
        )
        .unwrap();
    let id = run["agent"]["id"].as_str().unwrap().to_owned();
    at_rest(user, &id, message);
    id
}

fn open(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    until(shell, cx, "the session is in the tree", |cx| {
        present(cx, session_id(id))
    });
    settle(shell, cx);
    cx.update(|window, cx| window.click(session_id(id), cx));
    page(shell, cx)
}

#[gpui_kit::test]
fn a_message_of_several_lines_sent_to_a_session_scrolled_up_is_in_sight(cx: &mut TestAppContext) {
    let user = user();
    let id = session(&user, "talk a while");
    let (shell, cx) = window(&user, cx);
    let page = open(&shell, &id, cx);
    wheel(&shell, &page, 900., cx);
    assert!(!following(&page, cx));

    // The composer shrinks as it empties.
    sent_and_answered(
        &shell,
        &page,
        &id,
        "how is it going\n\nwith the export\n\nand with the docs\n\nplease",
        cx,
    );
}

#[gpui_kit::test]
fn a_message_that_waits_for_a_session_brings_its_end_in_sight(cx: &mut TestAppContext) {
    let user = user();
    let id = session(&user, "talk a while");
    let (shell, cx) = window(&user, cx);
    let page = open(&shell, &id, cx);
    send(&shell, &id, "wait for me", cx);
    let reply = shell
        .read_with(cx, |shell, _| shell.reply_of(&id).cloned())
        .unwrap();
    until(&shell, cx, "its turn", |cx| {
        reply.read_with(cx, |reply, _| reply.pending().is_empty())
            && row_of(&page, "wait for me", cx).is_some()
            && user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "working"
    });
    settle(&shell, cx);
    wheel(&shell, &page, 900., cx);
    assert!(!following(&page, cx));

    let key = send(&shell, &id, "how is it", cx);
    glided(cx);
    assert!(present(cx, queued_id(&format!("pending-{key}"))), "queued");
    let last = row_of(&page, "wait for me", cx).unwrap();
    assert!(in_sight(&page, format!("row-{last}-message"), cx));
    assert!(following(&page, cx));

    std::fs::write(user.path("fake").join("release"), "").unwrap();
    until(&shell, cx, "its answer", |cx| {
        row_of(&page, ANSWER, cx).is_some()
    });
    settle(&shell, cx);
    let at = row_of(&page, ANSWER, cx).unwrap();
    assert!(in_sight(&page, format!("row-{at}-text"), cx));
}

#[gpui_kit::test]
fn a_reader_scrolled_up_is_not_moved_by_what_arrives(cx: &mut TestAppContext) {
    let user = user();
    let id = bot(&user, "a long day");
    let (shell, cx) = window(&user, cx);
    let page = page(&shell, cx);
    wheel(&shell, &page, 900., cx);
    let before = offset(&page, cx);

    user.call("bot.send", json!({"bot": id, "message": "status"}))
        .unwrap();
    until(&shell, cx, "its answer", |cx| {
        row_of(&page, ANSWER, cx).is_some()
    });
    settle(&shell, cx);

    assert!((offset(&page, cx) - before).abs() < 1., "left in place");
    assert!(!following(&page, cx));
    assert!(present(cx, TO_END));
}

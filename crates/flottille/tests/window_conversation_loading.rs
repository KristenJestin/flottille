//! The scenarios of #1531, a conversation that loads: until the first page of its history has
//! arrived it shows a skeleton, never "Nothing said yet.", which it says only once the history is
//! read and empty; a history that cannot be read says so with "Try again"; a long conversation
//! opens on one page. And those of #1561: "Show earlier" reads only the page before the oldest
//! event shown, on the link already open, and keeps the rows shown where they are; and of #1602:
//! each page is read once, and the view holds only what its fold reads; and of #2334: a bot's
//! page never opens empty, the pages before are read until what it shows fills it. On GPUI's test platform
//! in front of a real daemon whose agent is the fake ACP agent, with a throwaway user. No window
//! opens on a screen.

use crate::common;

use std::collections::HashSet;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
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
use serde_json::{Value, json};

/// How many messages the long conversation holds, each said in a few pieces, as an agent streams.
const MESSAGES: usize = 3000;

/// Every how many messages a tool call with a long output comes.
const CALL_EVERY: usize = 5;

fn script() -> Value {
    json!({"turns": [
        {"when": "write a lot", "do": a_lot()},
    ]})
}

/// Thousands of messages, each in four pieces, a call with a long output between them.
fn a_lot() -> Vec<Value> {
    let output: String = (0..2000)
        .map(|n| format!("line {n}: the build compiled the module and its tests passed\n"))
        .collect();
    let mut steps = Vec::new();
    for n in 0..MESSAGES {
        let id = format!("m{n}");
        for piece in [
            "Message ",
            &n.to_string(),
            ": the work goes on, ",
            "step by step.\n",
        ] {
            steps.push(json!({"say": piece, "message": id}));
        }
        if n % CALL_EVERY == 0 {
            let call = format!("c{n}");
            steps.push(
                json!({"update": {"sessionUpdate": "tool_call", "toolCallId": call,
                "title": "mcp__flottille__fs_read", "kind": "other", "status": "in_progress",
                "rawInput": {"path": "build.log"}}}),
            );
            steps.push(
                json!({"update": {"sessionUpdate": "tool_call_update", "toolCallId": call,
                "status": "completed", "rawOutput": {"text": output}}}),
            );
        }
    }
    steps.push(json!({"say": "Finally.", "message": "last"}));
    steps
}

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(script());
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn eventually(what: &str, within: Duration, check: impl Fn() -> bool) {
    let deadline = Instant::now() + within;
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

/// A session the user started in the project `app`, its first turn ended.
fn lead(user: &User) -> String {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "lead the work"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the lead's first turn", Duration::from_secs(20), || {
        state_of(user, &id) == "idle"
    });
    id
}

/// The lead, once it wrote the long conversation.
fn long_lead(user: &User) -> String {
    let lead = lead(user);
    user.call(
        "agent.send",
        json!({"agent": lead, "message": "write a lot"}),
    )
    .unwrap();
    eventually("the long turn ends", Duration::from_secs(300), || {
        user.call("agent.show", json!({"agent": lead, "before": u64::MAX}))
            .unwrap()["events"]
            .as_array()
            .unwrap()
            .last()
            .is_some_and(|e| e["name"] == "agent.turn_ended")
    });
    lead
}

fn window_through<'a>(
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
    cx.simulate_resize(size(px(1440.), px(800.)));
    (shell, cx)
}

/// One turn of the window: what the links sent, then a frame.
fn turn(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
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
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        turn(shell, cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn session_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<SessionPage>> {
    shell.read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
}

fn histories(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    session_page(shell, cx).map_or(0, |page| page.read_with(cx, |page, _| page.histories()))
}

/// The times of opening the long conversation (the pull request gives them before and after):
/// what the daemon takes to read a page, and what the window takes from the click to the rows.
#[gpui_kit::test]
fn opening_a_long_conversation_reads_one_page(cx: &mut TestAppContext) {
    let user = user();
    let made = Instant::now();
    let lead = long_lead(&user);
    eprintln!("measure: fixture written in {:?}", made.elapsed());

    let mut size = 0;
    for _ in 0..3 {
        let asked = Instant::now();
        let shown = user
            .call("agent.show", json!({"agent": lead, "before": u64::MAX}))
            .unwrap();
        size = shown.to_string().len();
        eprintln!(
            "measure: agent.show (one page) {:?}, {} events, {size} bytes, more {}",
            asked.elapsed(),
            shown["events"].as_array().unwrap().len(),
            shown["more"]
        );
        assert_eq!(shown["more"], true);
    }
    // The page the window opens on is a page whatever the outputs it holds: a thousand events
    // of them were ten megabytes.
    assert!(size < 1_500_000, "a page of {size} bytes");

    let proxy = Proxy::new(History::Through);
    let connect = proxy.connect(&user);
    let (shell, cx) = window_through(&user, connect, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&lead)).is_some())
    });
    let clicked = Instant::now();
    cx.update(|window, cx| window.click(session_id(&lead), cx));
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let before = histories(&shell, cx);
        let polled = Instant::now();
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.run_until_parked();
        let poll = polled.elapsed();
        let framed = Instant::now();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        let frame = framed.elapsed();
        if histories(&shell, cx) > before {
            eprintln!(
                "measure: history arrived {:?} after the click; its rebuild {poll:?}, its first frame {frame:?}",
                clicked.elapsed() - poll - frame,
            );
            break;
        }
        assert!(Instant::now() < deadline, "the history never came");
        std::thread::sleep(Duration::from_millis(5));
    }
    let page = session_page(&shell, cx).unwrap();
    let (blocks, pages) = page.read_with(cx, |page, cx| {
        (page.conversation().read(cx).blocks().len(), page.pages())
    });
    let framed = Instant::now();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    eprintln!(
        "measure: {blocks} blocks made, {pages} page asked; a frame at rest {:?}; total {:?}",
        framed.elapsed(),
        clicked.elapsed()
    );
    assert_eq!(pages, 1, "opening reads one page");
    assert_eq!(proxy.asked(), 1, "and asks the daemon for one");
}

/// What the window's connections answer to its read of a conversation's history (an
/// `agent.show` with `before`): the daemon's answer, held until let through, an error, or an
/// empty history. Every other request goes to the daemon as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum History {
    Through,
    Held,
    /// The first read goes through, those after it are held.
    HeldEarlier,
    Unreadable,
    Empty,
}

/// The error the daemon is made to answer a history it cannot read.
const UNREADABLE: &str = "the store cannot be read";

/// Stands between the window and the daemon, line by line, and answers its reads of a history
/// as [`History`] says.
#[derive(Clone)]
struct Proxy {
    mode: Arc<(Mutex<History>, Condvar)>,
    /// How many reads of a history the window asked.
    asked: Arc<AtomicUsize>,
    /// The `before` of each read of a history, in the order asked.
    befores: Arc<Mutex<Vec<u64>>>,
    /// How many bytes the daemon answered to the reads of a history.
    read: Arc<AtomicUsize>,
    /// The method answered as a machine of before answers what its link cannot carry.
    refused: Arc<Mutex<Option<&'static str>>>,
    /// How many times a link of the window began to follow the events (`events.watch`).
    watches: Arc<AtomicUsize>,
}

impl Proxy {
    fn new(mode: History) -> Proxy {
        Proxy {
            mode: Arc::new((Mutex::new(mode), Condvar::new())),
            asked: Arc::default(),
            befores: Arc::default(),
            read: Arc::default(),
            refused: Arc::default(),
            watches: Arc::default(),
        }
    }

    fn set(&self, mode: History) {
        *self.mode.0.lock().unwrap() = mode;
        self.mode.1.notify_all();
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    fn befores(&self) -> Vec<u64> {
        self.befores.lock().unwrap().clone()
    }

    fn read(&self) -> usize {
        self.read.load(Ordering::SeqCst)
    }

    fn watches(&self) -> usize {
        self.watches.load(Ordering::SeqCst)
    }

    fn connect(&self, user: &User) -> Connect {
        let (real, proxy) = (user.connector(), self.clone());
        Arc::new(move || {
            let daemon = real()?;
            let (window, relay) = UnixStream::pair()?;
            let to_window = Arc::new(Mutex::new(relay.try_clone()?));
            let (from_daemon, mut to_daemon) = (daemon.try_clone()?, daemon);
            let back = to_window.clone();
            // The ids of this connection's reads of a history, whose answers are counted.
            let reads: Arc<Mutex<HashSet<String>>> = Arc::default();
            let (counted, read) = (reads.clone(), proxy.read.clone());
            std::thread::spawn(move || {
                let mut lines = BufReader::new(from_daemon);
                let mut line = Vec::new();
                while matches!(lines.read_until(b'\n', &mut line), Ok(n) if n > 0) {
                    let answer: Value = serde_json::from_slice(&line).unwrap_or_default();
                    if counted.lock().unwrap().remove(&answer["id"].to_string()) {
                        read.fetch_add(line.len(), Ordering::SeqCst);
                    }
                    if back.lock().unwrap().write_all(&line).is_err() {
                        break;
                    }
                    line.clear();
                }
                let _ = back.lock().unwrap().shutdown(Shutdown::Write);
            });
            let proxy = proxy.clone();
            std::thread::spawn(move || {
                let mut lines = BufReader::new(relay);
                let mut line = Vec::new();
                while matches!(lines.read_until(b'\n', &mut line), Ok(n) if n > 0) {
                    let asked: Value = serde_json::from_slice(&line).unwrap_or_default();
                    if asked["method"] == "events.watch" {
                        proxy.watches.fetch_add(1, Ordering::SeqCst);
                    }
                    let refused = *proxy.refused.lock().unwrap();
                    if let Some(method) = refused.filter(|method| asked["method"] == *method) {
                        let answer = json!({"id": asked["id"], "error": {"code": "unavailable",
                            "message": format!("{method}: its answer is 1790702 bytes, more than \
                                a link to another machine carries (1048576 bytes)")}});
                        let said = format!("{answer}\n");
                        if to_window
                            .lock()
                            .unwrap()
                            .write_all(said.as_bytes())
                            .is_err()
                        {
                            break;
                        }
                        line.clear();
                        continue;
                    }
                    if asked["method"] == "agent.show" && !asked["params"]["before"].is_null() {
                        let first = proxy.asked.fetch_add(1, Ordering::SeqCst) == 0;
                        let before = asked["params"]["before"].as_u64().unwrap_or_default();
                        proxy.befores.lock().unwrap().push(before);
                        reads.lock().unwrap().insert(asked["id"].to_string());
                        let (mode, changed) = &*proxy.mode;
                        let mut mode = mode.lock().unwrap();
                        while *mode == History::Held || (*mode == History::HeldEarlier && !first) {
                            mode = changed.wait(mode).unwrap();
                        }
                        let answer = match *mode {
                            History::Unreadable => Some(json!({"id": asked["id"],
                                "error": {"code": "internal", "message": UNREADABLE}})),
                            History::Empty => Some(json!({"id": asked["id"],
                                "result": {"agent": {}, "events": [], "more": false}})),
                            _ => None,
                        };
                        drop(mode);
                        if let Some(answer) = answer {
                            let said = format!("{answer}\n");
                            if to_window
                                .lock()
                                .unwrap()
                                .write_all(said.as_bytes())
                                .is_err()
                            {
                                break;
                            }
                            line.clear();
                            continue;
                        }
                    }
                    if to_daemon.write_all(&line).is_err() {
                        break;
                    }
                    line.clear();
                }
                let _ = to_daemon.shutdown(Shutdown::Write);
            });
            Ok(window)
        })
    }
}

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// Lets every animation end, the window's clock going on.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

fn skeleton(lead: &str) -> String {
    format!("conversation-skeleton-{lead}")
}

fn empty(lead: &str) -> String {
    format!("conversation-empty-{lead}")
}

fn rows(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    session_page(shell, cx).map_or(0, |page| {
        page.read_with(cx, |page, cx| page.conversation().read(cx).blocks().len())
    })
}

/// The window, its connections through `proxy`, once the user clicked the session `lead`.
fn opened<'a>(
    user: &User,
    lead: &str,
    proxy: &Proxy,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window_through(user, proxy.connect(user), cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(lead)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(lead), cx));
    (shell, cx)
}

#[gpui_kit::test]
fn a_conversation_loading_shows_its_skeleton_not_nothing_said_yet(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let proxy = Proxy::new(History::Held);
    let (shell, cx) = opened(&user, &lead, &proxy, cx);
    until(&shell, cx, "the history is asked", |_| proxy.asked() > 0);
    settle(cx);

    assert!(present(cx, &skeleton(&lead)), "the conversation loads");
    assert_eq!(
        label(cx, &skeleton(&lead)).as_deref(),
        Some("Reading the conversation…")
    );
    assert!(
        !present(cx, &empty(&lead)),
        "nothing says that nothing was said while it is read"
    );

    proxy.set(History::Through);
    until(&shell, cx, "the messages", |cx| rows(&shell, cx) > 0);
    // The messages are drawn under the skeleton, which fades out over them.
    assert!(
        present(cx, &skeleton(&lead)),
        "it fades, it does not vanish"
    );
    settle(cx);
    assert!(!present(cx, &skeleton(&lead)), "gone once it faded");
    assert!(!present(cx, &empty(&lead)));
}

#[gpui_kit::test]
fn nothing_said_yet_only_once_the_history_is_empty(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let proxy = Proxy::new(History::Held);
    let (shell, cx) = opened(&user, &lead, &proxy, cx);
    until(&shell, cx, "the history is asked", |_| proxy.asked() > 0);
    settle(cx);
    assert!(!present(cx, &empty(&lead)), "not before it is read");

    proxy.set(History::Empty);
    until(&shell, cx, "the history is read", |cx| {
        histories(&shell, cx) > 0
    });
    settle(cx);
    assert_eq!(
        label(cx, &empty(&lead)).as_deref(),
        Some("Nothing said yet.")
    );
    assert!(!present(cx, &skeleton(&lead)));
}

#[gpui_kit::test]
fn a_fast_open_shows_no_skeleton_flash(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let proxy = Proxy::new(History::Through);
    let (shell, cx) = opened(&user, &lead, &proxy, cx);
    // The history comes before the window's clock moved: within the delay of the skeleton.
    let deadline = Instant::now() + Duration::from_secs(60);
    while rows(&shell, cx) == 0 {
        turn(&shell, cx);
        assert!(
            !present(cx, &skeleton(&lead)),
            "no skeleton for a fast open"
        );
        assert!(Instant::now() < deadline, "the messages never came");
        std::thread::sleep(Duration::from_millis(10));
    }
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        assert!(!present(cx, &skeleton(&lead)), "nor once its delay passed");
    }
}

#[gpui_kit::test]
fn a_history_that_cannot_be_read_says_so_with_try_again(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let proxy = Proxy::new(History::Unreadable);
    let (shell, cx) = opened(&user, &lead, &proxy, cx);
    let unread = format!("conversation-unread-{lead}");
    until(
        &shell,
        cx,
        "the conversation says it cannot be read",
        |cx| present(cx, &unread),
    );
    settle(cx);
    let said = label(cx, &unread).unwrap_or_default();
    assert!(said.contains(UNREADABLE), "{said}");
    assert!(!present(cx, &empty(&lead)), "never the empty state");
    assert!(!present(cx, &skeleton(&lead)), "nor the skeleton");
    let again = format!("conversation-try-again-{lead}");
    assert_eq!(label(cx, &again).as_deref(), Some("Try again"));

    proxy.set(History::Through);
    let asked = proxy.asked();
    cx.update(|window, cx| window.click(again, cx));
    until(&shell, cx, "the messages", |cx| rows(&shell, cx) > 0);
    assert!(proxy.asked() > asked, "it was read again");
    settle(cx);
    assert!(!present(cx, &unread), "the error folded away");
}

#[gpui_kit::test]
fn a_part_that_cannot_be_read_leaves_the_conversation(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let proxy = Proxy::new(History::Through);
    let (shell, cx) = opened(&user, &lead, &proxy, cx);
    until(&shell, cx, "the messages", |cx| rows(&shell, cx) > 0);
    for (method, part) in [
        ("approval.list", "requests"),
        ("vault.asks", "vault requests"),
        ("run.list", "commands"),
        ("subscription.list", "subscriptions"),
        ("agent.tree", "agents"),
        ("agent.show", "earlier messages"),
    ] {
        *proxy.refused.lock().unwrap() = Some(method);
        let page = session_page(&shell, cx).unwrap();
        page.update(cx, |page, cx| page.read_again(cx));
        until(&shell, cx, method, |cx| present(cx, "session-unread"));
        settle(cx);
        let said = label(cx, "session-unread").unwrap();
        assert!(
            said.contains(part) && said.contains("1790702 bytes"),
            "{said}"
        );
        assert!(
            !present(cx, &format!("conversation-unread-{lead}")),
            "{method}: the page is open"
        );
        if method != "agent.show" {
            assert!(rows(&shell, cx) > 0, "{method}: its conversation is there");
        }

        // Asked again and refused again, the line stays.
        let watches = proxy.watches();
        cx.update(|window, cx| window.click("session-unread-again", cx));
        let page = session_page(&shell, cx).unwrap();
        settle(cx);
        assert!(present(cx, "session-unread"), "{method}: the line stays");

        *proxy.refused.lock().unwrap() = None;
        assert_eq!(
            label(cx, "session-unread-again").as_deref(),
            Some("Try again")
        );
        cx.update(|window, cx| window.click("session-unread-again", cx));
        until(&shell, cx, "all of it", |cx| {
            page.read_with(cx, |page, _| page.unread_line().is_none()) && rows(&shell, cx) > 0
        });
        settle(cx);
        assert!(!present(cx, "session-unread"), "{method}: the line folded");
        // That part alone was read, on the link that is there.
        assert_eq!(proxy.watches(), watches, "{method}: no other link was made");
        assert_eq!(session_page(&shell, cx), Some(page));
    }
}

#[gpui_kit::test]
fn a_waiting_request_that_cannot_be_shown_is_said(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    rusqlite::Connection::open(user.path("state/flottille/flottille.db"))
        .unwrap()
        .execute(
            "INSERT INTO approval_requests (agent, call_key, tool, arguments, shown, reasons, \
             sensitive, identity, held_by, forwards, state, created_at) VALUES (?1, 'held', \
             'fs_read', '{\"path\":\".env\"}', '{\"path\":\".env\"}', '[]', 1, 'held', 'user', \
             '[]', 'pending', 1790000000000)",
            [&lead],
        )
        .unwrap();
    let proxy = Proxy::new(History::Through);
    *proxy.refused.lock().unwrap() = Some("approval.list");
    let (shell, cx) = opened(&user, &lead, &proxy, cx);
    until(&shell, cx, "the page says it", |cx| {
        label(cx, "session-unread").is_some_and(|said| {
            said.starts_with("1 request waits for you and could not be shown: ")
                && said.contains("flottille approvals")
        })
    });

    *proxy.refused.lock().unwrap() = None;
    // Not by a click: the toast of what the window itself could not read is over the button.
    session_page(&shell, cx)
        .unwrap()
        .update(cx, |page, _| page.read_parts_again());
    until(&shell, cx, "its card, and the line gone", |cx| {
        session_page(&shell, cx).is_some_and(|page| {
            page.read_with(cx, |page, _| {
                page.unread_line().is_none() && page.shown_card(1).is_some()
            })
        })
    });
    settle(cx);
    assert!(!present(cx, "session-unread"), "the line folded");
}

#[gpui_kit::test]
fn a_request_asked_again_waits_on_the_page_with_its_new_card(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    // Its card says what the call no longer does.
    rusqlite::Connection::open(user.path("state/flottille/flottille.db"))
        .unwrap()
        .execute(
            "INSERT INTO approval_requests (agent, call_key, tool, arguments, shown, reasons, \
             sensitive, identity, held_by, forwards, state, created_at, kind, says) VALUES (?1, \
             'held', 'commands', ?2, ?2, '[]', 0, 'held', 'user', '[]', 'pending', \
             1790000000000, 'action', '[\"Add another command\"]')",
            [
                &lead,
                &json!({"action": "add", "name": "ship", "description": "Ships it",
                    "instructions": "Push the branch."})
                .to_string(),
            ],
        )
        .unwrap();
    let proxy = Proxy::new(History::Through);
    let (shell, cx) = opened(&user, &lead, &proxy, cx);
    until(&shell, cx, "its Allow", |cx| present(cx, "allow-1"));
    settle(cx);

    cx.update(|window, cx| window.click("allow-1", cx));

    until(&shell, cx, "its new card", |cx| {
        let page = session_page(&shell, cx).unwrap();
        page.read_with(cx, |page, _| page.shown_card(1))
            .is_some_and(|card| {
                card.decision.is_none()
                    && card.says.concat().contains("Push the branch.")
                    && card
                        .why
                        .is_some_and(|why| why.contains("changed since the user allowed it"))
            })
    });
    settle(cx);
    assert!(present(cx, "allow-1"), "it is answered as any other");

    // Allowed as it is now, it is done and waits no more.
    cx.update(|window, cx| window.click("allow-1", cx));
    until(&shell, cx, "the record", |cx| {
        let page = session_page(&shell, cx).unwrap();
        page.read_with(cx, |page, _| page.shown_card(1))
            .is_some_and(|card| card.decision.as_deref() == Some("once"))
    });
    eventually("the command", Duration::from_secs(20), || {
        user.call("command.show", json!({"project": "app", "name": "ship"}))
            .is_ok()
    });
}

#[gpui_kit::test]
fn a_session_opened_again_shows_what_the_window_holds_at_once(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let other = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "another thing"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the other's first turn", Duration::from_secs(20), || {
        state_of(&user, &other) == "idle"
    });
    let proxy = Proxy::new(History::Through);
    let (shell, cx) = opened(&user, &lead, &proxy, cx);
    until(&shell, cx, "the lead's messages", |cx| rows(&shell, cx) > 0);
    settle(cx);
    cx.update(|window, cx| window.click(session_id(&other), cx));
    until(&shell, cx, "the other's messages", |cx| {
        session_page(&shell, cx).is_some_and(|p| p.read_with(cx, |p, _| p.id() == other))
            && rows(&shell, cx) > 0
    });
    settle(cx);

    // Whatever the daemon is slow to answer now, the lead's conversation is held here.
    proxy.set(History::Held);
    cx.update(|window, cx| window.click(session_id(&lead), cx));
    turn(&shell, cx);
    let page = session_page(&shell, cx).unwrap();
    assert_eq!(page.read_with(cx, |p, _| p.id().to_owned()), lead);
    assert!(rows(&shell, cx) > 0, "its messages are shown at once");
    assert!(!present(cx, &skeleton(&lead)));
    proxy.set(History::Through);
}

/// How many heavy calls the heavy conversation holds: each one's output is most of a page, so
/// that each page read backwards holds one of them.
const HEAVY_CALLS: usize = 32;

/// A message higher than the window, then a call whose output is more than half a page, again and
/// again: a page read backwards stops at 1 MB, so each holds one message and its call.
fn heavy() -> Value {
    let output: String = (0..12000)
        .map(|n| format!("line {n}: the module was built and checked\n"))
        .collect();
    let mut steps = Vec::new();
    for n in 0..HEAVY_CALLS {
        let text: String = (0..40)
            .map(|p| format!("Paragraph {p} of message {n}, as the work goes on.\n\n"))
            .collect();
        steps.push(json!({"say": text, "message": format!("m{n}")}));
        let call = format!("c{n}");
        steps.push(
            json!({"update": {"sessionUpdate": "tool_call", "toolCallId": call,
            "title": "mcp__flottille__fs_read", "kind": "other", "status": "in_progress",
            "rawInput": {"path": "build.log"}}}),
        );
        steps.push(
            json!({"update": {"sessionUpdate": "tool_call_update", "toolCallId": call,
            "status": "completed", "rawOutput": {"text": output}}}),
        );
    }
    steps.push(json!({"say": "Finally.", "message": "last"}));
    json!({"turns": [{"when": "work heavily", "do": steps}]})
}

/// A lead whose conversation is more than thirty heavy pages.
fn heavy_lead(user: &User) -> String {
    user.fake_script(heavy());
    let lead = lead(user);
    user.call(
        "agent.send",
        json!({"agent": lead, "message": "work heavily"}),
    )
    .unwrap();
    eventually("the heavy turn ends", Duration::from_secs(300), || {
        user.call("agent.show", json!({"agent": lead, "before": u64::MAX}))
            .unwrap()["events"]
            .as_array()
            .unwrap()
            .last()
            .is_some_and(|e| e["name"] == "agent.turn_ended")
    });
    lead
}

/// The pages of the agent's history read backwards, newest first, as the daemon cuts them: the
/// number of the first event of each.
fn pages_of(user: &User, agent: &str) -> Vec<u64> {
    let (mut firsts, mut before) = (Vec::new(), u64::MAX);
    loop {
        let shown = user
            .call("agent.show", json!({"agent": agent, "before": before}))
            .unwrap();
        before = shown["events"][0]["seq"].as_u64().unwrap();
        firsts.push(before);
        if shown["more"] != true {
            return firsts;
        }
    }
}

/// The pages of the agent's history read backwards, newest first, as the daemon cuts them: how
/// many events each holds, and how many bytes its answer is.
fn page_sizes(user: &User, agent: &str) -> Vec<(usize, usize)> {
    let (mut sizes, mut before) = (Vec::new(), u64::MAX);
    loop {
        let shown = user
            .call("agent.show", json!({"agent": agent, "before": before}))
            .unwrap();
        let events = shown["events"].as_array().unwrap();
        before = events[0]["seq"].as_u64().unwrap();
        sizes.push((events.len(), shown.to_string().len()));
        if shown["more"] != true {
            return sizes;
        }
    }
}

/// The window, its connections through a proxy, on the heavy lead's conversation once its last
/// page is read.
fn heavy_opened<'a>(
    user: &User,
    lead: &str,
    cx: &'a mut TestAppContext,
) -> (
    Proxy,
    Entity<Shell>,
    Entity<SessionPage>,
    &'a mut VisualTestContext,
) {
    let proxy = Proxy::new(History::Through);
    let (shell, cx) = opened(user, lead, &proxy, cx);
    until(&shell, cx, "the last page is read", |cx| {
        rows(&shell, cx) > 0 && histories(&shell, cx) > 0
    });
    settle(cx);
    let page = session_page(&shell, cx).unwrap();
    assert!(page.read_with(cx, |p, cx| p.conversation().read(cx).has_earlier()));
    (proxy, shell, page, cx)
}

/// "Show earlier", until its page is drawn.
fn step_back(shell: &Entity<Shell>, page: &Entity<SessionPage>, cx: &mut VisualTestContext) {
    let before = rows(shell, cx);
    page.update(cx, |page, cx| page.show_earlier(cx));
    until(shell, cx, "the earlier page", |cx| rows(shell, cx) > before);
}

#[gpui_kit::test]
fn show_earlier_reads_only_the_page_before_the_oldest_shown(cx: &mut TestAppContext) {
    let user = user();
    let lead = heavy_lead(&user);
    let pages = pages_of(&user, &lead);
    let (proxy, shell, page, cx) = heavy_opened(&user, &lead, cx);
    assert_eq!(proxy.asked(), 1, "the window opened on one page");

    step_back(&shell, &page, cx);
    settle(cx);
    assert_eq!(
        proxy.befores()[1..],
        [pages[0]],
        "one page is read, the one before the oldest event shown"
    );
}

#[gpui_kit::test]
fn show_earlier_holds_only_what_its_fold_reads(cx: &mut TestAppContext) {
    let user = user();
    let lead = heavy_lead(&user);
    let (proxy, shell, page, cx) = heavy_opened(&user, &lead, cx);
    for step in 1..=3 {
        step_back(&shell, &page, cx);
        settle(cx);
        let held = page.read_with(cx, |p, cx| p.conversation().read(cx).held());
        // Each page is mostly a call's output, which nothing shown is made of: the view does not
        // keep it beside its rows.
        assert!(
            held * 20 < proxy.read(),
            "step {step}: the view holds {held} bytes of the {} read",
            proxy.read()
        );
    }
}

#[gpui_kit::test]
fn show_earlier_keeps_the_rows_already_shown_and_the_scroll_position(cx: &mut TestAppContext) {
    let user = user();
    let lead = heavy_lead(&user);
    let (_proxy, shell, page, cx) = heavy_opened(&user, &lead, cx);
    let shown: Vec<_> = page.read_with(cx, |p, cx| {
        let view = p.conversation().read(cx);
        view.rows()
            .iter()
            .map(|row| row.entity_id())
            .zip(view.blocks().to_vec())
            .collect()
    });
    // A paragraph in sight, and where it is.
    let (read, top) = cx.update(|window, cx| {
        let area = window.find(format!("conversation-{lead}")).bounds();
        let blocks = page.read(cx).conversation().read(cx).blocks().to_vec();
        blocks
            .iter()
            .enumerate()
            .filter(|(_, block)| matches!(block, Block::Text { .. }))
            .find_map(|(at, block)| {
                let bounds = window.try_find(format!("row-{at}-text"))?.bounds();
                (bounds.bottom() > area.top() && bounds.top() < area.bottom())
                    .then(|| (block.clone(), bounds.top()))
            })
            .expect("a paragraph in sight")
    });

    step_back(&shell, &page, cx);
    let at_top = |cx: &mut VisualTestContext| {
        let at = page
            .read_with(cx, |p, cx| {
                let view = p.conversation().read(cx);
                view.blocks().iter().position(|block| *block == read)
            })
            .expect("still there");
        cx.update(|window, _| window.find(format!("row-{at}-text")).bounds().top())
    };
    let moved = |cx: &mut VisualTestContext| (f32::from(at_top(cx)) - f32::from(top)).abs();
    assert!(moved(cx) <= 1.0, "what is read moved by {}", moved(cx));
    settle(cx);
    assert!(moved(cx) <= 1.0, "it settled {} away", moved(cx));
    page.read_with(cx, |p, cx| {
        let view = p.conversation().read(cx);
        let now: Vec<_> = view.rows().iter().map(|row| row.entity_id()).collect();
        assert!(now.len() > shown.len(), "rows came in above");
        let first = now.len() - shown.len();
        for (n, (row, block)) in shown.iter().enumerate() {
            assert_eq!(now[first + n], *row, "the row of {block:?} is the same");
            assert_eq!(view.blocks()[first + n], *block);
        }
    });
}

#[gpui_kit::test]
fn show_earlier_does_not_reopen_the_link(cx: &mut TestAppContext) {
    let user = user();
    let lead = heavy_lead(&user);
    let (proxy, shell, page, cx) = heavy_opened(&user, &lead, cx);
    let (token, watches) = (page.read_with(cx, |p, _| p.token()), proxy.watches());

    step_back(&shell, &page, cx);
    settle(cx);
    assert_eq!(page.read_with(cx, |p, _| p.token()), token, "the same link");
    assert_eq!(proxy.watches(), watches, "no link began again");
}

#[gpui_kit::test]
fn stepping_back_through_thirty_pages_reads_each_once(cx: &mut TestAppContext) {
    let user = user();
    let lead = heavy_lead(&user);
    let pages = pages_of(&user, &lead);
    assert!(pages.len() > 30, "{} pages", pages.len());
    let (proxy, shell, page, cx) = heavy_opened(&user, &lead, cx);
    let one = proxy.read();
    assert!(one > 500_000, "a heavy page: {one} bytes");

    while page.read_with(cx, |p, cx| p.conversation().read(cx).has_earlier()) {
        step_back(&shell, &page, cx);
        assert!(
            proxy.asked() <= pages.len(),
            "{} reads for {} pages",
            proxy.asked(),
            pages.len()
        );
    }
    let mut asked = proxy.befores();
    asked.remove(0);
    assert_eq!(
        asked,
        pages[..pages.len() - 1],
        "each page read once, before the oldest shown"
    );
    // Every page is read once: the whole history, not the sum of its growing tails. Each answer
    // is the page's, in its envelope (the id of the read).
    let all: usize = page_sizes(&user, &lead)
        .iter()
        .map(|(_, bytes)| bytes + 64)
        .sum();
    assert!(
        proxy.read() <= all,
        "{} bytes read for {} pages, {all} answered",
        proxy.read(),
        pages.len()
    );
}

/// The bot Ada, the default one, whose history holds what `said` says, oldest first: the name of
/// each event and its text. Its id.
fn bot_that_said<'a>(
    user: &User,
    show_work: bool,
    said: impl Iterator<Item = (&'a str, String)>,
) -> String {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full",
                "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    if show_work {
        user.call("bot.set", json!({"bot": id, "show_work": true}))
            .unwrap();
    }
    let mut store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(5)).unwrap();
    let store = store.transaction().unwrap();
    for (n, (name, text)) in said.enumerate() {
        let data = json!({"agent": id, "text": text, "message_id": format!("said-{n}")});
        store
            .execute(
                "INSERT INTO events (at, name, data) VALUES (?1, ?2, ?3)",
                rusqlite::params![1_790_000_000_000u64 + n as u64, name, data.to_string()],
            )
            .unwrap();
        store
            .execute(
                "INSERT INTO agent_events (seq, agent, name) VALUES (last_insert_rowid(), ?1, ?2)",
                rusqlite::params![id, name],
            )
            .unwrap();
    }
    store.commit().unwrap();
    id
}

/// `count` messages it told the user.
fn told(count: usize) -> impl Iterator<Item = (&'static str, String)> {
    (0..count).map(|n| ("agent.told", format!("Told {n}.")))
}

/// `count` texts of its own, which are its work.
fn work(count: usize) -> impl Iterator<Item = (&'static str, String)> {
    (0..count).map(|n| ("agent.message", format!("Work {n}.")))
}

/// Where the message `text` is drawn in the conversation of `agent`: how far its bottom is above
/// the conversation's. `None` while it is not in sight.
fn above_the_end(
    shell: &Entity<Shell>,
    agent: &str,
    text: &str,
    cx: &mut VisualTestContext,
) -> Option<f32> {
    let page = session_page(shell, cx)?;
    let at = page.read_with(cx, |page, cx| {
        page.conversation()
            .read(cx)
            .blocks()
            .iter()
            .position(|block| matches!(block, Block::Text { text: said } if said == text))
    })?;
    cx.update(|window, _| {
        let area = window.try_find(format!("conversation-{agent}"))?.bounds();
        let row = window.try_find(format!("row-{at}-text"))?.bounds();
        (row.top() >= area.top() && row.bottom() <= area.bottom())
            .then(|| f32::from(area.bottom() - row.bottom()))
    })
}

/// One frame of the window, 16 ms after the last, what the links sent taken first.
fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

/// Frames and time for what the page would ask by itself to be asked and drawn.
fn quiet(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for _ in 0..60 {
        step(shell, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn has_earlier(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    session_page(shell, cx)
        .is_some_and(|page| page.read_with(cx, |p, cx| p.conversation().read(cx).has_earlier()))
}

#[gpui_kit::test]
fn a_bot_s_page_opens_on_its_last_messages_when_its_last_events_are_all_work(
    cx: &mut TestAppContext,
) {
    let user = user();
    let bot = bot_that_said(&user, false, told(1200).chain(work(2500)));
    let proxy = Proxy::new(History::Through);
    let (shell, cx) = window_through(&user, proxy.connect(&user), cx);

    until(&shell, cx, "its last message, in sight", |cx| {
        above_the_end(&shell, &bot, "Told 1199.", cx).is_some()
    });
    quiet(&shell, cx);
    assert!(above_the_end(&shell, &bot, "Told 1199.", cx).is_some());
    // Two pages of work, then the one its last messages are in: none more.
    assert_eq!(proxy.asked(), 3, "{:?}", proxy.befores());
    assert!(has_earlier(&shell, cx), "the rest waits for a scroll");
}

#[gpui_kit::test]
fn a_page_that_opens_reads_no_more_than_it_needs(cx: &mut TestAppContext) {
    let user = user();
    let bot = bot_that_said(&user, false, work(3000).chain(told(100)));
    let proxy = Proxy::new(History::Through);
    let (shell, cx) = window_through(&user, proxy.connect(&user), cx);
    until(&shell, cx, "its last message, in sight", |cx| {
        above_the_end(&shell, &bot, "Told 99.", cx).is_some()
    });
    quiet(&shell, cx);
    assert_eq!(proxy.asked(), 1, "its last page fills it");
    assert!(has_earlier(&shell, cx));
}

#[gpui_kit::test]
fn the_last_message_stays_at_the_bottom_while_earlier_ones_come(cx: &mut TestAppContext) {
    let user = user();
    let last = std::iter::once(("agent.told", "The last one.".to_owned()));
    let bot = bot_that_said(&user, false, told(300).chain(work(1500)).chain(last));
    let proxy = Proxy::new(History::HeldEarlier);
    let (shell, cx) = window_through(&user, proxy.connect(&user), cx);
    let place = |cx: &mut VisualTestContext| above_the_end(&shell, &bot, "The last one.", cx);
    until(&shell, cx, "its last message", |cx| place(cx).is_some());
    until(&shell, cx, "the page before is asked", |_| {
        proxy.asked() == 2
    });
    quiet(&shell, cx);

    let bottom = place(cx).expect("in sight");
    assert!(bottom < 100., "at the bottom, {bottom} above the end");
    assert_eq!(
        label(cx, "earlier-loading-line").as_deref(),
        Some("Loading earlier…"),
        "a read that takes time says so"
    );
    assert!(!present(cx, "show-earlier"));

    proxy.set(History::Through);
    let had = rows(&shell, cx);
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut after = 0;
    while after < 40 {
        step(&shell, cx);
        let now = place(cx).expect("in sight on every frame");
        assert!(
            (now - bottom).abs() <= 1.,
            "it was {bottom} above the end, it is {now}"
        );
        match rows(&shell, cx) > had {
            true => after += 1,
            false => std::thread::sleep(Duration::from_millis(5)),
        }
        assert!(Instant::now() < deadline, "the page before never came");
    }
    assert!(
        above_the_end(&shell, &bot, "Told 299.", cx).is_some(),
        "the message before it, above"
    );
    assert!(!present(cx, "earlier-loading-line"));
}

#[gpui_kit::test]
fn a_page_that_becomes_short_as_its_work_is_hidden_reads_the_page_before(cx: &mut TestAppContext) {
    let user = user();
    let last = std::iter::once(("agent.told", "The last one.".to_owned()));
    let bot = bot_that_said(&user, true, told(300).chain(work(1500)).chain(last));
    let proxy = Proxy::new(History::Through);
    let (shell, cx) = window_through(&user, proxy.connect(&user), cx);
    let place = |cx: &mut VisualTestContext| above_the_end(&shell, &bot, "The last one.", cx);
    until(&shell, cx, "its last message", |cx| place(cx).is_some());
    quiet(&shell, cx);
    assert_eq!(proxy.asked(), 1, "its work fills it");
    let bottom = place(cx).unwrap();

    // As the user turns it off: the daemon keeps the choice.
    cx.update(|window, cx| window.click(flottille_window::bots::bot_menu_id(), cx));
    quiet(&shell, cx);
    cx.update(|window, cx| window.click(flottille_window::bots::bot_work_entry_id(), cx));
    let deadline = Instant::now() + Duration::from_secs(60);
    while above_the_end(&shell, &bot, "Told 299.", cx).is_none() {
        step(&shell, cx);
        let now = place(cx).expect("in sight on every frame");
        assert!(
            (now - bottom).abs() <= 1.,
            "it was {bottom} above the end, it is {now}"
        );
        std::thread::sleep(Duration::from_millis(5));
        assert!(Instant::now() < deadline, "the page before never came");
    }
}

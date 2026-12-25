//! A page never stops following its conversation (#2143): whatever stops the follow of a page
//! while the window's own link goes on (its connection lost, its events that stop coming, an
//! answer that never comes), the page starts it again from its last event and shows what the bot
//! told; while it cannot though Flottille answers, it says so once. The window's log says each
//! connection, and which subscription resumed from which event.
//!
//! The page's connections go through a proxy of the test, which tells them by what they ask (a
//! page's link watches the events, not as a window, and reads its session's tree) and cuts,
//! silences, slows or mutes them alone.

use crate::common;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::model::BotStatus;
use flottille_window::session::{BEHIND, SENDING, SessionPage};
use flottille_window::shell::Selection;
use flottille_window::window_log::{Level, Log};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

const HELLO: &str = "Hello, I am Ada.";
const AGAIN: &str = "Still here, after all.";
const NOTED: &str = "Noted.";

/// The page's limits in these scenarios: events stopped after a second behind, an answer not
/// coming after two.
const STALE: Duration = Duration::from_secs(1);
const ANSWER: Duration = Duration::from_secs(2);

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": HELLO}}},
            {"say": "Greeted the user."}]},
        {"when": "again", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": AGAIN}}},
            {"say": "Answered the user."}]},
        {"when": "note", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": NOTED}}},
            {"say": "Took note."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// How many times the agent told the user something.
fn told(user: &User, id: &str) -> usize {
    let shown = user.call("agent.show", json!({"agent": id})).unwrap();
    shown["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "agent.told")
        .count()
}

fn idle(user: &User, id: &str) -> bool {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
}

/// The bot Ada, the default one, once it greeted the user: its id.
fn greeted(user: &User) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full",
                "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    eventually("its greeting", || idle(user, &id) && told(user, &id) == 1);
    id
}

/// What the proxy does to a page's connection.
#[derive(Default)]
struct Page {
    /// Its events are dropped, its answers pass: the daemon's watch went silent.
    silent: AtomicBool,
    /// Its answers are dropped, its events pass: the daemon never answers what it asks.
    unanswered: AtomicBool,
    /// Each answer comes two seconds late, the events after it with it.
    slow: AtomicBool,
    /// The two ends, to cut it.
    ends: Mutex<Vec<UnixStream>>,
}

/// The window's connections, each through the test: the page's ones are kept to act on.
#[derive(Clone, Default)]
struct Proxy {
    pages: Arc<Mutex<Vec<Arc<Page>>>>,
    /// A page's new connection is closed once it is told: it cannot follow again.
    refuse: Arc<AtomicBool>,
    /// A page's new connection is never answered once it is told: it never catches up.
    unanswer_new: Arc<AtomicBool>,
}

impl Proxy {
    fn connect(&self, user: &User) -> flottille_window::link::Connect {
        let (inner, proxy) = (user.connector(), self.clone());
        Arc::new(move || {
            let daemon = inner()?;
            let (window, ours) = UnixStream::pair()?;
            proxy.carry(daemon, ours)?;
            Ok(window)
        })
    }

    fn carry(&self, daemon: UnixStream, ours: UnixStream) -> std::io::Result<()> {
        let page = Arc::new(Page::default());
        page.ends
            .lock()
            .unwrap()
            .extend([daemon.try_clone()?, ours.try_clone()?]);
        let paging = Arc::new(AtomicBool::new(false));
        // The window's requests: a watch that is not a window's, then its session's tree read,
        // is a page's (signed for another machine or not).
        {
            let (mut to_daemon, from_window) = (daemon.try_clone()?, ours.try_clone()?);
            let (pages, refuse, unanswer, page, paging) = (
                self.pages.clone(),
                self.refuse.clone(),
                self.unanswer_new.clone(),
                page.clone(),
                paging.clone(),
            );
            std::thread::spawn(move || {
                let mut watching = false;
                for line in BufReader::new(from_window).lines() {
                    let Ok(line) = line else { break };
                    let request: Value = serde_json::from_str(&line).unwrap_or_default();
                    let asked = match &request["signed"] {
                        Value::Null => &request,
                        signed => signed,
                    };
                    if asked["method"] == "events.watch" && asked["params"]["client"].is_null() {
                        watching = true;
                    }
                    if watching
                        && asked["method"] == "agent.tree"
                        && !paging.swap(true, Ordering::SeqCst)
                    {
                        if refuse.load(Ordering::SeqCst) {
                            cut(&page);
                            break;
                        }
                        if unanswer.load(Ordering::SeqCst) {
                            page.unanswered.store(true, Ordering::SeqCst);
                        }
                        pages.lock().unwrap().push(page.clone());
                    }
                    if writeln!(to_daemon, "{line}").is_err() {
                        break;
                    }
                }
                cut(&page);
            });
        }
        // The daemon's answers and events.
        let (from_daemon, mut to_window) = (daemon, ours);
        std::thread::spawn(move || {
            for line in BufReader::new(from_daemon).lines() {
                let Ok(line) = line else { break };
                if paging.load(Ordering::SeqCst) {
                    let message: Value = serde_json::from_str(&line).unwrap_or_default();
                    let event = message.get("event").is_some();
                    if (event && page.silent.load(Ordering::SeqCst))
                        || (!event && page.unanswered.load(Ordering::SeqCst))
                    {
                        continue;
                    }
                    if !event && page.slow.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_secs(2));
                    }
                }
                if writeln!(to_window, "{line}").is_err() {
                    break;
                }
            }
            cut(&page);
        });
        Ok(())
    }

    /// The pages' connections open now.
    fn open(&self) -> Vec<Arc<Page>> {
        self.pages.lock().unwrap().clone()
    }

    fn cut_pages(&self) {
        self.open().iter().for_each(|page| cut(page));
    }

    fn silence_pages(&self) {
        for page in self.open() {
            page.silent.store(true, Ordering::SeqCst);
        }
    }

    fn leave_pages_unanswered(&self) {
        for page in self.open() {
            page.unanswered.store(true, Ordering::SeqCst);
        }
    }

    fn slow_pages(&self) {
        for page in self.open() {
            page.slow.store(true, Ordering::SeqCst);
        }
    }
}

fn cut(page: &Page) {
    for end in page.ends.lock().unwrap().iter() {
        let _ = end.shutdown(std::net::Shutdown::Both);
    }
}

fn window<'a>(
    user: &User,
    proxy: &Proxy,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    window_with(user, proxy, ANSWER, None, cx)
}

/// [`window`], an answer not coming after `answer`, opened again on `page` as a window started
/// again by an update is.
fn window_with<'a>(
    user: &User,
    proxy: &Proxy,
    answer: Duration,
    page: Option<String>,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    flottille_window::session_link::page_limits_on_this_thread(STALE, answer);
    cx.update(|cx| {
        flottille_window::init_with(env, cx);
        flottille_window::window_log::set(Log::open(&user.path("logs"), Level::Info), cx);
    });
    let connect = proxy.connect(user);
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let mut shell = Shell::new_polled(connect, window, cx);
        if let Some(page) = &page {
            shell.reopen(page);
            shell.after_update(cx);
        }
        shell
    });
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
    until_within(shell, cx, Duration::from_secs(30), what, check)
}

fn until_within(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    within: Duration,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + within;
    loop {
        step(shell, cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn says(page: &Entity<SessionPage>, cx: &mut VisualTestContext, said: &str) -> bool {
    page.read_with(cx, |page, cx| {
        page.conversation()
            .read(cx)
            .blocks()
            .iter()
            .any(|b| matches!(b, Block::Text { text } if text == said))
    })
}

/// The bot's page, open at start as the default one, its greeting shown, its follow on.
fn bot_page(
    shell: &Entity<Shell>,
    proxy: &Proxy,
    cx: &mut VisualTestContext,
) -> Entity<SessionPage> {
    until(shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    until(shell, cx, "its greeting", |cx| says(&page, cx, HELLO));
    until(shell, cx, "the page's connection", |_| {
        !proxy.open().is_empty()
    });
    page
}

fn log_of(user: &User) -> String {
    std::fs::read_to_string(user.path("logs/window.log")).unwrap_or_default()
}

#[gpui_kit::test]
fn a_page_whose_connection_drops_resumes_from_its_last_event_and_shows_the_bots_answer(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = greeted(&user);
    let proxy = Proxy::default();
    let (shell, cx) = window(&user, &proxy, cx);
    let page = bot_page(&shell, &proxy, cx);

    proxy.cut_pages();
    user.call("bot.send", json!({"bot": id, "message": "again"}))
        .unwrap();
    eventually("its answer", || told(&user, &id) == 2);

    until(&shell, cx, "its answer in the window", |cx| {
        says(&page, cx, AGAIN)
    });
    // The log says the connection lost, and from which event its events resumed.
    let log = log_of(&user);
    let page = format!("page {id}");
    assert!(log.contains(&format!("{page}: follow starting")), "{log}");
    assert!(log.contains(&format!("{page}: connection lost:")), "{log}");
    assert!(
        log.contains(&format!("{page}: events resumed after event ")),
        "{log}"
    );
    assert!(log.contains("link connection 1: made"), "{log}");
}

#[gpui_kit::test]
fn a_page_whose_events_stop_coming_resumes_from_its_last_event_and_shows_the_bots_answer(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = greeted(&user);
    let proxy = Proxy::default();
    let (shell, cx) = window(&user, &proxy, cx);
    let page = bot_page(&shell, &proxy, cx);

    // The page's watch sends nothing more, its connection still answers: the window's own link
    // hears the bot's answer.
    proxy.silence_pages();
    user.call("bot.send", json!({"bot": id, "message": "again"}))
        .unwrap();
    eventually("its answer", || told(&user, &id) == 2);

    until(&shell, cx, "its answer in the window", |cx| {
        says(&page, cx, AGAIN)
    });
    let log = log_of(&user);
    assert!(log.contains("its events stopped coming"), "{log}");
}

#[gpui_kit::test]
fn a_page_whose_answer_never_comes_resumes_from_its_last_event_and_shows_the_bots_answer(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = greeted(&user);
    let proxy = Proxy::default();
    let (shell, cx) = window(&user, &proxy, cx);
    let page = bot_page(&shell, &proxy, cx);

    // A turn moves the tree: the page's link asks for it, and its answer never comes.
    proxy.leave_pages_unanswered();
    user.call("bot.send", json!({"bot": id, "message": "note"}))
        .unwrap();
    eventually("its note", || idle(&user, &id) && told(&user, &id) == 2);
    let waited = Instant::now() + Duration::from_millis(500);
    while Instant::now() < waited {
        step(&shell, cx);
    }
    user.call("bot.send", json!({"bot": id, "message": "again"}))
        .unwrap();
    eventually("its answer", || told(&user, &id) == 3);

    until(&shell, cx, "its answer in the window", |cx| {
        says(&page, cx, AGAIN)
    });
    let log = log_of(&user);
    assert!(log.contains("did not answer"), "{log}");
}

#[gpui_kit::test]
fn a_page_that_cannot_follow_again_says_so_once_then_follows(cx: &mut TestAppContext) {
    let user = user();
    let id = greeted(&user);
    let proxy = Proxy::default();
    let (shell, cx) = window(&user, &proxy, cx);
    let page = bot_page(&shell, &proxy, cx);

    // Flottille answers, the page's follow does not start again.
    proxy.refuse.store(true, Ordering::SeqCst);
    proxy.cut_pages();
    until(&shell, cx, "the page says it may be behind", |cx| {
        present(cx, "session-behind")
    });
    assert!(
        label(cx, "session-behind").is_some_and(|said| said.starts_with(BEHIND)),
        "{:?}",
        label(cx, "session-behind")
    );
    // Said by the page alone: the window is not offline.
    assert!(!present(cx, "offline"));
    user.call("bot.send", json!({"bot": id, "message": "again"}))
        .unwrap();
    eventually("its answer", || told(&user, &id) == 2);

    proxy.refuse.store(false, Ordering::SeqCst);
    until(&shell, cx, "its answer in the window", |cx| {
        says(&page, cx, AGAIN)
    });
    until(&shell, cx, "the line folds away", |cx| {
        !present(cx, "session-behind")
    });
}

/// Sends `text` from the composer of the bot's page.
fn send(shell: &Entity<Shell>, id: &str, text: &str, cx: &mut VisualTestContext) {
    let reply = shell
        .read_with(cx, |shell, _| shell.reply_of(id).cloned())
        .expect("the page's composer");
    let field = reply.read_with(cx, |reply, _| reply.field().clone());
    field.update_in(cx, |field, window, cx| field.set_value(text, window, cx));
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
}

#[gpui_kit::test]
fn a_message_sent_from_a_bot_page_stops_saying_sending_once_taken_and_shows_the_answer(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = greeted(&user);
    let proxy = Proxy::default();
    let (shell, cx) = window(&user, &proxy, cx);
    let page = bot_page(&shell, &proxy, cx);

    send(&shell, &id, "again", cx);
    let reply = shell
        .read_with(cx, |shell, _| shell.reply_of(&id).cloned())
        .unwrap();
    let key = reply.read_with(cx, |reply, _| reply.pending()[0].key);
    until(&shell, cx, "its answer in the window", |cx| {
        says(&page, cx, AGAIN)
    });
    until(&shell, cx, "the message taken", |cx| {
        reply.read_with(cx, |reply, _| reply.pending().is_empty())
    });
    let sending = format!("pending-{key}-sending");
    until(&shell, cx, "no line saying it is being sent", |cx| {
        !present(cx, &sending)
    });
    assert_ne!(label(cx, &sending).as_deref(), Some(SENDING));
}

#[gpui_kit::test]
fn a_page_whose_answers_never_come_on_any_connection_says_it_may_be_behind(
    cx: &mut TestAppContext,
) {
    let user = user();
    greeted(&user);
    let proxy = Proxy::default();
    // An answer waited for longer than a connection that held lasts: each try fails slowly.
    let (shell, cx) = window_with(&user, &proxy, Duration::from_secs(11), None, cx);
    let page = bot_page(&shell, &proxy, cx);

    proxy.unanswer_new.store(true, Ordering::SeqCst);
    proxy.cut_pages();
    until_within(
        &shell,
        cx,
        Duration::from_secs(60),
        "the page says it may be behind",
        |cx| page.read_with(cx, |page, _| page.behind().is_some()),
    );
}

#[gpui_kit::test]
fn the_line_that_says_a_page_may_be_behind_goes_with_its_link(cx: &mut TestAppContext) {
    let user = user();
    greeted(&user);
    let proxy = Proxy::default();
    let (shell, cx) = window(&user, &proxy, cx);
    let page = bot_page(&shell, &proxy, cx);
    proxy.refuse.store(true, Ordering::SeqCst);
    proxy.cut_pages();
    until(&shell, cx, "the page says it may be behind", |cx| {
        page.read_with(cx, |page, _| page.behind().is_some())
    });

    // Read again: the link it spoke of is gone, and so is what it said.
    page.update(cx, |page, cx| page.read_again(cx));
    assert_eq!(
        page.read_with(cx, |page, _| page.behind().map(str::to_owned)),
        None
    );
}

#[gpui_kit::test]
fn a_page_that_waits_on_a_slow_answer_while_events_come_does_not_take_them_as_stopped(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = greeted(&user);
    let proxy = Proxy::default();
    let (shell, cx) = window(&user, &proxy, cx);
    let page = bot_page(&shell, &proxy, cx);

    proxy.slow_pages();
    user.call("bot.send", json!({"bot": id, "message": "again"}))
        .unwrap();
    eventually("its answer", || told(&user, &id) == 2);
    until(&shell, cx, "its answer in the window", |cx| {
        says(&page, cx, AGAIN)
    });
    let waited = Instant::now() + Duration::from_secs(4);
    while Instant::now() < waited {
        step(&shell, cx);
    }
    let log = log_of(&user);
    assert!(!log.contains("its events stopped coming"), "{log}");
}

#[gpui_kit::test]
fn a_page_whose_follow_panics_starts_it_again_and_shows_the_conversation(cx: &mut TestAppContext) {
    let user = user();
    greeted(&user);
    let proxy = Proxy::default();
    flottille_window::session_link::panic_next_follow_on_this_thread();
    let (shell, cx) = window(&user, &proxy, cx);

    bot_page(&shell, &proxy, cx);
    let log = log_of(&user);
    assert!(
        log.contains("its follow failed: a scenario panics; it is inside…;"),
        "{log}"
    );
    // A panic may quote what it worked on: a piece of the conversation.
    assert!(!log.contains("Café"), "{log}");
}

#[gpui_kit::test]
fn a_window_started_again_by_an_update_on_a_bot_s_page_follows_that_bot(cx: &mut TestAppContext) {
    let user = user();
    greeted(&user);
    let made = user
        .call(
            "bot.create",
            json!({"name": "Bea", "look": {"colour": "#2a9d8f"}, "mode": "full"}),
        )
        .unwrap();
    let bea = made["bot"]["id"].as_str().unwrap().to_owned();
    let proxy = Proxy::default();
    let (shell, cx) = window_with(&user, &proxy, ANSWER, Some(format!("bot:{bea}")), cx);

    until(&shell, cx, "Bea's page", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .session_page()
                .is_some_and(|page| page.read(cx).id() == bea)
        })
    });
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    user.call("bot.send", json!({"bot": bea, "message": "again"}))
        .unwrap();
    until(&shell, cx, "Bea's answer in the window", |cx| {
        says(&page, cx, AGAIN)
    });
}

#[gpui_kit::test]
fn an_update_no_page_takes_is_a_line_of_the_log(cx: &mut TestAppContext) {
    let user = user();
    let id = greeted(&user);
    let proxy = Proxy::default();
    let (shell, cx) = window(&user, &proxy, cx);
    bot_page(&shell, &proxy, cx);

    // A link whose page is gone, its words late.
    let token = flottille_window::session_link::new_token();
    shell.read_with(cx, |s, _| {
        s.send_update(flottille_window::link::Update::Session {
            token,
            update: flottille_window::session_link::SessionUpdate::Behind(None),
        })
    });
    for _ in 0..5 {
        step(&shell, cx);
    }
    let log = log_of(&user);
    assert!(
        log.contains(&format!(
            "an update no page takes was dropped: behind (link {token})"
        )),
        "{log} {id}"
    );
}

/// `user`, with the project `app`: its settings are a modal too.
fn user_with_project() -> User {
    let user = user();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

/// How a modal is closed.
#[derive(Clone, Copy)]
enum Close {
    Escape,
    Button,
}

/// Opens `modal` over the page shown, then closes it `how`, as the user does.
fn open_and_close(shell: &Entity<Shell>, modal: Selection, how: Close, cx: &mut VisualTestContext) {
    let dialog = match &modal {
        Selection::Settings => "settings-dialog",
        _ => "project-settings-dialog",
    };
    shell.update_in(cx, |s, window, cx| s.open(modal, window, cx));
    until(shell, cx, "the modal open", |cx| present(cx, dialog));
    for _ in 0..20 {
        step(shell, cx);
    }
    match how {
        Close::Escape => cx.update(|window, cx| window.press("escape", cx)),
        Close::Button => cx.update(|window, cx| window.click(format!("{dialog}-close"), cx)),
    }
    until(shell, cx, "the modal closed", |cx| !present(cx, dialog));
}

/// A bot's page under `modal`, opened then closed `how`: a message the user sends there gets
/// its answer, its "Sending…" goes, and the header follows the bot (#2143).
fn a_bot_page_follows_after(modal: Selection, how: Close, cx: &mut TestAppContext) {
    let user = user_with_project();
    let id = greeted(&user);
    let proxy = Proxy::default();
    let (shell, cx) = window(&user, &proxy, cx);
    let page = bot_page(&shell, &proxy, cx);

    open_and_close(&shell, modal, how, cx);
    let shown = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    assert_eq!(shown, page, "the same page, drawn again");

    send(&shell, &id, "again", cx);
    let reply = shell
        .read_with(cx, |shell, _| shell.reply_of(&id).cloned())
        .unwrap();
    let key = reply.read_with(cx, |reply, _| reply.pending()[0].key);
    until(&shell, cx, "its answer in the window", |cx| {
        says(&page, cx, AGAIN)
    });
    let sending = format!("pending-{key}-sending");
    until(&shell, cx, "no line saying it is being sent", |cx| {
        !present(cx, &sending)
    });
    until(&shell, cx, "the header says the bot is idle", |cx| {
        page.read_with(cx, |page, _| page.bot_status() == Some(&BotStatus::Idle))
    });
    let log = log_of(&user);
    assert!(
        !log.contains("an update no page takes was dropped"),
        "{log}"
    );
}

#[gpui_kit::test]
fn a_bot_page_under_settings_closed_by_escape_follows_its_bot(cx: &mut TestAppContext) {
    a_bot_page_follows_after(Selection::Settings, Close::Escape, cx);
}

#[gpui_kit::test]
fn a_bot_page_under_settings_closed_by_its_button_follows_its_bot(cx: &mut TestAppContext) {
    a_bot_page_follows_after(Selection::Settings, Close::Button, cx);
}

#[gpui_kit::test]
fn a_bot_page_under_a_project_s_settings_closed_by_escape_follows_its_bot(cx: &mut TestAppContext) {
    a_bot_page_follows_after(Selection::ProjectSettings("app".into()), Close::Escape, cx);
}

#[gpui_kit::test]
fn a_bot_page_under_a_project_s_settings_closed_by_its_button_follows_its_bot(
    cx: &mut TestAppContext,
) {
    a_bot_page_follows_after(Selection::ProjectSettings("app".into()), Close::Button, cx);
}

#[gpui_kit::test]
fn a_session_page_under_settings_says_a_refused_answer(cx: &mut TestAppContext) {
    let user = user_with_project();
    let started = user
        .call("agent.run", json!({"project": "app", "message": "note"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its first turn", || idle(&user, &id));
    let proxy = Proxy::default();
    let (shell, cx) = window(&user, &proxy, cx);
    until(&shell, cx, "the session is known", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().session(&id).is_some())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Session(id.clone()), window, cx)
    });
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    until(&shell, cx, "its conversation", |cx| {
        page.read_with(cx, |page, cx| {
            !page.conversation().read(cx).rows().is_empty()
        })
    });

    open_and_close(&shell, Selection::Settings, Close::Escape, cx);
    // What the daemon answers to something asked of the session reaches its page.
    shell.read_with(cx, |s, _| {
        s.send_update(flottille_window::link::Update::Done(
            flottille_window::actions::Outcome::Resumed {
                session: id.clone(),
                refused: Some("the session cannot start again now".into()),
            },
        ))
    });
    until(&shell, cx, "the refusal said on the page", |cx| {
        page.read_with(cx, |page, _| page.resume_error().is_some())
    });
}

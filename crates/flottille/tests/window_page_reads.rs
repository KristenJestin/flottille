//! What the window asks while a page is shown (#2508): a page asks nothing it is refused each time,
//! a bot's page, which has no project, asks for none, and the first refusal of each kind is a line
//! of the window's log. On GPUI's test platform in front of a real daemon with its own temporary
//! HOME and XDG folders, the fake agent and a throwaway repository, through connections that note
//! each request and its answer. No window opens on a screen.

use crate::common;

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use flottille_window::session_link::RepositoryFacts;
use flottille_window::shell::Selection;
use flottille_window::tree::session_id;
use flottille_window::window_log::{Level, Log};
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(60);
/// Without a request for this long, what a page reads is read.
const QUIET: Duration = Duration::from_millis(1500);

/// A request the window made, and what it was answered.
struct Asked {
    method: String,
    params: Value,
    /// The code and the sentence of a refusal.
    refused: Option<(String, String)>,
    /// What the answer held, to tell the same one given again.
    held: u64,
    bytes: usize,
    took: Duration,
}

/// The requests of a window, in the order of their answers.
#[derive(Clone, Default)]
struct Requests {
    answered: Arc<Mutex<Vec<Asked>>>,
    /// The method the test refuses in the daemon's place, with this sentence.
    refusing: Option<(&'static str, &'static str)>,
}

impl Requests {
    fn connect(&self, user: &User) -> Connect {
        let (daemon, requests) = (user.connector(), self.clone());
        Arc::new(move || {
            let daemon = daemon()?;
            let (window, ours) = UnixStream::pair()?;
            let requests = requests.clone();
            std::thread::spawn(move || requests.carry(ours, daemon));
            Ok(window)
        })
    }

    fn carry(&self, ours: UnixStream, daemon: UnixStream) {
        type Waiting = HashMap<String, (String, Value, Instant)>;
        let waiting: Arc<Mutex<Waiting>> = Arc::default();
        let back = (
            daemon.try_clone().unwrap(),
            ours.try_clone().unwrap(),
            waiting.clone(),
            self.clone(),
        );
        std::thread::spawn(move || {
            let (daemon, mut ours, waiting, requests) = back;
            for line in BufReader::new(daemon).lines() {
                let Ok(mut line) = line else { break };
                let mut given: Value = serde_json::from_str(&line).unwrap();
                let asked = given["id"]
                    .as_str()
                    .and_then(|id| waiting.lock().unwrap().remove(id));
                if let Some((method, params, at)) = asked {
                    if let Some((refusing, why)) = requests.refusing
                        && refusing == method
                    {
                        given = json!({"id": given["id"],
                            "error": {"code": "not-found", "message": why}});
                        line = given.to_string();
                    }
                    let text = |key: &str| given["error"][key].as_str().unwrap_or("").to_owned();
                    let mut held = DefaultHasher::new();
                    given["result"].to_string().hash(&mut held);
                    requests.answered.lock().unwrap().push(Asked {
                        method,
                        params,
                        refused: given["error"]
                            .is_object()
                            .then(|| (text("code"), text("message"))),
                        held: held.finish(),
                        bytes: line.len() + 1,
                        took: at.elapsed(),
                    });
                }
                if writeln!(ours, "{line}").is_err() {
                    break;
                }
            }
            let _ = ours.shutdown(std::net::Shutdown::Both);
        });
        for line in BufReader::new(ours).lines() {
            let Ok(line) = line else { break };
            let request: Value = serde_json::from_str(&line).unwrap();
            waiting.lock().unwrap().insert(
                request["id"].as_str().unwrap().to_owned(),
                (
                    request["method"].as_str().unwrap().to_owned(),
                    request["params"].clone(),
                    Instant::now(),
                ),
            );
            if writeln!(&daemon, "{line}").is_err() {
                break;
            }
        }
        let _ = daemon.shutdown(std::net::Shutdown::Both);
    }

    fn count(&self) -> usize {
        self.answered.lock().unwrap().len()
    }

    /// The requests of `method` answered so far.
    fn of(&self, method: &str) -> usize {
        let answered = self.answered.lock().unwrap();
        answered.iter().filter(|one| one.method == method).count()
    }

    /// Those that were refused, each as a failure says it, but the one that tells the window that
    /// this machine's link to the others is off, once as it opens.
    fn refused(&self) -> Vec<String> {
        let answered = self.answered.lock().unwrap();
        answered
            .iter()
            .filter(|one| one.method != "remote.machines")
            .filter_map(|one| {
                let (code, why) = one.refused.as_ref()?;
                Some(format!("{} {}: {code}: {why}", one.method, one.params))
            })
            .collect()
    }

    /// Those that name a project that has no name.
    fn of_no_project(&self) -> Vec<String> {
        let answered = self.answered.lock().unwrap();
        answered
            .iter()
            .filter(|one| one.params["project"] == "" || one.params["name"] == "")
            .map(|one| format!("{} {}", one.method, one.params))
            .collect()
    }

    /// Prints what was asked since the request `from` (`--nocapture`): of each method, how many
    /// times, how many were refused, how many were answered as the same request was before, their
    /// bytes and their time.
    fn print(&self, what: &str, from: usize) {
        let answered = self.answered.lock().unwrap();
        let mut last: HashMap<(String, String), u64> = HashMap::new();
        let mut of: BTreeMap<&str, (usize, usize, usize, usize, Duration)> = BTreeMap::new();
        for (at, one) in answered.iter().enumerate() {
            let key = (one.method.clone(), one.params.to_string());
            let same = last.insert(key, one.held) == Some(one.held);
            if at < from {
                continue;
            }
            let of = of.entry(&one.method).or_default();
            of.0 += 1;
            of.1 += usize::from(one.refused.is_some());
            of.2 += usize::from(same && one.refused.is_none());
            of.3 += one.bytes;
            of.4 += one.took;
        }
        for (method, (count, refused, same, bytes, took)) in of {
            println!(
                "{what}: {method}: {count} asked, {refused} refused, {same} as before, \
                 {bytes} bytes, {:.1} ms",
                took.as_secs_f64() * 1000.
            );
        }
    }
}

/// A user whose fake agent answers in a word, with the project `atlas`.
fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "first", "do": [{"say": "Read."}]},
        {"when": "second", "do": [{"say": "Read too."}]},
        {"when": "third", "do": [{"say": "Read as well."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/atlas");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "atlas\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "atlas"}))
        .unwrap();
    user
}

fn idle(user: &User, id: &str) -> bool {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
}

fn at_rest(user: &User, id: &str) {
    let deadline = Instant::now() + WAIT;
    while !idle(user, id) {
        assert!(Instant::now() < deadline, "its turn never ended");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// A session of `atlas` in the project folder, whose first turn ended: its id.
fn session(user: &User) -> String {
    let started = user
        .call(
            "agent.start",
            json!({"project": "atlas", "message": "first"}),
        )
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    at_rest(user, &id);
    id
}

/// The bot Ada, the default one: its page opens with the window.
fn bot(user: &User) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full",
                "default": true}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

fn window<'a>(
    user: &User,
    requests: &Requests,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| {
        flottille_window::init_with(env, cx);
        flottille_window::window_log::set(Log::open(&user.path("logs"), Level::Info), cx);
    });
    let connect = requests.connect(user);
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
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
    let deadline = Instant::now() + WAIT;
    loop {
        step(shell, cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Everything the page shown reads is read: the window asked nothing for [`QUIET`].
fn quiet(shell: &Entity<Shell>, requests: &Requests, cx: &mut VisualTestContext) {
    let deadline = Instant::now() + WAIT;
    let (mut count, mut since) = (requests.count(), Instant::now());
    while since.elapsed() < QUIET {
        assert!(Instant::now() < deadline, "the window never stopped asking");
        step(shell, cx);
        let now = requests.count();
        if now != count {
            (count, since) = (now, Instant::now());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

/// Two turns of the agent `id`, written to by `method`, the page read again after each: what the
/// opening of the page asked and what the two refreshes asked are printed.
fn two_refreshes(
    user: &User,
    shell: &Entity<Shell>,
    requests: &Requests,
    (page, method, key, id): (&str, &str, &str, &str),
    cx: &mut VisualTestContext,
) {
    quiet(shell, requests, cx);
    requests.print(&format!("{page}, opened"), 0);
    let from = requests.count();
    for message in ["second", "third"] {
        user.call(method, json!({key: id, "message": message}))
            .unwrap();
        at_rest(user, id);
        quiet(shell, requests, cx);
    }
    requests.print(&format!("{page}, two turns"), from);
}

/// The window on the session `id`, its page open.
fn on_the_session<'a>(
    user: &User,
    id: &str,
    requests: &Requests,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, requests, cx);
    until(&shell, cx, "its row", |cx| present(cx, session_id(id)));
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Session(id.to_owned()), window, cx)
    });
    until(&shell, cx, "its page", |cx| {
        present(cx, "rail-workspace-read")
    });
    (shell, cx)
}

#[gpui_kit::test]
fn a_bot_s_page_asks_for_no_project(cx: &mut TestAppContext) {
    let user = user();
    let id = bot(&user);
    let requests = Requests::default();
    let (shell, cx) = window(&user, &requests, cx);
    until(&shell, cx, "its page", |cx| present(cx, "bot-header"));
    until(&shell, cx, "its tasks", |_| requests.of("bot.tasks") > 0);

    two_refreshes(
        &user,
        &shell,
        &requests,
        ("a bot's page", "bot.send", "bot", &id),
        cx,
    );

    assert_eq!(requests.of_no_project(), Vec::<String>::new());
    assert_eq!(requests.refused(), Vec::<String>::new());
}

#[gpui_kit::test]
fn a_session_s_place_is_still_read_when_its_project_answers(cx: &mut TestAppContext) {
    let user = user();
    let id = session(&user);
    let requests = Requests::default();
    let (shell, cx) = on_the_session(&user, &id, &requests, cx);

    two_refreshes(
        &user,
        &shell,
        &requests,
        ("a session's page", "agent.send", "agent", &id),
        cx,
    );

    // Read as the page opens, and again after each turn.
    assert!(requests.of("project.show") >= 3);
    let page = shell
        .read_with(cx, |shell, cx| {
            shell.main().read(cx).session_page().cloned()
        })
        .unwrap();
    let repositories = page.read_with(cx, |page, cx| {
        let rail = page.rail().read(cx);
        rail.place().map(|place| place.repositories.clone())
    });
    assert_eq!(
        repositories,
        Some(vec![(
            ".".to_owned(),
            RepositoryFacts::Branch(Some("main".to_owned()))
        )])
    );
    assert_eq!(requests.refused(), Vec::<String>::new());
}

#[gpui_kit::test]
fn a_project_s_page_is_refused_nothing(cx: &mut TestAppContext) {
    let user = user();
    let id = session(&user);
    let requests = Requests::default();
    let (shell, cx) = window(&user, &requests, cx);
    until(&shell, cx, "the project", |cx| present(cx, session_id(&id)));
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Project("atlas".to_owned()), window, cx)
    });
    until(&shell, cx, "its page", |cx| {
        shell.read_with(cx, |shell, cx| {
            shell.main().read(cx).project_page().is_some()
        })
    });

    two_refreshes(
        &user,
        &shell,
        &requests,
        ("a project's page", "agent.send", "agent", &id),
        cx,
    );

    assert_eq!(requests.refused(), Vec::<String>::new());
}

#[gpui_kit::test]
fn the_first_refusal_of_each_kind_is_a_line_of_the_log_without_its_arguments(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = session(&user);
    let requests = Requests {
        refusing: Some(("project.show", "there is no project atlas")),
        ..Requests::default()
    };
    let (shell, cx) = on_the_session(&user, &id, &requests, cx);
    quiet(&shell, &requests, cx);
    user.call("agent.send", json!({"agent": id, "message": "second"}))
        .unwrap();
    at_rest(&user, &id);
    quiet(&shell, &requests, cx);

    assert!(requests.of("project.show") > 1, "it is refused each time");
    let log = std::fs::read_to_string(user.path("logs/window.log")).unwrap();
    let said: Vec<&str> = log
        .lines()
        .filter(|line| line.contains("project.show"))
        .collect();
    assert_eq!(said.len(), 1, "{log}");
    assert!(
        said[0].ends_with("project.show was refused: not found (said the first time only)"),
        "{log}"
    );
    assert!(!log.contains("atlas"), "{log}");
}

/// A bot's page reads its composer's draft as a session's does: refused as of a project that is
/// gone, what the user typed to a bot was lost with the window.
#[test]
fn a_bot_s_draft_is_kept_until_the_bot_is_removed() {
    let user = user();
    let id = bot(&user);
    let draft = json!({"kind": "session", "target": id});
    let read = || user.call("draft.get", draft.clone());
    assert_eq!(read().unwrap()["draft"], Value::Null);

    user.call(
        "draft.set",
        json!({"kind": "session", "target": id, "text": "Look at the export"}),
    )
    .unwrap();
    // A daemon that starts forgets the drafts of what is gone, never a bot's.
    assert!(user.run(&["daemon", "stop"]).status.success());
    assert_eq!(read().unwrap()["draft"]["text"], "Look at the export");

    user.call("bot.remove", json!({"bot": id})).unwrap();
    assert_eq!(read().unwrap_err().0, "not-found");
    assert_eq!(
        user.call("draft.list", json!({})).unwrap()["drafts"],
        json!([])
    );
}

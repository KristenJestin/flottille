//! The scenarios of #2512: an open window reads again only what an event says changed. The
//! window's links in front of a real daemon, through a tap that notes each request they make and
//! gives them events of the test's own; the fake agent, a temporary HOME and XDG folders, invented
//! data. No window opens on a screen.

use crate::common;
use crate::window_whole_list::{add, as_they_come, now, spent_by_method, store, with_a_session};

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::User;
use flottille_window::link::{self, Connect, Seen, Update};
use flottille_window::model::Snapshot;
use flottille_window::session_link::{self, SessionUpdate, TreeAgent, Where};
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(60);

/// What stands between the window and its daemon.
#[derive(Default)]
struct Tap {
    /// The methods asked, in order.
    asked: Mutex<Vec<String>>,
    /// The bytes the daemon sent.
    bytes: AtomicU64,
    /// The connections that follow the events, to say some to.
    following: Mutex<Vec<Arc<Mutex<UnixStream>>>>,
    /// The method whose requests wait here, and the one they refuse.
    held: Mutex<Option<&'static str>>,
    refused: Mutex<Option<&'static str>>,
}

impl Tap {
    /// Connections to `user`'s daemon through a tap.
    fn on(user: &User) -> (Connect, Arc<Tap>) {
        let (daemon, tap) = (user.connector(), Arc::new(Tap::default()));
        let shared = tap.clone();
        let connect: Connect = Arc::new(move || {
            let daemon = daemon()?;
            let (window, ours) = UnixStream::pair()?;
            let to = Arc::new(Mutex::new(ours.try_clone()?));
            let (back, from, tap) = (to.clone(), daemon.try_clone()?, shared.clone());
            std::thread::spawn(move || {
                for line in BufReader::new(from).lines().map_while(Result::ok) {
                    tap.bytes
                        .fetch_add(line.len() as u64 + 1, Ordering::Relaxed);
                    if writeln!(back.lock().unwrap(), "{line}").is_err() {
                        break;
                    }
                }
                let _ = back.lock().unwrap().shutdown(Shutdown::Both);
            });
            let tap = shared.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(ours).lines().map_while(Result::ok) {
                    let asked: Value = serde_json::from_str(&line).unwrap();
                    let method = asked["method"].as_str().unwrap().to_owned();
                    if method == "events.watch" {
                        tap.following.lock().unwrap().push(to.clone());
                    }
                    let is = |of: &Mutex<Option<&'static str>>| {
                        *of.lock().unwrap() == Some(method.as_str())
                    };
                    let refuse = is(&tap.refused);
                    // A link that hears nothing asks whether the daemon is there: no read.
                    if method != "daemon.status" {
                        tap.asked.lock().unwrap().push(method.clone());
                    }
                    while is(&tap.held) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    if refuse {
                        let why = json!({"code": "unavailable", "message": "the store is busy"});
                        let refusal = json!({"id": asked["id"], "error": why});
                        let _ = writeln!(to.lock().unwrap(), "{refusal}");
                        continue;
                    }
                    if writeln!(&daemon, "{line}").is_err() {
                        break;
                    }
                }
                let _ = daemon.shutdown(Shutdown::Both);
            });
            Ok(window)
        });
        (connect, tap)
    }

    /// Waits until nothing was asked for a while: what was since the last time.
    fn quiet(&self) -> Vec<String> {
        let deadline = Instant::now() + WAIT;
        let mut last = (usize::MAX, Instant::now());
        loop {
            let count = self.asked.lock().unwrap().len();
            if count != last.0 {
                last = (count, Instant::now());
            } else if last.1.elapsed() > Duration::from_millis(800) {
                return std::mem::take(&mut *self.asked.lock().unwrap());
            }
            assert!(Instant::now() < deadline, "the window never stops asking");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits until `method` is asked.
    fn until_asked(&self, method: &str) {
        let deadline = Instant::now() + WAIT;
        while !self.asked.lock().unwrap().iter().any(|a| a == method) {
            assert!(Instant::now() < deadline, "{method} is never asked");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Cuts the connections that follow the events.
    fn cut(&self) {
        for window in self.following.lock().unwrap().drain(..) {
            let _ = window.lock().unwrap().shutdown(Shutdown::Both);
        }
    }

    /// Says `events` at once to every connection that follows them.
    fn say(&self, events: &[Value]) {
        let lines: String = events
            .iter()
            .map(|event| format!("{}\n", json!({"event": event})))
            .collect();
        for window in self.following.lock().unwrap().iter() {
            let _ = window.lock().unwrap().write_all(lines.as_bytes());
        }
    }
}

/// The window's link, which read everything, and what it asked for it.
struct Followed {
    updates: UnboundedReceiver<Update>,
    seen: Arc<Seen>,
    tap: Arc<Tap>,
    first: BTreeSet<String>,
    /// The last snapshot sent, with the faces said since.
    last: Option<Snapshot>,
}

impl Followed {
    fn of(user: &User) -> Followed {
        let (connect, tap) = Tap::on(user);
        let (updates, seen) = link::spawn(connect);
        let deadline = Instant::now() + WAIT;
        while seen.snapshots.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < deadline, "the first read never ended");
            std::thread::sleep(Duration::from_millis(20));
        }
        let first = tap.quiet().into_iter().collect();
        Followed {
            updates,
            seen,
            tap,
            first,
            last: None,
        }
    }

    /// The events `names`, numbered `after` events past the last one seen.
    fn events(&self, names: &[&str], after: u64) -> Vec<Value> {
        let last = self.seen.last_seq.load(Ordering::SeqCst);
        (names.iter().zip(last + after..))
            .map(|(name, seq)| json!({"seq": seq, "at": now(), "name": name, "data": {}}))
            .collect()
    }

    /// The methods the window asks once these events came one after the other, at once.
    fn asks_after(&self, names: &[&str]) -> Vec<String> {
        self.tap.say(&self.events(names, 1));
        self.tap.quiet()
    }

    /// What the window shows: the last snapshot sent, with the faces said since.
    fn shown(&mut self) -> &Snapshot {
        while let Ok(update) = self.updates.try_recv() {
            match (update, &mut self.last) {
                (Update::Snapshot(snapshot, _), last) => *last = Some(snapshot),
                (Update::BotFace(face), Some(last)) => {
                    for bot in last.bots.iter_mut().filter(|bot| bot.id == face.bot) {
                        bot.expression = Some(face.expression.clone());
                        bot.unread_since = face.unread_since;
                    }
                }
                _ => {}
            }
        }
        self.last.as_ref().expect("a read of the shell")
    }

    /// Waits until the window shows what a whole read of the daemon gives, after `what` was done:
    /// what it asked for that.
    fn shows_the_whole(&mut self, user: &User, what: &str) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut asked = Vec::new();
        loop {
            asked.extend(self.tap.quiet());
            let whole = link::read_once(user.connector()().unwrap()).unwrap();
            let differ = differences(self.shown(), &whole);
            if differ.is_empty() {
                return asked;
            }
            assert!(Instant::now() < deadline, "after {what}: {differ:#?}");
        }
    }
}

/// The fields in which `shown` is not `whole`, each with the two. A field added to a snapshot is
/// added here, or it does not compile.
fn differences(shown: &Snapshot, whole: &Snapshot) -> Vec<String> {
    macro_rules! compare {
        ([$($field:ident),*], [$($besides:ident),*]) => {{
            let Snapshot { $($field,)* $($besides: _,)* } = shown;
            let mut differ = Vec::new();
            $(if *$field != whole.$field {
                differ.push(format!("{}: {:#?}\nnot {:#?}", stringify!($field), $field, whole.$field));
            })*
            differ
        }};
    }
    compare!(
        [
            projects,
            unconfigured,
            sessions,
            elsewhere,
            workspaces,
            bell,
            unread,
            desktop_why,
            not_read,
            roots,
            homes,
            this_machine,
            bots,
            routines,
            limits,
            documents
        ],
        // How many events the link saw, which a read alone sees none of, and when it read.
        [project_changes, bots_read_at]
    )
}

/// The lists of the shell, each by its method.
const LISTS: [&str; 13] = [
    "project.list",
    "workspace.list",
    "agent.list",
    "agent.trees",
    "approval.list",
    "vault.asks",
    "run.list",
    "subscription.list",
    "notifications.list",
    "notifications.status",
    "bot.list",
    "routine.list",
    "document.list",
];

fn every_list() -> Vec<&'static str> {
    let mut lists = LISTS.to_vec();
    lists.sort_unstable();
    lists
}

fn sorted(mut asked: Vec<String>) -> Vec<String> {
    asked.sort();
    asked
}

#[test]
fn an_event_reads_again_only_what_it_touches() {
    let user = User::with_fake_agent();
    let id = with_a_session(&user);
    let mut window = Followed::of(&user);
    for list in LISTS {
        assert!(window.first.contains(list), "{list}: {:?}", window.first);
    }

    // What the daemon itself says, its numbers following one another: a title.
    user.call("agent.rename", json!({"agent": id, "title": "The notes"}))
        .unwrap();
    assert_eq!(sorted(window.tap.quiet()), ["agent.list", "agent.trees"]);
    let shown = window.shown();
    assert_eq!(shown.session(&id).unwrap().title, "The notes");
    assert_eq!(shown.projects.len(), 1, "the project read before");
    assert_eq!(window.seen.gaps.load(Ordering::SeqCst), 0);

    let every = every_list();
    let cases: [(&str, &[&str]); 13] = [
        ("run.started", &["run.list"]),
        ("run.ended", &["run.list"]),
        ("document.changed", &["document.list"]),
        ("agent.turn_ended", &["agent.list", "agent.trees"]),
        (
            "notifications.changed",
            &["notifications.list", "notifications.status"],
        ),
        ("workspace.step_done", &["workspace.list"]),
        (
            "subscription.opened",
            &["agent.list", "agent.trees", "subscription.list"],
        ),
        // Many, while an agent works: they change none of them.
        ("agent.message", &[]),
        ("agent.tool_call", &[]),
        ("agent.usage", &[]),
        // In several lists, and one of a daemon to come, which this window does not know.
        ("project.changed", &every),
        ("agent.created", &every),
        ("weather.changed", &every),
    ];
    for (event, lists) in cases {
        assert_eq!(sorted(window.asks_after(&[event])), lists, "{event}");
    }
}

#[test]
fn many_events_in_a_moment_make_one_refresh() {
    let user = User::with_fake_agent();
    with_a_session(&user);
    let window = Followed::of(&user);
    let before = window.seen.snapshots.load(Ordering::SeqCst);

    // A command that ends, what its agent says of it, and the turn.
    let mut names = ["run.started", "agent.updated", "run.ended"].repeat(20);
    names.push("agent.turn_ended");
    let asked = window.asks_after(&names);

    assert_eq!(sorted(asked), ["agent.list", "agent.trees", "run.list"]);
    assert_eq!(window.seen.snapshots.load(Ordering::SeqCst), before + 1);
}

#[test]
fn a_gap_in_the_events_has_the_whole_list_read_again() {
    let user = User::with_fake_agent();
    with_a_session(&user);
    let window = Followed::of(&user);

    window.tap.say(&window.events(&["run.started"], 1));
    assert_eq!(window.tap.quiet(), ["run.list"]);
    // Two events did not come: what they said is not known.
    window.tap.say(&window.events(&["run.ended"], 3));
    assert_eq!(sorted(window.tap.quiet()), every_list());
    assert_eq!(window.seen.gaps.load(Ordering::SeqCst), 1);
}

#[test]
fn an_event_that_comes_during_a_read_has_its_lists_read_after_it() {
    let user = User::with_fake_agent();
    with_a_session(&user);
    let window = Followed::of(&user);

    *window.tap.held.lock().unwrap() = Some("run.list");
    window.tap.say(&window.events(&["run.started"], 1));
    window.tap.until_asked("run.list");
    window.tap.say(&window.events(&["agent.updated"], 1));
    std::thread::sleep(Duration::from_millis(500));
    *window.tap.held.lock().unwrap() = None;

    assert_eq!(
        window.tap.quiet(),
        ["run.list", "agent.list", "agent.trees"]
    );
}

#[test]
fn a_list_that_was_refused_is_read_again_at_each_refresh_until_it_is_given() {
    let user = User::with_fake_agent();
    with_a_session(&user);
    let mut window = Followed::of(&user);
    let updated = ["agent.list", "agent.trees"];
    let with_runs = ["agent.list", "agent.trees", "run.list"];

    *window.tap.refused.lock().unwrap() = Some("run.list");
    assert_eq!(window.asks_after(&["run.started"]), ["run.list"]);
    assert_eq!(window.shown().not_read.len(), 1);
    assert_eq!(sorted(window.asks_after(&["agent.updated"])), with_runs);
    assert_eq!(window.shown().not_read.len(), 1, "still said");
    *window.tap.refused.lock().unwrap() = None;
    assert_eq!(sorted(window.asks_after(&["agent.updated"])), with_runs);
    assert!(window.shown().not_read.is_empty());
    assert_eq!(sorted(window.asks_after(&["agent.updated"])), updated);
}

/// #2517: a choice of the user is held until the bots were read after it. Those shown again with
/// another list are as old as when they were read.
#[test]
fn the_bots_shown_again_say_when_they_were_read() {
    let user = User::with_fake_agent();
    with_a_session(&user);
    let mut window = Followed::of(&user);
    let read = window.shown().bots_read_at.expect("they were read");

    assert_eq!(window.asks_after(&["run.started"]), ["run.list"]);
    assert_eq!(window.shown().bots_read_at, Some(read));
    window.asks_after(&["bot.updated"]);
    let again = window.shown().bots_read_at.expect("read again");
    assert!(again > read);

    *window.tap.refused.lock().unwrap() = Some("bot.list");
    window.asks_after(&["bot.updated"]);
    assert_eq!(window.shown().bots_read_at, None, "not what they are now");
    *window.tap.refused.lock().unwrap() = None;
    window.asks_after(&["run.started"]);
    assert!(window.shown().bots_read_at > Some(again));
}

#[test]
fn a_connection_made_again_has_every_list_read_again() {
    let user = User::with_fake_agent();
    with_a_session(&user);
    let window = Followed::of(&user);

    window.tap.cut();
    window.tap.until_asked("events.watch");
    let asked = window.tap.quiet();
    for list in every_list() {
        assert!(asked.iter().any(|a| a == list), "{list}: {asked:?}");
    }
}

/// What no event says shows after a while, once: a window at rest then asks for nothing, and a
/// hidden one waits until it is shown.
#[test]
fn a_part_read_alone_has_all_read_once_a_minute_later() {
    let every = Duration::from_secs(5);
    link::whole_every_on_this_thread(every);
    let user = User::with_fake_agent();
    with_a_session(&user);
    let window = Followed::of(&user);
    let after_a_while = || {
        std::thread::sleep(every + Duration::from_secs(1));
        sorted(window.tap.quiet())
    };
    assert_eq!(after_a_while(), [""; 0], "no part was read alone");

    // Everything was read long ago: an event reads it all, and what follows a part alone.
    assert_eq!(sorted(window.asks_after(&["run.started"])), every_list());
    assert_eq!(window.asks_after(&["run.ended"]), ["run.list"]);
    assert_eq!(after_a_while(), every_list(), "with no event");
    assert_eq!(after_a_while(), [""; 0], "once");

    assert_eq!(sorted(window.asks_after(&["run.started"])), every_list());
    window.seen.set_hidden(true);
    assert_eq!(window.asks_after(&["run.ended"]), ["run.list"]);
    assert_eq!(after_a_while(), [""; 0], "hidden");
    window.seen.set_hidden(false);
    assert_eq!(sorted(window.tap.quiet()), every_list(), "shown again");
    assert_eq!(after_a_while(), [""; 0]);
}

/// What the user wrote, taken by an agent that works (a note on a tool's result), is the
/// session's last exchange: its row moves up before the turn ends.
#[test]
fn a_message_taken_by_an_agent_that_works_moves_its_session() {
    let user = User::with_fake_agent();
    let id = with_a_session(&user);
    let mut window = Followed::of(&user);
    let at = now() + 1_000;
    store(&user)
        .execute(
            "UPDATE agents SET exchanged_at = ?1 WHERE id = ?2",
            (at, &id),
        )
        .unwrap();

    let last = window.seen.last_seq.load(Ordering::SeqCst);
    window.tap.say(&[
        json!({"seq": last + 1, "at": now(), "name": "delivery.sent",
        "data": {"agent": id, "deliveries": ["user-1"], "how": "note"}}),
    ]);

    assert_eq!(
        sorted(window.tap.quiet()),
        ["agent.list", "agent.trees", "subscription.list"]
    );
    assert_eq!(window.shown().session(&id).unwrap().exchanged_at, at);
}

/// #2512: whatever the daemon says it did, what the window read in parts is what it would read
/// whole, field by field.
#[test]
fn what_is_read_in_parts_is_what_is_read_whole() {
    // No whole read makes up for a part that was left out.
    link::whole_every_on_this_thread(Duration::from_secs(3_600));
    let user = User::with_fake_agent();
    let turn = |when: &str, tool: &str, arguments: Value| json!({"when": when, "do": [{"mcp": {"tool": tool, "arguments": arguments}}]});
    user.fake_script(json!({"turns": [
        turn("RUN ONE", "run", json!({"line": "sleep 300", "timeout": 1})),
        turn("READ A SECRET", "fs_read", json!({"path": ".env"})),
        turn("READ ANOTHER", "fs_read", json!({"path": ".env.local"})),
        turn("ASK ME", "ask_user", json!({"question": "CSV or JSON first?"})),
        turn("SORT THEM", "bot_task", json!({"action": "add", "title": "Sort the notes"})),
    ]}));
    let id = with_a_session(&user);
    // A first commit, for a workspace to start from.
    let folder = user.path("work/atlas");
    std::fs::write(folder.join("README.md"), "atlas\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let file = user.project_file("atlas");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str("\n[tasks.wait]\nline = \"sleep 300\"\nserve = true\n");
    std::fs::write(&file, text).unwrap();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "atlas", "message": "Read the plan"}),
        )
        .unwrap();
    let agent = answer["agent"]["id"].as_str().unwrap().to_owned();
    let mut window = Followed::of(&user);
    window.shows_the_whole(&user, "the opening");

    let call = |method: &str, params: Value| user.call(method, params).unwrap();
    // The agent takes a turn that does `what`, to its end.
    let says = |what: &str| {
        let deadline = Instant::now() + WAIT;
        let turns = || {
            let shown = call("agent.show", json!({"agent": agent}));
            let events = shown["events"].as_array().unwrap();
            let ended = events.iter().filter(|e| e["name"] == "agent.turn_ended");
            (ended.count(), shown["agent"]["state"] == "idle")
        };
        while !turns().1 {
            assert!(Instant::now() < deadline, "before {what}: never at rest");
            std::thread::sleep(Duration::from_millis(50));
        }
        let before = turns().0;
        call("agent.send", json!({"agent": agent, "message": what}));
        while turns().0 == before || !turns().1 {
            assert!(Instant::now() < deadline, "{what}: its turn never ends");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let in_parts = |asked: Vec<String>, what: &str| {
        assert!(
            !asked.contains(&"project.list".to_owned()),
            "{what}: {asked:?}"
        );
    };

    call("agent.rename", json!({"agent": id, "title": "The plan"}));
    in_parts(window.shows_the_whole(&user, "a title"), "a title");
    call("agent.pin", json!({"agent": id, "pinned": true}));
    in_parts(window.shows_the_whole(&user, "a pin"), "a pin");
    call("agent.mode", json!({"agent": id, "mode": "full"}));
    in_parts(window.shows_the_whole(&user, "a mode"), "a mode");
    call("agent.send", json!({"agent": id, "message": "Go on"}));
    in_parts(window.shows_the_whole(&user, "a message"), "a message");

    let ran = call("task.run", json!({"project": "atlas", "name": "wait"}));
    in_parts(window.shows_the_whole(&user, "a run"), "a run");
    assert_eq!(window.shown().projects[0].commands, 1);
    let run = ran["run"]["run"].as_str().or(ran["run"].as_str()).unwrap();
    call("run.stop", json!({"run": run}));
    in_parts(window.shows_the_whole(&user, "its end"), "its end");
    call("agent.mode", json!({"agent": agent, "mode": "full"}));
    says("RUN ONE");
    in_parts(window.shows_the_whole(&user, "its command"), "its command");
    call("agent.mode", json!({"agent": agent, "mode": "ask"}));

    // Two requests held for the user, one allowed and one denied, and what the bell says of them.
    for (turn, decided) in [
        ("READ A SECRET", "approval.approve"),
        ("READ ANOTHER", "approval.deny"),
    ] {
        says(turn);
        in_parts(window.shows_the_whole(&user, "a request"), "a request");
        let listed = call("approval.list", json!({}));
        let number = listed["requests"][0]["number"].as_u64().expect("a request");
        assert!(window.shown().unread.0 > 0, "it needs the user");
        call("notifications.read", json!({"session": agent}));
        in_parts(
            window.shows_the_whole(&user, "a notice read"),
            "a notice read",
        );
        call(decided, json!({"number": number}));
        in_parts(window.shows_the_whole(&user, decided), decided);
    }
    says("ASK ME");
    in_parts(window.shows_the_whole(&user, "a question"), "a question");
    let tree = call("agent.tree", json!({"agent": agent}));
    let question = tree["agents"][0]["questions"][0]["seq"].as_u64().unwrap();
    call(
        "agent.answer",
        json!({"agent": agent, "question": question, "answers": [{"text": "CSV."}]}),
    );
    in_parts(window.shows_the_whole(&user, "its answer"), "its answer");

    let routine = json!({"name": "Nightly", "project": "atlas", "prompt": "List the notes.",
        "schedule": "every day 07:00", "zone": "UTC"});
    let routine = call("routine.add", routine)["routine"]["id"].clone();
    in_parts(window.shows_the_whole(&user, "a routine"), "a routine");
    call("routine.pause", json!({"routine": routine}));
    in_parts(window.shows_the_whole(&user, "its pause"), "its pause");

    let place = json!({"project": "atlas", "name": "notes", "offline": true});
    call("workspace.create", place);
    window.shows_the_whole(&user, "a workspace");
    let deadline = Instant::now() + WAIT;
    let place = json!({"project": "atlas", "name": "notes"});
    while call("workspace.show", place.clone())["state"] == "preparing" {
        assert!(Instant::now() < deadline, "the workspace is never ready");
        std::thread::sleep(Duration::from_millis(50));
    }
    window.shows_the_whole(&user, "a workspace ready");
    call("workspace.remove", place);
    window.shows_the_whole(&user, "its removal");
    call(
        "project.set_settings",
        json!({"name": "atlas", "branch_prefix": "notes"}),
    );
    window.shows_the_whole(&user, "a project's setting");

    let bot = json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "role": "", "mode": "ask"});
    let bot = call("bot.create", bot)["bot"]["id"].clone();
    window.shows_the_whole(&user, "a bot");
    call("bot.set", json!({"bot": bot, "show_work": true}));
    window.shows_the_whole(&user, "its setting");
    call("bot.send", json!({"bot": bot, "message": "SORT THEM"}));
    let deadline = Instant::now() + WAIT;
    while call("bot.tasks", json!({"bot": bot}))["open"] == json!([]) {
        assert!(Instant::now() < deadline, "the bot never adds its task");
        std::thread::sleep(Duration::from_millis(50));
    }
    window.shows_the_whole(&user, "a task of its");

    call("agent.stop", json!({"agent": agent}));
    window.shows_the_whole(&user, "a session's end");
    assert_eq!(
        window.seen.gaps.load(Ordering::SeqCst),
        0,
        "no event missed"
    );
}

/// The last tree a page's link sent, when `ready` says so of it.
fn tree_when(
    updates: &mut UnboundedReceiver<Update>,
    what: &str,
    ready: impl Fn(&TreeAgent) -> bool,
) -> Vec<TreeAgent> {
    let deadline = Instant::now() + WAIT;
    loop {
        while let Ok(update) = updates.try_recv() {
            if let Update::Session {
                update: SessionUpdate::Tree(tree),
                ..
            } = update
                && tree.first().is_some_and(&ready)
            {
                return tree;
            }
        }
        assert!(Instant::now() < deadline, "{what} never came");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn page_of(connect: Connect, id: &str) -> (UnboundedReceiver<Update>, session_link::SessionLink) {
    let (sender, updates) = unbounded();
    let place = Where {
        project: "atlas".into(),
        workspace: None,
    };
    let (root, shown) = (id.to_owned(), id.to_owned());
    let link = session_link::spawn(connect, sender, root, shown, place, 1, None, None);
    (updates, link)
}

/// An agent reports its context once a second while it works: its gauge moves, its whole tree is
/// not read again for it.
#[test]
fn an_agent_s_report_of_its_context_moves_its_gauge_without_a_read() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "WORK ON", "do": [{"hold": "release"}]}]}));
    let id = with_a_session(&user);
    user.call("agent.send", json!({"agent": id, "message": "WORK ON"}))
        .unwrap();
    let (connect, tap) = Tap::on(&user);
    let (mut updates, _link) = page_of(connect, &id);
    tree_when(&mut updates, "its turn", |root| root.doing == "in a turn");
    tap.quiet();

    let report = |used: u64, size: Value| {
        json!({"seq": now(), "at": now(), "name": "agent.usage",
        "data": {"agent": id, "used": used, "size": size, "model": "m"}})
    };
    tap.say(&[report(1_000, Value::Null)]);
    let tree = tree_when(&mut updates, "the tokens", |root| {
        root.context_tokens == Some(1_000)
    });
    assert_eq!(tree[0].context, None, "of a window of no known size");
    tap.say(&[report(50_000, json!(200_000))]);
    tree_when(&mut updates, "the gauge", |root| {
        (root.context, root.context_tokens) == (Some(25), Some(50_000))
    });
    assert!(!tap.quiet().contains(&"agent.tree".to_owned()));

    // A command that starts is said by the tree.
    tap.say(&[json!({"seq": now(), "at": now(), "name": "run.started",
        "data": {"agent": id, "run": "r1"}})]);
    assert!(tap.quiet().contains(&"agent.tree".to_owned()));
}

/// The processor time the daemon of `user` took since it started, in ms.
fn processor(user: &User) -> u64 {
    let pid = std::fs::read_to_string(user.path("runtime/flottille/daemon.lock")).unwrap();
    let stat = std::fs::read_to_string(format!("/proc/{}/stat", pid.trim())).unwrap();
    let fields: Vec<&str> = stat
        .rsplit(')')
        .next()
        .unwrap()
        .split_whitespace()
        .collect();
    let ticks = |at: usize| fields[at].parse::<u64>().unwrap();
    // `utime` and `stime`, a hundred a second.
    (ticks(11) + ticks(12)) * 10
}

/// What an open window costs its daemon on a machine with 200 live sessions and 5,000 that ended,
/// one page open, while two agents write, run commands and report for a minute: run on demand
/// (`cargo test -p flottille --test group_window_shell
/// window_refresh::what_an_open_window_costs_while_two_agents_work -- --ignored --nocapture`), it
/// prints what the pull request gives.
#[test]
#[ignore = "a minute of two agents at work: a measure, run on demand"]
fn what_an_open_window_costs_while_two_agents_work() {
    let (user, ids) = as_they_come(200);
    add(&user, &ids[0], "e", 5_000, 0, |n| {
        format!("Notes, part {n}")
    });
    store(&user)
        .execute(
            "UPDATE agents SET state = 'ended', ended_at = created_at WHERE id LIKE 'e%'",
            [],
        )
        .unwrap();
    // Half a second of words, a report, a command, sixty times.
    let mut steps = Vec::new();
    for n in 0..60 {
        for _ in 0..10 {
            steps.push(json!({"say": "some words of an answer, "}));
            steps.push(json!({"wait": 50}));
        }
        steps.push(json!({"usage": {"used": 10_000 + n * 1_000, "size": 200_000}}));
        steps.push(json!({"mcp": {"tool": "run", "arguments": {"line": "ls -l"}}}));
        steps.push(json!({"wait": 300}));
    }
    user.fake_script(json!({"turns": [{"when": "WRITE ON", "do": steps}]}));
    let agents: Vec<String> = (0..2)
        .map(|n| {
            let asked = json!({"project": "atlas", "message": format!("Be ready, {n}")});
            let started = user.call("agent.start", asked).unwrap();
            let id = started["agent"]["id"].as_str().unwrap().to_owned();
            user.call("agent.mode", json!({"agent": id, "mode": "full"}))
                .unwrap();
            id
        })
        .collect();
    let working = || {
        agents.iter().any(|id| {
            let shown = user.call("agent.status", json!({"agent": id})).unwrap();
            shown["agent"]["state"] != "idle"
        })
    };
    while working() {
        std::thread::sleep(Duration::from_millis(100));
    }
    user.call("developer.set", json!({"timings": true}))
        .unwrap();

    let (connect, tap) = Tap::on(&user);
    let (mut updates, seen) = link::spawn(connect.clone());
    let (_page, _link) = page_of(connect, &agents[0]);
    let deadline = Instant::now() + WAIT;
    while seen.snapshots.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < deadline, "the first read never ended");
        std::thread::sleep(Duration::from_millis(20));
    }
    tap.quiet();
    std::thread::sleep(Duration::from_secs(3));

    let timings = user.path("state/flottille/timings.jsonl");
    let from = std::fs::read_to_string(&timings).unwrap().lines().count();
    let (spent, sent) = (processor(&user), tap.bytes.load(Ordering::SeqCst));
    let snapshots = seen.snapshots.load(Ordering::SeqCst);
    let began = Instant::now();
    for id in &agents {
        user.call("agent.send", json!({"agent": id, "message": "WRITE ON"}))
            .unwrap();
    }
    // Meanwhile another session is renamed now and then: how long until the window has it.
    let mut shown_after = Vec::new();
    let mut socket = user.connector()().unwrap();
    while began.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_secs(4));
        let title = format!("Renamed at {}", now());
        let asked = json!({"id": "1", "method": "agent.rename",
            "params": {"agent": ids[7], "title": title}});
        while updates.try_recv().is_ok() {}
        let renamed = Instant::now();
        writeln!(socket, "{asked}").unwrap();
        let has = |update: &Update| {
            matches!(update, Update::Snapshot(shown, _)
                if shown.session(&ids[7]).is_some_and(|s| s.title == title))
        };
        while !updates.try_recv().is_ok_and(|update| has(&update)) {
            assert!(renamed.elapsed() < WAIT, "the title never came");
            std::thread::sleep(Duration::from_millis(1));
        }
        shown_after.push(renamed.elapsed().as_millis());
    }
    let took = began.elapsed().as_secs_f64();
    let spent = processor(&user) - spent;
    shown_after.sort_unstable();
    println!(
        "{took:.0} s: the daemon's processor {spent} ms ({:.0} % of a core), {} KB sent to the \
         window, {} refreshes, a title shown after {} ms (median of {}, {} at most)",
        spent as f64 / took / 10.,
        (tap.bytes.load(Ordering::SeqCst) - sent) / 1000,
        seen.snapshots.load(Ordering::SeqCst) - snapshots,
        shown_after[shown_after.len() / 2],
        shown_after.len(),
        shown_after.last().unwrap(),
    );
    let mut methods: BTreeMap<_, _> = spent_by_method(&user, from);
    methods.retain(|_, (_, _, _, total)| *total > 1.);
    for (method, (count, bytes, lock, total)) in methods {
        println!(
            "  {method}: {count} answers, {} KB, lock held {lock:.0} ms, {total:.0} ms in all",
            bytes / 1000
        );
    }
}

// The contract.

/// The table of `refresh.rs` is the one place that says what an event has read again: an event
/// added to `docs/events.md` is said there too, were it to say that it changes no list.
#[test]
fn every_event_of_the_contract_says_the_lists_it_changes() {
    let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/events.md");
    let docs = std::fs::read_to_string(docs).unwrap();
    let named = |text: &'static str| {
        text.split('`').skip(1).step_by(2).filter(|name| {
            let word = |part: &str| {
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            };
            name.split_once('.')
                .is_some_and(|(of, what)| word(of) && word(what))
        })
    };
    let docs: &'static str = docs.leak();
    // A heading names events, even one a method has the name of (`workspace.forge`); the rest of
    // the file, those told in families, beside methods, files and settings.
    let headings = docs.lines().filter(|line| line.starts_with('#'));
    let mut events: BTreeSet<&str> = named(docs)
        .filter(|name| flottille_protocol::class(name).is_none())
        .filter(|name| !name.ends_with(".md") && !name.ends_with(".toml"))
        .filter(|name| !["about.name", "then.restart"].contains(name))
        .collect();
    events.extend(headings.flat_map(named));
    assert!(events.len() > 200, "{events:?}");

    let unsaid: Vec<&&str> = events
        .iter()
        .filter(|name| flottille_window::refresh::known(name).is_none())
        .collect();
    assert!(
        unsaid.is_empty(),
        "say in crates/flottille-window/src/refresh.rs which lists they change: {unsaid:?}"
    );
}

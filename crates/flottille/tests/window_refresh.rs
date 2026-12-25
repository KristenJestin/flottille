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
                    tap.asked.lock().unwrap().push(method);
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

    /// The last snapshot sent.
    fn shown(&mut self) -> Snapshot {
        let mut shown = None;
        while let Ok(update) = self.updates.try_recv() {
            if let Update::Snapshot(snapshot, _) = update {
                shown = Some(snapshot);
            }
        }
        shown.expect("a read of the shell")
    }
}

/// The lists of the shell, each by its method.
const LISTS: [&str; 12] = [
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

    let every = every_list();
    let cases: [(&str, &[&str]); 12] = [
        ("run.started", &["run.list"]),
        ("run.ended", &["run.list"]),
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

    // What the daemon itself says is shown, the lists not read again as they were.
    window.shown();
    user.call("agent.rename", json!({"agent": id, "title": "The notes"}))
        .unwrap();
    let deadline = Instant::now() + WAIT;
    let shown = loop {
        window.tap.quiet();
        let shown = window.shown();
        if shown.session(&id).is_some_and(|s| s.title == "The notes") {
            break shown;
        }
        assert!(Instant::now() < deadline, "the new title is never shown");
        // Numbers of the test's own were given: the daemon's next event is told apart again.
        window.tap.say(&window.events(&["agent.titled"], 1));
    };
    assert_eq!(shown.projects.len(), 1, "the project read before");
    assert!(shown.not_read.is_empty(), "{:?}", shown.not_read);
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

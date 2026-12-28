//! What the user has just chosen is never undone by an older read (#2517): a choice shown at once
//! and kept by the daemon stays shown when a read begun before it answers after it. A relay between
//! the window and a real daemon orders the answers; the daemon's agent is the fake ACP agent, its
//! user a throwaway one. On GPUI's test platform: no window opens on a screen.

use crate::common;
use crate::window_bot_tell::{click, its_page, settle, told, until, user, window_on};

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use flottille_window::session::SessionPage;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

/// The answers of the daemon on their way to the window: those of a method shut wait, each until
/// it is let through.
#[derive(Default)]
struct Gate {
    state: Mutex<State>,
    moved: Condvar,
}

#[derive(Default)]
struct State {
    shut: HashSet<String>,
    /// The answers that wait, in the order the daemon gave them: their number, method and line.
    held: Vec<(usize, String, String)>,
    next: usize,
    asked: HashMap<String, usize>,
    passed: HashMap<String, usize>,
}

impl Gate {
    fn shut(&self, method: &str) {
        self.state.lock().unwrap().shut.insert(method.to_owned());
    }

    /// Lets the first answer to `method` that waits through, and it alone.
    fn let_one(&self, method: &str) {
        let mut state = self.state.lock().unwrap();
        let first = state.held.iter().position(|(_, of, _)| of == method);
        state.held.remove(first.expect("an answer that waits"));
        self.moved.notify_all();
    }

    fn open(&self, method: &str) {
        let mut state = self.state.lock().unwrap();
        state.shut.remove(method);
        state.held.retain(|(_, of, _)| of != method);
        self.moved.notify_all();
    }

    fn held(&self, method: &str) -> Vec<String> {
        let state = self.state.lock().unwrap();
        let of = state.held.iter().filter(|(_, of, _)| of == method);
        of.map(|(_, _, line)| line.clone()).collect()
    }

    fn asked(&self, method: &str) -> usize {
        let state = self.state.lock().unwrap();
        state.asked.get(method).copied().unwrap_or(0)
    }

    fn passed(&self, method: &str) -> usize {
        let state = self.state.lock().unwrap();
        state.passed.get(method).copied().unwrap_or(0)
    }

    fn pass(&self, method: &str, line: &str) {
        let mut state = self.state.lock().unwrap();
        if state.shut.contains(method) {
            let number = state.next;
            state.next += 1;
            state
                .held
                .push((number, method.to_owned(), line.to_owned()));
            while state.held.iter().any(|(held, ..)| *held == number) {
                state = self.moved.wait(state).unwrap();
            }
        }
        *state.passed.entry(method.to_owned()).or_default() += 1;
    }

    /// The window's connections to the daemon of `user`, through this gate.
    fn before(self: &Arc<Self>, user: &User) -> Connect {
        let (daemon, gate) = (user.connector(), self.clone());
        Arc::new(move || {
            let daemon = daemon()?;
            let (window, relay) = UnixStream::pair()?;
            let methods: Arc<Mutex<HashMap<String, String>>> = Arc::default();
            let (asks, mut to_daemon) = (relay.try_clone()?, daemon.try_clone()?);
            let (by_id, asked) = (methods.clone(), gate.clone());
            std::thread::spawn(move || {
                for line in BufReader::new(asks).lines() {
                    let Ok(line) = line else { break };
                    let request: Value = serde_json::from_str(&line).unwrap();
                    let method = request["method"].as_str().unwrap().to_owned();
                    *(asked.state.lock().unwrap().asked)
                        .entry(method.clone())
                        .or_default() += 1;
                    by_id
                        .lock()
                        .unwrap()
                        .insert(request["id"].to_string(), method);
                    if writeln!(to_daemon, "{line}").is_err() {
                        break;
                    }
                }
                let _ = to_daemon.shutdown(Shutdown::Write);
            });
            let (gate, mut to_window) = (gate.clone(), relay);
            std::thread::spawn(move || {
                for line in BufReader::new(daemon).lines() {
                    let Ok(line) = line else { break };
                    let said: Value = serde_json::from_str(&line).unwrap();
                    let method = methods.lock().unwrap().remove(&said["id"].to_string());
                    if let Some(method) = method {
                        gate.pass(&method, &line);
                    }
                    if writeln!(to_window, "{line}").is_err() {
                        break;
                    }
                }
                let _ = to_window.shutdown(Shutdown::Both);
            });
            Ok(window)
        })
    }
}

/// Turns Show its work, in the bot's "⋯".
fn turn(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    click(shell, cx, flottille_window::bots::bot_menu_id());
    click(shell, cx, flottille_window::bots::bot_work_entry_id());
}

fn work_shown(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> bool {
    page.read_with(cx, |page, cx| page.conversation().read(cx).work_shown())
}

fn kept(user: &User, id: &str) -> bool {
    user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["show_work"] == true
}

#[gpui_kit::test]
fn a_read_begun_before_the_switch_does_not_turn_it_back(cx: &mut TestAppContext) {
    let user = user();
    let id = told(&user);
    let gate = Arc::new(Gate::default());
    let (shell, cx) = window_on(gate.before(&user), &user, cx);
    let page = its_page(&shell, cx);

    // Turned on, and a read of the bots says so: its answer is on its way.
    gate.shut("bot.list");
    turn(&shell, cx);
    until(&shell, cx, "a read that says it on", |_| {
        match gate.held("bot.list").first() {
            Some(said) if said.contains("\"show_work\":true") => true,
            // One begun before the switch was turned on.
            Some(_) => {
                gate.let_one("bot.list");
                false
            }
            None => false,
        }
    });

    // Turned off, which the daemon keeps and answers, before that read comes.
    turn(&shell, cx);
    until(&shell, cx, "both turns answered", |_| {
        gate.passed("bot.set") == 2
    });
    settle(&shell, cx);
    assert!(!kept(&user, &id));
    assert!(!work_shown(&page, cx));

    let reads = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| shell.seen().snapshots.load(Ordering::SeqCst))
    };
    let before = reads(cx);
    gate.let_one("bot.list");
    until(&shell, cx, "the older read", |cx| reads(cx) > before);
    settle(&shell, cx);
    assert!(!work_shown(&page, cx), "an older read turned it on again");

    // The read begun after it says it too, and what is changed elsewhere from then on is shown.
    gate.open("bot.list");
    until(&shell, cx, "the newer read", |cx| reads(cx) > before + 1);
    settle(&shell, cx);
    assert!(!work_shown(&page, cx));
    user.call("bot.set", json!({"bot": id, "show_work": true}))
        .unwrap();
    until(&shell, cx, "a change made elsewhere", |cx| {
        work_shown(&page, cx)
    });
}

#[gpui_kit::test]
fn two_quick_turns_reach_the_daemon_in_their_order(cx: &mut TestAppContext) {
    let user = user();
    let id = told(&user);
    let gate = Arc::new(Gate::default());
    let (shell, cx) = window_on(gate.before(&user), &user, cx);
    let page = its_page(&shell, cx);

    gate.shut("bot.set");
    turn(&shell, cx);
    until(&shell, cx, "the first turn kept", |_| {
        gate.held("bot.set").len() == 1
    });
    turn(&shell, cx);
    assert!(!work_shown(&page, cx), "shown at once");
    assert_eq!(gate.asked("bot.set"), 1, "the second waits for the first");

    gate.open("bot.set");
    until(&shell, cx, "the second turn kept", |_| !kept(&user, &id));
    settle(&shell, cx);
    assert_eq!(gate.asked("bot.set"), 2);
    assert!(!work_shown(&page, cx));
}

#[gpui_kit::test]
fn the_answer_to_one_hide_never_undoes_the_next(cx: &mut TestAppContext) {
    let user = user();
    let folder = user.path("work/bravo");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "bravo\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "bravo"}))
        .unwrap();
    told(&user);
    let gate = Arc::new(Gate::default());
    let (shell, cx) = window_on(gate.before(&user), &user, cx);
    its_page(&shell, cx);

    gate.shut("project.hide");
    for (n, name) in ["app", "bravo"].into_iter().enumerate() {
        shell.update_in(cx, |shell, window, cx| shell.hide_project(name, window, cx));
        until(&shell, cx, "the daemon hid it", |_| {
            gate.held("project.hide").len() == n + 1
        });
    }
    let hidden = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| shell.hidden_projects().to_vec())
    };
    // The first one's answer lists the first alone.
    gate.let_one("project.hide");
    until(&shell, cx, "the first answer", |_| {
        gate.passed("project.hide") == 1
    });
    settle(&shell, cx);
    assert_eq!(hidden(cx), ["app", "bravo"]);

    gate.open("project.hide");
    until(&shell, cx, "the second answer", |_| {
        gate.passed("project.hide") == 2
    });
    settle(&shell, cx);
    assert_eq!(hidden(cx), ["app", "bravo"]);
}

#[gpui_kit::test]
fn a_part_switched_is_not_switched_back_by_an_older_list(cx: &mut TestAppContext) {
    let user = user();
    told(&user);
    let gate = Arc::new(Gate::default());
    let (shell, cx) = window_on(gate.before(&user), &user, cx);
    its_page(&shell, cx);
    let parts = shell.read_with(cx, |shell, _| shell.extensions().clone());
    let on = |cx: &mut VisualTestContext| {
        parts.read_with(cx, |parts, _| parts.switch_on("review", None))
    };
    until(&shell, cx, "the parts listed", |cx| {
        parts.read_with(cx, |parts, _| parts.listed("review").is_some())
    });
    settle(&shell, cx);
    let was = on(cx);

    gate.shut("extension.list");
    parts.update(cx, |parts, cx| parts.read(cx));
    until(&shell, cx, "a list from before", |_| {
        gate.held("extension.list").len() == 1
    });
    parts.update(cx, |parts, cx| parts.flip("review", None, cx));
    until(&shell, cx, "the switch answered", |_| {
        gate.passed("extension.set") == 1
    });
    settle(&shell, cx);
    assert_eq!(on(cx), !was);

    let passed = gate.passed("extension.list");
    gate.let_one("extension.list");
    until(&shell, cx, "the older list", |_| {
        gate.passed("extension.list") > passed
    });
    settle(&shell, cx);
    assert_eq!(on(cx), !was, "an older list switched it back");
    gate.open("extension.list");
}

/// #2512: a command that starts has the runs alone read, the bots shown again as they were read
/// before: the choice made since stays, and is not held past the next change made elsewhere.
#[gpui_kit::test]
fn a_refresh_that_reads_no_bot_neither_undoes_a_choice_nor_holds_it_for_ever(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = told(&user);
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str("\n[tasks.wait]\nline = \"sleep 300\"\nserve = true\n");
    std::fs::write(&file, text).unwrap();
    let gate = Arc::new(Gate::default());
    let (shell, cx) = window_on(gate.before(&user), &user, cx);
    let page = its_page(&shell, cx);

    turn(&shell, cx);
    until(&shell, cx, "the choice answered", |_| {
        gate.passed("bot.set") == 1
    });
    let runs = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            let projects = &shell.snapshot().projects;
            projects
                .iter()
                .map(|project| project.commands)
                .sum::<usize>()
        })
    };
    user.call("task.run", json!({"project": "app", "name": "wait"}))
        .unwrap();
    until(&shell, cx, "the command in the tree", |cx| runs(cx) == 1);
    settle(&shell, cx);
    assert!(work_shown(&page, cx), "the choice was undone");

    user.call("bot.set", json!({"bot": id, "show_work": false}))
        .unwrap();
    until(&shell, cx, "a change made elsewhere", |cx| {
        !work_shown(&page, cx)
    });
}

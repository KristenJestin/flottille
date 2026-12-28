//! The scenarios of #2259 for what starts by itself or by an agent, with nobody there to see it
//! frozen: a routine's run, a session Specs starts, what a tool reads once its call has arrived,
//! the end of a led session's turn. A folder of the user's that never answers holds that alone.
//! What never answers is a FIFO no one writes, in the place of a file it reads.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

const PROMPT: &str = "Read the whole backlog";
const DAY: u64 = 24 * 3_600_000;

/// A user whose daemon waits `limit` ms for a folder, on a test clock.
fn user(limit: &str) -> User {
    User::with_fake_agent()
        .with_env("FLOTTILLE_TEST_PINS_MS", limit)
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
}

/// The project `app` over a throwaway repository, its folder.
fn app(user: &User) -> PathBuf {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    folder
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `file` never answers: a FIFO no one writes.
fn never_answers(file: &Path) {
    let made = std::process::Command::new("mkfifo").arg(file).status();
    assert!(made.unwrap().success());
}

/// It answers again: what waits for it goes on.
fn answers_again(file: &Path) {
    let mut open = std::fs::OpenOptions::new();
    drop(open.read(true).write(true).open(file).unwrap());
    std::fs::remove_file(file).unwrap();
}

fn others_are_answered(user: &User) {
    std::thread::sleep(Duration::from_millis(300));
    let asked = Instant::now();
    user.call("daemon.status", json!({})).unwrap();
    user.call("agent.list", json!({})).unwrap();
    let waited = asked.elapsed();
    assert!(
        waited < Duration::from_secs(1),
        "the others waited {waited:?}"
    );
}

/// `asked`, which waits for a folder, while the other requests are answered, then `meanwhile`: what
/// it came to.
fn held<T: Send>(user: &User, asked: impl FnOnce() -> T + Send, meanwhile: impl FnOnce()) -> T {
    std::thread::scope(|scope| {
        let asking = scope.spawn(asked);
        others_are_answered(user);
        meanwhile();
        asking.join().unwrap()
    })
}

fn sessions(user: &User) -> Vec<Value> {
    let listed = user.call("agent.list", json!({})).unwrap();
    listed["agents"].as_array().unwrap().clone()
}

fn idle(user: &User, agent: &str) {
    eventually("the end of its turn", || {
        user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] == "idle"
    });
}

/// A session of `app`, idle, in `workspace` when one is given: its id and its tools.
fn session(user: &User, workspace: Option<&str>) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let asked = json!({"project": "app", "message": "hello", "gate_mode": "full",
        "workspace": workspace});
    let started = user.call("agent.start", asked).unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    idle(user, &id);
    (id, Mcp::initialize(&url, &authorization))
}

fn prompted(user: &User, said: &str) -> bool {
    user.received_requests("session/prompt")
        .iter()
        .any(|request| request["params"]["prompt"].to_string().contains(said))
}

fn routine(user: &User, mode: &str) {
    let routine = json!({"name": "Backlog", "project": "app", "prompt": PROMPT,
        "schedule": "every day 07:00", "zone": "UTC", "missed_hours": 48, "mode": mode});
    user.call("routine.add", routine).unwrap();
}

/// The runs of the routine, the last first.
fn runs(user: &User) -> Vec<Value> {
    let shown = user.call("routine.show", json!({"routine": "Backlog"}));
    shown.unwrap()["runs"].as_array().unwrap().clone()
}

#[test]
fn a_routine_run_where_the_rules_never_answer_holds_no_other_request() {
    let user = user("3000");
    let rules = app(&user).join("CLAUDE.md");
    routine(&user, "auto");
    never_answers(&rules);
    let run = || user.call("routine.run", json!({"routine": "Backlog"}));

    let (_, why) = held(&user, run, || {
        // It is under way: another is refused at once.
        let (_, why) = run().unwrap_err();
        assert!(why.contains("runs already, its session starting"), "{why}");
    })
    .unwrap_err();

    assert!(why.contains("does not answer"), "{why}");
    let last = &runs(&user)[0];
    assert_eq!(last["outcome"], "failed", "{last}");
    assert!(sessions(&user).is_empty(), "a session was left");
    answers_again(&rules);
    std::fs::write(&rules, "Write tests first.\n").unwrap();
    let started = run().unwrap();
    let id = started["run"]["session"].as_str().unwrap();
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let agent = store.agent(id).unwrap().unwrap();
    assert!(agent.instructions.contains("Write tests first."));
}

#[test]
fn a_routine_due_where_the_rules_never_answer_holds_no_request_and_its_run_says_why() {
    let user = user("3000");
    let rules = app(&user).join("CLAUDE.md");
    routine(&user, "auto");
    never_answers(&rules);

    let advance = || user.call("test.advance", json!({"ms": DAY}));
    held(&user, advance, || {
        assert_eq!(runs(&user)[0]["outcome"], "running");
    })
    .unwrap();

    eventually("the run's end", || runs(&user)[0]["outcome"] == "failed");
    let why = runs(&user)[0]["why"].to_string();
    assert!(why.contains("does not answer"), "{why}");
    assert!(sessions(&user).is_empty(), "a session was left");
    answers_again(&rules);
}

#[test]
fn a_routine_edited_while_its_run_starts_runs_as_it_says_now() {
    let user = user("20000");
    let rules = app(&user).join("CLAUDE.md");
    routine(&user, "auto");
    never_answers(&rules);

    let run = || user.call("routine.run", json!({"routine": "Backlog"}));
    let started = held(&user, run, || {
        let edit = json!({"routine": "Backlog", "mode": "read_only", "prompt": "Read one ticket"});
        user.call("routine.edit", edit).unwrap();
        answers_again(&rules);
    });

    assert_eq!(started.unwrap()["run"]["mode"], "read_only");
    assert_eq!(runs(&user)[0]["mode"], "read_only");
    eventually("its prompt", || prompted(&user, "Read one ticket"));
    assert!(!prompted(&user, PROMPT));
    assert!(prompted(&user, "It is read only"));
}

#[test]
fn a_routine_removed_while_its_run_starts_starts_no_session() {
    let user = user("20000");
    let rules = app(&user).join("CLAUDE.md");
    routine(&user, "auto");
    never_answers(&rules);

    let run = || user.call("routine.run", json!({"routine": "Backlog"}));
    let started = held(&user, run, || {
        let named = json!({"routine": "Backlog"});
        user.call("routine.remove", named).unwrap();
        answers_again(&rules);
    });

    assert!(started.is_err(), "{started:?}");
    assert!(sessions(&user).is_empty(), "a session was started");
}

#[test]
fn a_spec_whose_session_reads_rules_that_never_answer_holds_no_other_request() {
    let user = user("3000");
    let rules = app(&user).join("CLAUDE.md");
    let on = json!({"name": "specs", "enabled": true, "project": null});
    user.call("extension.set", on).unwrap();
    never_answers(&rules);

    let asked = json!({"project": "app", "idea": "Log in with a link"});
    let new = || user.call("spec.new", asked.clone());
    let (_, why) = held(&user, new, || ()).unwrap_err();

    assert!(
        why.contains("is made, and its session could not start"),
        "{why}"
    );
    assert!(why.contains("does not answer"), "{why}");
    assert!(sessions(&user).is_empty(), "a session was left");
    answers_again(&rules);
    user.call("spec.new", asked).unwrap();
}

#[test]
fn a_session_read_whose_place_never_answers_holds_no_other_request() {
    let user = user("3000");
    app(&user);
    let made = json!({"project": "app", "name": "logo", "offline": true});
    let made = user.call("workspace.create", made).unwrap();
    let secrets = PathBuf::from(made["folder"].as_str().unwrap()).join(".env");
    eventually("the workspace ready", || {
        let named = json!({"project": "app", "name": "logo"});
        user.call("workspace.show", named).unwrap()["state"] == "ready"
    });
    let (read, _) = session(&user, Some("logo"));
    let (_, mcp) = session(&user, None);
    never_answers(&secrets);

    let asked = json!({"session": read});
    let answer = held(&user, || mcp.call("session_read", asked), || ());

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(".env is a pipe"), "{}", answer.text);
    answers_again(&secrets);
}

#[test]
fn the_end_of_a_led_session_s_turn_where_the_secrets_never_answer_holds_no_other_request() {
    let user = user("6000");
    let secrets = app(&user).join(".env");
    let (leader, mcp) = session(&user, None);
    let launch = json!({"kind": "led", "title": "Another", "brief": "Do it."});
    let launched = mcp.call("agent_launch", launch);
    assert!(!launched.error, "{}", launched.text);
    let led = sessions(&user)
        .into_iter()
        .find(|session| session["id"] != json!(leader))
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    idle(&user, &led);
    idle(&user, &leader);
    never_answers(&secrets);

    let again = json!({"agent": led, "message": "again"});
    held(&user, || user.call("agent.send", again).unwrap(), || ());

    eventually("its leader told", || {
        prompted(&user, "what it says cannot be shown")
    });
    answers_again(&secrets);
}

/// How many times the secrets of the place are opened for a call of `tool`: once as it arrives,
/// once as it ends, whatever the tool masks itself.
#[test]
fn a_tool_that_masks_what_it_keeps_reads_the_secrets_no_more_than_its_call() {
    let user = user("20000");
    let secrets = app(&user).join(".env");
    std::fs::write(&secrets, "WHERE=hunter2-hunter2\n").unwrap();
    let (id, mcp) = session(&user, None);

    let opened = crate::far_calls::opened(&secrets, || {
        let title = json!({"title": "Sign in with hunter2-hunter2"});
        let answer = mcp.call("session_title", title);
        assert!(!answer.error, "{}", answer.text);
    });

    let shown = user.call("agent.show", json!({"agent": id})).unwrap();
    let title = shown["agent"]["title"].as_str().unwrap();
    assert!(!title.contains("hunter2"), "{title}");
    assert!(opened <= 2, "the secrets were opened {opened} times");
}

/// `user`, whose folder `work/app` can be made to never answer, whatever is read there.
fn that_can_go(user: User) -> User {
    let folder = user.path("work/app");
    user.with_env("FLOTTILLE_TEST_HUNG_FOLDER", folder.to_str().unwrap())
}

#[test]
fn a_secret_in_a_report_made_while_its_place_is_silent_is_masked_when_its_lead_is_told() {
    let user = that_can_go(user("3000"));
    let folder = app(&user);
    std::fs::write(folder.join(".env"), "WHERE=hunter2-hunter2\n").unwrap();
    let (leader, mcp) = session(&user, None);
    let opened = user.received_requests("session/new").len();
    let launch = json!({"kind": "led", "title": "Another", "brief": "Do it."});
    let launched = mcp.call("agent_launch", launch);
    assert!(!launched.error, "{}", launched.text);
    let (url, authorization) = server_of(&user, opened);
    let led_mcp = Mcp::initialize(&url, &authorization);
    let led = sessions(&user)
        .into_iter()
        .find(|session| session["id"] != json!(leader))
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    idle(&user, &led);
    idle(&user, &leader);
    let hangs = folder.join(".hangs");
    never_answers(&hangs);

    let report = json!({"text": "The disk is gone, the key was hunter2-hunter2."});
    let reported = held(&user, || led_mcp.call("report", report), || ());
    assert!(!reported.error, "{}", reported.text);
    answers_again(&hangs);
    // It answers for the daemon too once it is asked again.
    eventually("the folder answering again", || {
        !led_mcp.call("fs_read", json!({"path": "README.md"})).error
    });
    let again = json!({"agent": led, "message": "again"});
    user.call("agent.send", again).unwrap();

    eventually("its lead told", || prompted(&user, "The disk is gone"));
    assert!(prompted(&user, "the key was [masked]"));
    assert!(!prompted(&user, "hunter2"), "the secret reached its lead");
}

#[test]
fn a_session_attached_where_the_secrets_never_answer_holds_no_other_request() {
    let user = user("3000");
    let secrets = app(&user).join(".env");
    let (asking, asking_mcp) = session(&user, None);
    let question = json!({"question": "Which colour for the axis?"});
    let asked = asking_mcp.call("ask", question);
    assert!(!asked.error, "{}", asked.text);
    let bot = json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full"});
    let bot = user.call("bot.create", bot).unwrap()["bot"]["id"].clone();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": bot, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let task = mcp.call("bot_task", json!({"action": "add", "title": "The axis"}));
    assert!(task.text.starts_with("Task 1 "), "{}", task.text);
    never_answers(&secrets);

    let attach = json!({"action": "attach", "task": 1, "sessions": [asking]});
    let attached = held(&user, || mcp.call("bot_task", attach), || ());

    assert!(!attached.error, "{}", attached.text);
    assert!(
        attached.text.contains("1 question open"),
        "{}",
        attached.text
    );
    assert!(
        attached.text.contains("cannot be shown"),
        "{}",
        attached.text
    );
    answers_again(&secrets);
}

#[test]
fn a_routine_paused_while_its_run_starts_starts_only_the_run_the_user_asked_for() {
    let user = user("20000");
    let rules = app(&user).join("CLAUDE.md");
    routine(&user, "auto");
    never_answers(&rules);
    let pause = || {
        let named = json!({"routine": "Backlog"});
        user.call("routine.pause", named).unwrap();
        answers_again(&rules);
    };

    user.call("test.advance", json!({"ms": DAY})).unwrap();
    assert_eq!(runs(&user)[0]["outcome"], "running");
    pause();

    eventually("the run let go", || runs(&user)[0]["outcome"] == "skipped");
    let why = runs(&user)[0]["why"].to_string();
    assert!(why.contains("paused"), "{why}");
    assert!(sessions(&user).is_empty(), "a session was started");

    user.call("routine.resume", json!({"routine": "Backlog"}))
        .unwrap();
    never_answers(&rules);
    let run = || user.call("routine.run", json!({"routine": "Backlog"}));
    let started = held(&user, run, pause).unwrap();
    assert!(started["run"]["session"].is_string(), "{started}");
}

const SECRET: &str = "hunter2-hunter2";

/// What an agent says from a place that is silent: its key is a secret of that place.
const SAID: &str = "The disk is gone, the key was hunter2-hunter2.";
const SHOWN: &str = "The disk is gone, the key was [masked].";

/// A user whose project `app` holds [`SECRET`] in its `.env` and can be made to never answer, asked
/// again often; `HANG` in a message keeps its agent in its turn. With the file that makes it hang.
fn with_a_secret(user: User) -> (User, PathBuf) {
    let user = that_can_go(user).with_env("FLOTTILLE_TEST_AGAIN_MS", "300");
    user.fake_script(json!({"turns": [{"when": "HANG", "do": [{"hang": true}]}]}));
    let folder = app(&user);
    std::fs::write(folder.join(".env"), format!("WHERE={SECRET}\n")).unwrap();
    let hangs = folder.join(".hangs");
    (user, hangs)
}

/// An agent of `kind` that `mcp`'s launches with `brief`: its id and its tools.
fn launched(user: &User, mcp: &Mcp, kind: &str, brief: &str) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let launch = json!({"kind": kind, "title": "Another", "brief": brief});
    let launched = mcp.call("agent_launch", launch);
    assert!(!launched.error, "{}", launched.text);
    let (url, authorization) = server_of(user, opened);
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let agents = store.agents().unwrap();
    let id = agents
        .iter()
        .find(|agent| agent.title.as_deref() == Some("Another"))
        .unwrap()
        .id
        .clone();
    (id, Mcp::initialize(&url, &authorization))
}

/// `tool` called where nothing answers: it goes through, and says that its words wait.
fn said_in_silence(user: &User, mcp: &Mcp, tool: &str, args: Value) {
    let said = held(user, || mcp.call(tool, args), || ());
    assert!(!said.error, "{}", said.text);
    assert!(said.text.contains("Its words wait"), "{}", said.text);
}

/// Nothing of what the agents were told, nor of what they said, holds the secret.
fn nothing_in_clear(user: &User) {
    assert!(!prompted(user, SECRET), "an agent was given the secret");
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    for agent in store.agents().unwrap() {
        for name in ["agent.reported", "agent.asked"] {
            for event in store.last_agent_events(&agent.id, name, 50).unwrap() {
                assert!(!event.data.to_string().contains(SECRET), "{name}");
            }
        }
        for delivery in store.last_deliveries(&agent.id, 64).unwrap() {
            assert!(!delivery.body.contains(SECRET), "{}", delivery.kind);
        }
    }
}

#[test]
fn a_child_s_report_made_while_its_place_is_silent_reaches_its_parent_masked() {
    let (user, hangs) = with_a_secret(user("3000"));
    let (_, mcp) = session(&user, None);
    let (child, child_mcp) = launched(&user, &mcp, "child", "HANG and write the tests");
    never_answers(&hangs);

    said_in_silence(&user, &child_mcp, "report", json!({"text": SAID}));

    // Told at once that it came, why its words wait, and that a stop of Flottille loses them.
    eventually("its parent told", || {
        prompted(&user, "What it reports cannot be shown yet")
    });
    assert!(prompted(&user, "does not answer"));
    assert!(prompted(&user, "its words are lost"));
    assert!(prompted(&user, &child));
    assert!(!prompted(&user, "The disk is gone"));
    nothing_in_clear(&user);
    answers_again(&hangs);
    eventually("its words told", || prompted(&user, SHOWN));
    nothing_in_clear(&user);
}

#[test]
fn a_question_asked_while_its_place_is_silent_shows_no_secret_of_it() {
    let (user, hangs) = with_a_secret(user("3000"));
    let (id, mcp) = session(&user, None);
    never_answers(&hangs);
    let shown = || {
        let tree = user.call("agent.tree", json!({"agent": id})).unwrap();
        tree.to_string()
    };

    let question = json!({"question": "Is hunter2-hunter2 still the key?", "options": [
        {"label": "Keep hunter2-hunter2"},
        {"label": "Make another", "description": "hunter2-hunter2 goes"}]});
    said_in_silence(&user, &mcp, "ask", question);

    assert!(shown().contains("What it asks cannot be shown yet"));
    assert!(!shown().contains("still the key"), "{}", shown());
    nothing_in_clear(&user);
    answers_again(&hangs);
    eventually("its words shown", || {
        shown().contains("Is [masked] still the key?")
    });
    let now = shown();
    assert!(now.contains("Keep [masked]"), "{now}");
    assert!(!now.contains("cannot be shown yet"), "it waits twice");
    nothing_in_clear(&user);
    // It is the one that is answered.
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let asked = store.last_agent_events(&id, "agent.asked", 1).unwrap()[0].seq;
    let answer = json!({"agent": id, "question": asked, "answers": [{"text": "Rotate it"}]});
    user.call("agent.answer", answer).unwrap();
    eventually("its answer", || prompted(&user, "Rotate it"));
}

#[test]
fn a_question_to_a_parent_or_a_lead_asked_while_its_place_is_silent_reaches_it_masked() {
    for kind in ["child", "led"] {
        let (user, hangs) = with_a_secret(user("3000"));
        let (_, mcp) = session(&user, None);
        let brief = match kind {
            "child" => "HANG and ask",
            _ => "Do it.",
        };
        let (asking, asking_mcp) = launched(&user, &mcp, kind, brief);
        if kind == "led" {
            idle(&user, &asking);
        }
        never_answers(&hangs);

        let question = json!({"question": "Is hunter2-hunter2 still the key?"});
        said_in_silence(&user, &asking_mcp, "ask", question);
        if kind == "child" {
            eventually("its parent told", || {
                prompted(&user, "What it asks cannot be shown yet")
            });
        }
        answers_again(&hangs);

        eventually("its words told", || {
            prompted(&user, "Is [masked] still the key?")
        });
        nothing_in_clear(&user);
    }
}

#[test]
fn a_report_told_while_its_turn_goes_on_is_followed_by_its_words_masked() {
    let (user, hangs) = with_a_secret(user("3000"));
    let (_, mcp) = session(&user, None);
    let (_, led_mcp) = launched(&user, &mcp, "led", "HANG and do it");
    never_answers(&hangs);
    said_in_silence(&user, &led_mcp, "report", json!({"text": SAID}));

    user.call("test.advance", json!({"ms": 61_000})).unwrap();

    eventually("its lead told", || {
        prompted(&user, "goes on with its turn: it reported.")
    });
    assert!(prompted(&user, "What it reports cannot be shown yet"));
    nothing_in_clear(&user);
    answers_again(&hangs);
    eventually("its words told", || prompted(&user, SHOWN));
    assert!(prompted(&user, "answers again: it reported."));
    nothing_in_clear(&user);
}

#[test]
fn a_report_of_a_session_that_ends_while_its_place_is_silent_is_followed_by_its_words_masked() {
    let (user, hangs) = with_a_secret(user("3000"));
    let (_, mcp) = session(&user, None);
    let (led, led_mcp) = launched(&user, &mcp, "led", "HANG and do it");
    never_answers(&hangs);
    said_in_silence(&user, &led_mcp, "report", json!({"text": SAID}));

    user.call("agent.stop", json!({"agent": led})).unwrap();

    eventually("its lead told", || {
        prompted(&user, "Your following of it is over")
    });
    assert!(prompted(&user, "What it reports cannot be shown yet"));
    nothing_in_clear(&user);
    answers_again(&hangs);
    eventually("its words told", || prompted(&user, SHOWN));
    nothing_in_clear(&user);
}

/// The read of the secrets of `folder` fails, though its other files answer: its `.env` is a link to
/// itself, until [`readable`].
fn unreadable(folder: &Path) {
    let secrets = folder.join(".env");
    if secrets.exists() {
        std::fs::remove_file(&secrets).unwrap();
    }
    std::os::unix::fs::symlink(".env", &secrets).unwrap();
}

fn readable(folder: &Path) {
    // In one step: never seen missing.
    let written = folder.join("written");
    std::fs::write(&written, format!("WHERE={SECRET}\n")).unwrap();
    std::fs::rename(written, folder.join(".env")).unwrap();
}

/// The texts of the reports of `agent`, the last first.
fn reports(user: &User, agent: &str) -> Vec<Value> {
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let events = store.last_agent_events(agent, "agent.reported", 50);
    events
        .unwrap()
        .into_iter()
        .map(|event| event.data)
        .collect()
}

#[test]
fn a_report_whose_words_wait_as_the_daemon_stops_shows_none_of_them_after() {
    let (user, hangs) = with_a_secret(user("3000"));
    let (id, mcp) = session(&user, None);
    never_answers(&hangs);
    said_in_silence(&user, &mcp, "report", json!({"text": SAID}));

    let daemon = user.status()["pid"].as_u64().unwrap();
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(daemon as i32, libc::SIGKILL) };
    eventually("the daemon's death", || {
        !Path::new(&format!("/proc/{daemon}")).exists()
    });
    std::fs::remove_file(&hangs).unwrap();
    user.status();

    let (_, reader) = session(&user, None);
    let read = reader.call("session_read", json!({"session": id}));
    assert!(!read.error, "{}", read.text);
    assert!(read.text.contains("its words are lost"), "{}", read.text);
    assert!(!read.text.contains("The disk is gone"), "{}", read.text);
    nothing_in_clear(&user);
}

#[test]
fn a_report_whose_place_never_answers_is_said_lost() {
    let user = user("3000").with_env("FLOTTILLE_TEST_WORDS_MS", "1500");
    let (user, hangs) = with_a_secret(user);
    let (_, mcp) = session(&user, None);
    let (child, child_mcp) = launched(&user, &mcp, "child", "HANG and write the tests");
    never_answers(&hangs);

    said_in_silence(&user, &child_mcp, "report", json!({"text": SAID}));

    eventually("its parent told its words are lost", || {
        prompted(&user, "can no longer be shown, and its words are lost")
    });
    assert_eq!(reports(&user, &child).len(), 2);
    nothing_in_clear(&user);
    answers_again(&hangs);
}

#[test]
fn a_question_whose_place_never_answers_is_closed_and_said_lost() {
    for kind in ["root", "child", "led"] {
        let user = user("3000").with_env("FLOTTILLE_TEST_WORDS_MS", "1500");
        let (user, hangs) = with_a_secret(user);
        let (root, mcp) = session(&user, None);
        let (asking, asking_mcp) = match kind {
            "root" => (root, mcp),
            _ => {
                let made = launched(&user, &mcp, kind, "HANG and ask");
                (made.0, made.1)
            }
        };
        never_answers(&hangs);

        let question = json!({"question": "Is hunter2-hunter2 still the key?"});
        said_in_silence(&user, &asking_mcp, "ask", question);

        eventually("the question closed", || {
            let shown = user.call("agent.show", json!({"agent": asking})).unwrap();
            shown["agent"]["waiting_on_answer"] != json!(true)
        });
        match kind {
            // The user's card goes, and the agent, at rest, is told to ask again.
            "root" => {
                let tree = user.call("agent.tree", json!({"agent": asking})).unwrap();
                assert!(!tree.to_string().contains("What it asks"), "{tree}");
                eventually("its agent told", || prompted(&user, "was never shown"));
            }
            _ => eventually("whom it asked told", || {
                prompted(&user, "that can no longer be shown")
            }),
        }
        nothing_in_clear(&user);
        answers_again(&hangs);
    }
}

#[test]
fn a_report_from_a_folder_that_is_gone_waits_for_it() {
    let (user, _) = with_a_secret(user("3000"));
    let folder = user.path("work/app");
    let (id, mcp) = session(&user, None);
    std::fs::rename(&folder, user.path("work/away")).unwrap();

    said_in_silence(&user, &mcp, "report", json!({"text": SAID}));

    nothing_recorded_in_clear(&user, &id);
    std::fs::rename(user.path("work/away"), &folder).unwrap();
    eventually("its words told", || reports(&user, &id)[0]["text"] == SHOWN);
    nothing_in_clear(&user);
}

/// No event of `agent` holds the secret, its calls included.
fn nothing_recorded_in_clear(user: &User, agent: &str) {
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    for event in store.agent_events(agent, 0, 1_000).unwrap() {
        let said = event.data.to_string();
        assert!(!said.contains(SECRET), "{}: {said}", event.name);
    }
}

#[test]
fn a_document_from_a_place_whose_secrets_cannot_be_read_is_refused_until_they_can() {
    let (user, _) = with_a_secret(user("3000"));
    let folder = user.path("work/app");
    let (id, mcp) = session(&user, None);
    let hand = || {
        let asked = json!({"action": "hand", "title": "The disk", "kind": "note", "text": SAID});
        mcp.call("document", asked)
    };
    let documents = || user.call("document.list", json!({})).unwrap()["documents"].clone();

    std::fs::rename(&folder, user.path("work/away")).unwrap();
    let gone = hand();
    assert!(gone.error, "{}", gone.text);
    std::fs::rename(user.path("work/away"), &folder).unwrap();
    unreadable(&folder);
    let unread = hand();
    assert!(unread.error, "{}", unread.text);
    assert_eq!(documents(), json!([]));
    nothing_recorded_in_clear(&user, &id);

    readable(&folder);
    let handed = hand();
    assert!(!handed.error, "{}", handed.text);
    let shown = json!({"document": documents()[0]["id"]});
    let shown = user.call("document.show", shown).unwrap();
    assert_eq!(shown["text"], format!("{SHOWN}\n"));
    nothing_recorded_in_clear(&user, &id);
}

#[test]
fn a_report_from_a_place_whose_secrets_cannot_be_read_waits_for_them() {
    let (user, _) = with_a_secret(user("3000"));
    let (id, mcp) = session(&user, None);
    unreadable(&user.path("work/app"));

    said_in_silence(&user, &mcp, "report", json!({"text": SAID}));

    nothing_recorded_in_clear(&user, &id);
    readable(&user.path("work/app"));
    eventually("its words told", || reports(&user, &id)[0]["text"] == SHOWN);
    nothing_in_clear(&user);
}

#[test]
fn words_said_from_a_workspace_removed_since_are_dropped_and_said_so() {
    for made_again in [false, true] {
        let (user, _) = with_a_secret(user("3000"));
        let app = user.path("work/app");
        std::fs::write(app.join(".env"), "WHERE=another-value\n").unwrap();
        std::fs::write(app.join(".git/info/exclude"), ".env\n").unwrap();
        let named = json!({"project": "app", "name": "logo"});
        let make = || {
            let made = json!({"project": "app", "name": "logo", "offline": true});
            let made = user.call("workspace.create", made).unwrap();
            eventually("the workspace ready", || {
                user.call("workspace.show", named.clone()).unwrap()["state"] == "ready"
            });
            PathBuf::from(made["folder"].as_str().unwrap())
        };
        let folder = make();
        let (id, mcp) = session(&user, Some("logo"));
        unreadable(&folder);
        said_in_silence(&user, &mcp, "report", json!({"text": SAID}));

        // Its agent removes it, and goes on in the project's folder.
        let removed = mcp.call("workspace", json!({"action": "remove"}));
        assert!(!removed.error, "{}", removed.text);
        eventually("the workspace removed", || {
            user.call("workspace.show", named.clone()).is_err()
        });
        if made_again {
            make();
        }

        eventually("its words said lost", || {
            let said = reports(&user, &id)[0]["text"].to_string();
            said.contains("its place was removed")
        });
        assert_eq!(reports(&user, &id).len(), 2);
        nothing_in_clear(&user);
    }
}

#[test]
fn a_reply_to_a_notice_is_no_answer_to_the_question_it_stands_for() {
    for kind in ["child", "led"] {
        let (user, _) = with_a_secret(user("3000"));
        let (_, mcp) = session(&user, None);
        let (asking, asking_mcp) = launched(&user, &mcp, kind, "Do it.");
        idle(&user, &asking);
        unreadable(&user.path("work/app"));
        let question = json!({"question": "Is hunter2-hunter2 still the key?"});
        said_in_silence(&user, &asking_mcp, "ask", question);

        const REPLY: &str = "Fine, what is needed?";
        let (tool, reply) = match kind {
            "child" => ("agent_send", json!({"agent_id": asking, "message": REPLY})),
            _ => ("session_send", json!({"session": asking, "text": REPLY})),
        };
        let replied = mcp.call(tool, reply);
        assert!(!replied.error, "{}", replied.text);
        eventually("the reply read", || prompted(&user, REPLY));
        idle(&user, &asking);
        readable(&user.path("work/app"));

        eventually("its words told", || {
            prompted(&user, "Is [masked] still the key?")
        });
        nothing_in_clear(&user);
    }
}

#[test]
fn two_questions_asked_in_silence_are_each_asked_again_once() {
    let (user, _) = with_a_secret(user("3000"));
    let (_, mcp) = session(&user, None);
    let (child, child_mcp) = launched(&user, &mcp, "child", "HANG and ask");
    unreadable(&user.path("work/app"));
    for question in [
        "Is hunter2-hunter2 the key?",
        "Where is hunter2-hunter2 used?",
    ] {
        said_in_silence(&user, &child_mcp, "ask", json!({"question": question}));
    }

    readable(&user.path("work/app"));

    eventually("the first told", || prompted(&user, "Is [masked] the key?"));
    eventually("the second told", || {
        prompted(&user, "Where is [masked] used?")
    });
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let asked = store.last_agent_events(&child, "agent.asked", 50).unwrap();
    assert_eq!(asked.len(), 4, "{asked:?}");
    nothing_in_clear(&user);
}

/// An agent told `TELL` says the secret in its turn, and one told `TELL and die` dies of it.
fn says_the_secret(user: &User) {
    user.fake_script(json!({"turns": [
        {"when": "TELL and die", "do": [{"say": SAID}, {"die": 3}]},
        {"when": "TELL", "do": [{"say": SAID}]},
        {"when": "HANG", "do": [{"hang": true}]}
    ]}));
}

/// What `agent_status` answers `mcp`'s agent with `args`.
fn status(mcp: &Mcp, args: Value) -> String {
    let said = mcp.call("agent_status", args);
    assert!(!said.error, "{}", said.text);
    said.text
}

#[test]
fn the_last_messages_of_a_child_that_failed_show_no_secret_of_its_place() {
    let (user, _) = with_a_secret(user("3000"));
    says_the_secret(&user);
    let (_, mcp) = session(&user, None);
    let launch = json!({"kind": "child", "title": "Another", "brief": "TELL and die"});
    let launched = mcp.call("agent_launch", launch);
    assert!(!launched.error, "{}", launched.text);

    // It dies in each turn it is given again, until it fails.
    eventually("its parent told", || {
        prompted(&user, "[flottille:child-failed]")
    });

    assert!(prompted(&user, "Its last messages:"));
    assert!(prompted(&user, SHOWN));
    nothing_in_clear(&user);
}

#[test]
fn the_last_messages_of_a_child_that_failed_in_a_silent_place_are_said_to_wait() {
    let (user, _) = with_a_secret(user("3000"));
    says_the_secret(&user);
    let (_, mcp) = session(&user, None);
    let (child, _) = launched(&user, &mcp, "child", "Do it.");
    idle(&user, &child);
    unreadable(&user.path("work/app"));

    let die = json!({"agent_id": child, "message": "TELL and die"});
    let sent = mcp.call("agent_send", die);
    assert!(!sent.error, "{}", sent.text);

    eventually("its parent told", || {
        prompted(&user, "[flottille:child-failed]")
    });
    assert!(prompted(&user, "Its last messages cannot be shown yet"));
    assert!(!prompted(&user, "The disk is gone"));
    nothing_in_clear(&user);
    // Where it is told to read them.
    readable(&user.path("work/app"));
    let shown = status(&mcp, json!({"agent_id": child}));
    assert!(shown.contains(SHOWN), "{shown}");
}

#[test]
fn agent_status_shows_no_secret_of_the_child_s_place() {
    let (user, hangs) = with_a_secret(user("20000"));
    says_the_secret(&user);
    let (_, mcp) = session(&user, None);
    let (child, _) = launched(&user, &mcp, "child", "TELL");
    let asks = [
        json!({"agent_id": child}),
        json!({"detail": "full"}),
        json!({"agent_id": child, "action": "conversation"}),
    ];
    // The end of a reply is held back until its turn ends.
    eventually("its message", || {
        status(&mcp, asks[0].clone()).contains("the key was")
    });
    let shown = |what: &str| {
        for ask in &asks {
            let said = status(&mcp, ask.clone());
            assert!(said.contains(what), "{ask}: {said}");
            assert!(!said.contains(SECRET), "{ask}: {said}");
            assert_eq!(what == SHOWN, said.contains("The disk is gone"), "{said}");
        }
    };

    shown(SHOWN);

    // A file that cannot be read, then a place that does not answer: said so at once, and the words
    // are there at a later call.
    unreadable(&user.path("work/app"));
    shown("cannot be shown yet");
    readable(&user.path("work/app"));
    shown(SHOWN);
    never_answers(&hangs);
    let asked = Instant::now();
    shown("cannot be shown yet");
    assert!(asked.elapsed() < Duration::from_secs(15), "it waited");
    answers_again(&hangs);
    eventually("its words again", || {
        status(&mcp, asks[0].clone()).contains(SHOWN)
    });
}

/// The recorder cuts a message at 2,000 characters and knows nothing of the `.env` of its place.
#[test]
fn a_secret_across_the_cut_of_a_long_message_is_masked() {
    let (user, _) = with_a_secret(user("3000"));
    let long = format!("{}{SECRET}{}", "word ".repeat(399), " and more".repeat(100));
    user.fake_script(json!({"turns": [{"when": "TELL", "do": [{"say": long}]}]}));
    let (_, mcp) = session(&user, None);
    let (child, _) = launched(&user, &mcp, "child", "TELL");
    idle(&user, &child);
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let pieces: Vec<String> = store
        .agent_events(&child, 0, 1_000)
        .unwrap()
        .into_iter()
        .filter(|event| event.name == "agent.message")
        .map(|event| event.data["text"].as_str().unwrap().to_owned())
        .collect();
    // It says `ok` too, reminded that it gave no report.
    assert!(pieces.concat().starts_with(&long), "{pieces:?}");
    assert!(!pieces.iter().any(|piece| piece.contains(SECRET)));

    let page = status(&mcp, json!({"agent_id": child, "action": "conversation"}));

    let said: String = page
        .lines()
        .filter_map(|line| Some(line.split_once(" said: ")?.1))
        .collect();
    assert!(
        said.starts_with(&long.replace(SECRET, "[masked]")),
        "{said}"
    );
    assert!(!page.contains("hunte"), "{page}");
}

/// The end of what the session said so far may be the start of a secret of its place, which the
/// recorder does not know: it waits, whichever way the session is read.
#[test]
fn session_read_holds_back_what_may_start_a_secret_of_its_place() {
    let (user, _) = with_a_secret(user("3000"));
    let words: Vec<String> = (0..60).map(|n| format!("alpha{n}")).collect();
    let phrase = words.join(" ");
    std::fs::write(user.path("work/app/.env"), format!("WHERE={phrase}\n")).unwrap();
    let start = words[..50].join(" ");
    user.fake_script(json!({"turns": [{"when": "TELL", "do": [
        {"say": "Good morning to you. ".repeat(10)}, {"say": format!("{start} ")}, {"hang": true}
    ]}]}));
    let (said, _) = session(&user, None);
    let (_, mcp) = session(&user, None);
    user.call("agent.send", json!({"agent": said, "message": "TELL"}))
        .unwrap();
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    eventually("the start of the secret recorded", || {
        let events = store.last_agent_events(&said, "agent.message", 50).unwrap();
        events
            .iter()
            .any(|event| event.data["text"].to_string().contains("alpha1"))
    });

    for args in [
        json!({"session": said}),
        json!({"session": said, "since": "2020-01-01"}),
    ] {
        let read = mcp.call("session_read", args.clone());
        assert!(!read.error, "{}", read.text);
        assert!(read.text.contains("Good morning"), "{args}: {}", read.text);
        assert!(!read.text.contains("alpha"), "{args}: {}", read.text);
    }
}

#[test]
fn a_last_event_that_cannot_be_read_hides_no_conversation() {
    let (user, _) = with_a_secret(user("3000"));
    says_the_secret(&user);
    let (_, mcp) = session(&user, None);
    let (child, _) = launched(&user, &mcp, "child", "TELL");
    let ask = json!({"agent_id": child, "action": "conversation"});
    eventually("its message", || status(&mcp, ask.clone()).contains(SHOWN));
    // Past its reminder: it says no more by itself.
    eventually("its two turns", || {
        status(&mcp, ask.clone()).matches("turn ended").count() == 2
    });
    idle(&user, &child);
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(5)).unwrap();
    let broken = store
        .execute(
            "UPDATE events SET data = '{' WHERE seq = \
             (SELECT max(seq) FROM agent_events WHERE agent = ?1)",
            [&child],
        )
        .unwrap();
    assert_eq!(broken, 1);

    let read = status(&mcp, ask);

    assert!(read.contains(SHOWN), "{read}");
}

#[test]
fn session_read_shows_no_secret_of_a_place_whose_secrets_cannot_be_read() {
    let (user, _) = with_a_secret(user("3000"));
    says_the_secret(&user);
    let (said, _) = session(&user, None);
    user.call("agent.send", json!({"agent": said, "message": "TELL"}))
        .unwrap();
    let (_, mcp) = session(&user, None);
    let read = || mcp.call("session_read", json!({"session": said}));
    eventually("its message", || read().text.contains("the key was"));
    assert!(read().text.contains(SHOWN), "{}", read().text);

    unreadable(&user.path("work/app"));

    let refused = read();
    assert!(refused.error, "{}", refused.text);
    let why = "cannot be shown yet";
    assert!(refused.text.contains(why), "{}", refused.text);
    assert!(!refused.text.contains("The disk is gone"));
    readable(&user.path("work/app"));
    assert!(read().text.contains(SHOWN), "{}", read().text);
}

#[test]
fn the_outside_server_shows_no_secret_of_an_agent_s_place() {
    let (user, hangs) = with_a_secret(user("20000"));
    says_the_secret(&user);
    let (id, _) = session(&user, None);
    user.call("agent.send", json!({"agent": id, "message": "TELL"}))
        .unwrap();
    let outside = Mcp::pilot(&user);
    let asks = [
        ("agent_status", json!({"agent_id": id})),
        ("agent_status", json!({})),
        ("agent_read", json!({"agent_id": id})),
    ];
    let read = |(tool, args): &(&str, Value)| {
        let said = outside.call(tool, args.clone());
        assert!(!said.error, "{tool} {args}: {}", said.text);
        said.text
    };
    eventually("its message", || read(&asks[0]).contains("the key was"));
    let shown = |what: &str| {
        for ask in &asks {
            let said = read(ask);
            assert!(said.contains(what), "{ask:?}: {said}");
            assert!(!said.contains(SECRET), "{ask:?}: {said}");
            assert_eq!(what == SHOWN, said.contains("The disk is gone"), "{said}");
            assert!(said.contains(&id), "{ask:?}: {said}");
        }
        // The user's own clients show them what they said, whatever its place does.
        let named = json!({"agent": id});
        for (method, args) in [
            ("agent.status", &named),
            ("agent.read", &named),
            ("agent.trees", &json!({})),
        ] {
            let said = user.call(method, args.clone()).unwrap().to_string();
            assert!(said.contains(SAID), "{method}: {said}");
        }
        let printed = user.run(&["agent", "read", &id]);
        let printed = String::from_utf8_lossy(&printed.stdout).into_owned();
        assert!(printed.contains(SAID), "{printed}");
    };

    shown(SHOWN);
    // A title may hold one too: the list of the agents is masked as well.
    let title = json!({"agent": id, "title": format!("Rotate {SECRET}")});
    user.call("agent.rename", title).unwrap();
    for args in [json!({}), json!({"agent_id": id})] {
        let listed = read(&("agents_list", args));
        assert!(listed.contains("Rotate [masked]"), "{listed}");
        assert!(!listed.contains(SECRET), "{listed}");
    }

    unreadable(&user.path("work/app"));
    shown("cannot be shown yet");
    for args in [json!({}), json!({"agent_id": id})] {
        let listed = read(&("agents_list", args));
        assert!(listed.contains("cannot be shown yet"), "{listed}");
        assert!(listed.contains(&id), "{listed}");
    }
    readable(&user.path("work/app"));
    shown(SHOWN);
    never_answers(&hangs);
    let asked = Instant::now();
    shown("cannot be shown yet");
    assert!(asked.elapsed() < Duration::from_secs(15), "it waited");
    answers_again(&hangs);
    eventually("its words again", || read(&asks[0]).contains(SHOWN));
}

#[test]
fn the_events_the_outside_server_gives_show_none_of_an_agent_s_words() {
    let (user, _) = with_a_secret(user("3000"));
    says_the_secret(&user);
    let (id, _) = session(&user, None);
    user.call("agent.send", json!({"agent": id, "message": "TELL"}))
        .unwrap();
    let outside = Mcp::pilot(&user);
    let read = json!({"agent_id": id});
    eventually("its message", || {
        outside
            .call("agent_read", read.clone())
            .text
            .contains(SHOWN)
    });

    let mut all = String::new();
    let mut after = 0;
    loop {
        let page = outside.call("events_since", json!({"after": after}));
        assert!(!page.error, "{}", page.text);
        all.push_str(&page.text);
        let Some((_, next)) = page
            .text
            .split_once("More events follow: events_since {\"after\": ")
        else {
            break;
        };
        after = next.trim_end_matches('}').parse().unwrap();
    }

    let said = all.lines().find(|line| line.contains(" agent.message "));
    let said = said.expect("the event of its message");
    assert!(said.contains(&id), "{said}");
    assert!(said.contains("agent_read"), "{said}");
    assert!(!all.contains("hunter2"), "{all}");
    assert!(!all.contains("The disk is gone"), "{all}");
    // The user's own watch gives them what was said.
    let shown = user.call("agent.read", json!({"agent": id})).unwrap();
    assert!(shown["lines"].to_string().contains(SAID), "{shown}");
}

#[test]
fn what_was_written_in_a_workspace_removed_since_is_never_given_to_the_memory_s_model() {
    let (user, _) = with_a_secret(user("3000"));
    let app = user.path("work/app");
    std::fs::write(app.join(".env"), "WHERE=another-value\n").unwrap();
    std::fs::write(app.join(".git/info/exclude"), ".env\n").unwrap();
    std::fs::create_dir_all(user.path("config/flottille")).unwrap();
    std::fs::write(
        user.path("config/flottille/memory.toml"),
        "[writer]\nprovider = \"claude\"\n",
    )
    .unwrap();
    let memory = |arguments: Value| json!({"mcp": {"tool": "memory", "arguments": arguments}});
    let drops = |note: &str| {
        let drop = json!({"action": "drop", "notes": [note], "why": "a test's note"});
        json!({"when": format!("{note} ·"), "do": [memory(drop)]})
    };
    let note = json!({"action": "note", "text": "Exports are kept"});
    user.fake_script(json!({"turns": [
        drops("N-1"), drops("N-2"), {"when": "NOTE", "do": [memory(note), {"say": "ok"}]}
    ]}));
    let made = json!({"project": "app", "name": "logo", "offline": true});
    let made = user.call("workspace.create", made).unwrap();
    let named = json!({"project": "app", "name": "logo"});
    eventually("the workspace ready", || {
        user.call("workspace.show", named.clone()).unwrap()["state"] == "ready"
    });
    readable(&PathBuf::from(made["folder"].as_str().unwrap()));
    let (id, mcp) = session(&user, Some("logo"));
    let send = |message: &str| {
        user.call("agent.send", json!({"agent": id, "message": message}))
            .unwrap();
        eventually("its turn", || prompted(&user, message));
        idle(&user, &id);
    };
    send(&format!("Sign the export with {SECRET}"));

    // Its agent removes it, and goes on in the project's folder.
    let removed = mcp.call("workspace", json!({"action": "remove"}));
    assert!(!removed.error, "{}", removed.text);
    eventually("the move", || {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        shown["agent"]["workspace"].is_null()
    });

    for (at, message) in ["NOTE the first export", "NOTE the second export"]
        .into_iter()
        .enumerate()
    {
        send(message);
        let batches = || -> Vec<String> {
            let prompts = user.received_requests("session/prompt");
            let prompts = prompts
                .iter()
                .map(|asked| asked["params"]["prompt"].to_string());
            prompts
                .filter(|text| text.contains("<memory_notes>"))
                .collect()
        };
        eventually("its notes filed", || {
            let waiting = user.call("memory.notes", json!({})).unwrap();
            batches().len() == at + 1 && waiting["notes"].as_array().unwrap().is_empty()
        });
        let given = batches().pop().unwrap();
        assert!(given.contains(message), "{given}");
        assert!(!given.contains(SECRET), "{given}");
        // Said to the first alone: it was let go with it.
        assert_eq!(
            given.contains("not shown: the workspace"),
            at == 0,
            "{given}"
        );
    }
}

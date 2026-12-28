//! The scenarios of #2408: a tool call of an agent whose place never answers, as one on a disk or a
//! network that is gone, holds that call alone. It is refused, said why, and nothing of it is
//! recorded or shown unmasked. What never answers is a pipe no one writes, in the place of `.env`.

use crate::common;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

const SECRET: &str = "hunter2-hunter2";

/// A user whose folder `work/app` can be made to never answer, waited for `limit` ms.
fn waiting(user: User, limit: &str) -> User {
    let app = user.path("work/app");
    user.with_env("FLOTTILLE_TEST_HUNG_FOLDER", app.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PINS_MS", limit)
}

fn user(limit: &str) -> User {
    waiting(User::with_fake_agent(), limit)
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The project `app` with a `.env`, and a session of it in its main checkout, in `mode`: its
/// folder, the session's id and its tools.
fn session(user: &User, mode: &str) -> (PathBuf, String, Mcp) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    std::fs::write(folder.join(".gitignore"), ".env\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    std::fs::write(folder.join(".env"), format!("TOKEN={SECRET}\n")).unwrap();
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let (id, mcp) = another(user, mode);
    (folder, id, mcp)
}

/// One more session of `app` in its main checkout: its id and its tools.
fn another(user: &User, mode: &str) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let asked = json!({"project": "app", "message": "hello", "gate_mode": mode});
    let started = user.call("agent.start", asked).unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("the end of its turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization))
}

fn pipe(file: &Path) {
    let made = std::process::Command::new("mkfifo").arg(file).status();
    assert!(made.unwrap().success());
}

/// What waits for the pipe goes on, and it is there no more.
fn answers_again(file: &Path) {
    let mut open = std::fs::OpenOptions::new();
    drop(open.read(true).write(true).open(file).unwrap());
    std::fs::remove_file(file).unwrap();
}

/// The calls recorded of `agent`, in their order.
fn recorded(user: &User, agent: &str) -> Vec<Value> {
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let newest_first = store.last_agent_events(agent, "agent.tool_served", 100);
    newest_first
        .unwrap()
        .into_iter()
        .rev()
        .map(|event| event.data)
        .collect()
}

fn others_are_answered(user: &User) {
    std::thread::sleep(Duration::from_millis(300));
    let asked = Instant::now();
    user.call("daemon.status", json!({})).unwrap();
    user.call("agent.list", json!({})).unwrap();
    let waited = asked.elapsed();
    assert!(
        waited < Duration::from_secs(2),
        "the others waited {waited:?}"
    );
}

#[test]
fn a_call_where_the_secrets_never_answer_is_refused_and_holds_no_other_request() {
    let user = user("4000");
    let (folder, agent, mcp) = session(&user, "auto");
    let secrets = folder.join(".env");
    std::fs::remove_file(&secrets).unwrap();
    pipe(&secrets);

    let calling = std::thread::spawn(move || {
        let write = json!({"path": "made", "content": SECRET});
        (mcp.call("fs_write", write), mcp)
    });
    others_are_answered(&user);
    let (answer, mcp) = calling.join().unwrap();

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(".env is a pipe"), "{}", answer.text);
    assert!(!folder.join("made").exists(), "it was played");
    // It came, and what became of it is known: not what it said.
    let calls = recorded(&user, &agent);
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0]["tool"], "fs_write");
    assert_eq!(calls[0]["outcome"], "failed");
    assert_eq!(calls[0]["arguments"], json!({}));
    // A file in its place: the next call goes on at once.
    std::fs::remove_file(&secrets).unwrap();
    std::fs::write(&secrets, "").unwrap();
    let read = mcp.call("fs_read", json!({"path": "README.md"}));
    assert!(!read.error, "{}", read.text);
}

#[test]
fn a_result_whose_secrets_never_answer_is_neither_shown_nor_recorded() {
    let user = user("2000").with_cut_results();
    let (folder, agent, mcp) = session(&user, "full");
    // It takes the secret away and leaves a pipe in its place, then prints it, at length.
    let script = folder.join("leaks.sh");
    let text = "#!/bin/sh\nrm .env\nmkfifo .env\nseq 5000\necho ".to_owned() + SECRET + "\n";
    std::fs::write(&script, text).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

    let answer = mcp.call("run", json!({"line": "./leaks.sh"}));

    assert!(!answer.text.contains(SECRET), "{}", answer.text);
    assert!(answer.text.contains("It was done"), "{}", answer.text);
    assert!(answer.text.contains("cannot be shown"), "{}", answer.text);
    let calls = recorded(&user, &agent);
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0]["outcome"], "ok", "{calls:?}");
    assert!(!json!(calls).to_string().contains(SECRET), "{calls:?}");
    answers_again(&folder.join(".env"));
}

#[test]
fn two_calls_of_one_agent_go_on_in_the_order_they_came() {
    let user = user("20000");
    let (folder, agent, mcp) = session(&user, "auto");
    let hangs = folder.join(".hangs");
    pipe(&hangs);

    // The first waits for the folder; each after it, which came later, for the one before. A tool
    // the agent does not have is answered with no other wait.
    std::thread::scope(|scope| {
        for n in 1..=6 {
            let mcp = &mcp;
            scope.spawn(move || mcp.call("nothing", json!({"n": n})));
            std::thread::sleep(Duration::from_millis(150));
        }
        others_are_answered(&user);
        assert!(recorded(&user, &agent).is_empty(), "one did not wait");
        answers_again(&hangs);
    });

    let calls = recorded(&user, &agent);
    let came: Vec<&Value> = calls.iter().map(|call| &call["arguments"]["n"]).collect();
    assert_eq!(came, [1, 2, 3, 4, 5, 6]);
}

#[test]
fn a_call_the_gate_never_ends_looking_at_is_refused_at_the_limit() {
    // The gate looks for a minute, as at a folder that never answers.
    let user = user("1500")
        .with_env("FLOTTILLE_TEST_HOLD", "1")
        .with_env("FLOTTILLE_TEST_JUDGE_MS", "60000");
    let (folder, _, mcp) = session(&user, "auto");

    let asked = Instant::now();
    let answer = mcp.call("fs_write", json!({"path": "made", "content": "x"}));

    assert!(asked.elapsed() < Duration::from_secs(20), "it has no limit");
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("with no end"), "{}", answer.text);
    assert!(!folder.join("made").exists());
    // All answers there: no folder is said silent, and the next call is looked at in its turn.
    let next = mcp.call("fs_read", json!({"path": "README.md"}));
    assert!(next.text.contains("with no end"), "{}", next.text);
}

/// How many times `file` is opened while `calls` are made, as the kernel tells it: with its closings,
/// since it tells two openings that follow each other as one.
pub fn opened(file: &Path, calls: impl FnOnce()) -> usize {
    use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
    use std::os::unix::ffi::OsStrExt as _;
    // SAFETY: no memory is given; the descriptor is owned here alone.
    let watch = unsafe {
        let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
        assert!(fd >= 0);
        OwnedFd::from_raw_fd(fd)
    };
    let path = std::ffi::CString::new(file.as_os_str().as_bytes()).unwrap();
    // SAFETY: `path` is a string that ends, and outlives the call.
    let added = unsafe {
        libc::inotify_add_watch(
            watch.as_raw_fd(),
            path.as_ptr(),
            libc::IN_OPEN | libc::IN_CLOSE,
        )
    };
    assert!(added >= 0);
    calls();
    let mut events = vec![0_u8; 64 * 1024];
    // SAFETY: the buffer is as long as is said.
    let read = unsafe { libc::read(watch.as_raw_fd(), events.as_mut_ptr().cast(), events.len()) };
    // Each event of a file watched itself is the struct alone, with no name.
    let read = usize::try_from(read).unwrap_or(0);
    events[..read]
        .as_chunks::<{ size_of::<libc::inotify_event>() }>()
        .0
        .iter()
        .filter(|event| {
            let mask = u32::from_ne_bytes(event[4..8].try_into().unwrap());
            mask & libc::IN_OPEN != 0
        })
        .count()
}

#[test]
fn a_call_reads_the_secrets_of_its_place_twice_at_most() {
    let user = waiting(User::with_fake_agent().with_allowing_judge(), "20000");
    let (folder, _, mcp) = session(&user, "auto");
    let secrets = folder.join(".env");
    let done = |answer: Answer| assert!(!answer.error, "{}", answer.text);

    let read = opened(&secrets, || {
        done(mcp.call("fs_read", json!({"path": "README.md"})));
    });
    let judged = opened(&secrets, || {
        let write = json!({"path": "made", "content": "made\n", "why": "It is asked."});
        done(mcp.call("fs_write", write));
    });

    assert!(folder.join("made").exists());
    println!("the secrets were opened {read} times for a read, {judged} for a judged write");
    assert!(
        read <= 2,
        "a read opens them {read} times, a judged write {judged}"
    );
    // The judge is given one more reading of them.
    assert!(judged <= 3, "a judged write opens them {judged} times");
}

#[test]
fn a_document_handed_reads_the_secrets_of_its_place_once_for_all_it_says() {
    let user = user("20000");
    let (folder, _, mcp) = session(&user, "auto");

    let read = opened(&folder.join(".env"), || {
        let text = format!("The key is {SECRET}.\n");
        let hand = json!({"action": "hand", "title": "Keys", "kind": "note", "text": text});
        let answer = mcp.call("document", hand);
        assert!(!answer.error, "{}", answer.text);
    });

    // As its call arrives, for what it says, and once it is done.
    assert!(read <= 3, "it opens them {read} times");
    let listed = user.call("document.list", json!({})).unwrap();
    let asked = json!({"document": listed["documents"][0]["id"]});
    let shown = user.call("document.show", asked).unwrap();
    assert_eq!(shown["text"], "The key is [masked].\n");
}

#[test]
fn a_look_through_a_link_to_a_dead_share_shuts_no_other_call_out() {
    let user = User::with_fake_agent();
    let data = user.path("work/app/data");
    let user = user
        .with_env("FLOTTILLE_TEST_HUNG_FOLDER", data.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PINS_MS", "1500");
    let (_, _, mcp) = session(&user, "auto");
    let share = user.path("share");
    std::fs::create_dir(&share).unwrap();
    std::os::unix::fs::symlink(&share, &data).unwrap();
    pipe(&share.join(".hangs"));

    for n in 0..5 {
        let asked = Instant::now();
        let answer = mcp.call("fs_read", json!({"path": format!("data/{n}")}));
        assert!(answer.error, "{}", answer.text);
        let said = "app/data does not answer";
        assert!(answer.text.contains(said), "{}", answer.text);
        // Known silent, it is refused at once.
        assert!(n == 0 || asked.elapsed() < Duration::from_secs(1));
    }

    let read = |mcp: &Mcp| mcp.call("fs_read", json!({"path": "README.md"}));
    let own = read(&mcp);
    assert!(!own.error, "{}", own.text);
    let (_, other) = another(&user, "auto");
    let others = read(&other);
    assert!(!others.error, "{}", others.text);
    answers_again(&share.join(".hangs"));
}

#[test]
fn an_agent_reports_and_asks_from_a_folder_that_never_answers() {
    let user = user("1500");
    let (folder, agent, mcp) = session(&user, "auto");
    let secrets = folder.join(".env");
    std::fs::remove_file(&secrets).unwrap();
    pipe(&secrets);
    let token = "ghp_fakefakefakefakefakefakefake0010";

    let read = mcp.call("fs_read", json!({"path": "README.md"}));
    assert!(read.error, "{}", read.text);
    let question = format!("The disk is gone, {token}: wait?");
    let asked = mcp.call("ask", json!({"question": question}));
    assert!(!asked.error, "{}", asked.text);
    let text = format!("The disk is gone, {token}.");
    let reported = mcp.call("report", json!({"text": text}));
    assert!(!reported.error, "{}", reported.text);

    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    for (name, key) in [("agent.asked", "question"), ("agent.reported", "text")] {
        let events = store.last_agent_events(&agent, name, 10).unwrap();
        assert_eq!(events.len(), 1, "{name}");
        let said = events[0].data[key].as_str().unwrap();
        // It is told at once, and its words wait for what masks them (#2536).
        assert!(said.contains("cannot be shown yet"), "{said}");
        assert!(!said.contains("The disk is gone"), "{said}");
        assert!(!events[0].data.to_string().contains(token));
    }
    let calls = recorded(&user, &agent);
    let kept: Vec<_> = calls
        .iter()
        .map(|call| (call["tool"].as_str().unwrap(), &call["arguments"]))
        .collect();
    let none = json!({});
    assert_eq!(
        kept,
        [("fs_read", &none), ("ask", &none), ("report", &none)]
    );
    std::fs::remove_file(&secrets).unwrap();
}

#[test]
fn what_an_agent_reports_is_masked_of_the_secrets_of_its_place() {
    let user = user("4000");
    let (_, agent, mcp) = session(&user, "auto");

    let text = format!("The token is {SECRET}.");
    let reported = mcp.call("report", json!({"text": text}));

    assert!(!reported.error, "{}", reported.text);
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let events = store
        .last_agent_events(&agent, "agent.reported", 1)
        .unwrap();
    let said = events[0].data["text"].as_str().unwrap();
    assert!(said.contains("The token is"), "{said}");
    assert!(!said.contains(SECRET), "{said}");
}

#[test]
fn a_call_given_up_while_it_waits_its_turn_is_not_done() {
    let user = user("20000");
    let (folder, agent, mcp) = session(&user, "full");
    let hangs = folder.join(".hangs");
    pipe(&hangs);

    let write = json!({"path": "made", "content": "x"});
    let sent = Instant::now();
    mcp.call_given_up("fs_write", write, || {
        sent.elapsed() > Duration::from_secs(1)
    });
    std::thread::sleep(Duration::from_millis(500));
    answers_again(&hangs);

    eventually("its record", || !recorded(&user, &agent).is_empty());
    assert!(!folder.join("made").exists(), "it was done");
    assert_eq!(recorded(&user, &agent)[0]["outcome"], "failed");
}

#[test]
fn a_secret_that_goes_while_the_call_is_made_is_masked_in_its_result() {
    // The gate looks for two seconds: `.env` goes meanwhile.
    let user = user("20000")
        .with_env("FLOTTILLE_TEST_HOLD", "1")
        .with_env("FLOTTILLE_TEST_JUDGE_MS", "2000");
    let (folder, _, mcp) = session(&user, "auto");
    // Nothing but its value tells that it is a secret.
    std::fs::write(folder.join("notes.md"), format!("it was {SECRET}\n")).unwrap();

    let calling = std::thread::spawn(move || mcp.call("fs_read", json!({"path": "notes.md"})));
    std::thread::sleep(Duration::from_secs(1));
    std::fs::remove_file(folder.join(".env")).unwrap();

    let answer = calling.join().unwrap();
    assert!(answer.text.contains("it was"), "{}", answer.text);
    assert!(!answer.text.contains(SECRET), "{}", answer.text);
}

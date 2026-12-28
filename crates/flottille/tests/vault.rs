//! The vault (`docs/vault.md`, #382): the user's secrets, kept by the keyring, that agents use
//! and never see. Against the real daemon with the fake ACP agent and the in-memory keyring the
//! tests' configuration chooses (`User::new`): the user's own keyring is never reached. No real
//! agent ever runs here.

use crate::common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// The secret set in the vault, which nothing may give back.
const SECRET: &str = "v4ult-s3cret-for-jira";

/// A project `name` over a throwaway repository with one commit.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The entry `jira`, of every project, with all its metadata.
fn set_jira(user: &User) -> Value {
    user.call(
        "vault.set",
        json!({"name": "jira", "secret": SECRET, "description": "Logs time on Jira",
            "url": "https://tracker.example.com", "username": "dev@example.com"}),
    )
    .unwrap()
}

/// Starts an agent of `project` with a first message and waits for its first turn's end: its
/// id.
fn agent(user: &User, project: &str, message: &str) -> String {
    let answer = user
        .call("agent.run", json!({"project": project, "message": message}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let after = answer["after"].as_u64().unwrap();
    let of = id.clone();
    user.watch(&["--after", &after.to_string()])
        .until(|e| e["data"]["agent"] == of.as_str() && e["name"] == "agent.turn_ended");
    id
}

/// Every file under `dir` holding `needle`, as a path.
fn files_holding(dir: &Path, needle: &str) -> Vec<String> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_holding(&path, needle));
        } else if let Ok(bytes) = std::fs::read(&path)
            && bytes
                .windows(needle.len())
                .any(|window| window == needle.as_bytes())
        {
            found.push(path.display().to_string());
        }
    }
    found
}

#[test]
fn vault_list_shows_metadata_only() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "start", "do": [{"say": "ready"}]}]}));
    project(&user, "app");
    let set = set_jira(&user);
    assert_eq!(set["name"], "jira");

    let listed = user.call("vault.list", json!({})).unwrap();
    assert_eq!(
        listed["entries"],
        json!([{"name": "jira", "description": "Logs time on Jira",
            "url": "https://tracker.example.com", "urls": ["https://tracker.example.com"],
            "username": "dev@example.com", "project": null, "for": null, "uses": [],
            "shared_from": null, "group": null, "every_project_only": false}]),
        "{listed}"
    );

    // An agent lists the same metadata with its tool, and nothing more.
    agent(&user, "app", "start");
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);
    assert!(mcp.names().iter().any(|name| name == "vault"), "listed");
    let answer = mcp.call("vault", json!({"action": "list"}));
    assert!(!answer.error, "{}", answer.text);
    assert!(answer.text.contains("jira"), "{}", answer.text);
    assert!(answer.text.contains("Logs time on Jira"), "{}", answer.text);
    assert!(
        answer.text.contains("https://tracker.example.com"),
        "{}",
        answer.text
    );
    assert!(answer.text.contains("dev@example.com"));
    assert!(!answer.text.contains(SECRET), "{}", answer.text);
}

#[test]
fn a_secret_is_never_returned_by_any_client() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "start", "do": [{"say": "ready"}]}]}));
    project(&user, "app");
    let set = set_jira(&user);
    // Replaced: the answer of a replacement says no more than the first.
    let replaced = user
        .call(
            "vault.set",
            json!({"name": "jira", "secret": format!("{SECRET}-2"), "description": "Logs time"}),
        )
        .unwrap();
    let mut said = vec![set.to_string(), replaced.to_string()];

    // The methods.
    said.push(user.call("vault.list", json!({})).unwrap().to_string());
    said.push(
        user.call("vault.list", json!({"project": "app"}))
            .unwrap()
            .to_string(),
    );
    // A refusal that names a field of the call: its message never repeats the secret.
    for refused in [
        json!({"name": "other", "secret": SECRET, "project": "nowhere"}),
        json!({"name": "bad name!", "secret": SECRET}),
        json!({"name": "other", "secret": SECRET, "url": 7}),
        json!({"name": "other", "secret": 12345678}),
        json!({"name": "other", "secret": "short"}),
    ] {
        let (_, message) = user.call("vault.set", refused).unwrap_err();
        said.push(message);
    }
    // The command line, in words and in JSON.
    for args in [&["vault", "list"][..], &["vault", "list", "--json"]] {
        let output = user.run(args);
        assert!(output.status.success(), "{output:?}");
        said.push(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    // The events, every one since the first.
    let events = user.watch(&["--after", "0"]).within(Duration::from_secs(1));
    assert!(
        events.iter().any(|e| e["name"] == "vault.changed"),
        "{events:?}"
    );
    said.push(serde_json::to_string(&events).unwrap());
    // An agent's tool, whatever action it asks.
    agent(&user, "app", "start");
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);
    for asked in [
        json!({"action": "list"}),
        json!({"action": "show", "name": "jira"}),
        json!({"action": "get", "name": "jira"}),
        json!({"action": "list", "secret": true}),
    ] {
        said.push(mcp.call("vault", asked).text);
    }

    for text in &said {
        assert!(!text.contains(SECRET), "a secret came back: {text}");
    }
    // Nor is it written anywhere of Flottille's: its store, its log, its files.
    eventually("the store is written", || {
        user.path("state/flottille").join("flottille.db").exists()
    });
    for folder in ["state", "config", "data", "runtime", "home"] {
        let holding = files_holding(&user.path(folder), SECRET);
        assert!(holding.is_empty(), "{holding:?}");
    }
}

#[test]
fn a_project_entry_is_not_seen_by_another_project() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "start", "do": [{"say": "ready"}]}]}));
    project(&user, "app");
    project(&user, "other");
    user.call(
        "vault.set",
        json!({"name": "deploy", "secret": SECRET, "project": "app",
            "description": "The app's deploy key"}),
    )
    .unwrap();
    user.call(
        "vault.set",
        json!({"name": "shared", "secret": "an0ther-s3cret", "description": "For all"}),
    )
    .unwrap();

    let names = |listed: Value| -> Vec<String> {
        listed["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        names(user.call("vault.list", json!({"project": "app"})).unwrap()),
        ["deploy", "shared"]
    );
    assert_eq!(
        names(
            user.call("vault.list", json!({"project": "other"}))
                .unwrap()
        ),
        ["shared"]
    );

    // An agent of `other` lists only what every project sees.
    agent(&user, "other", "start");
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);
    let answer = mcp.call("vault", json!({"action": "list"}));
    assert!(answer.text.contains("shared"), "{}", answer.text);
    assert!(!answer.text.contains("deploy"), "{}", answer.text);

    // And an agent of `app`, both.
    agent(&user, "app", "start");
    let (url, authorization) = server_of(&user, 1);
    let mcp = Mcp::initialize(&url, &authorization);
    let answer = mcp.call("vault", json!({"action": "list"}));
    assert!(answer.text.contains("shared"), "{}", answer.text);
    assert!(answer.text.contains("deploy"), "{}", answer.text);
}

#[test]
fn a_secret_value_is_masked_in_what_is_stored() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "tell", "do": [{"say": format!("the jira token is {SECRET}, keep it")}]}
    ]}));
    project(&user, "app");
    set_jira(&user);

    let id = agent(&user, "app", "tell");

    let page = user
        .call("agent.read", json!({"agent": id, "after": 0}))
        .unwrap();
    let text = page.to_string();
    assert!(!text.contains(SECRET), "{text}");
    assert!(
        text.contains("the jira token is [masked], keep it"),
        "{text}"
    );
    let events = user.watch(&["--after", "0"]).within(Duration::from_secs(1));
    let events = serde_json::to_string(&events).unwrap();
    assert!(!events.contains(SECRET), "{events}");
    assert!(files_holding(&user.path("state"), SECRET).is_empty());

    user.call("vault.remove", json!({"name": "jira"})).unwrap();
    assert_eq!(
        user.call("vault.list", json!({})).unwrap()["entries"],
        json!([])
    );
}

#[test]
fn vault_set_reads_stdin_not_an_argument() {
    let user = User::new();

    // A secret given as an argument would be in the shell's history and the process list.
    let refused = user.run(&["vault", "set", "jira", SECRET]);
    assert!(!refused.status.success(), "{refused:?}");
    assert_eq!(
        user.call("vault.list", json!({})).unwrap()["entries"],
        json!([])
    );

    let output = user.run_with_input(
        &["vault", "set", "jira", "--description", "Logs time on Jira"],
        &format!("{SECRET}\n"),
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("jira"), "{stdout}");
    assert!(!stdout.contains(SECRET), "{stdout}");
    let listed = user.call("vault.list", json!({})).unwrap();
    assert_eq!(listed["entries"][0]["name"], "jira");
    assert_eq!(listed["entries"][0]["description"], "Logs time on Jira");

    // Nothing on stdin is refused, not kept empty.
    let empty = user.run_with_input(&["vault", "set", "empty"], "");
    assert!(!empty.status.success(), "{empty:?}");

    let removed = user.run(&["vault", "remove", "jira", "--json"]);
    assert!(removed.status.success(), "{removed:?}");
    assert_eq!(
        user.call("vault.list", json!({})).unwrap()["entries"],
        json!([])
    );
}

#[test]
fn a_secret_set_while_an_agent_runs_is_masked_in_what_it_says() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "tell", "do": [
            {"wait": 3000},
            {"say": format!("the jira token is {SECRET}, keep it")}
        ]}
    ]}));
    project(&user, "app");
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "tell"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let after = answer["after"].as_u64().unwrap();

    // The agent's process runs, its masking already made: the secret comes after it.
    let of = id.clone();
    user.watch(&["--after", &after.to_string()])
        .until(|e| e["data"]["agent"] == of.as_str() && e["name"] == "agent.prompted");
    set_jira(&user);
    let of = id.clone();
    user.watch(&["--after", &after.to_string()])
        .until(|e| e["data"]["agent"] == of.as_str() && e["name"] == "agent.turn_ended");

    let page = user
        .call("agent.read", json!({"agent": id, "after": 0}))
        .unwrap()
        .to_string();
    assert!(!page.contains(SECRET), "{page}");
    assert!(
        page.contains("the jira token is [masked], keep it"),
        "{page}"
    );
    let events = user.watch(&["--after", "0"]).within(Duration::from_secs(1));
    let changed = events
        .iter()
        .position(|e| e["name"] == "vault.changed")
        .unwrap();
    let said = events
        .iter()
        .rposition(|e| e["name"] == "agent.message")
        .unwrap();
    assert!(
        changed < said,
        "the secret was set before it was said: {events:?}"
    );
    let events = serde_json::to_string(&events).unwrap();
    assert!(!events.contains(SECRET), "{events}");
    assert!(files_holding(&user.path("state"), SECRET).is_empty());
}

#[test]
fn a_remove_the_locked_keyring_refuses_keeps_the_entry_to_try_again() {
    let user = User::new();
    set_jira(&user);
    let keyring = user.path("config/flottille/keyring.toml");
    std::fs::write(&keyring, "backend = \"memory\"\nlocked = true\n").unwrap();

    // The daemon says once, at its start, that its keyring is its memory.
    let log = std::fs::read_to_string(user.path("state/flottille/daemon.log")).unwrap();
    assert_eq!(
        log.matches("the vault's keyring is the daemon's memory")
            .count(),
        1,
        "{log}"
    );

    let (code, message) = user
        .call("vault.remove", json!({"name": "jira"}))
        .unwrap_err();
    assert_eq!(code, "unavailable");
    assert!(message.contains("locked"), "{message}");
    assert_eq!(
        listed_names(&user),
        ["jira"],
        "the entry stays, to be removed once the keyring is unlocked"
    );

    std::fs::write(&keyring, "backend = \"memory\"\n").unwrap();
    user.call("vault.remove", json!({"name": "jira"})).unwrap();
    assert!(listed_names(&user).is_empty());
}

/// The keyring's file, locked; `unlock` what its fake `Unlock` does: `"accepted"` plays the user
/// who unlocks it at the keyring's prompt, left out the user who dismisses it.
fn lock_the_keyring(user: &User, unlock: Option<&str>) -> std::path::PathBuf {
    let keyring = user.path("config/flottille/keyring.toml");
    let unlock = unlock
        .map(|said| format!("unlock = \"{said}\"\n"))
        .unwrap_or_default();
    std::fs::write(
        &keyring,
        format!("backend = \"memory\"\nlocked = true\n{unlock}"),
    )
    .unwrap();
    keyring
}

/// What a locked keyring answers (#2621): what the thing is, that it is locked, what to do.
const LOCKED_WORDS: &str = "your computer's password store is locked: open Flottille's window, \
    Settings, Vault, and save an entry there, which asks for the store's password; then try again";

/// What the window's own save says when its prompt was dismissed.
const STILL_LOCKED_WORDS: &str =
    "Your computer's password store is still locked. Save again and give its password.";

/// How many times the keyring was asked to unlock, as its file counts them.
fn unlocks_asked(keyring: &Path) -> i64 {
    std::fs::read_to_string(keyring)
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("unlocks_asked = "))
        .map_or(0, |count| count.parse().unwrap())
}

#[test]
fn a_save_to_a_locked_keyring_says_the_locked_sentence_not_the_dbus_error() {
    let user = User::new();
    let keyring = lock_the_keyring(&user, None);

    let (code, message) = user
        .call(
            "vault.set",
            json!({"name": "jira", "secret": SECRET, "unlock": true}),
        )
        .unwrap_err();
    assert_eq!(code, "unavailable");
    assert_eq!(message, STILL_LOCKED_WORDS);
    assert_eq!(unlocks_asked(&keyring), 1, "the user was asked once");
    assert!(listed_names(&user).is_empty(), "nothing is stored");
}

/// #2621: the words are for a user who does not know what a keyring is, passed on by a bot.
#[test]
fn a_locked_keyring_says_what_to_do() {
    let user = User::new();
    lock_the_keyring(&user, None);

    let (_, message) = user
        .call("vault.set", json!({"name": "jira", "secret": SECRET}))
        .unwrap_err();
    for says in [
        "password store",
        "locked",
        "window",
        "Settings",
        "Vault",
        "password",
    ] {
        assert!(message.contains(says), "{says}: {message}");
    }
    for never in [
        "keyring",
        "their session",
        "dbus",
        "D-Bus",
        "GNOME",
        "KDE",
        "KWallet",
    ] {
        assert!(!message.contains(never), "{never}: {message}");
    }
    assert!(
        !message.contains("ask the user"),
        "said to nobody in particular: {message}"
    );
}

/// #2621: the user in the window's own dialog is not told to open the window.
#[test]
fn a_dismissed_save_from_the_window_says_it_is_still_locked() {
    let user = User::new();
    lock_the_keyring(&user, None);

    let (_, message) = user
        .call(
            "vault.set",
            json!({"name": "jira", "secret": SECRET, "unlock": true}),
        )
        .unwrap_err();
    assert_eq!(message, STILL_LOCKED_WORDS);
    assert!(!message.contains("window"), "{message}");
}

/// #2621: `vault list` says once, above the entries, that their secrets cannot be read now and
/// why, to the window's call, the command line and an agent, and asks the keyring nothing.
#[test]
fn the_list_says_that_the_secrets_cannot_be_read() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "start", "do": [{"say": "ready"}]}]}));
    project(&user, "app");
    set_jira(&user);
    agent(&user, "app", "start");
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);

    // Unlocked: nothing is said.
    let listed = user.call("vault.list", json!({})).unwrap();
    assert!(listed.get("unreadable").is_none(), "{listed}");
    let output = user.run(&["vault", "list"]);
    assert!(!String::from_utf8_lossy(&output.stdout).contains("cannot be read"));

    let keyring = lock_the_keyring(&user, Some("accepted"));
    let asked = Instant::now();

    let listed = user.call("vault.list", json!({})).unwrap();
    assert_eq!(listed["unreadable"], LOCKED_WORDS, "{listed}");
    assert_eq!(
        listed["entries"][0]["name"], "jira",
        "the entries stay listed"
    );

    let output = user.run(&["vault", "list"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let said = stdout.find("cannot be read").expect(&stdout);
    assert!(
        said < stdout.find("jira").expect(&stdout),
        "above the entries: {stdout}"
    );
    assert_eq!(
        stdout.matches("cannot be read").count(),
        1,
        "said once: {stdout}"
    );
    assert!(stdout.contains("password store is locked"), "{stdout}");
    assert!(stdout.contains("Logs time on Jira"), "{stdout}");

    let answer = mcp.call("vault", json!({"action": "list"}));
    assert!(!answer.error, "{}", answer.text);
    let said = answer.text.find("cannot be read").expect(&answer.text);
    assert!(
        said < answer.text.find("jira").expect(&answer.text),
        "{}",
        answer.text
    );
    assert_eq!(
        answer.text.matches("cannot be read").count(),
        1,
        "{}",
        answer.text
    );
    assert!(
        answer.text.contains("password store is locked"),
        "{}",
        answer.text
    );
    assert!(!answer.text.contains(SECRET), "{}", answer.text);

    assert!(asked.elapsed() < Duration::from_secs(3), "answered at once");
    assert_eq!(
        unlocks_asked(&keyring),
        0,
        "the list asked no one for a password"
    );
}

#[test]
fn a_save_from_the_window_asks_the_keyring_to_unlock_and_goes_through_once_unlocked() {
    let user = User::new();
    let keyring = lock_the_keyring(&user, Some("accepted"));

    let saved = user
        .call(
            "vault.set",
            json!({"name": "jira", "secret": SECRET, "unlock": true}),
        )
        .unwrap();
    assert_eq!(saved["name"], "jira");
    assert_eq!(unlocks_asked(&keyring), 1, "asked once, then written once");
    assert_eq!(listed_names(&user), ["jira"]);
    // The secret is the keyring's now: the entry removes as any other.
    user.call("vault.remove", json!({"name": "jira"})).unwrap();
}

#[test]
fn an_agents_write_to_a_locked_keyring_is_answered_at_once_with_the_locked_sentence() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "start", "do": [{"say": "ready"}]}]}));
    project(&user, "app");
    // An entry the vault has: its tool is the agent's.
    set_jira(&user);
    let keyring = lock_the_keyring(&user, Some("accepted"));
    agent(&user, "app", "start");
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);

    // The agent's ask is held for the user, at once: it prompts no one.
    let asked = Instant::now();
    let answer = mcp.call(
        "vault",
        json!({"action": "ask", "name": "staging-login", "why": "to sign in to staging"}),
    );
    assert!(!answer.error, "{}", answer.text);
    // A write no user is in front of (a connection's sign-in keeping its tokens, a feature's
    // key, a share): it does not ask to unlock, and is answered the locked sentence at once.
    let (code, message) = user
        .call(
            "vault.set",
            json!({"name": "staging-login", "secret": SECRET}),
        )
        .unwrap_err();
    assert!(asked.elapsed() < Duration::from_secs(3), "answered at once");
    assert_eq!(code, "unavailable");
    assert_eq!(message, LOCKED_WORDS);
    assert_eq!(unlocks_asked(&keyring), 0, "no one was asked to unlock");
    assert_eq!(listed_names(&user), ["jira"]);
}

fn listed_names(user: &User) -> Vec<String> {
    user.call("vault.list", json!({})).unwrap()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn ctrl_c_at_the_secret_s_prompt_gives_the_terminal_its_echo_back() {
    use std::io::Read;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;

    let user = User::new();
    let (mut master, mut slave) = (0, 0);
    // SAFETY: openpty fills the two descriptors it opens.
    let opened = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    assert_eq!(opened, 0);
    // SAFETY: both were just opened and are owned here alone.
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    let echoes = || {
        // SAFETY: tcgetattr only reads the terminal's flags.
        let mut flags: libc::termios = unsafe { std::mem::zeroed() };
        assert_eq!(unsafe { libc::tcgetattr(slave_raw(&slave), &mut flags) }, 0);
        flags.c_lflag & libc::ECHO != 0
    };
    fn slave_raw(fd: &OwnedFd) -> i32 {
        use std::os::fd::AsRawFd;
        fd.as_raw_fd()
    }
    assert!(echoes());

    let mut command = user.command(&["vault", "set", "jira"]);
    command
        .stdin(Stdio::from(slave.try_clone().unwrap()))
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    // SAFETY: setsid and ioctl are async-signal-safe: the pty becomes the child's terminal, so
    // that ^C sends it SIGINT as a shell's terminal would.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let mut prompt = Vec::new();
    let mut byte = [0u8; 1];
    while !prompt.ends_with(b": ") {
        assert_eq!(stderr.read(&mut byte).unwrap(), 1, "the prompt");
        prompt.push(byte[0]);
    }
    eventually("the echo is off at the prompt", || !echoes());

    let mut master = std::fs::File::from(master);
    std::io::Write::write_all(&mut master, b"\x03").unwrap();
    let status = child.wait().unwrap();

    assert!(!status.success(), "{status:?}");
    assert!(
        echoes(),
        "the terminal echoes again once the command is interrupted"
    );
}

/// The project `app`'s tracker, a Jira site whose worklog names the vault entry `entry`.
fn worklog_names(user: &User, entry: &str) {
    let folder = user.path("work/app");
    user.git(
        &folder,
        &["remote", "add", "origin", "git@github.com:acme/app.git"],
    );
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}],
            "tracker": {"kind": "jira", "site": "example.atlassian.net", "projects": ["ABC"],
                "worklog_token": entry}}),
    )
    .unwrap();
}

#[test]
fn an_unbound_entry_works_as_before() {
    let user = User::with_fake_agent();
    project(&user, "app");
    worklog_names(&user, "jira");
    set_jira(&user);

    let listed = user.call("vault.list", json!({})).unwrap();
    assert_eq!(listed["entries"][0]["for"], Value::Null, "{listed}");
    // Named by a feature, it is removed without a word, as before.
    user.call("vault.remove", json!({"name": "jira"})).unwrap();
    assert!(listed_names(&user).is_empty());

    // An unknown use is refused rather than kept.
    let (_, refused) = user
        .call(
            "vault.set",
            json!({"name": "jira", "secret": SECRET, "for": "everything"}),
        )
        .unwrap_err();
    assert!(refused.contains("everything"), "{refused}");
    assert!(listed_names(&user).is_empty());
}

#[test]
fn setting_a_bound_entry_again_checks_its_binding() {
    let user = User::with_fake_agent();
    project(&user, "alpha");
    user.call(
        "vault.set",
        json!({"name": "almanac.oauth", "secret": SECRET, "for": "connection:almanac"}),
    )
    .unwrap();

    // Another project, without naming the use again: the binding is checked, not kept as is (the
    // OAuth tokens of a connection are given to its server, which serves every project).
    let (_, refused) = user
        .call(
            "vault.set",
            json!({"name": "almanac.oauth", "secret": SECRET, "project": "alpha"}),
        )
        .unwrap_err();
    assert!(refused.contains("the connection almanac"), "{refused}");
    let listed = user.call("vault.list", json!({})).unwrap();
    assert_eq!(listed["entries"][0]["project"], Value::Null, "{listed}");
}

#[test]
fn a_binding_to_an_impossible_connection_name_is_refused() {
    let user = User::with_fake_agent();
    for bound in [
        "connection:a:b",
        "connection:Foo",
        "connection:with-dash",
        "connection:",
    ] {
        let (_, refused) = user
            .call(
                "vault.set",
                json!({"name": "token", "secret": SECRET, "for": bound}),
            )
            .unwrap_err();
        assert!(refused.contains(bound), "{refused}");
    }
    assert!(listed_names(&user).is_empty());
    // A name a connection can have is kept.
    user.call(
        "vault.set",
        json!({"name": "token", "secret": SECRET, "for": "connection:almanac_2"}),
    )
    .unwrap();
    assert_eq!(listed_names(&user), ["token"]);
}

#[test]
fn the_cli_edits_an_entry_without_its_secret() {
    let user = User::new();
    set_jira(&user);

    // Nothing is given on the standard input: no secret is read, and the one kept stays.
    let output = user.run_with_input(
        &[
            "vault",
            "edit",
            "jira",
            "--url",
            "https://tracker.example.org",
        ],
        "",
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("jira"), "{stdout}");
    let listed = user.call("vault.list", json!({})).unwrap();
    assert_eq!(listed["entries"][0]["url"], "https://tracker.example.org");
    // What the flags did not name is kept as it was.
    assert_eq!(listed["entries"][0]["description"], "Logs time on Jira");
    assert_eq!(listed["entries"][0]["username"], "dev@example.com");

    // An entry that does not exist cannot be edited into being: it has no secret.
    let missing = user.run_with_input(
        &["vault", "edit", "nowhere", "--url", "https://a.example.com"],
        "",
    );
    assert!(!missing.status.success(), "{missing:?}");
    assert_eq!(listed_names(&user), ["jira"]);
}

#[test]
fn the_cli_edit_keeps_every_url_of_an_entry() {
    let user = User::new();
    let urls = json!([
        "https://dev.example.com/login",
        "https://staging.example.com/login"
    ]);
    user.call(
        "vault.set",
        json!({"name": "sso", "secret": SECRET, "url": urls}),
    )
    .unwrap();
    // A flag on another field leaves every URL as it was.
    let output = user.run_with_input(
        &["vault", "edit", "sso", "--description", "The test account"],
        "",
    );
    assert!(output.status.success(), "{output:?}");
    let listed = user.call("vault.list", json!({})).unwrap();
    assert_eq!(listed["entries"][0]["urls"], urls, "{listed}");
    assert_eq!(listed["entries"][0]["description"], "The test account");
}

#[test]
fn the_cli_gives_an_entry_back_to_every_project() {
    let user = User::new();
    project(&user, "app");
    set_jira(&user);
    let bound = user.run_with_input(&["vault", "edit", "jira", "--project", "app"], "");
    assert!(bound.status.success(), "{bound:?}");
    assert_eq!(
        user.call("vault.list", json!({})).unwrap()["entries"][0]["project"],
        "app"
    );

    // An empty project is every project's: the entry is given back, not refused.
    let given_back = user.run_with_input(&["vault", "edit", "jira", "--project", ""], "");
    assert!(given_back.status.success(), "{given_back:?}");
    let listed = user.call("vault.list", json!({})).unwrap();
    assert!(listed["entries"][0]["project"].is_null(), "{listed}");
    assert_eq!(listed["entries"][0]["description"], "Logs time on Jira");
}

/// #1935: the CLI's list says every URL of an entry and its group, as the agent's list does.
#[test]
fn vault_list_shows_every_url_and_the_group() {
    let user = User::new();
    user.call(
        "vault.set",
        json!({"name": "sso", "secret": SECRET, "group": "Dev SSO",
            "url": ["https://dev.example.com/login", "https://staging.example.com/login"]}),
    )
    .unwrap();

    let output = user.run(&["vault", "list"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    for says in [
        "https://dev.example.com/login",
        "https://staging.example.com/login",
        "group Dev SSO",
    ] {
        assert!(stdout.contains(says), "{says}: {stdout}");
    }
}

/// #1935: the CLI renames an entry, adds a URL to it, and merges two, never asking a secret.
#[test]
fn the_cli_renames_adds_a_url_and_merges_without_a_secret() {
    let user = User::new();
    user.call(
        "vault.set",
        json!({"name": "sso", "secret": SECRET, "url": "https://dev.example.com/login"}),
    )
    .unwrap();
    user.call(
        "vault.set",
        json!({"name": "sso-staging", "secret": SECRET, "group": "Dev SSO",
            "url": "https://staging.example.com/login"}),
    )
    .unwrap();

    let renamed = user.run_with_input(
        &[
            "vault",
            "edit",
            "sso",
            "--rename",
            "dev-sso",
            "--add-url",
            "https://qa.example.com/login",
        ],
        "",
    );
    assert!(renamed.status.success(), "{renamed:?}");
    assert_eq!(listed_names(&user), ["dev-sso", "sso-staging"]);
    let listed = user.call("vault.list", json!({})).unwrap();
    assert_eq!(
        listed["entries"][0]["urls"],
        json!([
            "https://dev.example.com/login",
            "https://qa.example.com/login"
        ]),
        "{listed}"
    );

    let merged = user.run_with_input(&["vault", "merge", "dev-sso", "sso-staging"], "");
    assert!(merged.status.success(), "{merged:?}");
    let stdout = String::from_utf8_lossy(&merged.stdout);
    assert!(stdout.contains("Same secret"), "{stdout}");
    assert!(!stdout.contains(SECRET), "{stdout}");
    assert_eq!(listed_names(&user), ["dev-sso"]);
    let entry = &user.call("vault.list", json!({})).unwrap()["entries"][0];
    assert_eq!(entry["urls"].as_array().unwrap().len(), 3, "{entry}");
    // It had no group: it takes the one of the entry folded into it.
    assert_eq!(entry["group"], "Dev SSO", "{entry}");
}

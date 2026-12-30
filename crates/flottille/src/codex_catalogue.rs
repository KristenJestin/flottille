//! The model catalogue Flottille's Codex runs on (`docs/agents.md`, "Bare mode for Codex"). The
//! catalogue decides which tools of its own Codex offers a model, whatever its switches say, and
//! OpenAI's server can change it with no new version of Codex: Codex is given a copy of its own
//! catalogue in which no model has any. Codex then fetches none, so the copy is read again here.

use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, SystemTime};

use flottille_core::paths::{Paths, ensure_private_dir};
use serde_json::{Value, json};

use crate::children::Group;
use crate::codex::{self, Folders};
use crate::test_time::tuned;

/// How long a catalogue OpenAI's server gave serves before it is read again.
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// How long before a reading that got nothing from the server is tried again.
const AGAIN: Duration = Duration::from_secs(10 * 60);
/// `codex debug models` gives the server 5 s of its own.
const LIMIT: Duration = Duration::from_secs(15);
/// How long a `codex` that asks the server may run in all, its reading given up meanwhile: it may
/// be refreshing the login, whose new tokens are lost, and the user signed out, if it is ended
/// before a slow login server answers.
const LEFT: Duration = Duration::from_secs(5 * 60);

/// What takes Codex's own tools from a model: no `exec` and `wait`, no `apply_patch`, no clock nor
/// message of its own, no search for tools.
fn bare() -> Value {
    json!({
        "tool_mode": "direct",
        "apply_patch_tool_type": null,
        "experimental_supported_tools": [],
        "supports_search_tool": false,
    })
}

/// The edited catalogue of an account, whose server gives it its own.
pub fn file(folders: &Folders) -> PathBuf {
    folders.own().join("models.json")
}

/// The `CODEX_HOME` of a Codex that has no login: it never holds one.
pub fn unsigned_home(paths: &Paths) -> PathBuf {
    codex::folder(paths).join("unsigned")
}

/// That home made, with the switches of the bare mode.
pub fn make_unsigned_home(paths: &Paths) -> Result<PathBuf, String> {
    let home = unsigned_home(paths);
    ensure_private_dir(&home).map_err(|e| e.to_string())?;
    codex::replace(&home.join("config.toml"), &codex::configuration(None, &[]))?;
    Ok(home)
}

/// The edited catalogue there is, for the start check, which gives no Codex the user's login: with
/// none of this program's yet, the one it ships, until an agent that starts has the server's read
/// (`refreshed`).
pub fn unsigned(folders: &Folders, program: &Path) -> Result<PathBuf, String> {
    let paths = &folders.paths;
    let file = file(folders);
    let stamp = stamp(folders);
    let made_of = json!([identity(program), bare()]);
    let fits = || {
        let last: Option<Value> = std::fs::read_to_string(&stamp)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        file.exists() && last.is_some_and(|last| last["made_of"] == made_of)
    };
    if fits() {
        return Ok(file);
    }
    let _held = lock(folders)?;
    if fits() {
        return Ok(file);
    }
    let home = make_unsigned_home(paths)?;
    let mut command = codex::signed_out(paths, program, &home);
    command
        .args(["debug", "models", "--bundled"])
        .current_dir(codex::folder(paths).join("home"));
    let said = "`codex debug models --bundled`";
    let mut catalogue = output(command, said)
        .and_then(|bytes| parsed(&bytes, said))
        .map_err(|error| format!("cannot read Codex's model catalogue: {error}"))?;
    strip(&mut catalogue);
    codex::replace(&file, &catalogue.to_string())?;
    // As old as can be: the next agent reads the server's.
    let read = json!({"made_of": made_of, "login": null, "at": 0, "reached": false,
        "served": false});
    codex::replace(&stamp, &read.to_string())?;
    Ok(file)
}

fn stamp(folders: &Folders) -> PathBuf {
    folders.own().join("models-read.json")
}

/// Names the last `codex` that asked the server: this boot, its pid and when it started. The bridge
/// that started it may be gone before it.
fn asking(folders: &Folders) -> PathBuf {
    folders.own().join("models-asking.json")
}

/// The `codex` that still asks the server: its pid, when it started and how long it has run.
fn still_asking(folders: &Folders) -> Option<(u32, u64, Duration)> {
    let text = std::fs::read_to_string(asking(folders)).ok()?;
    let (boot, pid, at): (String, u32, u64) = serde_json::from_str(&text).ok()?;
    if boot.is_empty() || boot != crate::children::boot() {
        return None;
    }
    Some((pid, at, crate::children::age(pid, at)?))
}

/// Ends the `codex` that still asks the server past its time, whoever started it.
pub fn end_overdue(paths: &Paths) {
    for folders in Folders::all(paths) {
        if let Some((pid, at, age)) = still_asking(&folders)
            && age >= tuned("FLOTTILLE_TEST_CODEX_LEFT_MS", LEFT)
        {
            eprintln!("flottille daemon: ended a codex that asked its server for too long");
            crate::children::end_group_led(pid, at);
        }
    }
}

/// Ends the `codex` that still asks the server, as the daemon stops.
pub fn end_asking(paths: &Paths) {
    for folders in Folders::all(paths) {
        if let Some((pid, at, _)) = still_asking(&folders) {
            crate::children::end_group_led(pid, at);
        }
    }
}

/// One account's, which never waits for another's. Held until it is dropped; the system lets it go with a process that dies.
fn lock(folders: &Folders) -> Result<std::fs::File, String> {
    let lock = folders.own().join("models.lock");
    std::fs::File::create(&lock)
        .and_then(|held| held.lock().map(|()| held))
        .map_err(|e| format!("cannot lock {}: {e}", lock.display()))
}

/// The file of the edited catalogue, read again from `program` first when it or the login changed,
/// or the copy is old. A reading that fails keeps the last copy; with none at all, Codex cannot
/// run bare. One process reads at a time: the others wait for it, and use what it read.
pub fn refreshed(folders: &Folders, program: &Path) -> Result<PathBuf, String> {
    let file = file(folders);
    let stamp = stamp(folders);
    let made_of = json!([identity(program), bare()]);
    // Before the reading: a login that changes meanwhile has the catalogue read again.
    let login = login(folders);
    let last = || -> Value {
        std::fs::read_to_string(&stamp)
            .ok()
            .filter(|_| file.exists())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    };
    let recent = |last: &Value| {
        let serves = match last["reached"] == true {
            true => EVERY,
            false => AGAIN,
        };
        let age = last["at"].as_u64().and_then(|at| now().checked_sub(at));
        last["made_of"] == made_of
            && last["login"] == login
            && age.is_some_and(|age| age < serves.as_secs())
    };
    if recent(&last()) {
        return Ok(file);
    }
    let _held = lock(folders)?;
    let last = last();
    if recent(&last) {
        return Ok(file);
    }
    let same = last["made_of"] == made_of;

    let read = read(folders, program);
    let reached = matches!(read, Ok((_, true)));
    let kept = file.exists()
        && match &read {
            Err(_) => true,
            // Codex says nothing of a server it did not reach: it gives the catalogue it ships,
            // older than the copy. Another program's copy goes all the same.
            Ok((_, served)) => !served && same && last["served"] == true,
        };
    let served = if kept {
        if let Err(error) = &read {
            eprintln!("flottille: Codex's model catalogue is kept as it was: {error}");
        }
        last["served"].clone()
    } else {
        let (mut catalogue, served) =
            read.map_err(|error| format!("cannot read Codex's model catalogue: {error}"))?;
        strip(&mut catalogue);
        codex::replace(&file, &catalogue.to_string())?;
        served.into()
    };
    let read = json!({"made_of": made_of, "login": login, "at": now(), "reached": reached,
        "served": served});
    codex::replace(&stamp, &read.to_string())?;
    Ok(file)
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// What tells a login from another, or from none: its file's metadata, never what it holds, and
/// whether a sign-in variable is set.
fn login(folders: &Folders) -> Value {
    let file = identity(&folders.home().join("auth.json"));
    let keys = codex::PROVIDER.api_keys.iter();
    let set = keys.filter(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()));
    json!([file, set.collect::<Vec<_>>()])
}

fn strip(catalogue: &mut Value) {
    for model in catalogue["models"].as_array_mut().into_iter().flatten() {
        for (field, value) in bare().as_object().into_iter().flatten() {
            model[field] = value.clone();
        }
    }
}

/// What tells a file from the one that took its place, a program first of all. Its times are not enough: npm gives
/// every file it installs the same one.
pub fn identity(program: &Path) -> Value {
    let file = std::fs::canonicalize(program).unwrap_or_else(|_| program.to_owned());
    match std::fs::metadata(&file) {
        Ok(m) => json!([file, m.ino(), m.len(), m.mtime(), m.ctime(), m.ctime_nsec()]),
        Err(_) => json!([file]),
    }
}

/// Codex's own catalogue, and whether OpenAI's server gave it: it is not the one Codex ships.
fn read(folders: &Folders, program: &Path) -> Result<(Value, bool), String> {
    let shipped = ask(folders, program, &["debug", "models", "--bundled"], output);
    let served = ask(folders, program, &["debug", "models"], |command, said| {
        from_server(folders, command, said)
    });
    match (served, shipped) {
        (Ok(models), shipped) => {
            let served = shipped.as_ref() != Ok(&models);
            Ok((models, served))
        }
        (Err(_), Ok(shipped)) => Ok((shipped, false)),
        (Err(error), Err(_)) => Err(error),
    }
}

/// Runs `codex` in a `CODEX_HOME` of its own: the agents' names the edited copy, which Codex would
/// answer with. Its login is the agents' one, by a link.
fn ask(
    folders: &Folders,
    program: &Path,
    args: &[&str],
    output: impl FnOnce(Command, &str) -> Result<Vec<u8>, String>,
) -> Result<Value, String> {
    let home = folders.own().join("catalogue");
    ensure_private_dir(&home).map_err(|e| e.to_string())?;
    // Without a login, Codex gives the catalogue it ships.
    let _ = codex::link_login(&home.join("auth.json"), &folders.home().join("auth.json"));
    codex::replace(&home.join("config.toml"), &codex::configuration(None, &[]))?;
    let mut command = Command::new(program);
    codex::withhold(&mut command);
    command
        .args(args)
        .envs(folders.environment())
        .env("CODEX_HOME", &home)
        .current_dir(codex::folder(&folders.paths).join("home"));
    let said = format!("`codex {}`", args.join(" "));
    parsed(&output(command, &said)?, &said)
}

/// What a `codex` that ends by itself prints, its whole process group ended with it.
pub fn output(command: Command, said: &str) -> Result<Vec<u8>, String> {
    let (group, printed) = start(command, said)?;
    let bytes = printed
        .recv_timeout(LIMIT)
        .map_err(|_| format!("{said} did not end in time"))?;
    ended(group, bytes, said)
}

/// `output`, of a `codex` that asks the server and may refresh the login: past `LIMIT` its reading
/// is given up, and it ends by itself (`LEFT`). One at a time: none starts while another is left.
/// Called with the lock held.
fn from_server(folders: &Folders, command: Command, said: &str) -> Result<Vec<u8>, String> {
    if still_asking(folders).is_some() {
        return Err(format!("the last {said} still waits for its server"));
    }
    let (mut group, printed) = start(command, said)?;
    let pid = group.child().id();
    // Before it is waited for: this process may be ended meanwhile.
    let named = json!([
        crate::children::boot(),
        pid,
        crate::agents::start_time(pid).unwrap_or_default()
    ]);
    codex::replace(&asking(folders), &named.to_string())?;
    match printed.recv_timeout(tuned("FLOTTILLE_TEST_CODEX_READING_MS", LIMIT)) {
        Ok(bytes) => ended(group, bytes, said),
        Err(RecvTimeoutError::Timeout) => {
            std::thread::spawn(move || {
                let _ = printed.recv_timeout(LEFT);
                let _ = group.end(LIMIT);
            });
            Err(format!("{said} did not end in time"))
        }
        Err(RecvTimeoutError::Disconnected) => Err(format!("{said}: its output was not read")),
    }
}

type Printed = std::io::Result<Vec<u8>>;

/// Starts `command` in a process group of its own; all it prints comes once it closed its output.
fn start(mut command: Command, said: &str) -> Result<(Group, Receiver<Printed>), String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut group = Group::spawn(&mut command).map_err(|e| format!("{said}: {e}"))?;
    let mut stdout = group.child().stdout.take().expect("piped");
    let (sender, printed) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout.read_to_end(&mut bytes);
        let _ = sender.send(read.map(|_| bytes));
    });
    Ok((group, printed))
}

/// What it printed, once it ended well.
fn ended(mut group: Group, printed: Printed, said: &str) -> Result<Vec<u8>, String> {
    let bytes = printed.map_err(|e| format!("{said}: {e}"))?;
    let status = group.end(LIMIT).map_err(|e| format!("{said}: {e}"))?;
    if !status.success() {
        return Err(format!("{said} failed ({status})"));
    }
    Ok(bytes)
}

fn parsed(bytes: &[u8], said: &str) -> Result<Value, String> {
    serde_json::from_slice::<Value>(bytes)
        .ok()
        .filter(|catalogue| {
            catalogue["models"]
                .as_array()
                .is_some_and(|models| !models.is_empty() && models.iter().all(Value::is_object))
        })
        .ok_or_else(|| format!("{said} gave no catalogue"))
}

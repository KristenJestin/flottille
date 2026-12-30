//! The program Flottille starts as Codex (`docs/agents.md`, "Which program is started"). The `codex`
//! on `PATH` may be a version manager's shim, which finds nothing in the empty home Codex is given
//! (`codex::environment`): the program it ends up starting is found once, with the user's real home,
//! and started by itself since.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use flottille_core::paths::Paths;
use serde_json::{Value, json};

use crate::children::Group;
use crate::codex_catalogue::{identity, now};
use crate::{codex, codex_catalogue, providers};

/// How long what `codex --version` said serves: the processes of one start ask it one after another.
const JUST_SAID: Duration = Duration::from_secs(5);
/// How long the `codex` on `PATH` may take to start the program behind it.
const LIMIT: Duration = Duration::from_secs(15);

/// Whose home a `codex` is started with.
#[derive(Clone, Copy, PartialEq)]
enum Home {
    /// Flottille's empty one, as an agent's.
    Empty,
    /// The user's own, only to find the program: no login, no thread, no prompt.
    Real,
}

/// The `codex` on `PATH`, whatever it is.
pub fn on_path() -> Result<PathBuf, String> {
    providers::find_program("codex")
        .ok_or_else(|| "`codex` is not on PATH: install Codex and sign in with it first".into())
}

/// The program to start as Codex, found when it is not known.
pub fn program(paths: &Paths) -> Result<PathBuf, String> {
    let on_path = on_path()?;
    let version = version(paths, &on_path, false)?;
    behind(paths, &on_path, &version)
}

/// What is known of the `codex` on `PATH`: what it is, what it said and when, and the program
/// behind it, once found.
fn file(paths: &Paths) -> PathBuf {
    codex::folder(paths).join("version.json")
}

fn kept(paths: &Paths, on_path: &Path) -> Option<Value> {
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(file(paths)).ok()?).ok()?;
    (kept["of"] == identity(on_path)).then_some(kept)
}

fn keep(paths: &Paths, on_path: &Path, version: &str, program: Option<&Path>) {
    let kept = json!({"of": identity(on_path), "at": now(), "version": version,
        "program": program, "is": program.map(identity)});
    // Not kept, it is asked again.
    let _ = codex::replace(&file(paths), &kept.to_string());
}

/// The program behind `on_path` as it was found, still the same file and, when `version` is given,
/// for that version. Reads files only.
pub fn last(paths: &Paths, on_path: &Path, version: Option<&str>) -> Option<PathBuf> {
    let kept = kept(paths, on_path)?;
    let program = PathBuf::from(kept["program"].as_str()?);
    let same = version.is_none_or(|version| kept["version"] == version);
    (same && kept["is"] == identity(&program)).then_some(program)
}

/// The version the user's own `codex` says, asked again but for what it said just before, to this
/// process or another; always when `anew`. An answer that is not Codex's is an error, not kept.
pub fn version(paths: &Paths, on_path: &Path, anew: bool) -> Result<String, String> {
    if !anew
        && let Some(kept) = kept(paths, on_path)
        && let Some(at) = kept["at"].as_u64()
        && now()
            .checked_sub(at)
            .is_some_and(|age| age < JUST_SAID.as_secs())
        && let Some(version) = kept["version"].as_str()
    {
        return Ok(version.to_owned());
    }
    let agents = codex::folder(paths).join("home");
    let version = of_codex(on_path, says(paths, on_path, &agents, Home::Real))?;
    // The file on `PATH` may stop working by itself with nothing of it changed: a shim whose
    // folder a variable of the last daemon's environment named.
    let program = last(paths, on_path, Some(&version)).filter(|program| {
        program != on_path || version_in(paths, on_path, &agents).as_ref() == Some(&version)
    });
    keep(paths, on_path, &version, program.as_deref());
    Ok(version)
}

/// What `program` said of its version, when it says one as Codex does (`codex-cli 1.2.3`), whichever
/// it is. A shim that does not find Codex may answer for itself, as if all was right.
fn of_codex(program: &Path, said: Option<String>) -> Result<String, String> {
    let is_codex = |line: &str| {
        line.trim().to_lowercase().starts_with("codex") && providers::first_version(line).is_some()
    };
    let what = match said {
        Some(said) if said.lines().any(is_codex) => return Ok(said),
        Some(said) => {
            let first = said.lines().next().unwrap_or_default();
            let first: String = first.chars().filter(|c| !c.is_control()).take(80).collect();
            format!("said \"{first}\"")
        }
        None => "did not say its version".to_owned(),
    };
    Err(format!(
        "{} is not Codex, or does not find it: `codex --version` {what}; install Codex again, or \
         put the folder of the program itself before that one on PATH",
        program.display()
    ))
}

/// What `codex --version` says in `folder`, with the empty home: a version manager may choose
/// another one there. Asked with no login.
pub fn version_in(paths: &Paths, program: &Path, folder: &Path) -> Option<String> {
    says(paths, program, folder, Home::Empty)
}

fn says(paths: &Paths, program: &Path, folder: &Path, home: Home) -> Option<String> {
    let mut command = command(paths, program, home);
    command.arg("--version").current_dir(folder);
    let said = codex_catalogue::output(command, "`codex --version`").ok()?;
    let said = String::from_utf8_lossy(&said).trim().to_owned();
    (!said.is_empty()).then_some(said)
}

fn command(paths: &Paths, program: &Path, home: Home) -> std::process::Command {
    let unsigned = codex_catalogue::unsigned_home(paths);
    let mut command = codex::signed_out(paths, program, &unsigned);
    if home == Home::Real
        && let Some(home) = std::env::var_os("HOME")
    {
        command.env("HOME", home);
    }
    command
}

/// The program `on_path` starts, which says `version`: itself, when it says so with the empty home
/// too. Found once, as long as nothing changed.
pub fn behind(paths: &Paths, on_path: &Path, version: &str) -> Result<PathBuf, String> {
    if let Some(program) = last(paths, on_path, Some(version)) {
        return Ok(program);
    }
    let says_so = |program: &Path| {
        let agents = codex::folder(paths).join("home");
        version_in(paths, program, &agents).as_deref() == Some(version)
    };
    let program = if says_so(on_path) {
        on_path.to_owned()
    } else {
        started_by(paths, on_path, says_so)?.ok_or_else(|| {
            format!(
                "{} starts Codex through something Flottille cannot start by itself: put the \
                 folder of the program itself before that one on PATH",
                on_path.display()
            )
        })?
    };
    keep(paths, on_path, version, Some(&program));
    Ok(program)
}

/// The first program that runs behind `on_path`, started with the user's real home, and that
/// `is_codex` by itself: neither a shim nor an interpreter is.
fn started_by(
    paths: &Paths,
    on_path: &Path,
    is_codex: impl Fn(&Path) -> bool,
) -> Result<Option<PathBuf>, String> {
    // Its switches: with none, Codex fetches its plugins.
    codex_catalogue::make_unsigned_home(paths)?;
    let mut command = command(paths, on_path, Home::Real);
    command
        .args(codex::ARGUMENTS)
        .current_dir(codex::folder(paths).join("home"))
        // Held open: its end is Codex's.
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    first_run(&mut command, is_codex)
        .map_err(|e| format!("cannot start {}: {e}", on_path.display()))
}

/// The first program that runs behind `command`, started for that alone, and that `is_it` by itself.
pub fn first_run(
    command: &mut std::process::Command,
    is_it: impl Fn(&Path) -> bool,
) -> std::io::Result<Option<PathBuf>> {
    let mut group = Group::spawn(command)?;
    let deadline = Instant::now() + LIMIT;
    let mut tried = BTreeSet::new();
    let found = loop {
        let last = group.ended() || Instant::now() > deadline;
        let new = group.programs().into_iter();
        let mut new = new.filter(|program| tried.insert(program.clone()));
        let found = new.find(|program| is_it(program));
        if found.is_some() || last {
            break found;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let _ = group.end(Duration::ZERO);
    Ok(found)
}

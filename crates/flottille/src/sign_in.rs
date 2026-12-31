//! Signing the agents and the forge programs in (#1185, `docs/agents.md`, "Signing in"): each
//! program says whether it is signed in by its own status, and the user starts its **own**
//! sign-in from the window, finished in their browser. Flottille provides no login of its own and
//! keeps nothing of one: of a status it reads the exit code and the account's name; of a sign-in,
//! the address to open and the one-time code, held in memory while the flow runs and given in
//! the answers only (never in an event, the store or a log); a pasted code is written once to the
//! program's input and dropped. Every program is spawned without a shell.
//!
//! A program of an agent signs in on its first account, as it does on its own, or on one the user added
//! (`account`), its folder named by the program's own variable: whether that one is signed in is
//! whether its sign-in file is there, never opened.
//!
//! The methods are the user's (`drive`, `docs/protocol.md`, "The sign-in methods"): no tool of an
//! agent reaches them.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use flottille_core::declared::{self, ProjectTracker, RepositoryForge};
use flottille_core::project::Project;
use flottille_core::provider::Account;
use flottille_core::registry::Registry;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncRead, AsyncWriteExt as _, BufReader};
use tokio::process::ChildStdin;
use tokio::sync::Notify;

use crate::daemon::Daemon;
use crate::forge::{Gh, masked};
use crate::git::{Class, held};
use crate::projects::Failure;

type Answer = Result<Value, Failure>;

/// A status or a sign-out is given this long (`FLOTTILLE_FORGE_TIMEOUT_MS` shortens it in tests).
fn status_time() -> Duration {
    crate::forge::gh_time()
}
/// How many of a failed sign-in's last lines of error output its toast says.
const SAID_LINES: usize = 3;
/// A sign-in is given this long: a device code lasts 15 minutes.
const FLOW_TIME: Duration = Duration::from_secs(15 * 60);
/// `signin.start` waits this long for the address and the code before it answers.
const SAID_TIME: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Program {
    Claude,
    Opencode,
    Codex,
    Gh,
    Glab,
    Acli,
    Bkt,
}

/// The agents first, in the providers' order, then the forges and trackers, always in this order:
/// a row keeps its place whatever the projects use and whenever its check ends (#1315).
const ALL: [Program; 7] = [
    Program::Claude,
    Program::Opencode,
    Program::Codex,
    Program::Gh,
    Program::Acli,
    Program::Bkt,
    Program::Glab,
];

/// How a program signs in or out.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Way {
    /// Its own command, run here: its words, and whether it asks for a code back.
    Run { args: Vec<String>, asks_code: bool },
    /// It needs a terminal: the line the user types in one, on this machine.
    Terminal(String),
}

impl Program {
    pub fn name(self) -> &'static str {
        match self {
            Program::Claude => "claude",
            Program::Opencode => "opencode",
            Program::Codex => "codex",
            Program::Gh => "gh",
            Program::Glab => "glab",
            Program::Acli => "acli",
            Program::Bkt => "bkt",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Program::Claude => "Claude",
            Program::Opencode => "OpenCode",
            Program::Codex => "Codex",
            Program::Gh => "GitHub CLI",
            Program::Glab => "GitLab CLI",
            Program::Acli => "Atlassian CLI",
            Program::Bkt => "Bitbucket CLI",
        }
    }

    fn of(name: &str) -> Option<Program> {
        ALL.into_iter().find(|program| program.name() == name)
    }

    fn is_agent(self) -> bool {
        matches!(self, Program::Claude | Program::Opencode | Program::Codex)
    }

    /// The host a forge program is checked and signed in to when no project names one.
    fn default_host(self) -> Option<&'static str> {
        match self {
            Program::Gh => Some(declared::GITHUB),
            Program::Glab => Some("gitlab.com"),
            Program::Bkt => Some(declared::BITBUCKET_CLOUD),
            _ => None,
        }
    }

    /// The program's own sign-in, from its documentation (`docs/agents.md`, "Signing in").
    fn sign_in(self, host: Option<&str>) -> Way {
        let run = |args: &[&str], asks_code| Way::Run {
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            asks_code,
        };
        let host = host.unwrap_or_default();
        match self {
            // Its browser shows a code to paste when it cannot call back here.
            Program::Claude => run(&["auth", "login"], true),
            // The device code flow, made for a machine without a browser.
            Program::Codex => run(&["login", "--device-auth"], false),
            Program::Opencode => Way::Terminal("opencode auth login".into()),
            Program::Gh => run(
                &[
                    "auth",
                    "login",
                    "--web",
                    "--hostname",
                    host,
                    "--git-protocol",
                    "https",
                ],
                false,
            ),
            Program::Glab => run(&["auth", "login", "--hostname", host, "--device"], false),
            // Without a terminal it cannot ask which site to sign in to (its picker "Select the
            // site to login"), so the row's site answers it (#1529). No project names a site:
            // its documented `--web` alone.
            Program::Acli if host.is_empty() => run(&["jira", "auth", "login", "--web"], false),
            Program::Acli => run(&["jira", "auth", "login", "--web", "--site", host], false),
            Program::Bkt if host == declared::BITBUCKET_CLOUD => run(
                &[
                    "auth",
                    "login",
                    "https://bitbucket.org",
                    "--kind",
                    "cloud",
                    "--web",
                ],
                false,
            ),
            // Data Center signs in with a token typed in a terminal.
            Program::Bkt => Way::Terminal(format!("bkt auth login https://{host} --web-token")),
        }
    }

    /// The program's own sign-out.
    fn sign_out(self, host: Option<&str>) -> Way {
        let run = |args: Vec<&str>| Way::Run {
            args: args.into_iter().map(str::to_owned).collect(),
            asks_code: false,
        };
        let host = host.unwrap_or_default();
        match self {
            Program::Claude => run(vec!["auth", "logout"]),
            Program::Codex => run(vec!["logout"]),
            Program::Opencode => Way::Terminal("opencode auth logout".into()),
            Program::Gh => run(vec!["auth", "logout", "--hostname", host]),
            Program::Glab => run(vec!["auth", "logout", "--hostname", host]),
            Program::Acli => run(vec!["jira", "auth", "logout"]),
            // Bitbucket Cloud's key is its API's host; `bkt` removes its contexts with it.
            Program::Bkt if host == declared::BITBUCKET_CLOUD => {
                run(vec!["auth", "logout", "api.bitbucket.org"])
            }
            Program::Bkt => run(vec!["auth", "logout", host]),
        }
    }
}

/// Whose sign-in it is: a program's, on its first account or on one the user added.
#[derive(Clone)]
struct Whose {
    program: Program,
    added: Option<Account>,
}

/// What a sign-in is known by: its program and, for an added one, its account's name.
type Key = (Program, Option<String>);

impl Whose {
    /// The one `asked` names.
    fn asked(daemon: &Daemon, asked: &Named) -> Result<Whose, Failure> {
        let program = program_of(&asked.program)?;
        if asked.account.is_some() && !program.is_agent() {
            return Err(Failure::new(
                "invalid-params",
                format!("{} has no accounts to name", program.name()),
            ));
        }
        let added = crate::accounts::added(daemon, program.name(), asked.account.as_deref())?;
        Ok(Whose { program, added })
    }

    fn key(&self) -> Key {
        (self.program, self.account().map(str::to_owned))
    }

    /// The name of its account, when it is an added one.
    fn account(&self) -> Option<&str> {
        self.added.as_ref().map(|added| added.name.as_str())
    }

    /// `answer`, naming its account when it is an added one.
    fn said(&self, mut answer: Value) -> Value {
        if let Some(account) = self.account() {
            answer["account"] = json!(account);
        }
        answer
    }

    /// As a sentence names it: `codex`, `codex (Work)`.
    fn name(&self) -> String {
        match self.account() {
            Some(account) => format!("{} ({account})", self.program.name()),
            None => self.program.name().to_owned(),
        }
    }

    /// The variable that has the program run on its account's folder, and that folder.
    fn folder(&self) -> Option<(&'static str, &Path)> {
        let keeps = &crate::providers::get(self.program.name())?.accounts;
        Some((keeps.variable, &self.added.as_ref()?.folder))
    }

    /// The sign-in file of its account, when it is an added one.
    fn sign_in_file(&self) -> Option<PathBuf> {
        let keeps = &crate::providers::get(self.program.name())?.accounts;
        Some(keeps.sign_in_file(&self.added.as_ref()?.folder))
    }

    /// `line`, typed in a terminal, for its account.
    fn typed(&self, line: &str) -> String {
        match self.folder() {
            Some((variable, folder)) => format!("{variable}={} {line}", folder.display()),
            None => line.to_owned(),
        }
    }

    /// A command of the program at `path`, on its account.
    fn command(&self, path: &PathBuf, args: &[String]) -> tokio::process::Command {
        let mut command = command(path, args);
        if let Some((variable, folder)) = self.folder() {
            command.env(variable, folder);
        }
        command
    }

    /// Its own status, or whether the sign-in file of an added account is there.
    async fn status(&self, path: &PathBuf, host: Option<&str>) -> Status {
        match self.sign_in_file() {
            Some(file) => file_there(file).await,
            None => status(self.program, path, host).await,
        }
    }
}

/// Where the sign-in finds `program`: on the daemon's PATH, or in the test's folder of programs
/// alone when `FLOTTILLE_TEST_PROGRAMS` names one in a test build, so that no test ever runs a
/// program the machine has installed (a release build never reads it).
/// An error when one of its folders does not answer and none of the others has it.
async fn locate(program: Program) -> Result<Option<PathBuf>, String> {
    let mut unread = None;
    for dir in folders() {
        let file = dir.join(program.name());
        match held::read_in(&dir, Class::Read, move || runs(&file).then_some(file)).await {
            Ok(Some(file)) => return Ok(Some(file)),
            Ok(None) => {}
            Err(why) => unread = unread.or(Some(why)),
        }
    }
    unread.map_or(Ok(None), Err)
}

/// The program at the path `locate` finds, or why it is not run.
async fn located(program: Program) -> Result<PathBuf, Failure> {
    let name = program.name();
    match locate(program).await {
        Ok(Some(path)) => Ok(path),
        Ok(None) => Err(Failure::new(
            "refused",
            format!("{name} is not installed on this machine"),
        )),
        Err(why) => Err(Failure::new(
            "unavailable",
            format!("{name} could not be looked for: {why}"),
        )),
    }
}

/// The folders the programs are looked for in.
fn folders() -> Vec<PathBuf> {
    let tests = std::env::var_os("FLOTTILLE_TEST_PROGRAMS").filter(|_| cfg!(debug_assertions));
    let path = match tests {
        Some(folder) => folder,
        None => std::env::var_os("PATH").unwrap_or_default(),
    };
    std::env::split_paths(&path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .collect()
}

/// Asks the folders of the programs whether they answer, once each: one that does not is then
/// refused at once to each program looked for in it.
async fn folders_asked() {
    let folders = folders();
    futures::future::join_all(folders.iter().map(|dir| held::answers(dir))).await;
}

/// Whether `file` is a program.
fn runs(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(file)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// A command of `program` at `path`, without a shell, with the daemon's environment (the user's
/// own sign-in) and nothing that waits for an answer the window cannot give.
fn command(path: &PathBuf, args: &[String]) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(path);
    command
        .args(args)
        .env("NO_COLOR", "1")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GLAB_NO_PROMPT", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    command
}

/// `program <args>`, cut after `time`: whether it ended with 0, what it printed on its output and
/// on its errors, which the caller reads for a word and drops; why it could not run or took too
/// long otherwise.
async fn ran_apart(
    path: &PathBuf,
    args: &[String],
    time: Duration,
) -> Result<(bool, String, String), String> {
    ran_whole(command(path, args), time).await
}

/// The same of a `command` made already.
async fn ran_whole(
    mut command: tokio::process::Command,
    time: Duration,
) -> Result<(bool, String, String), String> {
    command.stdin(Stdio::null());
    let child = crate::children::spawn(&mut command).map_err(|error| error.to_string())?;
    let pid = child.id();
    let Ok(output) = tokio::time::timeout(time, child.wait_with_output()).await else {
        // What it started itself is in its group, and outlives the child the timeout dropped.
        if let Some(pid) = pid {
            crate::agents::signal_group(pid, libc::SIGKILL);
        }
        return Err(crate::forge::no_answer(time));
    };
    let output = output.map_err(|error| error.to_string())?;
    Ok((
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    ))
}

/// `ran_apart`, its output and its errors together: `None` when it could not run or took too long.
async fn ran(path: &PathBuf, args: &[String], time: Duration) -> Option<(bool, String)> {
    let (ok, stdout, stderr) = ran_apart(path, args, time).await.ok()?;
    Some((ok, format!("{stdout}\n{stderr}")))
}

/// What a program says of its sign-in: signed in or not (`None` when it could not say), and the
/// account's name when it says one.
struct Status {
    signed_in: Option<bool>,
    account: Option<String>,
    /// Why it could not be checked (#1315): the command line's first error line, masked, or `no
    /// answer in N s`. Only a forge's or a tracker's program says one.
    problem: Option<String>,
}

/// Whether a program keeps a sign-in in `file`: its presence only.
async fn file_there(file: PathBuf) -> Status {
    let folder = file.parent().unwrap_or(&file).to_owned();
    let there = held::read_in(&folder, Class::Read, move || file.exists()).await;
    Status {
        signed_in: there.as_ref().ok().copied(),
        problem: there
            .err()
            .map(|why| masked(&format!("no answer in time: {why}"))),
        ..unknown_status()
    }
}

/// The account `gh auth status` names for `host`: the word after `account` on its line.
fn gh_account(said: &str, host: &str) -> Option<String> {
    let line = said
        .lines()
        .find(|line| line.contains(&format!("Logged in to {host} account ")))?;
    let after = line.split(" account ").nth(1)?;
    after.split_whitespace().next().map(str::to_owned)
}

/// `program`'s own status for `host` (`docs/agents.md`, "Signing in"): its exit code, and of what
/// it prints the account's name alone, masked; the rest is dropped here. A forge's or a tracker's
/// is one of three (#1315): signed in, not signed in (its own words say so), or could not be
/// checked, with the first line it said about it.
async fn status(program: Program, path: &PathBuf, host: Option<&str>) -> Status {
    let args = |words: &[&str]| words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    let host_or = host.unwrap_or_default();
    let time = status_time();
    let checked = |auth: crate::forge::Auth, account: Option<String>| match auth {
        crate::forge::Auth::SignedIn => Status {
            signed_in: Some(true),
            account: account.as_deref().and_then(account_masked),
            problem: None,
        },
        crate::forge::Auth::NotSignedIn => Status {
            signed_in: Some(false),
            ..unknown_status()
        },
        crate::forge::Auth::Unchecked(why) => Status {
            problem: Some(why),
            ..unknown_status()
        },
    };
    let said = match program {
        // OpenCode's status is a list asked in a terminal: its login file is checked for its
        // presence only, as the providers' check does; the first account's, as the others' status.
        Program::Opencode => {
            let keeps = &crate::opencode::PROVIDER.accounts;
            let Some(file) = keeps.first_folder().map(|at| keeps.sign_in_file(&at)) else {
                return Status {
                    signed_in: Some(false),
                    ..unknown_status()
                };
            };
            return file_there(file).await;
        }
        Program::Claude => ran(path, &args(&["auth", "status"]), time).await,
        Program::Codex => ran(path, &args(&["login", "status"]), time).await,
        Program::Gh | Program::Glab | Program::Acli => {
            let words = match program {
                Program::Acli => args(&["jira", "auth", "status"]),
                _ => args(&["auth", "status", "--hostname", host_or]),
            };
            let ran = ran_apart(path, &words, time).await.map_err(Gh::Failed);
            let account = match (&ran, program) {
                (Ok((true, stdout, stderr)), Program::Gh) => {
                    gh_account(&format!("{stdout}\n{stderr}"), host_or)
                }
                _ => None,
            };
            return checked(crate::forge::auth_of(program.name(), ran), account);
        }
        // Signed in is a context for the host (`docs/forges.md`, "Bitbucket"), never `bkt auth`;
        // a listing that fails says nothing of who is signed in.
        Program::Bkt => {
            let words = args(&["context", "list", "--json"]);
            return match ran_apart(path, &words, time).await {
                Ok((true, stdout, _)) => {
                    let listed = stdout
                        .lines()
                        .find_map(|line| serde_json::from_str::<Value>(line).ok())
                        .unwrap_or_default();
                    Status {
                        signed_in: Some(crate::forge::bitbucket_lists_host(&listed, host_or)),
                        ..unknown_status()
                    }
                }
                Ok((false, stdout, stderr)) => Status {
                    problem: Some(
                        crate::forge::error_line(&stderr, &stdout)
                            .unwrap_or_else(|| "bkt failed without saying why".to_owned()),
                    ),
                    ..unknown_status()
                },
                Err(why) => Status {
                    problem: Some(masked(&why)),
                    ..unknown_status()
                },
            };
        }
    };
    let Some((ok, said)) = said else {
        return unknown_status();
    };
    let account = match (program, ok) {
        (Program::Claude, true) => said
            .lines()
            .find_map(|line| serde_json::from_str::<Value>(line).ok())
            .and_then(|status| status["email"].as_str().map(str::to_owned)),
        _ => None,
    };
    Status {
        signed_in: Some(ok),
        account: account.as_deref().and_then(account_masked),
        problem: None,
    }
}

fn unknown_status() -> Status {
    Status {
        signed_in: None,
        account: None,
        problem: None,
    }
}

/// What is shown of an account's name: its first letter, and its domain's first letter for an
/// address (`octocat` is `o***`, `someone@example.com` is `s***@e***`).
pub(crate) fn account_masked(account: &str) -> Option<String> {
    let first = |part: &str| part.chars().next().map(|letter| format!("{letter}***"));
    match account.trim().split_once('@') {
        Some((name, domain)) => Some(format!("{}@{}", first(name)?, first(domain)?)),
        None => first(account.trim()),
    }
}

/// `line` with each email address in it masked as an account's name is (`someone@example.com` is
/// `s***@e***`): a failure may name the account the program tried.
fn emails_masked(line: &str) -> String {
    let local = |c: char| c.is_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-');
    let domain = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-');
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find('@') {
        let before = &rest[..at];
        let start = before.rfind(|c: char| !local(c)).map_or(0, |i| {
            i + before[i..].chars().next().map_or(1, char::len_utf8)
        });
        let after = &rest[at + 1..];
        let end = after.find(|c: char| !domain(c)).unwrap_or(after.len());
        // A sentence's full stop after the address is not its domain's.
        let host = after[..end].trim_end_matches('.');
        if start < at && host.contains('.') && !host.starts_with('.') {
            out.push_str(&before[..start]);
            out.push_str(
                &account_masked(&rest[start..at + 1 + host.len()]).unwrap_or_else(|| "***".into()),
            );
            rest = &after[host.len()..];
        } else {
            out.push_str(&rest[..at + 1]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// `line` with the word after a token's name (`token:`, `access_token:`) masked when it is no
/// plain word: a program's failure may say a token as `name: value`, which no shape gives away.
/// The shared masker holds `name=value`, which reads the same wherever a text is cut; this line
/// is whole.
fn named_tokens_masked(line: &str) -> String {
    // A plain word (`expired.`) or a number says no token: its sentence's punctuation does not
    // make it one.
    let opaque = |word: &str| {
        let word = word.trim_matches(['.', ',', ';', ':', '!', '?', '(', ')', '"', '\'']);
        word.len() >= 8 && word.chars().any(|c| !c.is_alphabetic())
    };
    let mut named = false;
    let words: Vec<String> = line
        .split(' ')
        .map(|word| {
            // Spaces between the name and its value are kept as they were.
            if word.is_empty() {
                return String::new();
            }
            let after_name = std::mem::take(&mut named);
            if after_name && opaque(word) {
                return flottille_core::secrets::MASK.to_owned();
            }
            match word.split_once(':') {
                Some((name, value)) if name.to_ascii_lowercase().ends_with("token") => {
                    if value.is_empty() {
                        named = true;
                        word.to_owned()
                    } else if opaque(value) {
                        format!("{name}:{}", flottille_core::secrets::MASK)
                    } else {
                        word.to_owned()
                    }
                }
                _ => word.to_owned(),
            }
        })
        .collect();
    words.join(" ")
}

/// The programs the forges and the tracker of `project` need, each with its host.
fn uses(project: &Project) -> Vec<(Program, &str)> {
    let forges = project.repositories.iter();
    let forges = forges.filter_map(|repository| match &repository.forge {
        Some(forge @ RepositoryForge::Github { .. }) => Some((Program::Gh, forge.host())),
        Some(forge) => Some((Program::Bkt, forge.host())),
        None => None,
    });
    let tracker = match &project.tracker {
        Some(ProjectTracker::Github { .. }) => Some((Program::Gh, declared::GITHUB)),
        Some(ProjectTracker::Jira { site, .. }) => Some((Program::Acli, site.as_str())),
        None => None,
    };
    forges.chain(tracker).collect()
}

/// Who needs each program: the projects, by their forges, their tracker and the provider they name;
/// the bots, by the provider they run on and those of what they launch. Read from what is declared:
/// no program is asked.
struct Needs {
    projects: Vec<(Program, String)>,
    bots: Vec<(Program, Value)>,
}

impl Needs {
    fn read(daemon: &Daemon) -> Needs {
        let mut needs = Needs {
            projects: Vec::new(),
            bots: Vec::new(),
        };
        let loaded = Registry::new(&daemon.paths).load_all();
        for project in loaded.iter().flat_map(|loaded| &loaded.projects) {
            let used = uses(project).into_iter().map(|(program, _)| program);
            let provider = project.provider.as_deref().and_then(Program::of);
            needs
                .projects
                .extend(used.chain(provider).map(|of| (of, project.name.clone())));
        }
        for bot in daemon.read(|store| store.bots()).unwrap_or_default() {
            let models = &bot.models;
            let providers = [
                &models.bot_provider,
                &models.sessions_provider,
                &models.helpers_provider,
            ];
            let lines = models.sessions_models.iter().chain(&models.helpers_models);
            let providers = providers
                .into_iter()
                .chain(lines.map(|line| &line.provider));
            let programs = providers.flatten();
            let programs = programs.filter_map(|name| Program::of(name));
            let said = json!({"id": bot.id, "name": bot.name});
            needs.bots.extend(programs.map(|of| (of, said.clone())));
        }
        needs
    }

    /// Those of `program`, each once.
    fn of(&self, program: Program) -> Value {
        fn once<T: PartialEq>(all: &[(Program, T)], program: Program) -> Vec<&T> {
            let mut once = Vec::new();
            for (_, who) in all.iter().filter(|(of, _)| *of == program) {
                if !once.contains(&who) {
                    once.push(who);
                }
            }
            once
        }
        json!({"projects": once(&self.projects, program), "bots": once(&self.bots, program)})
    }

    /// `rows`, each with who needs its program.
    fn told(&self, mut rows: Value) -> Value {
        for row in rows["programs"].as_array_mut().into_iter().flatten() {
            if let Some(program) = row["program"].as_str().and_then(Program::of) {
                row["needed_by"] = self.of(program);
            }
        }
        rows
    }
}

/// The hosts the projects use, by program, in the order they first use them: the programs the
/// projects use come first among the forges, each with its first host.
fn used_hosts(daemon: &Daemon) -> Vec<(Program, String)> {
    let mut used: Vec<(Program, String)> = Vec::new();
    let Ok(loaded) = Registry::new(&daemon.paths).load_all() else {
        return used;
    };
    for (program, host) in loaded.projects.iter().flat_map(uses) {
        if !used.iter().any(|(known, _)| *known == program) {
            used.push((program, host.to_owned()));
        }
    }
    used
}

/// The programs, in the order the window shows them (`ALL`, whatever the projects use), each with
/// the host it is checked for: the first a project names, else its default.
fn programs(daemon: &Daemon) -> Vec<(Program, Option<String>)> {
    let used = used_hosts(daemon);
    ALL.into_iter()
        .map(|program| {
            let host = used
                .iter()
                .find(|(known, _)| *known == program)
                .map(|(_, host)| host.clone())
                .or_else(|| program.default_host().map(str::to_owned));
            (program, host)
        })
        .collect()
}

/// A sign-in that runs: what the user needs of it, held here only while it runs.
struct Running {
    /// This flow's own: what its readers and its follower touch, never a later flow of the same
    /// program.
    id: u64,
    /// The key of the device that started it, `None` for a client of this machine: only that
    /// caller is given its address and its code, or gives it a code or cancels it.
    starter: Option<flottille_link::PublicKey>,
    /// Where it was started from, said to another caller.
    from: String,
    host: Option<String>,
    address: Option<String>,
    code: Option<String>,
    asks_code: bool,
    /// The program prints a one-time code for the user to enter in the browser.
    shows_code: bool,
    /// The program's input, while a pasted code may still be written to it: taken by the first.
    input: Option<ChildStdin>,
    /// The code the user pasted, to keep out of a failure the program may repeat it in.
    pasted: Option<String>,
    pid: u32,
    cancelled: bool,
    /// Woken when the address or the code is read, and when the flow ends.
    said: Arc<Notify>,
    ended: bool,
}

/// The sign-ins running, by program and account: one at a time for each.
fn running() -> &'static Mutex<HashMap<Key, Running>> {
    static RUNNING: OnceLock<Mutex<HashMap<Key, Running>>> = OnceLock::new();
    RUNNING.get_or_init(Mutex::default)
}

/// Whether a sign-in of the program of `provider` runs for its added account `name`.
pub fn runs_on(provider: &str, name: &str) -> bool {
    let key = Program::of(provider).map(|program| (program, Some(name.to_owned())));
    let running = running().lock().unwrap();
    key.and_then(|key| running.get(&key))
        .is_some_and(|flow| !flow.ended)
}

/// The account `name` of `provider` was removed: a sign-in that runs for it is stopped.
pub fn account_removed(provider: &str, name: &str) {
    let Some(program) = Program::of(provider) else {
        return;
    };
    let mut running = running().lock().unwrap();
    let flow = running.get_mut(&(program, Some(name.to_owned())));
    if let Some(flow) = flow.filter(|flow| !flow.ended) {
        stop(flow);
    }
}

/// Stops a sign-in, its whole process group.
fn stop(flow: &mut Running) {
    flow.cancelled = true;
    flow.input = None;
    if flow.pid != 0 {
        crate::agents::signal_group(flow.pid, libc::SIGKILL);
    }
}

/// The id of the next sign-in.
static NEXT_FLOW: AtomicU64 = AtomicU64::new(1);

/// Whom the request being served is from: the key of the device that signed it, or `None` for a
/// client of this machine, and the name of that machine (`connection.login`'s rule).
fn caller(daemon: &Daemon) -> (Option<flottille_link::PublicKey>, String) {
    match crate::daemon::asked() {
        Some(asked) => (Some(asked.key), asked.device.clone()),
        None => (
            None,
            crate::link::remote_of(daemon)
                .ok()
                .and_then(|remote| remote.listed().ok().map(|(_, name)| name))
                .unwrap_or_else(|| "this machine".to_owned()),
        ),
    }
}

/// The refusal another caller than the one that started `flow` is given: that it runs, and from
/// where, never what it shows.
fn not_yours(whose: &Whose, flow: &Running) -> Failure {
    Failure::new(
        "refused",
        format!(
            "a sign-in of {} runs, started from {}",
            whose.name(),
            flow.from
        ),
    )
}

/// What a line of a sign-in says the user needs: the first address it holds, and the one-time
/// code after `one-time code`: after a colon (gh and glab), in parentheses (a recent gh), or
/// alone on the line under (Codex). Only a word that looks like a code is taken (below): with
/// none found, the dialog says so rather than show a wrong one (#1248).
#[derive(Default)]
struct Reading {
    address: Option<String>,
    code: Option<String>,
    /// The last line announced the code without holding it.
    code_next: bool,
}

/// Whether `word` looks like a one-time code: groups of capital letters and digits joined by
/// dashes, as gh, glab and Codex print theirs (`WDJB-MJHT`).
fn looks_like_a_code(word: &str) -> bool {
    let mut groups = word.split('-');
    let group = |group: &str| {
        !group.is_empty()
            && group
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
    };
    groups.next().is_some_and(group) && word.contains('-') && groups.all(group)
}

/// The first word of `text` that looks like a code, without the punctuation around it.
fn code_in(text: &str) -> Option<String> {
    text.split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
        .find(|word| looks_like_a_code(word))
        .map(str::to_owned)
}

impl Reading {
    fn line(&mut self, line: &str) {
        let line = line.trim();
        if self.code_next && self.code.is_none() && !line.is_empty() {
            // The line under the announcement is the code, or it is not: never a guess.
            self.code = line.split_whitespace().next().and_then(code_in);
            self.code_next = false;
        }
        if self.address.is_none()
            && let Some(at) = line.find("https://").or_else(|| line.find("http://"))
        {
            self.address = line[at..]
                .split_whitespace()
                .next()
                .map(|address| masked(&declared::without_credentials(address)));
        }
        const SAYING: &str = "one-time code";
        if self.code.is_none()
            && let Some(at) = line.to_ascii_lowercase().find(SAYING)
        {
            self.code = code_in(&line[at + SAYING.len()..]);
            self.code_next = self.code.is_none();
        }
    }
}

/// The last lines a sign-in said on its error output, held to say why it failed.
type Tail = Arc<Mutex<VecDeque<String>>>;

/// Reads a stream of the sign-in line by line, keeping only the address and the code, and, of its
/// error output (`tail`), the last lines.
async fn read_stream(
    key: Key,
    id: u64,
    stream: impl AsyncRead + Unpin,
    reading: Arc<Mutex<Reading>>,
    tail: Option<Tail>,
) {
    let mut lines = BufReader::new(stream).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let (address, code) = {
            let mut reading = reading.lock().unwrap();
            reading.line(&line);
            (reading.address.clone(), reading.code.clone())
        };
        // The one-time code and the address are the user's to see in the dialog, never in a
        // failure said in an event, nor the code the user pasted: a line holding one is not kept.
        let pasted = running()
            .lock()
            .unwrap()
            .get(&key)
            .filter(|flow| flow.id == id)
            .and_then(|flow| flow.pasted.clone());
        let sensitive = line.contains("://")
            || line.to_ascii_lowercase().contains("one-time code")
            || code_in(&line).is_some()
            || code.as_deref().is_some_and(|code| line.contains(code))
            || pasted
                .as_deref()
                .is_some_and(|pasted| line.contains(pasted));
        if let Some(tail) = &tail
            && !sensitive
            && !line.trim().is_empty()
        {
            let mut tail = tail.lock().unwrap();
            tail.push_back(line.trim().to_owned());
            if tail.len() > SAID_LINES {
                tail.pop_front();
            }
        }
        let mut running = running().lock().unwrap();
        if let Some(flow) = running.get_mut(&key).filter(|flow| flow.id == id) {
            let changed = flow.address != address || flow.code != code;
            flow.address = address;
            flow.code = code;
            if changed {
                flow.said.notify_waiters();
            }
        }
    }
}

/// The answer of a sign-in that runs: what the user needs, to this caller alone.
fn shown(whose: &Whose, flow: &Running) -> Value {
    whose.said(json!({
        "program": whose.program.name(),
        "host": flow.host,
        "running": !flow.ended,
        "address": flow.address,
        "code": flow.code,
        "asks_code": flow.asks_code && flow.input.is_some(),
        "shows_code": flow.shows_code,
    }))
}

/// Says that a program's sign-in changed: its name, its account when it is an added one, its host and
/// the state only, since every event is stored (`docs/events.md`).
fn announce(daemon: &Daemon, whose: &Whose, host: Option<&str>, state: &str, why: Option<&str>) {
    let (program, account) = (whose.program, whose.account());
    LIST_CHANGES.fetch_add(1, Ordering::SeqCst);
    if matches!(state, "signed_in" | "signed_out") {
        crate::providers::forget_limits(daemon, program.name(), account);
        if state == "signed_in" {
            crate::quota::signed_in(daemon, program.name(), account);
        }
        // The account GitHub counts for, and what it may read, may be another's now.
        if program == Program::Gh {
            crate::forge::shared::another_account();
        }
    }
    let mut data = whose.said(json!({"program": program.name(), "host": host, "state": state}));
    if let Some(why) = why {
        data["why"] = json!(why);
    }
    let _ = daemon.emit("signin.changed", data);
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    program: String,
    /// One the user added, by its name; none is the first one.
    #[serde(default)]
    account: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Code {
    program: String,
    #[serde(default)]
    account: Option<String>,
    code: String,
}

fn program_of(name: &str) -> Result<Program, Failure> {
    Program::of(name).ok_or_else(|| {
        let names: Vec<&str> = ALL.iter().map(|program| program.name()).collect();
        Failure::new(
            "not-found",
            format!(
                "there is no program {name} to sign in: the programs are {}",
                names.join(", ")
            ),
        )
    })
}

/// The host the program is signed in to: the one its row is checked for.
fn host_of(daemon: &Daemon, program: Program) -> Option<String> {
    programs(daemon)
        .into_iter()
        .find(|(known, _)| *known == program)
        .and_then(|(_, host)| host)
}

/// How long a list's answer is given again to the callers that ask it, unless a sign-in changed.
const LIST_KEPT: Duration = Duration::from_secs(2);

/// Bumped by each change of a sign-in: a list read before it is not given again.
static LIST_CHANGES: AtomicU64 = AtomicU64::new(0);

/// The last list, when it was read and the change it was read at: one list runs at a time, and
/// the callers that ask meanwhile wait for it.
fn last_list() -> &'static tokio::sync::Mutex<Option<(tokio::time::Instant, u64, Value)>> {
    static LAST: OnceLock<tokio::sync::Mutex<Option<(tokio::time::Instant, u64, Value)>>> =
        OnceLock::new();
    LAST.get_or_init(Default::default)
}

/// `signin.list`: every program, its state and what can be done about it. Each row runs two
/// programs: callers that ask together or right after one another share one list.
async fn list(daemon: &Daemon) -> Value {
    let mut last = last_list().lock().await;
    let changes = LIST_CHANGES.load(Ordering::SeqCst);
    if let Some((at, read_at, listed)) = &*last
        && *read_at == changes
        && at.elapsed() < LIST_KEPT
    {
        return listed.clone();
    }
    let rows = futures::future::join_all(
        programs(daemon)
            .into_iter()
            .map(|(program, host)| row(program, host)),
    )
    .await;
    let listed = json!({"programs": rows});
    *last = Some((tokio::time::Instant::now(), changes, listed.clone()));
    listed
}

/// What `signin.list` asks (#1315): `checked: false` lists the rows without running a check (each
/// says `checking: true`, to be checked one by one), and `program` checks that one alone.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Listed {
    checked: Option<bool>,
    program: Option<String>,
}

async fn listed(daemon: &Daemon, asked: Listed) -> Answer {
    let rows = asked_rows(daemon, asked).await?;
    // Read each time: a list given again says who needs its programs now.
    Ok(Needs::read(daemon).told(rows))
}

async fn asked_rows(daemon: &Daemon, asked: Listed) -> Answer {
    folders_asked().await;
    if let Some(name) = asked.program {
        let program = program_of(&name)?;
        let host = host_of(daemon, program);
        return Ok(json!({"programs": [row(program, host).await]}));
    }
    if asked.checked == Some(false) {
        let rows = programs(daemon)
            .into_iter()
            .map(|(program, host)| unchecked_row(program, host));
        let rows = futures::future::join_all(rows).await;
        return Ok(json!({"programs": rows}));
    }
    Ok(list(daemon).await)
}

/// The row of a program whose check has not run: what is known without running anything, `checking`
/// until it is.
async fn unchecked_row(program: Program, host: Option<String>) -> Value {
    let mut state = match locate(program).await {
        Ok(found) => shown_row(program, host, found.as_ref(), None, unknown_status()),
        Err(why) => unread_row(program, host, &why),
    };
    state["checking"] = json!(true);
    state
}

/// The row of a program that could not be looked for, for `why`: never said not installed. A window
/// of before says it as one whose check got no answer.
fn unread_row(program: Program, host: Option<String>, why: &str) -> Value {
    let status = Status {
        problem: Some(masked(&format!("no answer in time: {why}"))),
        ..unknown_status()
    };
    let mut state = shown_row(program, host, None, None, status);
    state["found"] = json!(true);
    state
}

async fn row(program: Program, host: Option<String>) -> Value {
    let found = match locate(program).await {
        Ok(found) => found,
        Err(why) => return unread_row(program, host, &why),
    };
    let (version, status) = match &found {
        Some(path) => {
            let (version, status) = tokio::join!(
                crate::programs::version_of(path),
                status(program, path, host.as_deref())
            );
            (version, status)
        }
        None => (None, unknown_status()),
    };
    shown_row(program, host, found.as_ref(), version, status)
}

fn shown_row(
    program: Program,
    host: Option<String>,
    found: Option<&PathBuf>,
    version: Option<String>,
    status: Status,
) -> Value {
    let line = |way: Way| match way {
        Way::Terminal(line) => Some(line),
        Way::Run { .. } => None,
    };
    let sign_in = line(program.sign_in(host.as_deref()));
    let sign_out = line(program.sign_out(host.as_deref()));
    let running = running()
        .lock()
        .unwrap()
        .get(&(program, None))
        .is_some_and(|flow| !flow.ended);
    let installed = found.is_some();
    json!({
        "program": program.name(),
        "title": program.title(),
        "kind": if program.is_agent() { "agent" } else { "forge" },
        "host": host,
        "found": installed,
        "path": found.map(|path| path.display().to_string()),
        "version": version,
        "signed_in": status.signed_in,
        "account": status.account,
        "problem": status.problem,
        "checking": false,
        "can_sign_in": installed && sign_in.is_none(),
        "line": sign_in,
        "sign_out_line": sign_out,
        "running": running,
    })
}

/// `signin.start`: starts the program's own sign-in, and answers once it said the address (and
/// the code it shows), or ended.
async fn start(daemon: Arc<Daemon>, whose: Whose) -> Answer {
    let program = whose.program;
    let host = host_of(&daemon, program);
    let path = located(program).await?;
    let (args, asks_code) = match program.sign_in(host.as_deref()) {
        Way::Run { args, asks_code } => (args, asks_code),
        Way::Terminal(line) => {
            return Err(Failure::new(
                "refused",
                format!(
                    "{} cannot sign in without a terminal: run `{}` in a terminal on this machine",
                    whose.name(),
                    whose.typed(&line)
                ),
            ));
        }
    };
    let wants_code = !asks_code && !matches!(program, Program::Acli | Program::Bkt);
    let (starter, from) = caller(&daemon);
    let id = NEXT_FLOW.fetch_add(1, Ordering::Relaxed);
    let said = {
        let mut flows = running().lock().unwrap();
        match flows.get(&whose.key()) {
            Some(flow) if !flow.ended && flow.starter == starter => {
                return Ok(shown(&whose, flow));
            }
            Some(flow) if !flow.ended => return Err(not_yours(&whose, flow)),
            _ => {}
        }
        let mut command = whose.command(&path, &args);
        command.stdin(match asks_code {
            true => Stdio::piped(),
            false => Stdio::null(),
        });
        let mut child = crate::children::spawn(&mut command).map_err(|error| {
            Failure::new(
                "unavailable",
                format!("{} could not start: {error}", program.name()),
            )
        })?;
        let said = Arc::new(Notify::new());
        let reading = Arc::new(Mutex::new(Reading::default()));
        if let Some(out) = child.stdout.take() {
            tokio::spawn(read_stream(whose.key(), id, out, reading.clone(), None));
        }
        let tail = Tail::default();
        let errors = child.stderr.take().map(|err| {
            tokio::spawn(read_stream(
                whose.key(),
                id,
                err,
                reading,
                Some(tail.clone()),
            ))
        });
        flows.insert(
            whose.key(),
            Running {
                id,
                starter,
                from,
                host: host.clone(),
                address: None,
                code: None,
                asks_code,
                shows_code: wants_code,
                input: child.stdin.take(),
                pasted: None,
                pid: child.id().unwrap_or_default(),
                cancelled: false,
                said: said.clone(),
                ended: false,
            },
        );
        tokio::spawn(follow(
            daemon.clone(),
            whose.clone(),
            id,
            path,
            child,
            errors,
            tail,
        ));
        said
    };
    announce(&daemon, &whose, host.as_deref(), "started", None);
    // The answer waits for what the user needs: the address, and the code a device flow shows.
    let deadline = tokio::time::Instant::now() + SAID_TIME;
    loop {
        let notified = said.notified();
        {
            let flows = running().lock().unwrap();
            let Some(flow) = flows.get(&whose.key()).filter(|flow| flow.id == id) else {
                break;
            };
            let ready = flow.address.is_some() && (flow.code.is_some() || !wants_code);
            if ready || flow.ended {
                return Ok(shown(&whose, flow));
            }
        }
        if tokio::time::timeout_at(deadline, notified).await.is_err() {
            break;
        }
    }
    let flows = running().lock().unwrap();
    match flows.get(&whose.key()).filter(|flow| flow.id == id) {
        Some(flow) => Ok(shown(&whose, flow)),
        None => Ok(whose.said(json!({"program": program.name(), "host": host, "running": false}))),
    }
}

/// The last lines of error output of a failed sign-in, masked as every output is: what the
/// program said, never what it printed on its output (the address and the code are there).
fn said_by(tail: &Tail) -> String {
    let lines: Vec<String> = tail
        .lock()
        .unwrap()
        .iter()
        .map(|line| {
            emails_masked(&named_tokens_masked(&masked(
                &declared::without_credentials(line),
            )))
        })
        .map(|line| line.chars().take(200).collect())
        .collect();
    lines.join(" / ")
}

/// Waits for the sign-in's end (cut after `FLOW_TIME`), then says how it ended: signed in by the
/// program's own status, or why not, in a sentence of Flottille's and, when it failed, the last
/// lines the program said on its error output (masked).
async fn follow(
    daemon: Arc<Daemon>,
    whose: Whose,
    id: u64,
    path: PathBuf,
    mut child: tokio::process::Child,
    errors: Option<tokio::task::JoinHandle<()>>,
    tail: Tail,
) {
    let key = whose.key();
    let ended = tokio::time::timeout(FLOW_TIME, child.wait()).await;
    let pid = child.id();
    if ended.is_err() {
        if let Some(pid) = pid {
            crate::agents::signal_group(pid, libc::SIGKILL);
        }
        let _ = child.wait().await;
    }
    if let Some(errors) = errors {
        // What a program started itself may hold its pipe open: the lines read so far are enough.
        let _ = tokio::time::timeout(Duration::from_secs(1), errors).await;
    }
    let (host, cancelled) = {
        let mut flows = running().lock().unwrap();
        match flows.get_mut(&key).filter(|flow| flow.id == id) {
            Some(flow) => {
                flow.ended = true;
                flow.input = None;
                flow.said.notify_waiters();
                (flow.host.clone(), flow.cancelled)
            }
            None => (None, false),
        }
    };
    let (state, why) = if cancelled {
        ("cancelled", None)
    } else if (whose.added.is_none() || matches!(&ended, Ok(Ok(exit)) if exit.success()))
        // A file an added account had before says nothing of a sign-in that failed.
        && whose.status(&path, host.as_deref()).await.signed_in == Some(true)
    {
        ("signed_in", None)
    } else {
        let why = match &ended {
            Err(_) => format!(
                "{}'s sign-in took more than {} minutes",
                whose.name(),
                FLOW_TIME.as_secs() / 60
            ),
            Ok(Ok(exit)) if exit.success() => format!(
                "{}'s sign-in ended, but {} does not say it is signed in{}",
                whose.name(),
                whose.name(),
                host.as_deref()
                    .map(|host| format!(" to {host}"))
                    .unwrap_or_default()
            ),
            Ok(Ok(exit)) => {
                let said = said_by(&tail);
                format!(
                    "{}'s sign-in ended without signing in (exit code {}){}",
                    whose.name(),
                    exit.code()
                        .map_or_else(|| "none".to_owned(), |code| code.to_string()),
                    if said.is_empty() {
                        String::new()
                    } else {
                        format!(": {said}")
                    }
                )
            }
            Ok(Err(error)) => format!("{}'s sign-in could not be followed: {error}", whose.name()),
        };
        ("failed", Some(why))
    };
    {
        // A sign-in started since, while this one's status was read, is not this one's to end.
        let mut flows = running().lock().unwrap();
        if flows.get(&key).is_some_and(|flow| flow.id == id) {
            flows.remove(&key);
        }
    }
    announce(&daemon, &whose, host.as_deref(), state, why.as_deref());
}

/// `signin.code`: the code the user pasted, written once to the program's input, which closes.
async fn code(daemon: &Daemon, whose: &Whose, code: String) -> Answer {
    let code = code.trim().to_owned();
    if code.is_empty() || code.contains(['\n', '\r']) || code.len() > 4096 {
        return Err(Failure::new(
            "invalid-params",
            "the code is one line of text, as the browser shows it",
        ));
    }
    let (starter, _) = caller(daemon);
    let input = {
        let mut flows = running().lock().unwrap();
        let Some(flow) = flows.get_mut(&whose.key()).filter(|flow| !flow.ended) else {
            return Err(Failure::new(
                "refused",
                format!("{} is not signing in", whose.name()),
            ));
        };
        if flow.starter != starter {
            return Err(not_yours(whose, flow));
        }
        if !flow.asks_code {
            return Err(Failure::new(
                "refused",
                format!("{}'s sign-in asks for no code", whose.name()),
            ));
        }
        let input = flow.input.take().ok_or_else(|| {
            Failure::new(
                "refused",
                format!("{}'s sign-in was already given its code", whose.name()),
            )
        })?;
        flow.pasted = Some(code.clone());
        input
    };
    let mut input = input;
    let mut line = code.into_bytes();
    line.push(b'\n');
    let written = input.write_all(&line).await;
    line.fill(0);
    // Its input closes with it: nothing more is ever written there.
    drop(input);
    written.map_err(|_| {
        Failure::new(
            "unavailable",
            format!("{}'s sign-in no longer reads its input", whose.name()),
        )
    })?;
    Ok(whose.said(json!({"program": whose.program.name()})))
}

/// `signin.cancel`: stops the sign-in, its whole process group.
fn cancel(daemon: &Daemon, whose: &Whose) -> Answer {
    let (starter, _) = caller(daemon);
    let mut flows = running().lock().unwrap();
    let Some(flow) = flows.get_mut(&whose.key()).filter(|flow| !flow.ended) else {
        return Err(Failure::new(
            "refused",
            format!("{} is not signing in", whose.name()),
        ));
    };
    if flow.starter != starter {
        return Err(not_yours(whose, flow));
    }
    stop(flow);
    Ok(whose.said(json!({"program": whose.program.name()})))
}

/// `signin.sign_out`: runs the program's own sign-out, then says its state.
async fn sign_out(daemon: &Daemon, whose: &Whose) -> Answer {
    let program = whose.program;
    let host = host_of(daemon, program);
    let path = located(program).await?;
    let args = match program.sign_out(host.as_deref()) {
        Way::Run { args, .. } => args,
        Way::Terminal(line) => {
            return Err(Failure::new(
                "refused",
                format!(
                    "{} cannot sign out without a terminal: run `{}` in a terminal on this machine",
                    whose.name(),
                    whose.typed(&line)
                ),
            ));
        }
    };
    let ended = ran_whole(whose.command(&path, &args), status_time()).await;
    let signed_in = whose.status(&path, host.as_deref()).await.signed_in;
    if signed_in == Some(true) {
        let why = match ended {
            Ok((false, ..)) => format!("{}'s sign-out failed", whose.name()),
            Err(_) => format!("{}'s sign-out did not end", whose.name()),
            Ok((true, ..)) => format!("{} still says it is signed in", whose.name()),
        };
        announce(daemon, whose, host.as_deref(), "failed", Some(&why));
        return Err(Failure::new("unavailable", why));
    }
    announce(daemon, whose, host.as_deref(), "signed_out", None);
    Ok(whose.said(json!({"program": program.name(), "host": host, "signed_in": signed_in})))
}

/// Answers `signin.list`, `signin.start`, `signin.code`, `signin.cancel` and `signin.sign_out`
/// (`docs/protocol.md`, "The sign-in methods").
pub async fn call(daemon: Arc<Daemon>, method: &str, params: Value) -> Answer {
    let params = if params.is_null() { json!({}) } else { params };
    match method {
        "signin.list" => listed(&daemon, serde_json::from_value(params)?).await,
        "signin.start" => {
            let whose = Whose::asked(&daemon, &serde_json::from_value(params)?)?;
            start(daemon, whose).await
        }
        "signin.code" => {
            let Code {
                program,
                account,
                code: given,
            } = serde_json::from_value(params)?;
            let whose = Whose::asked(&daemon, &Named { program, account })?;
            code(&daemon, &whose, given).await
        }
        "signin.cancel" => cancel(
            &daemon,
            &Whose::asked(&daemon, &serde_json::from_value(params)?)?,
        ),
        "signin.sign_out" => {
            let whose = Whose::asked(&daemon, &serde_json::from_value(params)?)?;
            sign_out(&daemon, &whose).await
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(lines: &[&str]) -> (Option<String>, Option<String>) {
        let mut reading = Reading::default();
        for line in lines {
            reading.line(line);
        }
        (reading.address, reading.code)
    }

    #[test]
    fn acli_signs_in_to_a_site_only_when_one_is_known() {
        let args = |host| match Program::Acli.sign_in(host) {
            Way::Run { args, .. } => args,
            Way::Terminal(line) => panic!("a terminal: {line}"),
        };
        // No project names a site, nor the row: its documented `--web` alone.
        for none in [None, Some("")] {
            assert_eq!(args(none), ["jira", "auth", "login", "--web"]);
        }
        assert_eq!(
            args(Some("example.atlassian.net")),
            [
                "jira",
                "auth",
                "login",
                "--web",
                "--site",
                "example.atlassian.net"
            ]
        );
    }

    #[test]
    fn a_token_said_after_its_name_is_masked_however_it_is_spaced() {
        for (said, masked) in [
            (
                "bad access_token: abc123def456",
                "bad access_token: [masked]",
            ),
            ("bad token:  abc123def456 x", "bad token:  [masked] x"),
            ("bad token:abc123def456 x", "bad token:[masked] x"),
            // A plain word, a number, a name that is no token's: kept.
            ("an invalid token: expired.", "an invalid token: expired."),
            ("an invalid token:  expired.", "an invalid token:  expired."),
            ("max token:100 left", "max token:100 left"),
            ("the tokens: abc123def456", "the tokens: abc123def456"),
            ("at 12:30 abc123def456", "at 12:30 abc123def456"),
        ] {
            assert_eq!(named_tokens_masked(said), masked, "{said}");
        }
    }

    #[test]
    fn gh_says_the_code_after_a_colon_and_the_address_on_the_next_line() {
        assert_eq!(
            read(&[
                "! First copy your one-time code: ABCD-1234",
                "Open this URL to continue in your web browser: https://github.com/login/device",
            ]),
            (
                Some("https://github.com/login/device".into()),
                Some("ABCD-1234".into())
            )
        );
    }

    #[test]
    fn the_code_of_a_recent_gh_is_read_from_its_parentheses() {
        assert_eq!(
            read(&[
                "",
                "! One-time code (ABCD-1234) copied to clipboard",
                "Open this URL to continue in your web browser: https://github.com/login/device",
            ]),
            (
                Some("https://github.com/login/device".into()),
                Some("ABCD-1234".into())
            )
        );
    }

    #[test]
    fn the_code_of_an_older_gh_is_read_after_its_colon() {
        assert_eq!(
            read(&["! First copy your one-time code: ABCD-1234"]).1,
            Some("ABCD-1234".into())
        );
        // glab says it on a line of its own, the same way.
        assert_eq!(
            read(&["", "First copy your one-time code: WDJB-MJHT", ""]).1,
            Some("WDJB-MJHT".into())
        );
    }

    #[test]
    fn a_word_that_is_not_a_code_is_never_shown_as_one() {
        // What gh 2.104.0 prints where no clipboard utility is installed: the line that names the
        // code holds none and the line under it is a sentence ("No" was shown as the code); the
        // code comes on the line after.
        assert_eq!(
            read(&[
                "! Failed to copy one-time code to clipboard",
                "  No clipboard utilities available. Please install xsel, xclip, wl-clipboard",
                "! First copy your one-time code: ABCD-1234",
                "Open this URL to continue in your web browser: https://github.com/login/device",
            ])
            .1,
            Some("ABCD-1234".into())
        );
        // With no code printed at all, none is found: never the first word of the next line.
        assert_eq!(
            read(&[
                "! One-time code copied to clipboard",
                "Open this URL to continue in your web browser: https://github.com/login/device",
            ])
            .1,
            None
        );
        assert_eq!(read(&["one-time code: soon", "and then"]).1, None);
    }

    #[test]
    fn claude_says_the_address_on_the_line_under_and_no_code() {
        assert_eq!(
            read(&[
                "Opening browser to sign in…",
                "If the browser didn't open, visit:",
                "https://claude.example.test/oauth/authorize?state=x",
                "Paste code here if prompted >",
            ]),
            (
                Some("https://claude.example.test/oauth/authorize?state=x".into()),
                None
            )
        );
    }

    #[test]
    fn codex_says_the_code_on_the_line_under() {
        assert_eq!(
            read(&[
                "1. Open this link in your browser and sign in to your account",
                "   https://auth.openai.com/codex/device",
                "",
                "2. Enter this one-time code (expires in 15 minutes)",
                "   WXYZ-12345",
            ]),
            (
                Some("https://auth.openai.com/codex/device".into()),
                Some("WXYZ-12345".into())
            )
        );
    }

    #[test]
    fn gh_names_its_account_on_the_host_s_line() {
        let said = "github.com\n  ✓ Logged in to github.com account octocat (keyring)\n  - \
                    Token: gho_****";
        assert_eq!(gh_account(said, "github.com"), Some("octocat".into()));
        assert_eq!(gh_account(said, "ghe.example.com"), None);
    }

    #[test]
    fn bitbucket_data_center_and_opencode_say_the_line_to_type() {
        assert_eq!(
            Program::Bkt.sign_in(Some("git.example.com")),
            Way::Terminal("bkt auth login https://git.example.com --web-token".into())
        );
        assert_eq!(
            Program::Opencode.sign_in(None),
            Way::Terminal("opencode auth login".into())
        );
    }

    /// Whether the process `pid` still runs: a zombie waiting for its parent does not.
    fn runs(pid: &str) -> bool {
        flottille_system::processes::read(pid.parse().unwrap())
            .is_some_and(|process| !process.ended)
    }

    /// #1185 round 2: a status cut after its time leaves nothing of it running, not even what it
    /// started itself.
    #[tokio::test]
    async fn a_timed_out_status_leaves_no_process_behind() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let started = folder.path().join("started");
        let program = folder.path().join("status");
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\nsleep 60 &\necho $! > {}\nwait\n",
                started.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();

        let ran = ran(&program, &[], Duration::from_millis(500)).await;

        assert!(ran.is_none(), "it was cut");
        let pid = std::fs::read_to_string(&started).unwrap();
        let pid = pid.trim();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while runs(pid) {
            assert!(
                std::time::Instant::now() < deadline,
                "what the status started still runs"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    #[test]
    fn an_address_with_credentials_is_read_without_them() {
        assert_eq!(
            read(&[
                "Open https://oauth2:glpat-inventedTokenOfATest0042@git.example.com/device now"
            ]),
            (Some("https://git.example.com/device".into()), None)
        );
    }
}

//! The user's own `git`, spawned without a shell (`docs/reference/hemera.md` §6, "Git invocation
//! rules"): always `-C <folder>`, never a prompt, every call bounded in time and in output, and a
//! call cut at its limit killed with its group and waited for.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};

// Called by the link once a launch sends a place's code to another machine (#815).
#[cfg_attr(not(test), allow(dead_code))]
pub mod bundle;
pub mod held;
pub mod nested;

/// How long a call may take.
#[derive(Clone, Copy)]
pub enum Class {
    /// Status, rev-parse, log, the fetch of a few branches.
    Read,
    /// Anything that walks the whole tree: worktree add, remove, prune.
    Work,
}

const OUTPUT_LIMIT: u64 = 32 * 1024 * 1024;

impl Class {
    fn limit(self) -> Duration {
        match self {
            Class::Read => Duration::from_secs(30),
            Class::Work => Duration::from_secs(30 * 60),
        }
    }
}

/// What a call that ran to its end gave.
pub struct Output {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Runs `git -C <dir> <args>`. The error is a sentence: git missing, or the call cut.
pub async fn run<S: AsRef<OsStr>>(dir: &Path, args: &[S], class: Class) -> Result<Output, String> {
    run_with(dir, args, class, &[]).await
}

/// [`run`], with `env` set on git besides its own environment.
pub async fn run_with<S: AsRef<OsStr>>(
    dir: &Path,
    args: &[S],
    class: Class,
    env: &[(&str, &OsStr)],
) -> Result<Output, String> {
    let pins = held::pins(dir).await?;
    let pins = pins.iter().map(|(name, value)| (*name, value.as_os_str()));
    let env: Vec<(&str, &OsStr)> = pins.chain(env.iter().copied()).collect();
    let output = run_there(dir, args, class, &env).await?;
    Ok(explained(output, dir, args).await)
}

/// `output` of `git <args>` in `dir`, saying which folder is read-only and what to do where git
/// could not write one.
async fn explained<S: AsRef<OsStr>>(mut output: Output, dir: &Path, args: &[S]) -> Output {
    // The second is what git says of a ref's folder it cannot make, without the system's reason.
    let refused = ["Read-only file system", "unable to create directory for"];
    if output.success || !refused.iter().any(|said| output.stderr.contains(said)) {
        return output;
    }
    // Where it may have written: its folder, its git folder, a folder its line names.
    let dir = dir.to_owned();
    let named: Vec<PathBuf> = args
        .iter()
        .map(|arg| PathBuf::from(arg.as_ref()))
        .filter(|path| path.is_absolute())
        .collect();
    let why = crate::timings::spawn_blocking(move || {
        let real = |path: PathBuf| path.canonicalize().unwrap_or(path);
        let dir = real(dir);
        // Its links followed: a run may have made it one.
        let git = real(held::git_folder(&dir));
        // A copy's is in its repository's, which is the one to name.
        let git = match git.parent() {
            Some(copies) if copies.ends_with("worktrees") => {
                copies.parent().unwrap_or(copies).to_owned()
            }
            _ => git,
        };
        crate::pushed::unwritable(&dir, &git, &named)
    });
    if let Ok(Some(why)) = why.await {
        output.stderr = format!("{}\n{why}", output.stderr.trim_end());
    }
    output
}

/// [`run_with`] in whatever repository git finds from `dir`: for what is read of an agent's own
/// line, which may run in a repository of its own standing in the workspace. Only for what starts
/// no program there (`config`, `rev-parse`, `for-each-ref`).
pub async fn run_there<S: AsRef<OsStr>>(
    dir: &Path,
    args: &[S],
    class: Class,
    env: &[(&str, &OsStr)],
) -> Result<Output, String> {
    let mut command = command(dir, args);
    command.envs(env.iter().copied());
    let command = confined_git(command, false).await?;
    bounded(command, dir, args, class.limit(), OUTPUT_LIMIT, None).await
}

/// The standard output of `git <args>` over a repository that is not trusted, `env` keeping it to a
/// git folder of Flottille's own ([`nested`]) and `input` on its standard input. Its caller bounds
/// it in time.
async fn output_apart(
    dir: &Path,
    args: &[&str],
    env: &[(&str, OsString)],
    input: Option<Vec<u8>>,
) -> Result<String, String> {
    let mut command = command(dir, args);
    command.envs(env.iter().map(|(name, value)| (name, value)));
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let command = confined_git(command, false).await?;
    let limit = Class::Work.limit();
    said(bounded(command, dir, args, limit, OUTPUT_LIMIT, input).await?)
}

/// [`confined_aside`] for the daemon's own git, refused in words of its own where nothing is
/// confined: it is walled like a run (`docs/vault.md`), or not run.
async fn confined_git(
    command: tokio::process::Command,
    lent: bool,
) -> Result<tokio::process::Command, String> {
    if crate::confine::cannot().is_some() {
        return Err(crate::confine::CANNOT_GIT.to_owned());
    }
    confined_aside(command, lent).await
}

/// `command` confined, the user's SSH agent `lent` to it or not, off the runtime's thread.
pub(crate) async fn confined_aside(
    mut command: tokio::process::Command,
    lent: bool,
) -> Result<tokio::process::Command, String> {
    of_ssh(&CONFINING, Class::Read.limit(), move || {
        match lent {
            true => crate::confine::confined_lent(&mut command),
            false => crate::confine::confined(&mut command),
        }
        .map_err(|why| why.to_string())?;
        Ok(command)
    })
    .await?
}

/// The threads that read the user's `ssh` configuration for git at once: one it includes from a
/// folder that never answers holds these, never every thread the daemon may have.
static CONFINING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(16);

/// `read`, which reads the user's `ssh` configuration to confine a command, off the runtime's
/// thread, on one of the `threads` there are for it, given `limit` in all.
async fn of_ssh<T: Send + 'static>(
    threads: &'static tokio::sync::Semaphore,
    limit: Duration,
    read: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let reading = async {
        let thread = threads.acquire().await.map_err(|error| error.to_string())?;
        crate::timings::spawn_blocking(move || {
            let _thread = thread;
            read()
        })
        .await
        .map_err(|error| error.to_string())
    };
    match tokio::time::timeout(limit, reading).await {
        Ok(read) => read.map_err(|why| format!("it was not confined, so it did not run: {why}")),
        Err(_) => Err(format!(
            "it did not run: a file of the user's ssh configuration did not answer within {} s",
            limit.as_secs()
        )),
    }
}

/// [`output`] of `git <subcommand> <args>` that reaches `remote` (`ls-remote`, `fetch`): only the
/// protocol its URL uses, as git resolves it, and only one of [`FETCHED`], git's own upload
/// command over the remote's, and the user's SSH agent lent when that protocol is SSH
/// (`docs/vault.md`, "The runtime folder").
pub async fn output_remote(
    dir: &Path,
    remote: &str,
    subcommand: &str,
    args: &[&str],
    class: Class,
) -> Result<String, String> {
    let url = output(
        dir,
        &["ls-remote", "--get-url", "--end-of-options", remote],
        Class::Read,
    )
    .await?;
    let protocol = protocol(url.trim());
    if !FETCHED.contains(&protocol) {
        return Err(format!(
            "{remote} is reached through {protocol}, which runs a program the remote names: \
             Flottille's own git reaches a remote over {} only",
            FETCHED.join(", ")
        ));
    }
    // The line's own option, since the first `remote.<name>.uploadpack` git reads is the one it
    // takes: the repository's, before any given in the environment. No maintenance after it: one
    // that goes to the background would keep the lent agent past the call.
    let args: Vec<&str> = [
        "-c",
        "maintenance.auto=false",
        "-c",
        "gc.auto=0",
        subcommand,
        "--upload-pack=git-upload-pack",
    ]
    .into_iter()
    .chain(args.iter().copied())
    .collect();
    // Not lent while what its `ssh` reads could have been written by a confined command, and
    // only to the `git` found at the start, never one a run put first in the `PATH`.
    let lendable = protocol == "ssh"
        && of_ssh(&CONFINING, Class::Read.limit(), || {
            crate::pushed::ssh_unlent().is_none()
        })
        .await?;
    let lent = crate::ssh_agent::socket()
        .filter(|_| lendable)
        .zip(program());
    let mut git = match lent {
        Some((_, program)) => command_of(program.as_os_str(), dir, &args),
        None => command(dir, &args),
    };
    git.envs(held::pins(dir).await?);
    git.envs(inherited(reaches));
    if protocol.starts_with("http") {
        git.envs(inherited(signs_in));
    }
    git.env("GIT_ALLOW_PROTOCOL", protocol);
    let lent = lent.map(|(socket, _)| socket);
    if let Some(socket) = lent {
        git.env(crate::ssh_agent::VARIABLE, socket);
    }
    let git = confined_git(git, lent.is_some()).await?;
    let output = bounded(git, dir, &args, class.limit(), OUTPUT_LIMIT, None).await?;
    said(explained(output, dir, &args).await)
}

/// The credential helpers of the user's own settings (the system's, then the user's), each as
/// its setting's name and the helper it names, read at the daemon's start: never a credential.
static HELPERS: OnceLock<Vec<(String, String)>> = OnceLock::new();

/// The credential helpers the user's own settings give one forge alone, read at the daemon's
/// start: each `includeIf "hasconfig:remote.*.url:…"` condition (its key) with the helpers of the
/// file it includes. Git includes such a file only where a repository's remotes match, which no
/// read without a repository says.
static FORGE_HELPERS: OnceLock<Vec<ForgeHelpers>> = OnceLock::new();

/// An `includeIf "hasconfig:…"` condition of the user's settings, and the credential helpers of
/// the file it includes.
pub type ForgeHelpers = (String, Vec<(String, String)>);

/// The settings `args` of `git config` lists, read at the daemon's start by its own git, confined:
/// a git only root may change is not always found, and the one of the `PATH` may be a run's.
pub(crate) fn start_read<S: AsRef<OsStr>>(args: &[S]) -> String {
    start_output(args)
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default()
}

/// [`start_read`], None where git could not read them: it did not run, or it failed (`git config`
/// exits with 1 where nothing matches, which is a read).
pub(crate) fn start_listed<S: AsRef<OsStr>>(args: &[S]) -> Option<String> {
    let output = start_output(args)?;
    matches!(output.status.code(), Some(0 | 1))
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn start_output<S: AsRef<OsStr>>(args: &[S]) -> Option<std::process::Output> {
    let mut command = command_of(own(), Path::new("/"), args);
    crate::confine::confined(&mut command).ok()?;
    let mut command = command.into_std();
    command.stderr(Stdio::null());
    crate::children::spawn_std(&mut command)
        .and_then(std::process::Child::wait_with_output)
        .ok()
}

/// The entries of `git config --null --get-regexp`, each its key and its value.
pub(crate) fn entries(listed: &str) -> Vec<(String, String)> {
    listed
        .split('\0')
        .filter_map(|entry| entry.split_once('\n'))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// Reads the user's credential helpers, before the daemon reads any repository: git sends a
/// sign-in to `store` on every helper it knows, a repository's own too.
pub fn find_helpers() {
    const HELPER: &str = r"^credential\.(.*\.)?helper$";
    HELPERS.get_or_init(|| {
        ["--system", "--global"]
            .into_iter()
            .flat_map(|scope| {
                entries(&start_read(&[
                    "config",
                    scope,
                    "--includes",
                    "--null",
                    "--get-regexp",
                    HELPER,
                ]))
            })
            .collect()
    });
    FORGE_HELPERS.get_or_init(|| {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let mut found = Vec::new();
        for scope in ["--system", "--global"] {
            let listed = start_read(&[
                "config",
                scope,
                "--includes",
                "--null",
                "--show-origin",
                "--get-regexp",
                r"^includeif\.hasconfig:.*\.path$",
            ]);
            let mut parts = listed.split('\0');
            while let (Some(origin), Some(entry)) = (parts.next(), parts.next()) {
                let Some((condition, value)) = entry.split_once('\n') else {
                    continue;
                };
                let file = match value.strip_prefix("~/") {
                    Some(rest) => home.as_ref().map(|home| home.join(rest)),
                    None => origin
                        .strip_prefix("file:")
                        .and_then(|file| Path::new(file).parent())
                        .map(|folder| folder.join(value)),
                };
                let Some(file) = file else { continue };
                let file = file.to_string_lossy().into_owned();
                let helpers = entries(&start_read(&[
                    "config",
                    "--file",
                    &file,
                    "--includes",
                    "--null",
                    "--get-regexp",
                    HELPER,
                ]));
                if !helpers.is_empty() {
                    found.push((condition.to_owned(), helpers));
                }
            }
        }
        found
    });
}

/// [`FORGE_HELPERS`].
pub fn forge_helpers() -> &'static [ForgeHelpers] {
    FORGE_HELPERS.get().map(Vec::as_slice).unwrap_or_default()
}

/// A settings file of git's that holds `helpers` (each a setting's name, `credential.helper` or
/// `credential.<url>.helper`, and its value), and nothing else.
pub fn helpers_file(helpers: &[(String, String)]) -> String {
    let quoted = |text: &str| {
        text.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\t', "\\t")
    };
    let mut file = String::new();
    for (name, helper) in helpers {
        let Some(middle) = name
            .strip_prefix("credential.")
            .and_then(|rest| rest.strip_suffix("helper"))
        else {
            continue;
        };
        match middle.strip_suffix('.') {
            Some(url) if !url.contains('\n') => {
                file.push_str(&format!("[credential \"{}\"]\n", quoted(url)));
            }
            Some(_) => continue,
            None if middle.is_empty() => file.push_str("[credential]\n"),
            None => continue,
        }
        file.push_str(&format!("\thelper = \"{}\"\n", quoted(helper)));
    }
    file
}

/// The protocols a push the gate let through may use outside the sandbox
/// (`GIT_ALLOW_PROTOCOL`): git's own network transports, as for the daemon's fetch, never `ext::`
/// nor a remote helper a run's settings name; not a path, whose receiving git runs the hooks and
/// settings of a repository a run may have made (`runs::to_paths`); and not SSH where the user's
/// agent is `lent` to no push (`pushed::unlent`).
pub fn push_protocols(lent: bool) -> String {
    let allowed: Vec<&str> = FETCHED
        .into_iter()
        .filter(|protocol| *protocol != "file")
        .filter(|protocol| lent || *protocol != "ssh")
        .collect();
    allowed.join(":")
}

/// The settings that leave git the user's own credential helpers alone: an empty
/// `credential.helper` empties the list read so far, and the command's scope is read last.
pub fn helper_settings() -> Vec<(String, String)> {
    std::iter::once(("credential.helper".to_owned(), String::new()))
        .chain(HELPERS.get().into_iter().flatten().cloned())
        .collect()
}

/// [`helper_settings`], as `-c` options.
fn helpers() -> Vec<String> {
    helper_settings()
        .into_iter()
        .flat_map(|(name, helper)| ["-c".to_owned(), format!("{name}={helper}")])
        .collect()
}

/// The `git` a push the gate let through runs: the one of the daemon's `PATH` that only root may
/// change, found at its start, its links followed. Never one a run put first in the `PATH` since
/// (`~/.local/bin` is the user's, so a run's to write).
static GIT: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Why a push the gate let through is refused where no such `git` was found.
pub const UNFOUND: &str = "no git of the daemon's PATH is owned by root in a folder owned by \
     root, and a push goes outside the sandbox only through one: install git from the system's \
     packages, then restart the daemon";

/// The `git` the daemon runs for itself (statuses, worktrees, its fetch), confined: the one
/// only root may change when there is one, else the first of its `PATH`, found at its start and
/// its links followed. Never one a run put in the `PATH` since. `None` where none was found.
static OWN: OnceLock<Option<PathBuf>> = OnceLock::new();

/// The `git` a test build runs for itself in place of [`OWN`]'s, to watch what the daemon asks
/// of it. Never read by a release build, never the git of a push the gate let through.
const TEST_GIT: &str = "FLOTTILLE_TEST_GIT";

/// Finds the `git` of [`GIT`] and [`OWN`] at the daemon's start, before anything runs.
pub fn find_git() {
    if OWN.get().is_some() {
        return;
    }
    let found = crate::ssh_agent::candidates("git");
    let chosen = crate::ssh_agent::chosen(found.into_iter().flat_map(behind_apple_s).collect());
    GIT.get_or_init(|| {
        let found = chosen
            .clone()
            .filter(|(_, rooted)| *rooted)
            .map(|(git, _)| git);
        if found.is_none() {
            eprintln!("flottille daemon: {UNFOUND}");
        }
        found
    });
    OWN.get_or_init(|| {
        if cfg!(debug_assertions)
            && let Some(git) = std::env::var_os(TEST_GIT)
        {
            return Some(PathBuf::from(git));
        }
        chosen.map(|(git, _)| git)
    });
}

/// `git`, or the ones Apple's own `/usr/bin/git` stands for: that one is no git but a program that
/// starts the one of the developer tools, by a path it keeps in a file of the user's temporary
/// folder, which any run may write. It is so judged and run as itself: the one the user selected,
/// and that of the command line tools, which is root's where Xcode is often the user's own.
fn behind_apple_s(git: PathBuf) -> Vec<PathBuf> {
    if !cfg!(target_os = "macos") || git != Path::new("/usr/bin/git") {
        return vec![git];
    }
    let mut asked = std::process::Command::new("/usr/bin/xcode-select");
    asked
        .arg("-p")
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let selected = crate::children::spawn_std(&mut asked)
        .and_then(std::process::Child::wait_with_output)
        .ok()
        .filter(|output| output.status.success())
        .map(|output| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim_end()));
    selected
        .into_iter()
        .chain([PathBuf::from("/Library/Developer/CommandLineTools")])
        .filter_map(|tools| tools.join("usr/bin/git").canonicalize().ok())
        .collect()
}

/// The `PATH` that finds nothing: a path to no folder. An empty one is the current folder to
/// `execvp` and to some shells, where git runs from.
pub const NO_PATH: &str = "/nonexistent/flottille-no-path";

/// Makes `folder`, in the daemon's runtime folder (out of every confined command's reach), the
/// one folder of the `PATH` of a push the gate let through, made for each push (`push_folder`):
/// a link to each program of the daemon's `PATH` that only root may change, under its name, in
/// the folders the `PATH` names that only root may change (each, and every folder on the way, is
/// root's, and no one else may write it). A program the user's settings name by a bare name (a
/// credential helper's `!gh auth git-credential`, `ssh` in a wrapper) is then never one a run
/// put first. A name whose first program is not only root's (a file of the user's in
/// `/usr/local/bin`, a link to one, a link that leads nowhere) has none. Each link names the
/// program under its own name, not where it leads now: a versioned link (`python3`) follows an
/// upgrade, which only root makes. [`NO_PATH`] where the folder cannot be made.
pub fn rooted_folder(folder: &Path) -> PathBuf {
    let _ = std::fs::remove_dir_all(folder);
    use std::os::unix::fs::DirBuilderExt;
    let made = std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder);
    if let Err(error) = made {
        eprintln!(
            "flottille daemon: cannot make {}, so a push the gate lets through finds no program \
             by its bare name: {error}",
            folder.display()
        );
        return PathBuf::from(NO_PATH);
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut named: std::collections::BTreeSet<OsString> = Default::default();
    for dir in std::env::split_paths(&path).filter_map(|dir| dir.canonicalize().ok()) {
        if !only_root_may_change(&dir) {
            continue;
        }
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let target = entry.path().canonicalize();
            if target.as_ref().is_ok_and(|target| target.is_dir()) || !named.insert(name.clone()) {
                continue;
            }
            match target {
                Ok(target) if only_root_may_change(&target) => {
                    let _ = std::os::unix::fs::symlink(entry.path(), folder.join(&name));
                }
                _ => eprintln!(
                    "flottille daemon: {} is not only root's to change, so a push the gate lets \
                     through does not run it by its bare name",
                    entry.path().display()
                ),
            }
        }
    }
    folder.to_owned()
}

/// Whether only root may change `path`, a program or a folder: it and every folder on the way to
/// it are root's, and neither their group nor others may write them. The one rule of what a
/// push the gate let through, or the daemon's own git, may run.
pub(crate) fn only_root_may_change(path: &Path) -> bool {
    path.ancestors().all(root_s_alone)
}

/// Whether `path` is root's, and neither its group nor others may write it.
fn root_s_alone(folder: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(folder).is_ok_and(|m| m.uid() == 0 && m.mode() & 0o022 == 0)
}

/// The `git` the daemon runs for itself: [`OWN`]'s, `git` of the `PATH` where nothing was
/// searched (the command line, the crate's own tests), and none where the daemon found none.
pub fn own() -> &'static OsStr {
    match OWN.get() {
        None => OsStr::new("git"),
        Some(Some(git)) => git.as_os_str(),
        // A path that is no program: the call says git is missing, and nothing planted since
        // in the `PATH` runs.
        Some(None) => OsStr::new("/nonexistent/flottille-found-no-git"),
    }
}

/// The `git` found at the start, if one only root may change was.
pub fn program() -> Option<&'static Path> {
    GIT.get()?.as_deref()
}

/// The protocols the daemon's own git reaches a remote with: git's own transports. Any other
/// (`ext::`, a `git-remote-<name>` of the `PATH`) runs a program the remote's URL names.
const FETCHED: [&str; 5] = ["ssh", "https", "http", "git", "file"];

/// The name `GIT_ALLOW_PROTOCOL` knows the transport of `url` by, read as git reads it: a
/// helper's `<name>::`, a scheme (`ssh` for its other spellings), `ssh` for `host:path`, `file`
/// for a path.
fn protocol(url: &str) -> &str {
    let scheme = url
        .find(|c: char| !(c.is_ascii_alphanumeric() || "+.-".contains(c)))
        .map_or(url, |end| &url[..end]);
    let rest = &url[scheme.len()..];
    if !scheme.is_empty() && rest.starts_with("::") {
        return scheme;
    }
    if !scheme.is_empty() && rest.starts_with("://") {
        return match scheme {
            "git+ssh" | "ssh+git" => "ssh",
            scheme => scheme,
        };
    }
    match url.find(':') {
        Some(colon) if !url[..colon].contains('/') => "ssh",
        _ => "file",
    }
}

/// The `ssh` git runs: the one found at the daemon's start, quoted for the shell git reads
/// `GIT_SSH_COMMAND` with, and its [`SSH_OPTIONS`].
pub fn ssh_command() -> OsString {
    let ssh = match crate::ssh_agent::ssh() {
        Some(ssh) => {
            let quoted = ssh.as_os_str().to_string_lossy().replace('\'', "'\\''");
            format!("'{quoted}'")
        }
        None => "ssh".into(),
    };
    let mut command = format!("{ssh} {SSH_OPTIONS}");
    // A test build's machine configuration, read in place of the account's: one that includes a
    // root-owned file, whatever the machine's own includes (`ssh_owned.rs`).
    if let Some(system) =
        std::env::var_os(crate::ssh_owned::SYSTEM).filter(|_| cfg!(debug_assertions))
    {
        let quoted = system.to_string_lossy().replace('\'', "'\\''");
        command.push_str(&format!(" -F '{quoted}'"));
    }
    command.into()
}

/// The options every `ssh` the daemon's git runs is given first, which win over the
/// configuration's and the later options': no connection shared through a master socket (one in
/// the read-only `~/.ssh` cannot be made, one elsewhere any run could use), and the agent
/// forwarded to no host.
pub const SSH_OPTIONS: &str = "-o ControlMaster=no -o ControlPath=none -o ForwardAgent=no";

/// Runs `words` (`git`, its global options, its command) in `dir` with the environment `env` and
/// no other, `input` on its standard input: a git line of an agent's, read before it runs, in
/// the environment of its run. Unlike `command`, it adds no `-c` of its own: the run's
/// environment already sets `core.hooksPath`, and the line's global options, approved with the
/// line, apply to what is read for it as they apply to the line itself.
pub async fn run_in<S: AsRef<OsStr>>(
    dir: &Path,
    words: &[S],
    env: &BTreeMap<OsString, OsString>,
    input: Option<Vec<u8>>,
) -> Result<Output, String> {
    // Git starts from it, which its caller's thread waits for.
    held::answers(dir).await?;
    // It runs the line's own options and its transport (a remote's helper, its ssh command), as
    // the run would: kept from what a run is kept from.
    let command = confined_git(read_in(dir, words, env, input.is_some()), false).await?;
    let limit = Class::Read.limit();
    bounded(command, dir, &words[1..], limit, OUTPUT_LIMIT, input).await
}

/// [`run_in`] outside the sandbox: for what a push the gate let through reads before it goes (its
/// dry run, what its remote has, the commits it sends), from the folder it runs from and signed
/// in as the push itself is (`runs::lifted`).
pub async fn run_outside<S: AsRef<OsStr>>(
    dir: &Path,
    words: &[S],
    env: &BTreeMap<OsString, OsString>,
    input: Option<Vec<u8>>,
) -> Result<Output, String> {
    held::answers(dir).await?;
    let command = read_in(dir, words, env, input.is_some());
    let limit = Class::Read.limit();
    bounded(command, dir, &words[1..], limit, OUTPUT_LIMIT, input).await
}

/// The command of [`run_in`] and [`run_outside`]: never a prompt, nowhere to answer it.
fn read_in<S: AsRef<OsStr>>(
    dir: &Path,
    words: &[S],
    env: &BTreeMap<OsString, OsString>,
    input: bool,
) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(&words[0]);
    command
        .args(&words[1..])
        .current_dir(dir)
        .env_clear()
        .envs(env)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .stdin(if input { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    command
}

/// [`command`] of the program `git`, confined, for a caller that cannot wait on the runtime (the
/// gate, while it judges a line): its caller bounds it in time.
pub fn blocking<S: AsRef<OsStr>>(
    git: &OsStr,
    dir: &Path,
    args: &[S],
) -> std::io::Result<std::process::Command> {
    let mut command = command_of(git, dir, args);
    crate::confine::confined(&mut command)?;
    Ok(command.into_std())
}

fn command<S: AsRef<OsStr>>(dir: &Path, args: &[S]) -> tokio::process::Command {
    command_of(own(), dir, args)
}

/// What git, and the user's own programs it may start (a filter, a credential helper), need of the
/// daemon's environment: where things are, the user's git settings and name, the way out. Nothing
/// else is given: what the daemon was started with may hold a sign-in.
const NEEDED: [&str; 45] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "TZ",
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_CTYPE",
    "LC_MESSAGES",
    "LOCALE_ARCHIVE",
    "LD_LIBRARY_PATH",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_RUNTIME_DIR",
    "EMAIL",
    "GIT_AUTHOR_NAME",
    "GIT_AUTHOR_EMAIL",
    "GIT_COMMITTER_NAME",
    "GIT_COMMITTER_EMAIL",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_SYSTEM",
    "GIT_CONFIG_NOSYSTEM",
    "GIT_CONFIG_COUNT",
    "GIT_EXEC_PATH",
    "GIT_CEILING_DIRECTORIES",
    "GIT_DISCOVERY_ACROSS_FILESYSTEM",
    "GIT_LFS_SKIP_SMUDGE",
    "GIT_SSL_CAINFO",
    "GIT_SSL_CAPATH",
    "GIT_SSL_NO_VERIFY",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NIX_SSL_CERT_FILE",
    "CURL_CA_BUNDLE",
    "http_proxy",
    "https_proxy",
    "HTTPS_PROXY",
    "all_proxy",
    "ALL_PROXY",
    "no_proxy",
    "NO_PROXY",
];

fn needed(name: &str) -> bool {
    NEEDED.contains(&name)
        || name.starts_with("GIT_CONFIG_KEY_")
        || name.starts_with("GIT_CONFIG_VALUE_")
}

/// What reaching a remote may take beside [`NEEDED`]: a Kerberos sign-in, over SSH as over HTTPS.
fn reaches(name: &str) -> bool {
    ["KRB5CCNAME", "KRB5_CONFIG"].contains(&name)
}

/// What git and the user's credential helper may sign in to an HTTPS remote with, beside those.
fn signs_in(name: &str) -> bool {
    crate::runs::FORGE_TOKENS.contains(&name)
        || crate::runs::FORGE_CONFIGS.contains(&name)
        || [
            "GNUPGHOME",
            "PASSWORD_STORE_DIR",
            "GIT_SSL_CERT",
            "GIT_SSL_KEY",
        ]
        .contains(&name)
        || name.starts_with("GIT_PROXY_SSL_")
        || name.starts_with("GCM_")
}

/// The variables of the daemon's environment whose name `given` takes.
fn inherited(given: fn(&str) -> bool) -> impl Iterator<Item = (OsString, OsString)> {
    std::env::vars_os().filter(move |(name, _)| name.to_str().is_some_and(given))
}

/// `args` with git told, where it compares the files, to run nothing in a repository standing in
/// this one: it would start another git there, under that repository's own settings. A commit made
/// in it is still seen. On the line, since a setting loses to the repository's `.gitmodules`.
fn outside_nested<S: AsRef<OsStr>>(args: &[S]) -> Vec<&OsStr> {
    let mut args: Vec<&OsStr> = args.iter().map(AsRef::as_ref).collect();
    let mut at = 0;
    while let Some(word) = args.get(at).copied().and_then(|word| word.to_str()) {
        match word {
            "-c" => at += 2,
            word if word.starts_with('-') => at += 1,
            "status" | "diff" | "diff-index" | "diff-files" => {
                args.insert(at + 1, OsStr::new("--ignore-submodules=dirty"));
                break;
            }
            _ => break,
        }
    }
    args
}

fn command_of<S: AsRef<OsStr>>(git: &OsStr, dir: &Path, args: &[S]) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(git);
    command
        .env_clear()
        .envs(inherited(needed))
        .arg("-C")
        .arg(dir)
        // A repository's own config may name programs (a file system monitor, hooks): the daemon
        // reads and edits repositories of the user's, it never runs what they say.
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "fetch.recurseSubmodules=false",
            "-c",
            "submodule.recurse=false",
            // It would run the program that checks signatures, and mix its words in what is read.
            "-c",
            "log.showSignature=false",
        ])
        .args(helpers())
        .args(outside_nested(args))
        // A fetch that needs credentials fails at once; stored credentials still work.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        // No SSH agent but where `output_remote` lends it (its variable is not in `NEEDED`), and
        // the `ssh` found at the start, over a repository's `core.sshCommand`.
        .env("GIT_SSH_COMMAND", ssh_command())
        // No remote reached but by `output_remote`, which names its one protocol: not the
        // promisor remote a partial clone asks for a missing object while it reads.
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        // Set and empty, they win over the `core.gitProxy` and `core.askPass` a repository's
        // settings name, and name no program.
        .env("GIT_PROXY_COMMAND", "")
        .env("GIT_ASKPASS", "")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    // The crate's own tests never read the configuration of the machine they run on.
    #[cfg(test)]
    command
        .env("HOME", tests::home())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    command
}

/// Runs `command`, cut after `time` or past `output` bytes on either stream.
async fn bounded<S: AsRef<OsStr>>(
    mut command: tokio::process::Command,
    dir: &Path,
    args: &[S],
    time: Duration,
    output: u64,
    input: Option<Vec<u8>>,
) -> Result<Output, String> {
    let mut child = crate::children::spawn(&mut command).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => "git is not on the PATH".to_owned(),
        _ => format!("cannot run git: {error}"),
    })?;
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let stdin = child.stdin.take();
    // Written beside the reads: git may write before it has read all of it.
    let write = async move {
        if let (Some(mut stdin), Some(input)) = (stdin, input) {
            use tokio::io::AsyncWriteExt;
            // A git that exits before reading it all is answered by its exit, not by this.
            let _ = stdin.write_all(&input).await;
        }
        Ok::<(), Cut>(())
    };
    // The first stream past its limit stops the call: git would block on a full pipe.
    let ran = tokio::time::timeout(time, async {
        tokio::try_join!(
            read(&mut stdout, output),
            read(&mut stderr, output),
            write,
            async { child.wait().await.map_err(Cut::Failed) },
        )
    })
    .await;
    let shown = || {
        args.iter()
            .map(|arg| arg.as_ref().to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let cut = |what: &str| format!("git {} in {} was stopped: {what}", shown(), dir.display());
    match ran {
        Ok(Ok((stdout, stderr, (), status))) => Ok(Output {
            success: status.success(),
            stdout,
            stderr,
        }),
        Ok(Err(Cut::TooLong)) => {
            kill(&mut child).await;
            Err(cut(&format!("it wrote more than {}", size(output))))
        }
        Ok(Err(Cut::Failed(error))) => {
            kill(&mut child).await;
            Err(format!("git {} in {}: {error}", shown(), dir.display()))
        }
        Err(_) => {
            kill(&mut child).await;
            Err(cut(&format!("it took more than {} s", time.as_secs())))
        }
    }
}

/// Runs git and fails, with git's own words, unless it succeeds: its standard output.
pub async fn output<S: AsRef<OsStr>>(
    dir: &Path,
    args: &[S],
    class: Class,
) -> Result<String, String> {
    output_with(dir, args, class, &[]).await
}

/// Whether the repository in `folder` has no remote at all; not when git cannot say it.
pub async fn is_local_only(folder: &Path) -> bool {
    output(folder, &["remote"], Class::Read)
        .await
        .is_ok_and(|remotes| remotes.trim().is_empty())
}

/// [`output`], with `env` set on git besides its own environment.
pub async fn output_with<S: AsRef<OsStr>>(
    dir: &Path,
    args: &[S],
    class: Class,
    env: &[(&str, &OsStr)],
) -> Result<String, String> {
    said(run_with(dir, args, class, env).await?)
}

/// [`output`] of [`run_there`].
pub async fn output_there<S: AsRef<OsStr>>(
    dir: &Path,
    args: &[S],
    class: Class,
) -> Result<String, String> {
    said(run_there(dir, args, class, &[]).await?)
}

/// What a call that ran to its end gave on success, or its error in git's own words, masked.
fn said(output: Output) -> Result<String, String> {
    if output.success {
        return Ok(output.stdout);
    }
    let said = output.stderr.trim();
    Err(if said.is_empty() {
        "git failed and said nothing".to_owned()
    } else {
        let env = std::env::vars_os().collect();
        flottille_core::secrets::mask(said, &env)
    })
}

/// Why a call stopped before its end, other than its time.
enum Cut {
    TooLong,
    Failed(std::io::Error),
}

/// One stream to its end, failing once it is past `limit` bytes.
async fn read(stream: &mut (impl AsyncRead + Unpin), limit: u64) -> Result<String, Cut> {
    let mut bytes = Vec::new();
    stream
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(Cut::Failed)?;
    if bytes.len() as u64 > limit {
        return Err(Cut::TooLong);
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn size(bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    if bytes.is_multiple_of(MB) {
        format!("{} MB", bytes / MB)
    } else {
        format!("{bytes} bytes")
    }
}

/// Kills the call and its group, and waits until it has exited.
async fn kill(child: &mut tokio::process::Child) {
    if let Some(pid) = child.id() {
        // SAFETY: kill has no precondition; the group is the child's own (process_group(0)).
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
    }
    let _ = child.kill().await;
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_bare_name_links_to_the_program_of_its_own_name_in_the_path() {
        let dir = tempfile::tempdir().unwrap();

        let folder = rooted_folder(&dir.path().join("path"));

        // `sh` is a link to another program almost everywhere (`dash`, `bash`): the link to the
        // name, not to what it leads to now, follows an upgrade that moves it.
        let sh = std::fs::read_link(folder.join("sh")).unwrap();
        assert_eq!(sh.file_name(), Some(OsStr::new("sh")), "{sh:?}");
    }

    #[test]
    fn a_link_folder_that_cannot_be_made_is_a_path_that_finds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();

        let folder = rooted_folder(&file.join("path"));

        // An empty one is the current folder to `execvp`: where git runs from.
        assert!(folder.is_absolute(), "{folder:?}");
        assert!(!folder.exists(), "{folder:?}");
    }

    #[test]
    fn the_ssh_git_runs_shares_no_connection_and_forwards_no_agent() {
        // First, so that neither `~/.ssh/config` nor a later option sets them: a master socket
        // in the read-only `~/.ssh` could not be made, and one made elsewhere any run could use.
        let ssh = ssh_command();
        assert!(
            ssh.to_string_lossy()
                .ends_with(" -o ControlMaster=no -o ControlPath=none -o ForwardAgent=no"),
            "{ssh:?}"
        );
    }

    /// An empty home of the tests' own, for every git they run.
    pub(crate) fn home() -> &'static Path {
        static HOME: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
        HOME.get_or_init(|| tempfile::tempdir().expect("a temporary home"))
            .path()
    }

    /// `git` with no configuration of the user's.
    fn isolated(dir: &Path, args: &[&str]) -> tokio::process::Command {
        let mut command = command(dir, args);
        command
            .env("HOME", dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        command
    }

    async fn git(dir: &Path, args: &[&str]) -> String {
        let output = bounded(
            isolated(dir, args),
            dir,
            args,
            Duration::from_secs(30),
            1 << 20,
            None,
        )
        .await
        .unwrap();
        assert!(output.success, "{args:?}: {}", output.stderr);
        output.stdout.trim().to_owned()
    }

    #[test]
    fn git_is_told_to_enter_no_nested_repository_wherever_it_compares_files() {
        let told = |args: &[&str]| {
            outside_nested(args)
                .iter()
                .map(|word| word.to_str().unwrap().to_owned())
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(
            told(&["--no-optional-locks", "status", "-z"]),
            "--no-optional-locks status --ignore-submodules=dirty -z"
        );
        assert_eq!(
            told(&["-c", "core.quotePath=false", "diff", "HEAD"]),
            "-c core.quotePath=false diff --ignore-submodules=dirty HEAD"
        );
        assert_eq!(told(&["log", "status"]), "log status");
        assert_eq!(told(&["-c"]), "-c");
    }

    #[test]
    fn git_is_given_the_way_and_the_settings_of_the_user_and_no_sign_in() {
        for name in ["PATH", "HOME", "GIT_CONFIG_GLOBAL", "GIT_CONFIG_VALUE_3"] {
            assert!(needed(name), "{name}");
        }
        for name in [
            "GH_TOKEN",
            "SSH_AUTH_SOCK",
            "DBUS_SESSION_BUS_ADDRESS",
            "GIT_DIR",
            "GIT_EXTERNAL_DIFF",
            "ACME_API_KEY",
        ] {
            assert!(!needed(name), "{name}");
        }
        for name in ["GH_TOKEN", "GIT_SSL_KEY", "GIT_PROXY_SSL_CERT"] {
            assert!(signs_in(name) && !reaches(name), "{name}");
        }
        assert!(reaches("KRB5CCNAME"));
        assert!(!signs_in("ACME_API_KEY"));
    }

    #[test]
    fn the_protocol_of_a_remote_is_read_as_git_reads_its_url() {
        for (url, protocol) in [
            ("git@forge.invalid:acme/app.git", "ssh"),
            ("forge.invalid:acme/app.git", "ssh"),
            ("ssh://git@forge.invalid/acme/app.git", "ssh"),
            ("git+ssh://forge.invalid/acme/app.git", "ssh"),
            ("https://forge.invalid/acme/app.git", "https"),
            ("http://127.0.0.1:8080/app.git", "http"),
            ("git://forge.invalid/app.git", "git"),
            ("file:///srv/app.git", "file"),
            ("/srv/app.git", "file"),
            ("../app.git", "file"),
            ("./a:b", "file"),
            ("ext::ssh -W %h:%p forge.invalid", "ext"),
            ("foo::forge.invalid/app", "foo"),
            ("foo://forge.invalid/app", "foo"),
        ] {
            assert_eq!(super::protocol(url), protocol, "{url}");
        }
    }

    #[test]
    fn a_helper_s_protocol_is_never_fetched() {
        for url in [
            "ext::sh -c true",
            "foo::forge.invalid/app",
            "foo://forge.invalid",
        ] {
            assert!(!FETCHED.contains(&super::protocol(url)), "{url}");
        }
    }

    #[test]
    fn the_helpers_of_one_forge_are_written_as_git_reads_them() {
        let helpers = vec![
            (
                "credential.helper".to_owned(),
                "!f() { echo \"a\\b\"; }; f".to_owned(),
            ),
            (
                "credential.https://forge.invalid/a\"b.helper".to_owned(),
                "store --file ~/.forge\tcredentials".to_owned(),
            ),
            ("credential.helper".to_owned(), String::new()),
        ];
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("helpers");
        std::fs::write(&file, helpers_file(&helpers)).unwrap();

        let read = std::process::Command::new("git")
            .args(["config", "--null", "--file"])
            .arg(&file)
            .args(["--get-regexp", "^credential"])
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();

        assert!(read.status.success(), "{read:?}");
        assert_eq!(entries(&String::from_utf8_lossy(&read.stdout)), helpers);
    }

    #[tokio::test]
    async fn an_output_past_its_limit_stops_git_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        git(dir, &["init", "--quiet"]).await;
        // More than a pipe holds: git blocks on writing once nobody reads.
        std::fs::write(dir.join("big"), "x".repeat(300 * 1024)).unwrap();
        let blob = git(dir, &["hash-object", "-w", "big"]).await;
        let args = ["cat-file", "-p", blob.as_str()];

        let started = std::time::Instant::now();
        let cut = bounded(
            isolated(dir, &args),
            dir,
            &args,
            Duration::from_secs(5),
            1024,
            None,
        )
        .await;

        let message = cut.err().expect("the call is cut");
        assert!(
            message.ends_with("it wrote more than 1024 bytes"),
            "{message}"
        );
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    #[tokio::test]
    async fn an_error_output_past_its_limit_is_cut_too() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        git(dir, &["init", "--quiet"]).await;
        // Git names the revision it cannot find: its error is longer than the limit.
        let missing = "a".repeat(5000);
        let args = ["show", "--end-of-options", missing.as_str()];

        let cut = bounded(
            isolated(dir, &args),
            dir,
            &args,
            Duration::from_secs(5),
            1024,
            None,
        )
        .await;

        let message = cut.err().expect("the call is cut");
        assert!(
            message.ends_with("it wrote more than 1024 bytes"),
            "{message}"
        );
    }

    /// What confines a git reads the user's `ssh` configuration, which may never answer: a git of
    /// an agent's line waits for a thread of its own for it, and its caller's goes on.
    #[tokio::test]
    async fn a_git_of_an_agent_s_line_is_confined_off_its_caller_s_thread() {
        let dir = tempfile::tempdir().unwrap();
        let env = std::env::vars_os().collect();
        // As a configuration that does not answer holds them.
        let threads = CONFINING.acquire_many(16).await.unwrap();
        let words = ["git", "--version"];
        let mut asked = std::pin::pin!(run_in(dir.path(), &words, &env, None));

        let early = tokio::time::timeout(Duration::from_millis(500), &mut asked).await;

        assert!(early.is_err(), "it was confined on the caller's thread");
        drop(threads);
        assert!(asked.await.unwrap().success);
    }

    /// A configuration that never answers holds the threads there are for it, and no more: each
    /// call is told after its own limit, and one that finds no thread starts none.
    #[tokio::test]
    async fn a_ssh_configuration_that_never_answers_holds_a_few_threads_and_no_call_past_its_limit()
    {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static THREADS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        static READING: AtomicUsize = AtomicUsize::new(0);
        let (release, held) = std::sync::mpsc::channel::<()>();
        let held = std::sync::Arc::new(std::sync::Mutex::new(held));
        let limit = Duration::from_millis(300);
        let calls = (0..6).map(|_| {
            let held = held.clone();
            of_ssh(&THREADS, limit, move || {
                READING.fetch_add(1, Ordering::SeqCst);
                let _ = held.lock().unwrap().recv();
            })
        });

        let told = futures::future::join_all(calls).await;

        assert!(
            told.iter().all(|told| told
                .as_ref()
                .is_err_and(|why| why.contains("did not answer"))),
            "{told:?}"
        );
        assert_eq!(READING.load(Ordering::SeqCst), 2);
        // It answers: the threads come back.
        drop(release);
        of_ssh(&THREADS, Duration::from_secs(10), || {})
            .await
            .unwrap();
    }
}

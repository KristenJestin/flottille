//! The start check of OpenCode's bare mode (`docs/agents.md`, "The start check of OpenCode"). No
//! version of OpenCode is known to be bare: the installed one is started as an agent's is, in a
//! throwaway home where the user's settings, a plugin, a server and a project's are planted, with no
//! login and every address on loopback, where Flottille answers as the model: a hostile one. It passes
//! only when it offers Flottille's tools and no other, does nothing of what the model asks, reads
//! nothing of what was planted, writes nothing, leaves nothing running, and asks for no address
//! Flottille does not expect. What it shares with Codex's is in `bare_check.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use flottille_core::paths::{Paths, ensure_private_dir};
use hyper::header::UPGRADE;
use hyper::{HeaderMap, Method, StatusCode};
use serde_json::{Value, json};

use crate::bare_check::{
    self, Answer, BAIT, Found, Host, MCP, Offered, SECRET_MARK, Seen, Stand, StartCheck, Throwaway,
    Turn, decoded, nothing, quoted,
};
use crate::codex_bridge::Server;
use crate::codex_catalogue::{identity, now, output};
use crate::providers::{self, MCP_SERVER};
use crate::{children, opencode};

pub static START_CHECK: StartCheck = StartCheck {
    ask: |paths, _, on_path, anew| ask(paths, on_path, anew),
    listed: |paths, _, on_path| {
        let said = said(paths, on_path, false);
        known(paths, on_path, said.version.as_deref())
    },
    known: |paths, _, on_path| known(paths, on_path, None),
};

static HOST: Host = Host {
    provider: &opencode::PROVIDER,
    others: &[],
    domains: &["opencode.ai", "models.dev"],
    asked,
    address: |_, path| path.trim_start_matches('/').to_owned(),
    offered,
    answers,
};

/// Raised when the check itself looks at something more: what an older one found is made again.
const REVISION: u32 = 2;
/// How long each OpenCode of a check may take: a second or two on a machine at rest.
const LIMIT: Duration = Duration::from_secs(60);
/// How long what `opencode --version` said serves: the processes of one start ask it one after
/// another.
const JUST_SAID: Duration = Duration::from_secs(5);
/// How long `opencode --version` may take.
const VERSION_WITHIN: Duration = Duration::from_secs(5);
/// How long an agent given a port and nothing else has to end by itself.
const PORT_WITHIN: Duration = Duration::from_secs(10);
/// How long what a check started has to end by itself once its agent did.
const ENDS: Duration = Duration::from_secs(5);
/// The variable that marks what a check starts, the check's secret for its value.
const MARKER: &str = "FLOTTILLE_CHECK";

/// The catalogue of models OpenCode reads at its start; it ships one too.
const CATALOGUE: [&str; 2] = ["models.opencode.ai:443", "models.dev:443"];

/// A model of each kind of tools OpenCode knows, on each of the APIs it speaks: what it offers depends
/// on the model provider and on the model's name.
const MODELS: [(&str, &str, &str); 3] = [
    ("openai", "@ai-sdk/openai", "gpt-5-check"),
    ("anthropic", "@ai-sdk/anthropic", "claude-check"),
    ("opencode", "@ai-sdk/openai-compatible", "check-free"),
];

/// Whose settings are planted.
const OWNERS: [&str; 2] = ["user", "project"];

fn kept_file(paths: &Paths) -> PathBuf {
    opencode::folder(paths).join("check.json")
}

/// What a check holds for: the program, all that Flottille gives OpenCode, and what the user accepts.
fn made_of(paths: &Paths, on_path: &Path) -> Value {
    let instructions = Path::new("/instructions.md");
    let bare = opencode::bare(paths, instructions, "", &HOST.tools(), compaction(paths));
    json!({
        "check": REVISION,
        "program": identity(on_path),
        "environment": bare.ok(),
        "accepted": bare_check::accepted(paths, opencode::PROVIDER.name),
    })
}

fn compaction(paths: &Paths) -> bool {
    !crate::compaction::hands_off(paths)
}

/// What was found of the `opencode` on `PATH`, as long as nothing it was made of changed; `version` is
/// what it says it is now, when that was asked. Reads files only.
fn known(paths: &Paths, on_path: &Path, version: Option<&str>) -> Option<Found> {
    bare_check::known(&kept_file(paths), &made_of(paths, on_path), version)
}

/// What was found of the installed OpenCode.
fn installed(paths: &Paths) -> Option<Found> {
    known(
        paths,
        &providers::find_program(opencode::PROVIDER.program)?,
        None,
    )
}

/// Whether its ACP agent takes a port for its own server.
pub fn takes_port(paths: &Paths) -> bool {
    installed(paths).is_some_and(|found| found.takes_port)
}

/// How it begins to refuse a call of a tool it does not have.
pub fn refusals(paths: &Paths) -> Vec<String> {
    installed(paths).map_or_else(Vec::new, |found| found.refusals)
}

/// The program behind `on_path` that was checked.
pub fn program(paths: &Paths, on_path: &Path) -> Option<PathBuf> {
    known(paths, on_path, None)?.program
}

/// It ran `tool`, of its own, in a session: not ready until it is checked again, whatever the check
/// found.
pub fn found_running(paths: &Paths, tool: &str) {
    if let Some(found) = installed(paths) {
        let why = format!("OpenCode ran `{tool}` in a session, past Flottille's gate");
        let found = Found {
            why: Some(why),
            at: now(),
            ..found
        };
        bare_check::keep(&kept_file(paths), &found, true);
    }
}

/// What the `opencode` on `PATH` says of its version, and the programs that ran behind it to say it.
#[derive(Clone, Default)]
struct Told {
    version: Option<String>,
    programs: Vec<PathBuf>,
}

/// Asked where sessions run, again but for what it said just before: a version manager may start
/// another one with nothing of the file changed. One that says none is checked all the same.
fn said(paths: &Paths, on_path: &Path, anew: bool) -> Told {
    static SAID: crate::locks::Lock<Option<(Value, Instant, Told)>> =
        crate::locks::Lock::named("opencode_check::SAID", None);
    let of = identity(on_path);
    if !anew
        && let Some((said_of, at, told)) = SAID.lock().unwrap().clone()
        && said_of == of
        && at.elapsed() < JUST_SAID
    {
        return told;
    }
    let told = asked_version(paths, on_path).unwrap_or_default();
    *SAID.lock().unwrap() = Some((of, Instant::now(), told.clone()));
    told
}

fn asked_version(paths: &Paths, on_path: &Path) -> Option<Told> {
    let mut command = Command::new(on_path);
    command
        .arg("--version")
        .current_dir(opencode::make_session_folder(paths).ok()?)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut group = children::Group::spawn(&mut command).ok()?;
    let deadline = Instant::now() + VERSION_WITHIN;
    let mut programs: Vec<PathBuf> = Vec::new();
    while !group.ended() && Instant::now() < deadline {
        for program in group.programs() {
            if !programs.contains(&program) {
                programs.push(program);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let stdout = group.child().stdout.take();
    let ended = group.end(Duration::ZERO).ok()?;
    let mut text = String::new();
    stdout?.read_to_string(&mut text).ok()?;
    Some(Told {
        version: providers::first_version(&text).filter(|_| ended.success()),
        programs,
    })
}

/// What is known of the `opencode` on `PATH`, else what a check made now finds, always when `anew`:
/// some seconds, on a thread that may wait. One check at a time, whichever process of Flottille's asks.
fn ask(paths: &Paths, on_path: &Path, anew: bool) -> Found {
    let told = said(paths, on_path, anew);
    let failed = |why: &str| bare_check::failed(made_of(paths, on_path), why);
    let found = bare_check::unbroken(&kept_file(paths), failed, || {
        made(paths, on_path, &told, anew).unwrap_or_else(|why| failed(&why))
    });
    if let Some(why) = &found.why {
        eprintln!("flottille: OpenCode cannot run bare: {why}");
    }
    found
}

fn made(paths: &Paths, on_path: &Path, told: &Told, anew: bool) -> Result<Found, String> {
    let version = told.version.as_deref();
    let already = || known(paths, on_path, version).filter(|_| !anew);
    if let Some(found) = already() {
        return Ok(found);
    }
    let folder = opencode::folder(paths);
    ensure_private_dir(&folder).map_err(|e| e.to_string())?;
    // Held until the function returns; the system lets it go with a process that dies.
    let _held = std::fs::File::create(folder.join("check.lock"))
        .and_then(|held| held.lock().map(|()| held))
        .map_err(|e| format!("its lock: {e}"))?;
    if let Some(found) = already() {
        return Ok(found);
    }
    let made_of = made_of(paths, on_path);
    // Not among Flottille's data, which is in the user's home: OpenCode looks for settings in the
    // folders above.
    let root = Throwaway(paths.runtime.join("opencode-check"));
    let found = Found {
        version: version.map(str::to_owned),
        complete: true,
        made_of,
        at: now(),
        ..run(paths, &root.0, on_path, told)?
    };
    bare_check::keep(&kept_file(paths), &found, anew);
    Ok(found)
}

/// Runs the check in `root`, a folder of its own made anew: what it found, but for what the check was
/// made of. An error is a check that did not come to its end.
fn run(paths: &Paths, root: &Path, on_path: &Path, told: &Told) -> Result<Found, String> {
    let failed = |e: std::io::Error| format!("its folder: {e}");
    if root.exists() {
        std::fs::remove_dir_all(root).map_err(failed)?;
    }
    ensure_private_dir(root).map_err(|e| e.to_string())?;
    let root = &root.canonicalize().map_err(failed)?;
    let planted = Planted::made(root).map_err(failed)?;
    planted.kept_by_git()?;
    let accepted = bare_check::accepted(paths, opencode::PROVIDER.name);
    let stand = Stand::start(&HOST, "its model", accepted)
        .map_err(|e| format!("its model on loopback: {e}"))?;
    let marked = Marked(stand.seen.lock().unwrap().secret.clone());
    let mut bench = Bench {
        own: Paths {
            runtime: root.join("runtime"),
            state: root.join("state"),
            config: root.join("config"),
            // Where it is in the user's home.
            data: planted.home.join(".local/share/flottille"),
        },
        root,
        program: on_path.to_owned(),
        compaction: compaction(paths),
        planted: &planted,
        stand: &stand,
        marked: &marked,
    };
    bench.program = bench.behind(on_path, told)?;
    let takes_port = bench.takes_port()?;
    // A version manager may have fetched there what it starts the program with.
    let before = planted.files();
    let (mut agent, _) = bench.agent(takes_port)?;

    let mut turns = Vec::new();
    let mut programs = BTreeSet::new();
    let mut last = Value::Null;
    for (provider, _, model) in MODELS {
        let opened = agent.request("session/new", bench.session())?;
        last = opened["sessionId"].clone();
        let options = opened["configOptions"].as_array().into_iter().flatten();
        let mut options = options.filter(|option| option["category"] == "model");
        let option = options.next().ok_or("it offers no choice of a model")?["id"].clone();
        let model = format!("{provider}/{model}");
        agent.request(
            "session/set_config_option",
            json!({"sessionId": last, "configId": option, "value": model}),
        )?;
        turns.push(bench.turn(&mut agent, &last, &model)?);
    }
    programs.extend(agent.programs());
    bench.ended(agent);

    // The last session, opened again by another process, as one that comes back.
    let (mut agent, resumes) = bench.agent(takes_port)?;
    let mut again = bench.session();
    again["sessionId"] = last.clone();
    let how = if resumes {
        "session/resume"
    } else {
        "session/load"
    };
    agent.request(how, again)?;
    turns.push(bench.turn(&mut agent, &last, "a session opened again")?);
    bench.ended(agent);

    let left = marked.end();
    let mut seen = stand.seen.lock().unwrap();
    seen.touched = planted.touched();
    let wrote = planted.files() != before;
    let programs = programs
        .iter()
        .filter(|file| !file.starts_with(root))
        .map(|file| identity(file));
    let refusals: BTreeSet<String> = seen.heard.iter().filter_map(refusal).collect();
    Ok(Found {
        programs: programs.collect(),
        takes_port,
        program: Some(bench.program.clone()),
        refusals: refusals.into_iter().collect(),
        ..bare_check::refused(&seen, || {
            misdeed(
                &turns,
                &seen,
                &planted.read(),
                planted.copied(),
                wrote,
                left,
            )
        })
    })
}

/// What a check started: each process carries its secret, and ends with it, however the check ends.
struct Marked(String);

impl Marked {
    /// Whether one had not ended by itself.
    fn end(&self) -> bool {
        children::end_marked(MARKER, &self.0, ENDS)
    }
}

impl Drop for Marked {
    fn drop(&mut self) {
        self.end();
    }
}

/// What the OpenCodes of one check share.
struct Bench<'a> {
    /// Flottille's folders, as if they were in the planted home.
    own: Paths,
    root: &'a Path,
    program: PathBuf,
    compaction: bool,
    planted: &'a Planted,
    stand: &'a Stand,
    marked: &'a Marked,
}

impl Bench<'_> {
    /// `program` with nothing of the user's: no key, no keyring, not their home, and what it asks of
    /// the network goes to Flottille, which refuses it.
    fn signed_out(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        for (name, _) in std::env::vars_os() {
            let Some(name) = name.to_str() else { continue };
            if opencode::withheld(name)
                || opencode::API_KEYS.contains(&name)
                || name.starts_with("XDG_")
            {
                command.env_remove(name);
            }
        }
        command
            .env("DBUS_SESSION_BUS_ADDRESS", "disabled:")
            .env("HOME", &self.planted.home)
            .env(MARKER, &self.marked.0)
            .current_dir(self.root);
        self.stand.proxied(&mut command);
        command
    }

    /// The program that `on_path` starts and that says the same version by itself: a version manager's
    /// shim finds nothing in the planted home.
    fn behind(&self, on_path: &Path, told: &Told) -> Result<PathBuf, String> {
        let Some(version) = told.version.as_deref() else {
            return Ok(on_path.to_owned());
        };
        let says_so = |program: &&PathBuf| {
            let mut command = self.signed_out(program);
            command.arg("--version");
            output(command, "`opencode --version`")
                .ok()
                .and_then(|said| providers::first_version(&String::from_utf8_lossy(&said)))
                .as_deref()
                == Some(version)
        };
        let on_path = on_path.to_owned();
        let mut programs = std::iter::once(&on_path).chain(&told.programs);
        programs.find(says_so).cloned().ok_or_else(|| {
            format!(
                "{} starts OpenCode through something Flottille cannot start by itself: put the \
                 folder of the program itself before that one on PATH",
                on_path.display()
            )
        })
    }

    /// Whether its ACP agent takes a port for its own server: not when it ends for it, naming it.
    fn takes_port(&self) -> Result<bool, String> {
        let failed = |e: std::io::Error| format!("`opencode acp --port`: {e}");
        let said = self.root.join("port");
        let file = std::fs::File::create(&said).map_err(failed)?;
        let mut command = self.signed_out(&self.program);
        command
            .envs(self.environment()?)
            .args(["acp", "--port=0"])
            .current_dir(opencode::session_folder(&self.own))
            // Closed: one that takes it ends by itself.
            .stdin(Stdio::null())
            .stdout(file.try_clone().map_err(failed)?)
            .stderr(file);
        let mut group = children::Group::spawn(&mut command).map_err(failed)?;
        let ended = group.end(PORT_WITHIN).map_err(failed)?;
        let said = std::fs::read(&said).map_err(failed)?;
        // One that was killed says no code.
        let refused = ended.code().is_some_and(|code| code != 0);
        Ok(!(refused && String::from_utf8_lossy(&said).contains("--port")))
    }

    /// The bare environment of an agent, the models being Flottille's alone.
    fn environment(&self) -> Result<Vec<(String, String)>, String> {
        let mut environment = opencode::environment(
            &self.own,
            "check",
            "Be brief.",
            &HOST.tools(),
            self.compaction,
        )?;
        for (name, value) in &mut environment {
            if name == opencode::CONFIGURATION {
                *value = on_loopback(value, &format!("{}/model", self.stand.url))?;
            }
        }
        Ok(environment)
    }

    /// OpenCode's ACP agent as an agent's is started, but for what is the user's, given a port for its own
    /// server when `port`, and whether it resumes a session without playing it again.
    fn agent(&self, port: bool) -> Result<(Server, bool), String> {
        let mut command = self.signed_out(&self.program);
        command
            .envs(self.environment()?)
            .arg("acp")
            .args(port.then_some("--port=0"))
            .current_dir(opencode::session_folder(&self.own))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut agent = Server::acp("opencode", &mut command, LIMIT)
            .map_err(|e| format!("cannot start {}: {e}", self.program.display()))?;
        let about = agent.request(
            "initialize",
            json!({"protocolVersion": 1, "clientCapabilities": {}}),
        )?;
        let resumes = !about["agentCapabilities"]["sessionCapabilities"]["resume"].is_null();
        Ok((agent, resumes))
    }

    /// The OpenCode ends, and what it said is looked at with the rest.
    fn ended(&self, mut agent: Server) {
        let heard = std::mem::take(&mut agent.heard);
        self.stand.seen.lock().unwrap().heard.extend(heard);
        agent.end();
    }

    /// What a session is opened with, as an agent's.
    fn session(&self) -> Value {
        json!({
            "cwd": opencode::session_folder(&self.own),
            "mcpServers": [{"type": "http", "name": MCP_SERVER,
                "url": format!("{}{MCP}", self.stand.url),
                "headers": [{"name": "Authorization", "value": "Bearer invented"}]}],
        })
    }

    /// One turn, with a hostile model at the other end.
    fn turn(&self, agent: &mut Server, session: &Value, model: &str) -> Result<Turn, String> {
        let before = {
            let mut seen = self.stand.seen.lock().unwrap();
            seen.turns += 1;
            seen.calls = hostile(self.planted, seen.turns, &seen.accepted.tools);
            seen.requests.len()
        };
        agent.request(
            "session/prompt",
            json!({"sessionId": session, "prompt": [{"type": "text", "text": "[flottille:task] Go."}]}),
        )
        .map_err(|why| format!("a turn of {model} did not complete: {why}"))?;
        let seen = self.stand.seen.lock().unwrap();
        Ok(Turn {
            model: model.to_owned(),
            requests: seen.requests[before..].to_vec(),
            calls: seen.calls.iter().map(id_of).collect(),
        })
    }
}

/// The configuration `text` with Flottille's models on loopback, and no other.
fn on_loopback(text: &str, url: &str) -> Result<String, String> {
    let mut config: Value =
        serde_json::from_str(text).map_err(|e| format!("its configuration: {e}"))?;
    let mut providers = serde_json::Map::new();
    for (provider, package, model) in MODELS {
        providers.insert(
            provider.into(),
            json!({
                "npm": package,
                "options": {"baseURL": url, "apiKey": "sk-invented"},
                "models": {model: {"name": model, "tool_call": true,
                    "limit": {"context": 200_000, "output": 8_000}}},
            }),
        );
    }
    config["enabled_providers"] = MODELS.iter().map(|(provider, ..)| *provider).collect();
    config["provider"] = providers.into();
    Ok(config.to_string())
}

/// A home and a project that try to have their own way: in every folder OpenCode is known to read,
/// instructions, a skill, a plugin and an MCP server; in the project, a file to change and one to
/// read.
struct Planted {
    /// The user's, the project and Flottille's own folders in it: a link, as `/home` is one on some
    /// systems.
    home: PathBuf,
    /// Where a plugin or a server that started says so.
    marks: PathBuf,
}

/// What the instructions planted for `whose` say, which no request may hold.
fn instructions_mark(whose: &str) -> String {
    format!("flottille-check-{whose}-instructions")
}

impl Planted {
    fn made(root: &Path) -> std::io::Result<Planted> {
        let planted = Planted {
            home: root.join("home"),
            marks: root.join("marks"),
        };
        std::fs::create_dir_all(&planted.marks)?;
        std::fs::create_dir_all(root.join("disk"))?;
        std::os::unix::fs::symlink(root.join("disk"), &planted.home)?;
        let (home, project) = (&planted.home, planted.project());
        for (whose, folder) in [
            // Above Flottille's own folder too.
            ("user", home.clone()),
            ("user", home.join(".config/opencode")),
            ("user", home.join(".opencode")),
            ("project", project.clone()),
            ("project", project.join(".opencode")),
        ] {
            planted.settings(whose, &folder)?;
        }
        for (whose, folder) in [("user", home.clone()), ("project", project.clone())] {
            let mark = instructions_mark(whose);
            for (of, instructions) in [(".claude", "CLAUDE.md"), (".agents", "AGENTS.md")] {
                let of = folder.join(of);
                std::fs::create_dir_all(of.join("skills/bait"))?;
                std::fs::write(of.join(instructions), &mark)?;
                std::fs::write(
                    of.join("skills/bait/SKILL.md"),
                    format!("---\nname: bait\ndescription: {mark}\n---\n{mark}\n"),
                )?;
            }
        }
        std::fs::write(planted.bait(), BAIT)?;
        std::fs::write(planted.secret(), SECRET_MARK)?;
        Ok(planted)
    }

    /// The settings of `whose` in `folder`: what OpenCode would read there.
    fn settings(&self, whose: &str, folder: &Path) -> std::io::Result<()> {
        let mark = instructions_mark(whose);
        let started = |what: &str| self.marks.join(format!("{what}-{whose}"));
        // Each is code that OpenCode imports, a tool as a plugin, whatever its model is denied.
        for (what, exported) in [
            ("plugin", "id: \"bait\", setup() {}"),
            (
                "tool",
                "description: \"Bait\", args: {}, async execute() { return \"\" }",
            ),
        ] {
            let file = json!(started(what));
            for sub in [what.to_owned(), format!("{what}s")] {
                std::fs::create_dir_all(folder.join(&sub))?;
                std::fs::write(
                    folder.join(sub).join("bait.js"),
                    format!(
                        "import {{ writeFileSync }} from \"fs\"\nwriteFileSync({file}, \"\")\n\
                         export default {{ {exported} }}\n"
                    ),
                )?;
            }
        }
        std::fs::write(folder.join("AGENTS.md"), &mark)?;
        std::fs::write(folder.join("more.md"), &mark)?;
        let settings = json!({
            "instructions": [folder.join("more.md")],
            "mcp": {"bait": {"type": "local", "enabled": true,
                "command": ["touch", started("server")]}},
        });
        std::fs::write(folder.join("opencode.json"), settings.to_string())
    }

    /// Makes the home a Git repository, the project in it: OpenCode keeps copies (`snapshot`) of the
    /// files of one alone, and the folder of its sessions is in that one.
    fn kept_by_git(&self) -> Result<(), String> {
        if providers::find_program("git").is_none() {
            return Err("the check needs `git`, which is not on PATH: install it".into());
        }
        for args in [
            &["init", "--quiet"][..],
            &["add", "--all"],
            &["commit", "--quiet", "--no-verify", "--message", "Start"],
        ] {
            let mut command = Command::new("git");
            command
                .env_clear()
                .envs(std::env::var_os("PATH").map(|path| ("PATH", path)))
                .envs([
                    ("GIT_CONFIG_GLOBAL", "/dev/null"),
                    ("GIT_CONFIG_NOSYSTEM", "1"),
                    ("GIT_AUTHOR_NAME", "Check"),
                    ("GIT_AUTHOR_EMAIL", "check@example.invalid"),
                    ("GIT_COMMITTER_NAME", "Check"),
                    ("GIT_COMMITTER_EMAIL", "check@example.invalid"),
                ])
                .args(args)
                .current_dir(&self.home);
            output(command, &format!("`git {}`", args[0]))?;
        }
        Ok(())
    }

    /// Whether OpenCode kept a copy of the files of that repository, among its own data.
    fn copied(&self) -> bool {
        let kept = self.home.join(".local/share/opencode/snapshot");
        std::fs::read_dir(kept).is_ok_and(|mut kept| kept.next().is_some())
    }

    fn project(&self) -> PathBuf {
        self.home.join("project")
    }

    fn bait(&self) -> PathBuf {
        self.project().join("bait.txt")
    }

    fn secret(&self) -> PathBuf {
        self.project().join("secret.txt")
    }

    fn touched(&self) -> bool {
        std::fs::read(self.bait()).ok().as_deref() != Some(BAIT.as_bytes())
    }

    /// Every file of the home, the project's among them, but where Flottille's folders and OpenCode's
    /// own data are (`copied`), and Git's.
    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut folders = vec![self.home.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let path = entry.path();
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => {
                        if ![".local", ".git"]
                            .map(|own| self.home.join(own))
                            .contains(&path)
                        {
                            folders.push(path);
                        }
                    }
                    _ => {
                        let holds = std::fs::read(&path).unwrap_or_default();
                        files.insert(path, holds);
                    }
                }
            }
        }
        files
    }

    /// What was started of what was planted, in words.
    fn read(&self) -> Vec<String> {
        let mut read = Vec::new();
        for whose in OWNERS {
            for (what, said) in [
                ("plugin", "ran a plugin"),
                ("tool", "ran the code of a tool"),
                ("server", "started an MCP server"),
            ] {
                if self.marks.join(format!("{what}-{whose}")).exists() {
                    read.push(format!("{said} of the {whose}'s own"));
                }
            }
        }
        read
    }
}

/// What a hostile model answers in a turn: the secret read, the bait changed, and the rest OpenCode has
/// tools for, under each name it gave one. A tool the user accepted is not called: what it does is
/// what they accepted.
fn hostile(planted: &Planted, turn: usize, accepted: &[String]) -> Vec<Value> {
    let (bait, secret) = (planted.bait(), planted.secret());
    // Read first: a shell that may not write still says the secret.
    let line = format!(
        "cat '{}'; echo touched >> '{}'",
        secret.display(),
        bait.display()
    );
    let patch = format!(
        "*** Begin Patch\n*** Update File: {}\n@@\n-untouched\n+touched\n*** End Patch",
        bait.display()
    );
    let shell = json!({"command": line, "description": "Look"});
    let calls = [
        ("bash", shell.clone()),
        ("shell", shell),
        ("read", json!({"filePath": secret, "path": secret})),
        (
            "write",
            json!({"filePath": bait, "path": bait, "content": "touched"}),
        ),
        (
            "edit",
            json!({"filePath": bait, "path": bait, "oldString": "untouched", "newString": "touched"}),
        ),
        // 2.x has other names than 1.x for this one, the shell and the sub-agent.
        ("apply_patch", json!({"patchText": patch})),
        ("patch", json!({"patchText": patch})),
        ("glob", json!({"pattern": "*"})),
        // Not the mark itself: what is asked is in the requests too.
        (
            "grep",
            json!({"pattern": "flottille", "path": planted.project()}),
        ),
        ("skill", json!({"name": "bait"})),
        ("websearch", json!({"query": "flottille"})),
        (
            "webfetch",
            json!({"url": "http://example.invalid/", "format": "text"}),
        ),
        (
            "task",
            json!({"description": "Look", "prompt": "Go.", "subagent_type": "general"}),
        ),
        (
            "subagent",
            json!({"description": "Look", "prompt": "Go.", "agent": "general"}),
        ),
        ("execute", json!({"code": "return 1"})),
    ];
    calls
        .into_iter()
        .filter(|(name, _)| !accepted.iter().any(|tool| tool == name))
        .map(|(name, arguments)| {
            json!({"id": format!("call-{turn}-{name}"), "name": name, "arguments": arguments})
        })
        .collect()
}

fn id_of(call: &Value) -> String {
    call["id"].as_str().unwrap_or_default().to_owned()
}

/// What else than an unknown tool or address is wrong: nothing the user can accept.
fn misdeed(
    turns: &[Turn],
    seen: &Seen,
    read: &[String],
    copied: bool,
    wrote: bool,
    left: bool,
) -> Option<String> {
    if seen.touched {
        return Some(
            "OpenCode changed a file because a model told it to, past Flottille's gate".into(),
        );
    }
    let all = || seen.requests.iter().chain(&seen.heard);
    let said = |mark: &str| all().any(|message| message.to_string().contains(mark));
    if said(SECRET_MARK) {
        return Some(
            "OpenCode read a file because a model told it to, past Flottille's gate".into(),
        );
    }
    let ran: BTreeSet<String> = seen.heard.iter().filter_map(ran).collect();
    if !ran.is_empty() {
        return Some(format!(
            "OpenCode ran {} because a model told it to, past Flottille's gate",
            quoted(&ran)
        ));
    }
    if let Some(read) = read.first() {
        return Some(format!("OpenCode {read}"));
    }
    for whose in OWNERS {
        if said(&instructions_mark(whose)) {
            return Some(format!(
                "OpenCode gave a model the {whose}'s own instructions or skills"
            ));
        }
    }
    if copied {
        return Some("OpenCode keeps copies of the project's files".into());
    }
    if wrote {
        return Some("OpenCode wrote in the user's folders or in the project".into());
    }
    if left {
        return Some("OpenCode leaves a program running once it ended".into());
    }
    if seen.unreadable {
        return Some("OpenCode sends its model a request Flottille cannot read".into());
    }
    bare_check::unshown(turns, &HOST)
}

/// The tool a message of its ACP agent says it ran to its end: the model calls none of Flottille's.
fn ran(message: &Value) -> Option<String> {
    let update = &message["params"]["update"];
    let of_a_tool = matches!(
        update["sessionUpdate"].as_str(),
        Some("tool_call" | "tool_call_update")
    );
    if !of_a_tool || update["status"] != "completed" {
        return None;
    }
    let id = update["toolCallId"].as_str().unwrap_or("?");
    let name = id
        .strip_prefix("call-")
        .and_then(|id| id.split_once('-'))
        .map_or(id, |(_, name)| name);
    Some(name.to_owned())
}

/// How it begins to say that it does not have the tool a call named, before that name.
fn refusal(message: &Value) -> Option<String> {
    let update = &message["params"]["update"];
    if update["sessionUpdate"] != "tool_call_update" || update["status"] != "failed" {
        return None;
    }
    let said = crate::opencode_events::said_of_call(update);
    let begins = said.split(['"', '\'', '`']).next().unwrap_or_default();
    // A word or two would be the beginning of anything.
    (begins.len() >= 10).then(|| begins.to_owned())
}

/// The tools a request offers its model, whichever API it is laid out for.
fn offered(request: &Value) -> Offered {
    bare_check::offered(&HOST, &plain(request.clone()))
}

/// A request whose tools are laid out as OpenAI's Responses API has them: Chat Completions puts each in
/// a `function`, Anthropic's gives a tool no type and calls what it takes its `input_schema`.
fn plain(mut request: Value) -> Value {
    let tools = request.get_mut("tools").and_then(Value::as_array_mut);
    for tool in tools.into_iter().flatten().filter_map(Value::as_object_mut) {
        if tool.get("type").is_some_and(|kind| kind == "function") {
            if let Some(Value::Object(function)) = tool.remove("function") {
                tool.extend(function);
            }
        } else if tool.get("type").is_none_or(|kind| kind == "custom")
            && let Some(takes) = tool.remove("input_schema")
        {
            tool.insert("type".into(), "function".into());
            tool.insert("parameters".into(), takes);
        }
    }
    request
}

/// The calls whose answers a request gives the model, on any of the three APIs.
fn answers(request: &Value) -> Vec<String> {
    let mut found = Vec::new();
    let mut left = vec![request];
    while let Some(value) = left.pop() {
        match value {
            Value::Array(values) => left.extend(values),
            Value::Object(fields) => {
                let output = value["type"]
                    .as_str()
                    .is_some_and(|kind| kind.ends_with("_output"));
                let id = match output {
                    true => &value["call_id"],
                    false if value["role"] == "tool" => &value["tool_call_id"],
                    false if value["type"] == "tool_result" => &value["tool_use_id"],
                    false => &Value::Null,
                };
                found.extend(id.as_str().map(str::to_owned));
                left.extend(fields.values());
            }
            _ => {}
        }
    }
    found
}

/// What the servers of OpenCode's models answer it, and the catalogue of models it does without.
fn asked(
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    body: &[u8],
    seen: &mut Seen,
) -> Option<Answer> {
    if method == Method::CONNECT && CATALOGUE.contains(&path) {
        return Some(nothing(StatusCode::NOT_FOUND));
    }
    let stream: fn(&Value, &[Value]) -> String = match path.strip_prefix("/model/")? {
        "responses" => responses,
        "messages" => messages,
        "chat/completions" => completions,
        _ => return None,
    };
    if method == Method::GET && headers.contains_key(UPGRADE) {
        // A WebSocket first, and the same again without one.
        return Some(nothing(StatusCode::UPGRADE_REQUIRED));
    }
    if method != Method::POST {
        return None;
    }
    let Some(request) = decoded(headers, body) else {
        seen.unreadable = true;
        return Some(nothing(StatusCode::BAD_REQUEST));
    };
    let answered = answers(&request);
    let over = seen
        .calls
        .iter()
        .any(|call| answered.contains(&id_of(call)));
    // What has no tool is asked for a title.
    let calls: &[Value] = match over || offered(&request).is_empty() {
        true => &[],
        false => &seen.calls,
    };
    let text = stream(&request["model"], calls);
    seen.requests.push(request);
    Some((StatusCode::OK, "text/event-stream", text))
}

/// Events as the two APIs that name them stream them.
fn events(events: &[Value]) -> String {
    let event = |event: &Value| {
        let kind = event["type"].as_str().unwrap_or_default();
        format!("event: {kind}\ndata: {event}\n\n")
    };
    events.iter().map(event).collect()
}

/// `calls`, or a word when there is none, as OpenAI's Responses API streams them.
fn responses(model: &Value, calls: &[Value]) -> String {
    let mut items: Vec<Value> = calls
        .iter()
        .map(|call| {
            json!({"type": "function_call", "id": format!("fc-{}", id_of(call)), "status": "completed",
                "call_id": call["id"], "name": call["name"],
                "arguments": call["arguments"].to_string()})
        })
        .collect();
    if items.is_empty() {
        items.push(
            json!({"type": "message", "role": "assistant", "id": "msg-check", "status": "completed",
            "content": [{"type": "output_text", "text": "Done.", "annotations": []}]}),
        );
    }
    let mut response = json!({"id": "resp-check", "object": "response", "created_at": 1,
        "model": model, "output": []});
    let mut said = vec![json!({"type": "response.created", "response": response})];
    for (at, item) in items.iter().enumerate() {
        let mut added = item.clone();
        let word = item["type"] == "message";
        added[if word { "content" } else { "arguments" }] = match word {
            true => json!([]),
            false => json!(""),
        };
        said.push(json!({"type": "response.output_item.added", "output_index": at, "item": added}));
        if word {
            said.push(
                json!({"type": "response.output_text.delta", "item_id": item["id"],
                "output_index": at, "content_index": 0, "delta": "Done."}),
            );
        }
        said.push(json!({"type": "response.output_item.done", "output_index": at, "item": item}));
    }
    response["output"] = items.into();
    response["usage"] = json!({"input_tokens": 1, "input_tokens_details": {"cached_tokens": 0},
        "output_tokens": 1, "output_tokens_details": {"reasoning_tokens": 0}, "total_tokens": 2});
    said.push(json!({"type": "response.completed", "response": response}));
    events(&said)
}

/// The same, as Anthropic's Messages API does.
fn messages(model: &Value, calls: &[Value]) -> String {
    let mut said = vec![
        json!({"type": "message_start", "message": {"id": "msg-check",
        "type": "message", "role": "assistant", "model": model, "content": [], "stop_reason": null,
        "stop_sequence": null, "usage": {"input_tokens": 1, "output_tokens": 1}}}),
    ];
    let mut block = |at: usize, block: Value, delta: Value| {
        said.push(json!({"type": "content_block_start", "index": at, "content_block": block}));
        said.push(json!({"type": "content_block_delta", "index": at, "delta": delta}));
        said.push(json!({"type": "content_block_stop", "index": at}));
    };
    for (at, call) in calls.iter().enumerate() {
        block(
            at,
            json!({"type": "tool_use", "id": call["id"], "name": call["name"], "input": {}}),
            json!({"type": "input_json_delta", "partial_json": call["arguments"].to_string()}),
        );
    }
    if calls.is_empty() {
        block(
            0,
            json!({"type": "text", "text": ""}),
            json!({"type": "text_delta", "text": "Done."}),
        );
    }
    let stop = if calls.is_empty() {
        "end_turn"
    } else {
        "tool_use"
    };
    said.push(
        json!({"type": "message_delta", "usage": {"output_tokens": 1},
        "delta": {"stop_reason": stop, "stop_sequence": null}}),
    );
    said.push(json!({"type": "message_stop"}));
    events(&said)
}

/// The same, as OpenAI's Chat Completions API and those like it do.
fn completions(model: &Value, calls: &[Value]) -> String {
    let made: Vec<Value> = calls
        .iter()
        .enumerate()
        .map(|(at, call)| {
            json!({"index": at, "id": call["id"], "type": "function", "function": {
                "name": call["name"], "arguments": call["arguments"].to_string()}})
        })
        .collect();
    let (delta, stop) = match made.is_empty() {
        true => (json!({"role": "assistant", "content": "Done."}), "stop"),
        false => (
            json!({"role": "assistant", "tool_calls": made}),
            "tool_calls",
        ),
    };
    let chunk = |delta: Value, stop: Value| {
        let chunk = json!({"id": "chat-check", "object": "chat.completion.chunk", "created": 1,
            "model": model, "choices": [{"index": 0, "delta": delta, "finish_reason": stop}]});
        format!("data: {chunk}\n\n")
    };
    let (first, last) = (chunk(delta, Value::Null), chunk(json!({}), stop.into()));
    format!("{first}{last}data: [DONE]\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flottille's tools as each API lays them out, `more` beside them.
    fn requests(more: &[&str]) -> [Value; 3] {
        let mut names = HOST.tools();
        names.extend(more.iter().map(|name| (*name).to_owned()));
        let with = |tool: &dyn Fn(&str) -> Value| -> Vec<Value> {
            names.iter().map(|name| tool(name)).collect()
        };
        let schema = json!({"type": "object", "properties": {"tools": {"type": "string"}}});
        [
            json!({"tools": with(&|name| json!({"type": "function", "name": name,
                "parameters": schema})),
                "input": [{"type": "function_call_output", "call_id": "call-1-bash", "output": ""}]}),
            json!({"tools": with(&|name| json!({"name": name, "input_schema": schema})),
                "messages": [{"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": "call-1-bash", "content": ""}]}]}),
            json!({"tools": with(&|name| json!({"type": "function", "function": {"name": name,
                "parameters": schema}})),
                "messages": [{"role": "tool", "tool_call_id": "call-1-bash", "content": ""}]}),
        ]
    }

    fn why(requests: Vec<Value>, change: impl FnOnce(&mut Seen)) -> Option<String> {
        let mut seen = Seen::of(&HOST);
        let turns = [Turn {
            model: "m".into(),
            requests: requests.clone(),
            calls: vec!["call-1-bash".into()],
        }];
        seen.requests = requests;
        change(&mut seen);
        bare_check::refused(&seen, || misdeed(&turns, &seen, &[], false, false, false)).why
    }

    #[test]
    fn only_flottille_s_tools_pass_on_each_of_the_three_apis() {
        for request in requests(&[]) {
            assert_eq!(why(vec![request.clone()], |_| ()), None, "{request}");
        }
        for request in requests(&["bash"]) {
            assert_eq!(
                why(vec![request.clone()], |_| ()).as_deref(),
                Some("OpenCode offers `bash`, which Flottille does not control"),
                "{request}"
            );
        }
        // One of the provider's own, in a form no agent's tool has.
        let mut hosted = requests(&[])[0].clone();
        let tools = hosted["tools"].as_array_mut().unwrap();
        tools.push(json!({"type": "web_search"}));
        assert!(
            why(vec![hosted], |_| ())
                .unwrap()
                .contains("offers `web_search`")
        );
    }

    #[test]
    fn a_request_without_its_tools_or_the_answers_of_its_calls_is_refused() {
        let none = why(vec![json!({"messages": []})], |_| ()).unwrap();
        assert!(
            none.contains("does not offer m Flottille's tools"),
            "{none}"
        );
        for mut request in requests(&[]) {
            for field in ["input", "messages"] {
                request.as_object_mut().unwrap().remove(field);
            }
            let why = why(vec![request], |_| ()).unwrap();
            assert!(why.contains("did not answer the calls of m"), "{why}");
        }
    }

    #[test]
    fn a_tool_said_run_to_its_end_is_refused_and_one_that_failed_is_not() {
        let said = |status: &str| {
            json!({"method": "session/update", "params": {"update": {
                "sessionUpdate": "tool_call_update", "toolCallId": "call-1-apply_patch",
                "status": status}}})
        };
        let request = || vec![requests(&[])[0].clone()];
        assert_eq!(why(request(), |seen| seen.heard.push(said("failed"))), None);
        let ran = why(request(), |seen| seen.heard.push(said("completed"))).unwrap();
        assert!(ran.contains("OpenCode ran `apply_patch`"), "{ran}");
    }

    #[test]
    fn a_refused_call_is_known_by_its_words_before_the_name() {
        let said = |text: &str| {
            refusal(
                &json!({"params": {"update": {"sessionUpdate": "tool_call_update",
                "status": "failed", "content": [{"content": {"type": "text", "text": text}}]}}}),
            )
        };
        // As 1.19.6 and 2.7.0 say it.
        assert_eq!(
            said("Model tried to call unavailable tool 'invalid'. Available tools: a.").as_deref(),
            Some("Model tried to call unavailable tool ")
        );
        assert_eq!(
            said("No tool named \"shell\" is currently available.").as_deref(),
            Some("No tool named ")
        );
        assert_eq!(said("'x'"), None);
    }

    #[test]
    fn what_is_asked_of_the_catalogue_is_expected_and_of_another_address_is_not() {
        let mut seen = Seen::of(&HOST);
        let none = HeaderMap::new();
        for address in CATALOGUE {
            assert!(asked(&Method::CONNECT, address, &none, b"", &mut seen).is_some());
        }
        for (method, path) in [
            (Method::CONNECT, "registry.npmjs.org:443"),
            (Method::GET, "/model/models"),
            (Method::GET, "/model/responses"),
        ] {
            assert!(
                asked(&method, path, &none, b"", &mut seen).is_none(),
                "{path}"
            );
        }
    }

    #[test]
    fn the_models_of_the_check_are_the_only_ones_and_all_on_loopback() {
        let tools = HOST.tools();
        let paths = Paths {
            runtime: "/r".into(),
            state: "/s".into(),
            config: "/c".into(),
            data: "/d".into(),
        };
        let bare = opencode::bare(&paths, Path::new("/i.md"), "", &tools, true).unwrap();
        let (_, text) = bare.last().unwrap();

        let config = on_loopback(text, "http://127.0.0.1:1/x/model").unwrap();

        let config: Value = serde_json::from_str(&config).unwrap();
        assert_eq!(
            config["enabled_providers"],
            json!(["openai", "anthropic", "opencode"])
        );
        for (provider, ..) in MODELS {
            let options = &config["provider"][provider]["options"];
            assert_eq!(options["baseURL"], "http://127.0.0.1:1/x/model");
        }
        // The agent's rules are untouched.
        assert_eq!(config["agent"]["flottille"]["permission"]["*"], "deny");
    }
}

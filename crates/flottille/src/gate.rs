//! The gate every tool call goes through, once, before it is performed (`docs/design.md` §7,
//! `docs/tools.md`, "The gate"). It does not grant rights: it puts each call in one of three
//! classes. **Harmless** calls pass; **to judge** calls make a card in Ask and go to the judge in
//! Auto (`judge.rs`); **base** calls always make a card, with a strong warning. What it refuses
//! is not a permission but a call that cannot be made as it is: shell syntax, a malformed call,
//! a login printed, the daemon driven from a command.

pub mod deeds;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use flottille_core::approval::Kind;
use flottille_core::project::Task;
use flottille_system::names::{self, below, same_name, within};
use serde_json::Value;

use crate::mcp::Grant;
use crate::place::{self, Resolved, Unfollowed};

/// A call, as the gate sees it.
pub struct Call<'a> {
    /// The agent that makes it, its place and its tools.
    pub grant: &'a Grant,
    pub tool: &'a str,
    pub args: &'a Value,
    /// The words of the line a run would start, split without a shell; empty for any other call,
    /// and for a line that cannot be split (refused here with its sentence).
    pub words: &'a [String],
    /// The paths the call reaches, resolved: for a run, the folder it runs in first. Empty for a
    /// call that names none, or names one that cannot be read (the tool refuses it).
    pub paths: &'a [Resolved],
    /// The task a run names, with its name. For a write of a task or a setup step, the task it
    /// leaves to run (as the write leaves it), and `words`, `paths` (each folder it would start
    /// in) and `pushed` are those of that run.
    pub command: Option<(&'a str, &'a Task)>,
    /// The project's tasks: a line one of them holds keeps its rules under any other name.
    pub tasks: &'a BTreeMap<String, Task>,
    /// The project's never list; `None` when the project's configuration cannot be read.
    pub never: Option<&'a [Vec<String>]>,
    /// Flottille's own folders (its data, configuration, state): sensitive places.
    pub own: &'a [PathBuf],
    /// The workspace's branch is on a remote: rewriting its history rewrites what others may
    /// have. Always false in the project folder, where every rewrite is base anyway.
    pub pushed: bool,
    /// Where a run looks for a program named bare: its `PATH`. `None` for any other call.
    pub search: Option<&'a std::ffi::OsStr>,
    /// The folders the agent can write: the project folder, its workspaces, the place. A program
    /// found there is the agent's own file, whatever its name.
    pub writable: &'a [PathBuf],
    /// The process groups of the agent's runs: reading their `/proc` is reading its own.
    pub groups: &'a [u32],
    /// Whether the agent reads what Flottille gave the agent of this id: itself, or one of its tree.
    pub reads: &'a dyn Fn(&str) -> bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// Harmless: it passes in both modes.
    Allow,
    /// Refused, with the sentence that says why and what to do.
    Deny(String),
    /// To judge or base: a card, unless the judge allows a call to judge in Auto.
    Ask(Ask),
}

/// The class of a call that does not simply pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// What the rules do not class elsewhere: the user's card in Ask, the judge's in Auto.
    Judge,
    /// What always comes to the user, with a strong warning, whatever the mode.
    Base,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    /// Why, one sentence each: the base ones first.
    pub reasons: Vec<String>,
    /// How many of `reasons`, from the first, are base: what an exception lifts is told apart from
    /// what stays (`exceptions.rs`).
    pub base: usize,
    pub class: Class,
    /// What the card shows: a call, or an action said in words.
    pub kind: Kind,
    /// What the call would act on, read when it was asked, which what it does must still be: the
    /// files an upload sends (`connections`), stored with the request (its `digest`) and compared
    /// exactly, never through the words the user read.
    pub pin: Option<String>,
}

/// The entries of a pin (`Ask::pin`, stored as a request's digest): none when it is no pin.
pub fn pinned(pin: Option<&str>) -> Vec<String> {
    pin.and_then(|pin| serde_json::from_str(pin).ok())
        .unwrap_or_default()
}

impl Verdict {
    /// How a recorded call names it.
    pub fn word(&self) -> &'static str {
        match self {
            Verdict::Allow => "allow",
            Verdict::Deny(_) => "deny",
            Verdict::Ask(_) => "ask",
        }
    }
}

/// Programs that are shells: a task running one is judged, and the line one runs
/// with `-c` is judged in its place.
const SHELLS: [&str; 11] = [
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
    "mksh",
    "ash",
    "fish",
    "cmd",
    "powershell",
    "pwsh",
];
/// Wrappers unwrapped at most, one inside the other.
const LAYERS_MAX: usize = 16;
const WRITES: [&str; 2] = ["fs_write", "fs_edit"];
const FILES: [&str; 5] = ["fs_read", "fs_list", "search", "fs_write", "fs_edit"];
/// Programs that only read, whatever their arguments but those `writes_anyway` names: a line of
/// one of them, alone, inside the place, is harmless.
const READS: [&str; 38] = [
    "ls", "pwd", "cat", "head", "tail", "wc", "grep", "rg", "egrep", "fgrep", "find", "fd", "stat",
    "file", "tree", "du", "df", "ps", "pgrep", "pidof", "which", "whoami", "uname", "date", "echo",
    "diff", "cmp", "basename", "dirname", "realpath", "readlink", "id", "hostname", "uptime",
    "free", "true", "test", "lsof",
];
/// Git's subcommands that only read.
const GIT_READS: [&str; 19] = [
    "status",
    "log",
    "diff",
    "show",
    "blame",
    "shortlog",
    "describe",
    "rev-parse",
    "rev-list",
    "ls-files",
    "ls-tree",
    "cat-file",
    "grep",
    "whatchanged",
    "merge-base",
    "name-rev",
    "for-each-ref",
    "show-ref",
    "help",
];
/// Sensitive wherever they are along a path (`docs/reference/hemera.md` §4).
const SENSITIVE: [&str; 15] = [
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".config/gcloud",
    ".kube",
    ".docker/config.json",
    ".config/gh",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    ".local/share/keyrings",
    "Library/Keychains",
    ".local/share/opencode",
];
/// The agents' own folders. The home's hold their logins and the user's own agent settings; one
/// anywhere else is a repository's configuration, which an agent reads but never writes:
/// `.mcp.json` names the programs Claude's command line starts there, once the user agrees.
pub(crate) const AGENT_FOLDERS: [&str; 4] = [".claude", ".claude.json", ".codex", ".mcp.json"];
/// A login moved into an agent's folder outside the home.
pub(crate) const AGENT_LOGINS: [&str; 2] = [".credentials.json", "auth.json"];
/// Sensitive from the top of the file system only.
const SYSTEM_SENSITIVE: [&str; 6] = [
    "/etc/shadow",
    "/etc/sudoers",
    "/etc/sudoers.d",
    // macOS: `/etc` is a link there.
    "/private/etc/sudoers",
    "/private/etc/sudoers.d",
    "/private/etc/master.passwd",
];
/// What runs at the user's next login or command, or starts a process later, from the home
/// folder (`docs/design.md` §7.1): an agent never writes it.
const STARTUP: [&str; 21] = [
    ".bashrc",
    ".bash_profile",
    ".bash_login",
    ".profile",
    ".zshrc",
    ".zshenv",
    ".zprofile",
    ".zlogin",
    ".config/fish",
    ".gitconfig",
    ".config/git",
    ".config/autostart",
    ".config/systemd/user",
    ".config/environment.d",
    ".config/hypr",
    ".config/sway",
    ".config/niri",
    ".local/share/systemd/user",
    ".local/bin",
    "bin",
    // Read by every `curl` of the user, the update's included (`update::curl_command` reads
    // none, but the user's own do).
    ".curlrc",
];
/// The same of macOS alone: elsewhere `~/Library` is a folder like another.
const MACOS_STARTUP: &[&str] = if cfg!(target_os = "macos") {
    &["Library/LaunchAgents"]
} else {
    &[]
};
/// What is read from the user's configuration folder, wherever it is: [`STARTUP`]'s.
const CONFIG_STARTUP: [&str; 9] = [
    "curlrc",
    "fish",
    "git",
    "autostart",
    "systemd/user",
    "environment.d",
    "hypr",
    "sway",
    "niri",
];
/// Programs that start a process outside the daemon's tree of processes, or later, or on another
/// host: what it runs escapes the gate and the daemon's ancestry check, as the user.
const LAUNCHERS: [&str; 22] = [
    "systemd-run",
    "launchctl",
    "osascript",
    "tmux",
    "screen",
    "zellij",
    "dtach",
    "abduco",
    "setsid",
    "at",
    "batch",
    "crontab",
    "dbus-send",
    "gdbus",
    "busctl",
    "ssh",
    "scp",
    "sftp",
    "loginctl",
    "hyprctl",
    "swaymsg",
    "i3-msg",
];
/// Programs that read and drive the windows of the user's desktop, by its accessibility bus or as
/// its keyboard and pointer: what they click is taken for the user's own hand, Allow on one of
/// Flottille's cards included. Refused in Ask and Auto; in Full, which is the user's own terminal,
/// they pass.
const WINDOW_DRIVERS: [&str; 7] = [
    "agent-desktop",
    "xdotool",
    "ydotool",
    "dotool",
    "wtype",
    "wlrctl",
    "kdotool",
];
/// What the reason of a line that starts one of them says: `drives_windows` finds it.
const DRIVES_WINDOWS: &str = "drives the user's windows: in Full only";
/// Programs that open a link or a file on the user's desktop. A run has no graphical session, so
/// nothing would show: `web show_link` hands the user the link, and only the window opens it.
const OPENERS: [&str; 3] = ["xdg-open", "open", "start"];
/// Programs whose words are text, never a file they write (`tr / _`).
const TEXT: [&str; 4] = ["tr", "printf", "expr", "seq"];
/// Password managers and keyrings: whatever they do, they read or write the user's logins.
const KEYRINGS: [&str; 7] = [
    "pass",
    "gopass",
    "secret-tool",
    "security",
    "op",
    "bw",
    "rbw",
];
/// What makes a `.env.*` file a template, free to read and write.
const TEMPLATES: [&str; 4] = [".example", ".sample", ".template", ".dist"];

/// What the rules found in a call: why it is base, why it is to judge.
#[derive(Default)]
struct Found {
    base: Vec<String>,
    judge: Vec<String>,
}

impl Found {
    fn base(&mut self, reason: String) {
        if !self.base.contains(&reason) {
            self.base.push(reason);
        }
    }

    fn judge(&mut self, reason: String) {
        if !self.judge.contains(&reason) {
            self.judge.push(reason);
        }
    }

    /// The verdict: base wins over to judge, and nothing found is harmless.
    fn verdict(self, kind: Kind) -> Verdict {
        if !self.base.is_empty() {
            let base = self.base.len();
            let mut reasons = self.base;
            reasons.extend(self.judge);
            return Verdict::Ask(Ask {
                reasons,
                base,
                class: Class::Base,
                kind,
                pin: None,
            });
        }
        if !self.judge.is_empty() {
            return Verdict::Ask(Ask {
                reasons: self.judge,
                base: 0,
                class: Class::Judge,
                kind,
                pin: None,
            });
        }
        Verdict::Allow
    }
}

/// Judges a line a write sets as a run of it in each folder the write's run would start in, its
/// reasons added to `found`; `Err` with the refusal when one is refused.
fn judge_set(
    call: &Call,
    args: &Value,
    words: &[String],
    command: Option<(&str, &Task)>,
    shown: &str,
    found: &mut Found,
) -> Result<(), Verdict> {
    let folders: Vec<&[Resolved]> = match call.paths {
        [] => vec![&[]],
        paths => paths.iter().map(std::slice::from_ref).collect(),
    };
    for paths in folders {
        match run(&Call {
            tool: "run",
            args,
            words,
            paths,
            command,
            ..*call
        }) {
            Verdict::Deny(why) => return Err(Verdict::Deny(why)),
            Verdict::Ask(ask) => {
                for reason in ask.reasons {
                    let reason = format!("the line it sets, {shown}: {reason}");
                    match ask.class {
                        Class::Base => found.base(reason),
                        Class::Judge => found.judge(reason),
                    }
                }
            }
            Verdict::Allow => {}
        }
    }
    Ok(())
}

/// The verdict on a call: refused when it cannot be made as it is, else its class.
pub fn decide(call: &Call) -> Verdict {
    if let Some(family) = crate::actions::family(call.tool, call.args) {
        let mut found = Found::default();
        // Nothing checks a tracker against the project, as a forge is against its remote.
        if family == "settings" && call.args.get("tracker").is_some() {
            found.base(
                "it changes the project's tracker, which nothing checks against the project".into(),
            );
        } else if family == "rules" {
            let what = if call.args.get("text").is_some() {
                "it sets the project's rules, the instructions of every agent created after it"
            } else {
                "it only switches whether the project's agents also get the global rules"
            };
            found.base(what.into());
        } else if family == "about" {
            found.base(ABOUT_YOU.into());
        } else {
            found.judge(crate::actions::asked(family));
        }
        if let Some(line) = crate::actions::line_of(call.tool, call.args)
            && let Err(why) = flottille_core::command::split_line(line)
        {
            return Verdict::Deny(why);
        }
        // A line a task or a setup step holds runs later without this gate (a task in a
        // workspace is harmless, a workspace's setup runs on its own): setting it is judged as
        // running it, in each folder it would start in, base when that would be. So are the lines
        // a task runs to tell when it is ready and where it answers.
        if !call.words.is_empty() {
            let args = match call.command {
                Some((name, _)) => serde_json::json!({"task": name}),
                None => serde_json::json!({"line": shown_words(call.words)}),
            };
            let shown = shown_words(call.words);
            if let Err(denied) =
                judge_set(call, &args, call.words, call.command, &shown, &mut found)
            {
                return denied;
            }
        }
        // The task as the write leaves it: a line it already held runs in the folder the write
        // may move it to.
        let other_lines = match (call.tool, call.command) {
            ("tasks" | "services", Some((_, task))) => task.other_lines(),
            _ => Vec::new(),
        };
        for line in other_lines {
            let words = match flottille_core::command::split_line(line) {
                Ok(words) => words,
                Err(why) => return Verdict::Deny(why),
            };
            let args = serde_json::json!({"line": line});
            if let Err(denied) = judge_set(call, &args, &words, None, line, &mut found) {
                return denied;
            }
        }
        for why in later(call) {
            found.base(why);
        }
        return found.verdict(Kind::Action);
    }
    match call.tool {
        "forge" => forge(call),
        "tickets" => tickets(call),
        "agent_launch" if crate::tree::starts_session(call.args) => {
            root_launch(call.grant, call.args)
        }
        "session_send" => session_send(call.grant, call.args),
        "bot_create" => bot_create(call.grant, call.args),
        // Its own session (none named, or its id) is no other's conversation: the answer says the tree's mode.
        "session_read"
            if call.args["session"].is_null()
                || call.args["session"] == call.grant.agent.as_str() =>
        {
            Verdict::Allow
        }
        "session_read" => {
            let mut found = Found::default();
            found.judge(SESSION_READ.into());
            found.verdict(Kind::Action)
        }
        "agent_launch" => match too_long("brief", &call.args["brief"]) {
            Some(refused) => refused,
            None => Verdict::Allow,
        },
        "workspace" if call.args["action"] == "remove" => {
            let which = match call.args["name"].as_str() {
                Some(name) => format!("the workspace {name}"),
                None => "a workspace".to_owned(),
            };
            // A write as any other: what it would lose is weighed once known (`mcp::losing`).
            Found {
                base: Vec::new(),
                judge: vec![format!(
                    "it removes {which} and deletes its branches that hold nothing of their own"
                )],
            }
            .verdict(Kind::Action)
        }
        "run" => run(call),
        // A service is shared by every project: only the user stops it, in every mode.
        "services" if call.args["action"] == "stop" => Found {
            base: vec![crate::services::stop_reason(call.args)],
            judge: Vec::new(),
        }
        .verdict(Kind::Action),
        "services" if call.args["action"] == "start" => run(call),
        // A connection's command runs with the user's rights and its tool reaches every agent of
        // every project: only the user writes one, in every mode.
        tool if crate::extensions::held_for_the_user(tool, call.args) => Found {
            base: vec![crate::extensions::held_reason(call.args)],
            judge: Vec::new(),
        }
        .verdict(Kind::Action),
        tool if FILES.contains(&tool) => files(call),
        // Reads, the tree's tools, the outputs of the agent's own runs.
        _ => Verdict::Allow,
    }
}

/// A file tool: reading inside the place, and writing in a workspace, are harmless.
fn files(call: &Call) -> Verdict {
    if let Some(why) = malformed(call.paths) {
        return Verdict::Deny(why);
    }
    let write = WRITES.contains(&call.tool);
    let home = call.grant.place.home.as_deref();
    if let Some(why) = call
        .paths
        .iter()
        .find_map(|path| forbidden(call.own, home, path, write))
    {
        return Verdict::Deny(why);
    }
    let mut found = Found::default();
    for path in call.paths {
        if write && in_git(path) {
            found.base(format!(
                "{} is in a .git folder, which git keeps: writing there can rewrite the \
                 repository or run code at its next command",
                path.shown
            ));
        }
        if let Some(why) = process(call.groups, path) {
            found.base(why);
        } else if !write && given(call.own, path, call.reads) {
            // What Flottille gave the agent is its own to read (#848, #2132, #2355).
        } else if let Some(place) = sensitive(call.own, home, path) {
            found.base(format!("{} is a sensitive place ({place})", path.shown));
        } else if !path.inside {
            found.judge(format!("{} is outside this agent's place", path.shown));
        }
    }
    if write && call.grant.place.workspace.is_none() {
        found.judge(
            "it writes in the project folder (main), the user's own checkout, not in a workspace"
                .into(),
        );
    }
    found.verdict(Kind::Call)
}

/// Whether `path` is a file Flottille gave an agent whose files the caller reads, as `reads` says of
/// its id: a file right in that agent's folder of images in Flottille's data folder, the first of
/// `own` (what the user pasted or attached, the pictures its tools gave it), both as written and
/// where it leads (no link, no `..` out of it).
pub fn given(own: &[PathBuf], path: &Resolved, reads: impl Fn(&str) -> bool) -> bool {
    let Some(data) = own.first() else {
        return false;
    };
    if path.unfollowed.is_some() {
        return false;
    }
    // A bot's face is no secret, and is its own to read, with its tree, for the program it gives
    // it to (#2800).
    if face_of_a_bot(data, path).is_some_and(&reads) {
        return true;
    }
    let images = data.join("images");
    let Ok(real) = place::real_path(&images) else {
        return false;
    };
    // The agent whose folder `file` is right in, and the file's name.
    fn kept<'a>(images: &Path, file: &'a Path) -> Option<(&'a str, &'a str)> {
        let mut parts = file.strip_prefix(images).ok()?.iter();
        let (agent, name) = (parts.next()?.to_str()?, parts.next()?.to_str()?);
        parts.next().is_none().then_some((agent, name))
    }
    let Some(found) = kept(&real, &path.path) else {
        return false;
    };
    [&images, &real]
        .iter()
        .any(|images| kept(images, &path.written) == Some(found))
        && reads(found.0)
}

/// The bot whose face file `path` is, right in its folder of the data folder, both as written and
/// where it leads (no link, no `..` out of it).
fn face_of_a_bot<'a>(data: &Path, path: &'a Resolved) -> Option<&'a str> {
    let bots = data.join("bots");
    let real = place::real_path(&bots).ok()?;
    let kept = |bots: &Path, file: &'a Path| -> Option<&'a str> {
        let mut parts = file.strip_prefix(bots).ok()?.iter();
        let (bot, name) = (parts.next()?.to_str()?, parts.next()?.to_str()?);
        (parts.next().is_none() && bot != ".." && name == crate::bot_face::FILE).then_some(bot)
    };
    let found = kept(&real, &path.path)?;
    [&bots, &real]
        .iter()
        .any(|bots| kept(bots, &path.written) == Some(found))
        .then_some(found)
}

/// Why the gate holds `agent_launch` with `root`.
pub const ROOT_LAUNCH: &str = "it starts a new session for the user, a root agent with the \
    project's tools, outside this agent's tree";

/// Why a session started by a root another agent started comes to the user: a chain of them
/// needs the user at each step.
pub const LAUNCHED_LAUNCH: &str = "this agent is a session another agent started for the user, \
    and a session it starts comes to the user, since it was itself started by an agent";

/// `agent_launch` with `root`: a session for the user acts with a root's tools, outside the
/// caller's tree. Its first message is shown whole to the user and to the judge.
pub fn root_launch(grant: &Grant, args: &Value) -> Verdict {
    let mut found = Found::default();
    found.judge(ROOT_LAUNCH.into());
    if grant.launched {
        found.base(LAUNCHED_LAUNCH.into());
    }
    if let Err(refused) = texts(grant, args, &["brief"], &mut found) {
        return refused;
    }
    found.verdict(Kind::Action)
}

/// Why a bot's `bot_create` is judged: a bot that works on its own, within its creator's leave.
pub const BOT_CREATE: &str = "it creates a bot of the user's, which works on its own in the \
    projects of its scope, in its mode";

/// `bot_create`: judged in the creator's mode as a launch in a project of its scope is (a card in
/// Ask, the judge in Auto, through in Full). Its role and first message are shown whole, masked as
/// they are when the new bot is given them.
fn bot_create(grant: &Grant, args: &Value) -> Verdict {
    let mut found = Found::default();
    found.judge(BOT_CREATE.into());
    // Both are masked before the new bot is given them: nothing of a secret reaches it.
    for key in ["instructions", "first_message"] {
        if let Some(refused) = too_long(key, &args[key]) {
            return refused;
        }
        if let Some(text) = args[key].as_str()
            && crate::mcp::masked(text, &grant.place) != text
        {
            found.judge(format!(
                "its {key} holds what looks like a secret: it is masked on this card and in what \
                 the new bot is given"
            ));
        }
    }
    found.verdict(Kind::Action)
}

/// Why a launch in another project comes to the user, every time: it starts a lead in a project
/// the caller does not work in, with that project's tools, settings and vault entries.
pub const LAUNCH_ELSEWHERE: &str = "it starts a session in another project, with that project's \
    tools: the user decides, every time, in every mode, Full included";

/// `agent_launch` of a session in another project: base, never judged, and held in Full
/// (`asks_launch_elsewhere`). Its first message is shown whole to the user.
pub fn launch_elsewhere(grant: &Grant, args: &Value) -> Verdict {
    let mut found = Found::default();
    found.base(LAUNCH_ELSEWHERE.into());
    if grant.launched {
        found.base(LAUNCHED_LAUNCH.into());
    }
    if let Err(refused) = texts(grant, args, &["brief"], &mut found) {
        return refused;
    }
    found.verdict(Kind::Action)
}

/// Why what a bot launches on a model its user did not give it comes to them, every time.
pub const OTHER_MODEL: &str = "it runs on a model that is not in the list the user gave this bot: \
    the user decides, every time, in every mode, Full included";

/// `verdict`, of a call that names such a model: base, never judged, and held in Full
/// (`asks_other_model`), with what else it is held for.
pub fn other_model(verdict: Verdict) -> Verdict {
    let mut ask = match verdict {
        Verdict::Deny(why) => return Verdict::Deny(why),
        Verdict::Ask(ask) => ask,
        Verdict::Allow => Ask {
            reasons: Vec::new(),
            base: 0,
            class: Class::Base,
            kind: Kind::Action,
            pin: None,
        },
    };
    ask.reasons.insert(0, OTHER_MODEL.into());
    ask.base += 1;
    ask.class = Class::Base;
    Verdict::Ask(ask)
}

/// Whether `reasons` hold a call for its model.
pub fn for_other_model(reasons: &[String]) -> bool {
    reasons.iter().any(|reason| reason == OTHER_MODEL)
}

/// Whether a held call is held for its model: only the user answers it.
pub fn asks_other_model(ask: &Ask) -> bool {
    for_other_model(&ask.reasons)
}

/// Whether a held call starts a session in another project: only the user answers it.
pub fn asks_launch_elsewhere(ask: &Ask) -> bool {
    ask.reasons.iter().any(|reason| reason == LAUNCH_ELSEWHERE)
}

/// Why the gate holds `session_send`.
pub const SESSION_SEND: &str = "it writes to another session, the user's, as this agent: what it \
    sends steers that session's work";

/// Why the first message of a session to another it did not start comes to the user, in every
/// mode: what the user allows with it is every later one of the pair.
pub const LEAVE: &str = "this session has not written to that one before: the user lets it, \
    once for the pair and one way, in every mode, Full included";

/// Why the first read of another project's session the caller did not start comes to the user,
/// in every mode: what the user allows with it is every later read and message of the pair.
pub const READ_LEAVE: &str = "this session has not reached that one, of another project, \
    before: the user lets it read and write to it, once for the pair and one way, in every mode, \
    Full included";

/// The first read of another project's session the caller did not start: the user's leave,
/// which never reaches the judge and which Full does not let through (`asks_leave`).
pub fn read_leave() -> Verdict {
    let mut found = Found::default();
    found.base(READ_LEAVE.into());
    found.judge(SESSION_READ.into());
    found.verdict(Kind::Action)
}

/// Why the gate holds `session_read`: each read of another session is judged.
pub const SESSION_READ: &str = "it reads another session's conversation: what the user said to \
    that session's agent, and what that agent answered, which this agent was not told";

/// `session_send`: a message into a session of the user's, which acts on it with a root's tools.
/// Its text is shown whole to the user and to the judge.
fn session_send(grant: &Grant, args: &Value) -> Verdict {
    let mut found = Found::default();
    found.judge(SESSION_SEND.into());
    if let Err(refused) = texts(grant, args, &["text"], &mut found) {
        return refused;
    }
    found.verdict(Kind::Action)
}

/// What the reason of a line that runs a pull request's code in the copy its review reads ends
/// with: `asks_pull_request_code` finds it, and Full does not let it through.
pub const PULL_REQUEST_CODE: &str = "in the copy its review reads: only the user lets a review run \
    it, in every mode, Full included";

/// Whether a held call runs the code of a pull request in its review's copy: held for the user in
/// every mode, Full included, and never decided by the judge.
pub fn asks_pull_request_code(ask: &Ask) -> bool {
    ask.reasons
        .iter()
        .any(|reason| reason.contains(PULL_REQUEST_CODE))
}

/// What every reason of a verdict on a pull request ends with, whichever way it is given (the
/// tool `forge`, a `gh` or a `bkt` line): `asks_review` finds it, and Full does not let it through.
pub const REVIEW_VERDICT: &str = "only the user approves a pull request or asks for changes on \
    it, in every mode, Full included";

/// Why a held call is refused outside Full: it starts a program that drives the user's windows.
pub fn drives_windows(ask: &Ask) -> Option<String> {
    let why = ask
        .reasons
        .iter()
        .find(|reason| reason.contains(DRIVES_WINDOWS))?;
    Some(format!(
        "refused: {why}. It could answer Flottille's own cards in the user's place"
    ))
}

/// Whether a held call is a verdict on a pull request: held for the user in every mode, Full
/// included, and never decided by the judge.
pub fn asks_review(ask: &Ask) -> bool {
    ask.reasons
        .iter()
        .any(|reason| reason.contains(REVIEW_VERDICT))
}

/// Why `project set_about` comes to the user, every time: About you is read by every agent
/// started after it, on every project, so a text an agent writes there is an instruction to all.
pub const ABOUT_YOU: &str = "it changes About you, which every agent started after it reads, on \
    every project: only the user changes it, in every mode, Full included";

/// Whether a held call changes About you: held for the user in every mode, Full included, and
/// never decided by the judge.
pub fn asks_about(ask: &Ask) -> bool {
    ask.reasons.iter().any(|reason| reason == ABOUT_YOU)
}

/// Why `tickets worklog_delete` comes to the user, every time: a worklog deleted cannot be got
/// back, and its time may already be billed.
pub const WORKLOG_DELETE: &str = "a deleted worklog cannot be got back: only the user deletes \
    one, in every mode, Full included";

/// Whether a held call deletes a worklog: held for the user in every mode, Full included, and
/// never decided by the judge.
pub fn asks_worklog_delete(ask: &Ask) -> bool {
    ask.reasons.iter().any(|reason| reason == WORKLOG_DELETE)
}

/// Whether a call of `forge` approves a pull request or requests changes on it.
pub fn decides_a_review(tool: &str, args: &Value) -> bool {
    tool == "forge"
        && args["action"] == "review"
        && matches!(
            args["verdict"].as_str(),
            Some("approve" | "request_changes")
        )
}

/// The first `session_send` of a session to another it did not start: the user's leave, asked
/// with the message, which never reaches the judge and which Full does not let through
/// (`asks_leave`).
pub fn session_leave(grant: &Grant, args: &Value) -> Verdict {
    let mut found = Found::default();
    found.base(LEAVE.into());
    found.judge(SESSION_SEND.into());
    if let Err(refused) = texts(grant, args, &["text"], &mut found) {
        return refused;
    }
    found.verdict(Kind::Action)
}

/// Why an agent's write that leaves a routine running in `ask` or `auto` comes to the user, every
/// time: the sessions it starts by itself act without anyone asked first.
pub const ROUTINE_RUNS: &str = "it leaves a routine in ask or auto, whose runs start sessions \
    that act by themselves: the user decides, every time, in every mode, Full included";

/// The verdict on a call of `routine` that leaves one running in `ask` or `auto`: base, never
/// judged, and held in Full (`asks_routine`), with the reasons it had besides.
pub fn routine_runs(verdict: Verdict) -> Verdict {
    let mut found = Found::default();
    found.base(ROUTINE_RUNS.into());
    match verdict {
        Verdict::Deny(_) => return verdict,
        Verdict::Ask(ask) => {
            for reason in ask.reasons {
                found.judge(reason);
            }
        }
        Verdict::Allow => {}
    }
    found.verdict(Kind::Action)
}

/// Whether a held call leaves a routine in `ask` or `auto`: only the user answers it.
pub fn asks_routine(ask: &Ask) -> bool {
    ask.reasons.iter().any(|reason| reason == ROUTINE_RUNS)
}

/// Why `agent_stop` of a session that is not the caller's child comes to the user, every time:
/// it ends the user's other conversation, and no leave is kept.
pub const END_SESSION: &str = "it ends a session of the user's, not one of this agent's helpers: \
    the user decides, every time, in every mode, Full included";

/// `agent_stop` of a session that is not the caller's child: base, never judged, and held in
/// Full (`asks_end`).
pub fn end_session() -> Verdict {
    let mut found = Found::default();
    found.base(END_SESSION.into());
    found.verdict(Kind::Action)
}

/// Why `agent_stop` of a session the caller leads is to judge: it is the caller's own job, ended
/// as a call of its tree is, in its mode.
pub const END_LED: &str = "it ends a child session of this agent, with its tree, its runs and \
    what was queued for it; its workspace stays";

/// `agent_stop` of a session the caller leads: judged as any call of its tree, never held
/// "always".
pub fn end_led() -> Verdict {
    let mut found = Found::default();
    found.judge(END_LED.into());
    found.verdict(Kind::Action)
}

/// Why a bot's `agent_stop` of a session of its scope is to judge: the scope is its leave, and its
/// mode decides (`docs/bots.md`, "Its scope").
pub const END_IN_SCOPE: &str = "it ends a session of this bot's scope, which the user let it act \
    on: its tree, its runs and what was queued for it stop; its workspace stays";

/// `agent_stop` of a bot on a session of its scope: judged in its mode, never held "always".
pub fn end_in_scope() -> Verdict {
    let mut found = Found::default();
    found.judge(END_IN_SCOPE.into());
    found.verdict(Kind::Action)
}

/// Whether a held call ends a session that is not the caller's child: only the user answers it.
pub fn asks_end(ask: &Ask) -> bool {
    ask.reasons.iter().any(|reason| reason == END_SESSION)
}

/// Whether a held call asks the user's leave for a pair of sessions: only the user answers it.
pub fn asks_leave(ask: &Ask) -> bool {
    ask.reasons
        .iter()
        .any(|reason| reason == LEAVE || reason == READ_LEAVE)
}

/// The texts a write posts or sends, which the user's card and the judge show whole: one longer
/// than the judge is given whole is refused, and one that holds what the masking takes for a
/// secret is base, since what is shown is masked and what is sent is not.
fn texts(grant: &Grant, args: &Value, keys: &[&str], found: &mut Found) -> Result<(), Verdict> {
    for key in keys {
        if let Some(refused) = too_long(key, &args[*key]) {
            return Err(refused);
        }
        let Some(text) = args[*key].as_str() else {
            continue;
        };
        if crate::mcp::masked(text, &grant.place) != text {
            found.base(format!(
                "its {key} holds what looks like a secret: the card shows it masked, and it is \
                 sent as it is written"
            ));
        }
    }
    Ok(())
}

/// The refusal of a text longer than the judge is given whole. A brief is handed to the judge in
/// the agent block, so any launch's, child or root, is held to it.
pub fn too_long(key: &str, text: &Value) -> Option<Verdict> {
    let count = text.as_str()?.chars().count();
    (count > crate::judge::WHOLE_CHARS).then(|| {
        Verdict::Deny(format!(
            "refused: the {key} is longer than the {} characters the user and the judge are \
             shown whole ({count}): shorten it",
            crate::judge::WHOLE_CHARS
        ))
    })
}

/// A text given to a write that takes none (a title on a comment, a body on a close, a title or a
/// body on a merge): refused before anything is asked, since the card would show what is never
/// posted.
fn untexted(tool: &str, action: &str, args: &Value, keys: &[&str]) -> Result<(), Verdict> {
    for key in keys {
        if args.get(*key).is_some_and(|text| !text.is_null()) {
            let takers = match (*key, tool) {
                ("title", _) => "edit and create",
                ("comment", _) => "close and reopen",
                ("message", _) => "a merge by squash",
                ("body", "tickets") if action.starts_with("worklog_") => {
                    "create, comment and log_time (a worklog's new text is comment)"
                }
                (_, "forge") => "create, comment, edit, reply and review",
                _ => "create, comment and edit",
            };
            return Err(Verdict::Deny(format!(
                "refused: {tool} {action} takes no {key}: {key} is for {takers}"
            )));
        }
    }
    Ok(())
}

/// `forge`: its reads are harmless, and so is waiting for what happens to a pull request; a malformed call is refused; merging what the checks or a
/// review block is base, since it is the user's own decision; the other writes are to judge.
fn forge(call: &Call) -> Verdict {
    let action = call.args["action"].as_str().unwrap_or_default();
    let method = call.args.get("method").filter(|m| !m.is_null());
    let methods = crate::forge::MERGE_METHODS;
    let by = match method.map(Value::as_str) {
        None => methods[0],
        Some(_) if action != "merge" => {
            return Verdict::Deny(format!(
                "refused: forge {action} takes no method: method is for merge"
            ));
        }
        Some(Some(method)) if methods.contains(&method) => method,
        Some(_) => {
            return Verdict::Deny(format!(
                "refused: forge merge has no method {}: its methods are squash (the default), \
                 merge and rebase",
                method.unwrap()
            ));
        }
    };
    let merged = format!("it merges a pull request on the forge, by {by}");
    let said = match action {
        "list" | "show" | "checks" | "people" | "subscribe" | "unsubscribe" | "pipelines"
        | "runs" | "run_view" | "run_logs" | "follow_run" => return Verdict::Allow,
        "create" => "it opens a pull request on the forge",
        "comment" => "it comments on a pull request on the forge",
        "reply" => "it replies in a review thread on the forge",
        "resolve" => match call.args["resolved"].as_bool() {
            Some(false) => "it opens a resolved review thread again on the forge",
            _ => "it resolves a review thread on the forge",
        },
        "review" => match call.args["verdict"].as_str() {
            Some(verdict) if crate::forge::REVIEW_VERDICTS.contains(&verdict) => {
                "it posts a review on a pull request on the forge"
            }
            _ => {
                return Verdict::Deny(format!(
                    "refused: forge review needs verdict, one of {}",
                    crate::forge::REVIEW_VERDICTS.join(", ")
                ));
            }
        },
        "edit" => {
            "it changes a pull request on the forge: its title, its description, whether it is a \
             draft, its reviewers, its labels or its base"
        }
        "merge" => merged.as_str(),
        "rerun" => "it re-runs the failed jobs of a pipeline on the forge",
        "close" => "it closes a pull request on the forge",
        "reopen" => "it reopens a pull request on the forge",
        "run" => "it runs a pipeline on the forge",
        "stop" => "it stops a pipeline's run on the forge",
        "step" => "it starts a step of a pipeline's run on the forge, or runs it again",
        _ => {
            return Verdict::Deny(format!(
                "refused: forge has no action {action:?}: its actions are {FORGE_ACTIONS}"
            ));
        }
    };
    let none: &[&str] = match action {
        "comment" | "review" | "reply" => &["title", "comment", "message"],
        "resolve" => &["title", "body", "comment", "message"],
        "merge" => &["title", "body", "comment"],
        "rerun" | "run" | "stop" | "step" => &["title", "body", "comment", "message"],
        "close" | "reopen" => &["title", "body", "message"],
        _ => &["comment", "message"],
    };
    if let Err(refused) = untexted("forge", action, call.args, none) {
        return refused;
    }
    for (key, takers) in FORGE_ONLY {
        let given = call.args.get(key).is_some_and(|value| !value.is_null());
        if given && !takers.contains(&action) {
            let takers = takers.join(" and ");
            return Verdict::Deny(format!(
                "refused: forge {action} takes no {key}: {key} is for {takers}"
            ));
        }
    }
    if by != methods[0] && call.args.get("message").is_some_and(|m| !m.is_null()) {
        return Verdict::Deny(format!(
            "refused: forge merge by {by} takes no message: a message is the squashed commit's, \
             for a merge by squash; leave it out, and the forge writes its own"
        ));
    }
    if let Some(why) = crate::given::untaken("forge", call.args) {
        return Verdict::Deny(why);
    }
    let mut found = Found::default();
    found.judge(said.into());
    // What blocks or approves a pull request is the user's to decide, never a judge's.
    match call.args["verdict"].as_str() {
        Some("approve") => found.base(format!(
            "it approves a pull request on the forge: {REVIEW_VERDICT}"
        )),
        Some("request_changes") => found.base(format!(
            "it requests changes on a pull request on the forge, which blocks it: \
             {REVIEW_VERDICT}"
        )),
        _ => {}
    }
    if let Err(refused) = texts(
        call.grant,
        call.args,
        &["title", "body", "comment", "message"],
        &mut found,
    ) {
        return refused;
    }
    for inline in call.args["comments"].as_array().into_iter().flatten() {
        if let Err(refused) = texts(call.grant, inline, &["body"], &mut found) {
            return refused;
        }
    }
    if let Some(waived) = call.args.get("waive").filter(|w| !w.is_null()) {
        if action != "merge" {
            return Verdict::Deny(
                "refused: waive is for merge only: it merges a pull request whose checks or \
                 review block it, once the user allows it"
                    .into(),
            );
        }
        let Some(why) = waived.as_str().map(str::trim).filter(|w| !w.is_empty()) else {
            return Verdict::Deny(
                "refused: waive says why the user lets the pull request be merged as it is: give \
                 their words"
                    .into(),
            );
        };
        found.base(format!("{WAIVED}: {why}"));
    }
    found.verdict(Kind::Call)
}

/// The arguments of `forge` that belong to some actions alone, and those.
const FORGE_ONLY: [(&str, &[&str]); 19] = [
    ("author", &["list"]),
    ("since", &["list"]),
    ("until", &["list"]),
    ("draft", &["create", "edit"]),
    ("reviewers", &["create"]),
    ("labels", &["create"]),
    ("delete_branch_on_merge", &["create"]),
    ("subscribe", &["create"]),
    ("delete_branch", &["close", "merge"]),
    ("reviewers_add", &["edit"]),
    ("reviewers_remove", &["edit"]),
    ("labels_add", &["edit"]),
    ("labels_remove", &["edit"]),
    ("base", &["create", "edit"]),
    ("verdict", &["review"]),
    ("comments", &["review"]),
    ("query", &["people"]),
    ("thread", &["reply", "resolve"]),
    ("resolved", &["resolve"]),
];

/// The actions of `forge`, as a refusal names them.
pub const FORGE_ACTIONS: &str = "list, show, checks, people, subscribe, unsubscribe, create, comment, reply, resolve, review, \
     edit, merge, rerun, close, reopen, pipelines, runs, run_view, run_logs, run, follow_run, stop and \
     step";
/// The actions of `tickets`, as a refusal names them.
pub const TICKET_ACTIONS: &str = "list, search, show, people, me, types, fields, link_types, sprints, milestones, subscribe, \
     unsubscribe, create, comment, reply, edit, close, reopen, status, link, unlink, comment_edit, \
     comment_delete, milestone_create, milestone_edit, log_time, worklog_edit, worklog_delete, \
     time_spent and worklogs";
/// What `tickets close` closes for, as `gh issue close --reason` names it.
pub const CLOSE_REASONS: [&str; 2] = ["completed", "not planned"];
/// The arguments of `tickets` that belong to `edit` or `close` alone.
const TICKET_ONLY: [(&str, &[&str]); 14] = [
    ("append", &["edit"]),
    ("replace", &["edit"]),
    ("with", &["edit"]),
    ("section", &["show", "edit"]),
    ("find", &["show"]),
    ("duration", &["log_time", "worklog_edit"]),
    ("started", &["log_time", "worklog_edit"]),
    ("worklog", &["worklog_edit", "worklog_delete"]),
    ("to", &["worklogs"]),
    ("author", &["worklogs"]),
    ("reason", &["close"]),
    ("remove_labels", &["edit"]),
    ("assignees", &["edit"]),
    ("remove_assignees", &["edit"]),
];

/// `tickets`: its reads are harmless, and so is waiting for what happens to a ticket; its writes
/// to the tracker are to judge.
fn tickets(call: &Call) -> Verdict {
    let action = call.args["action"].as_str().unwrap_or_default();
    let words = |key: &str| call.args[key].as_str().unwrap_or("?").trim().to_owned();
    // What the agent wrote, as the card shows it: masked.
    let shown = |key: &str| crate::mcp::masked(&words(key), &call.grant.place);
    let said = match action {
        "list" | "search" | "show" | "people" | "me" | "types" | "fields" | "link_types"
        | "sprints" | "milestones" | "progress" | "subscribe" | "unsubscribe" | "time_spent"
        | "worklogs" => {
            return Verdict::Allow;
        }
        "log_time" => format!(
            "it logs {} on {} on the tracker, started {}",
            shown("duration"),
            shown("ticket"),
            call.args["started"].as_str().map_or_else(
                || "that long before it is logged".to_owned(),
                |_| shown("started")
            )
        ),
        "worklog_edit" => format!(
            "it changes the worklog {} of {} on the tracker",
            shown("worklog"),
            shown("ticket")
        ),
        "worklog_delete" => format!(
            "it deletes the worklog {} of {} on the tracker",
            shown("worklog"),
            shown("ticket")
        ),
        // The link as the ticket named reads it, so that the card says its direction.
        "link" => format!(
            "it links two tickets on the tracker: {} {} {}",
            shown("ticket"),
            shown("kind"),
            shown("other")
        ),
        "unlink" => format!(
            "it removes a link between two tickets on the tracker: {} {} {}",
            shown("ticket"),
            shown("kind"),
            shown("other")
        ),
        // Which comment, and its new words in full, as the other writes show theirs.
        "comment_edit" => format!(
            "it changes the comment {} an agent posted on {} on the tracker, its new text: {}",
            shown("comment"),
            shown("ticket"),
            shown("body")
        ),
        "comment_delete" => format!(
            "it deletes the comment {} an agent posted on {} on the tracker",
            shown("comment"),
            shown("ticket")
        ),
        // Whom it answers, and its words in full, as a comment shows them.
        "reply" => format!(
            "it replies to the comment {} of {} on the tracker, its text: {}",
            shown("comment"),
            shown("ticket"),
            shown("body")
        ),
        "create" => "it opens a ticket on the tracker".into(),
        "milestone_create" => "it creates a milestone on the tracker".into(),
        "milestone_edit" => {
            "it changes a milestone of the tracker (its title, description, due date or state)"
                .into()
        }
        "comment" => "it comments on a ticket on the tracker".into(),
        "edit" => {
            "it changes the title, the description, the labels, the assignees or the milestone of \
             a ticket on the tracker"
                .into()
        }
        "close" => "it closes a ticket on the tracker".into(),
        "reopen" => "it reopens a ticket on the tracker".into(),
        "status" => "it moves a ticket to another status on the tracker".into(),
        _ => {
            return Verdict::Deny(format!(
                "refused: tickets has no action {action:?}: its actions are {TICKET_ACTIONS}"
            ));
        }
    };
    let none: &[&str] = match action {
        "comment" | "reply" | "comment_edit" | "log_time" => &["title"],
        "close" | "reopen" | "status" | "link" | "unlink" | "comment_delete" | "worklog_edit"
        | "worklog_delete" => &["title", "body"],
        // A milestone's text is its description.
        "milestone_create" | "milestone_edit" => &["body"],
        _ => &[],
    };
    if let Err(refused) = untexted("tickets", action, call.args, none) {
        return refused;
    }
    for (key, takers) in TICKET_ONLY {
        if !takers.contains(&action) && call.args.get(key).is_some_and(|value| !value.is_null()) {
            return Verdict::Deny(format!(
                "refused: tickets {action} takes no {key}: {key} is for {}",
                takers.join(" and ")
            ));
        }
    }
    // An assignee is a filter of `list` and `search`, and what `create` and `edit` set.
    if !["create", "edit"].contains(&action)
        && call.args.get("assignee").is_some_and(|a| !a.is_null())
    {
        return Verdict::Deny(format!(
            "refused: tickets {action} takes no assignee: assignee is for create and edit"
        ));
    }
    if let Some(reason) = call.args["reason"].as_str()
        && !CLOSE_REASONS.contains(&reason)
    {
        return Verdict::Deny(format!(
            "refused: tickets close has no reason {reason:?}: its reasons are completed and not \
             planned"
        ));
    }
    if let Some(why) = crate::given::untaken("tickets", call.args) {
        return Verdict::Deny(why);
    }
    let mut found = Found::default();
    found.judge(said);
    if action == "worklog_delete" {
        found.base(WORKLOG_DELETE.into());
    }
    if let Err(refused) = texts(
        call.grant,
        call.args,
        // A worklog's new text is its `comment`: read like a body, as `log_time`'s is.
        if action == "worklog_edit" {
            &["title", "body", "description", "status", "kind", "comment"]
        } else {
            // A part of a description: what is added, and a passage's new words.
            &[
                "title",
                "body",
                "description",
                "status",
                "kind",
                "append",
                "with",
            ]
        },
        &mut found,
    ) {
        return refused;
    }
    found.verdict(Kind::Call)
}

/// The tasks whose line is `words`.
fn holding<'a>(
    tasks: &'a BTreeMap<String, Task>,
    words: &'a [String],
) -> impl Iterator<Item = (&'a str, &'a Task)> {
    tasks
        .iter()
        .filter(move |(_, task)| {
            flottille_core::command::split_line(&task.line).is_ok_and(|line| line == words)
        })
        .map(|(name, task)| (name.as_str(), task))
}

/// Why a write of a task or a setup step is base for what it leaves to happen later without
/// this gate, beside the line it sets: what only the user's word may say of a task, and a step
/// that reaches the user's checkout or copies a secret into every workspace.
fn later(call: &Call) -> Vec<String> {
    let args = call.args;
    let mut why = Vec::new();
    match (call.tool, args["action"].as_str()) {
        ("tasks", Some(action @ ("add" | "edit"))) => {
            if action == "edit" && args["ask_before_running"] == false {
                why.push(
                    "it turns off asking before the task runs: only the user lets a task run \
                     unasked"
                        .into(),
                );
            }
            // A parameter is a hole in the line the gate judged: its bounds say what any run may
            // put there unasked, which only the user decides.
            if args.get("params").is_some() {
                why.push(
                    "it sets the task's parameters, whose bounds say what any run of it may add \
                     to its line without being asked: the user's word"
                        .into(),
                );
            }
            // A restart stops and starts runs that are not the agent's own: the user's, another
            // session's. Who may be restarted by whose run is the user's word.
            if args["then"]["restart"]
                .as_array()
                .is_some_and(|restart| !restart.is_empty())
            {
                why.push(
                    "it makes each run of the task that succeeds restart the servers it names                      in its place, whoever started them: the user's word"
                        .into(),
                );
            }
            // A run started again after Flottille restarts is not judged again, whoever started
            // it: that it runs on unasked is the user's word.
            if args["restart_after_stop"] == true {
                why.push(
                    "it says Flottille starts its runs again after it restarts, whoever started \
                     them, without judging them again: the user's word"
                        .into(),
                );
            }
            for (flag, said) in [("check", "is a check"), ("read_only", "changes nothing")] {
                if args[flag] == true {
                    why.push(format!(
                        "it says the task {said}, which the window shows as the user's word"
                    ));
                }
            }
            if let Some((name, task)) = call.command
                && !task.ask_before_running
                && let Some((other, _)) = holding(call.tasks, call.words)
                    .find(|(other, task)| *other != name && task.ask_before_running)
            {
                why.push(format!(
                    "its line is that of the task {other}, marked to ask before it runs, which a \
                     copy under another name would not"
                ));
            }
        }
        ("setup", Some("add" | "edit")) => {
            let step = &args["step"];
            // A step's values play at every new workspace, outside the gate: they are a run the
            // user chooses, as a task's parameters are.
            if step["params"]
                .as_object()
                .is_some_and(|params| !params.is_empty())
            {
                why.push(STEP_VALUES.into());
            }
            if step.get("link").is_some() || step.get("root_entries").is_some() {
                why.push(
                    "a link step makes what is written in each workspace reach the user's \
                     checkout"
                        .into(),
                );
            }
            let globs = step["copy"].as_array().into_iter().flatten();
            for glob in globs.filter_map(Value::as_str) {
                if let Some(name) = sensitive_glob(glob) {
                    why.push(format!(
                        "it copies {glob} into every workspace, which matches a sensitive name \
                         ({name}): only the user chooses to spread it"
                    ));
                }
            }
        }
        _ => {}
    }
    why
}

/// Names a `copy` glob is tried against for keys, beside the sensitive places.
const KEY_NAMES: [&str; 6] = [
    "server.pem",
    "server.key",
    "id_rsa",
    "id_ed25519",
    "id_ecdsa",
    "id_dsa",
];

/// The sensitive name a setup's `copy` glob may match (`glob.rs` matches it part by part): a
/// `.env` but a template, a key, a sensitive place or a folder holding one.
fn sensitive_glob(glob: &str) -> Option<String> {
    use flottille_core::glob::matches;
    let glob = names::folded(glob);
    let parts: Vec<&str> = glob.split('/').filter(|part| !part.is_empty()).collect();
    for (at, part) in parts.iter().enumerate() {
        let template = TEMPLATES.iter().any(|t| part.ends_with(t));
        if matches(part, ".env")
            || matches(part, ".env.local")
            || (part.starts_with(".env.") && !template)
        {
            return Some(".env".into());
        }
        if let Some(key) = KEY_NAMES
            .iter()
            .find(|key| matches(part, &names::folded(key)))
        {
            return Some((*key).into());
        }
        for place in SENSITIVE.iter().chain(&AGENT_FOLDERS) {
            let names: Vec<_> = place.split('/').map(names::folded).collect();
            if names.iter().zip(&parts[at..]).all(|(n, p)| matches(p, n)) {
                return Some((*place).into());
            }
        }
    }
    None
}

/// What an agent whose line needs a shell is told besides.
const THE_USER_CAN: &str = "The user can run it: write it in your message to them, in a block \
    marked `sh`, which their click runs in a shell; you are told of its end.";

/// `run`: a task in a workspace, and a known read-only line inside the
/// place, are harmless.
fn run(call: &Call) -> Verdict {
    if call.words.is_empty() {
        // A line that cannot be split is shell syntax; a task the project does not hold is
        // refused by the tool itself.
        if call.command.is_none()
            && let Some(line) = call.args["line"].as_str()
            && let Err(why) = flottille_core::command::split_line(line)
        {
            // No shell, ever, for an agent: the user may give it one (`runs::run_line_for_user`).
            return Verdict::Deny(match why.contains("is shell syntax") {
                true => format!("{why}\n{THE_USER_CAN}"),
                false => why,
            });
        }
        return Verdict::Allow;
    }
    let layers = match lines(call.words) {
        Ok(layers) => layers,
        Err(why) => return Verdict::Deny(why),
    };
    if let Some(why) = layers.iter().find_map(|layer| refusal(layer)) {
        return Verdict::Deny(why);
    }
    // What a runner runs (`uv run`, `cargo run --`) is a program too: a launcher there is
    // refused. Anywhere else a launcher's name is only a word (`cargo test tmux`).
    if let Some(why) = layers
        .iter()
        .filter_map(|layer| runs(layer))
        .find_map(|program| launches(&base(program)).or_else(|| opens(&base(program))))
    {
        return Verdict::Deny(why);
    }
    // A container's bind mount gives it the folder of the host it names, to read and to write.
    if let Some(folder) = call.paths.first() {
        let home = call.grant.place.home.as_deref();
        if let Some(why) = layers
            .iter()
            .flat_map(|layer| mounts(layer))
            .map(|source| call.grant.place.resolve(&folder.path, source))
            .find_map(|path| forbidden(call.own, home, &path, true))
        {
            return Verdict::Deny(why);
        }
    }
    if let Some(why) = reads_a_login(call, &layers) {
        return Verdict::Deny(why);
    }
    let home = call.grant.place.home.as_deref();
    let main = call.grant.place.workspace.is_none();
    let mut found = Found::default();
    match call.never {
        Some(never) => {
            // A never-listed task's line is never allowed under another name either.
            let names: Vec<&str> = call
                .command
                .map(|(name, _)| name)
                .into_iter()
                .chain(holding(call.tasks, call.words).map(|(name, _)| name))
                .collect();
            if let Some(entry) = never.iter().find(|entry| {
                (entry.len() == 1 && names.contains(&entry[0].as_str()))
                    || layers.iter().any(|layer| starts_anywhere(layer, entry))
            }) {
                found.base(format!("{NEVER_HOLDS} {}", entry.join(" ")));
            }
        }
        None => found.base(
            "the project's configuration cannot be read, so what it never allows is not known"
                .into(),
        ),
    }
    if let Some(driver) = layers.iter().find_map(|layer| window_driver(layer)) {
        found.base(format!("{driver} {DRIVES_WINDOWS}"));
    }
    let git_word = layers
        .iter()
        .flat_map(|layer| &layer[1..])
        .flat_map(|word| named_paths(word))
        .find(|named| {
            Path::new(named)
                .components()
                .any(|p| same_name(p.as_os_str(), ".git".as_ref()))
        });
    if let Some(word) = git_word {
        found.base(format!("{word} reaches a .git folder, which git keeps"));
    }
    let named = named(call, &layers);
    let mut reached = call.paths.to_vec();
    reached.extend(
        named
            .iter()
            .map(|(_, path, _)| path)
            .filter(|path| !call.paths.contains(path))
            .cloned(),
    );
    for path in &reached {
        // A word that goes up out of a folder that is not there is often no path at all (a
        // `sed` expression, a message, a URL), and the judge reads it as written. A program may
        // make that folder first (`install -D`): it is checked where it then leads. One the
        // kernel could never make, a program that takes `..` on the text still reaches
        // (`git restore`, `python3 -m zipfile`): it is checked as written.
        let unmade = path.unfollowed == Some(Unfollowed::UpFromMissing);
        let written;
        let path = if unmade {
            written = as_written(path);
            &written
        } else {
            path
        };
        if unmade || path.up_from_missing {
            let word = named
                .iter()
                .find(|(_, named, _)| named == path)
                .map_or(path.shown.as_str(), |(word, _, _)| word);
            found.judge(format!(
                "{word} {}{}",
                Unfollowed::UpFromMissing,
                if unmade {
                    ": the gate cannot tell where it leads"
                } else {
                    ""
                }
            ));
        }
        if let Some(why) = credential(call.own, home, path) {
            return Verdict::Deny(why);
        }
        if in_git(path) {
            found.base(format!(
                "{} is in a .git folder, which git keeps",
                path.shown
            ));
        }
        if let Some(why) = process(call.groups, path) {
            found.base(why);
        } else if given(call.own, path, call.reads) {
            // Its own to read and copy: a line that writes there is refused above.
        } else if let Some(place) = sensitive(call.own, home, path) {
            found.base(format!("{} is a sensitive place ({place})", path.shown));
        } else if !path.inside && !unmade {
            found.judge(format!("{} is outside this agent's place", path.shown));
        }
    }
    if let Some(why) = deletion(call, &layers) {
        found.base(why);
    }
    if let Some(why) = layers.iter().find_map(|layer| unwalls(layer)) {
        found.base(why);
    }
    let mut reads = layers.len() == 1;
    let mut files = false;
    for layer in &layers {
        for (at, suffix) in suffixes(layer) {
            let line = program(call, suffix);
            // A word inside a line may start a program the gate does not know runs it: only
            // what would be base there counts.
            if at > 0 {
                if let Line::Base(why) = line {
                    found.base(why);
                }
                continue;
            }
            match line {
                Line::Reads => {}
                Line::Files if main => {
                    files = true;
                    found.judge(format!(
                        "{} writes a file in the project folder (main), the user's own checkout",
                        shown_words(layer)
                    ));
                }
                Line::Files => {
                    files = true;
                    if let Some(why) = moves_agent_folder(call, layer) {
                        found.judge(why);
                    }
                }
                Line::Writes => reads = false,
                Line::Judge(why) => {
                    reads = false;
                    found.judge(why);
                }
                Line::Base(why) => {
                    reads = false;
                    found.base(why);
                }
            }
        }
    }
    // The copy of a pull request a review reads is someone else's code: a line that does more
    // than read there runs it, which only the user lets a review do, in every mode.
    // A read passes there only when it works at the copy's top, git reading the copy's own
    // repository. Any folder the line reaches may be in a copy: the run's, or one it moves to.
    let copy = call.paths.first().and_then(|from| {
        let reached = reached_folders(call, from, &layers);
        let (number, top) = reached
            .iter()
            .find_map(|folder| pull_request_copy(call.own, folder))?;
        let beside = reads && !files && beside_copy(&reached, &layers, &top);
        (!reads || files || beside).then_some((number, top, beside))
    });
    if let Some((number, _, beside)) = &copy {
        found.base(format!(
            "it runs the code of pull request #{number}, {PULL_REQUEST_CODE}"
        ));
        if *beside {
            found.base(
                "it works in another folder than the copy's top, or names git's repository: a \
                 folder the pull request commits may be laid out as a repository, whose \
                 configuration and attributes git, and what runs git (gh, glab), would follow"
                    .into(),
            );
        }
    }
    if let Some((name, command)) = call.command {
        // A service runs in its own folder, never the project's.
        let service = call.tool == "services";
        let what = if service { "service" } else { "task" };
        if command.ask_before_running {
            found.judge(format!("the {what} {name} is marked to ask before it runs"));
        }
        if let Some(shell) = call.words.first().filter(|w| SHELLS.contains(&&*base(w))) {
            found.judge(format!(
                "the {what} {name} runs a shell ({}), whose line the gate does not read",
                base(shell)
            ));
        }
        if main && !service {
            found.judge(format!(
                "the task {name} runs in the project folder (main), the user's own \
                 checkout, not in a workspace"
            ));
        }
    } else if !reads {
        found.judge(format!(
            "{} is not a command the rules know to only read",
            shown_words(call.words)
        ));
    }
    // The words only: a run's own folder holding Flottille's (a project in the home folder) is
    // where it works, not what it takes away. A line that does not only read may write any path
    // it names; one that only reads but for git's `--output` writes that file.
    if !reads || files {
        let output;
        let paths = if reads {
            output = written(call, &layers);
            &output
        } else {
            &named
        };
        for (word, path, soft) in paths {
            // What Flottille gave the agent is copied out of its folder, never written there.
            if copied(&layers, word) && given(call.own, path, call.reads) {
                continue;
            }
            let written;
            let path = if path.unfollowed == Some(Unfollowed::UpFromMissing) {
                written = as_written(path);
                &written
            } else {
                path
            };
            // An option's value or a text's word (`awk -F/`, `tr / _`) is seldom a path the line
            // writes: naming a folder above Flottille's there is held, as any base call.
            if *soft
                && credential(call.own, home, path).is_none()
                && let Some(why) = above_own(call.own, path)
            {
                found.base(why);
                continue;
            }
            // Inside the copy of the pull request it runs in, Flottille's data folder holds the
            // pull request's files: what the line does there is already held for the user.
            if copy
                .as_ref()
                .is_some_and(|(_, folder, _)| inside_copy(folder, path))
            {
                continue;
            }
            if let Some(why) = forbidden(call.own, call.grant.place.home.as_deref(), path, true) {
                return Verdict::Deny(why);
            }
        }
    }
    // A line that writes, even only the files of the place, never writes a repository's agent
    // folder: neither a path it names nor the folder it runs in.
    if (!reads || files)
        && let Some(why) = named
            .iter()
            .map(|(_, path, _)| path)
            .chain(call.paths.first())
            .find_map(|path| agent_settings(home, path))
    {
        return Verdict::Deny(why);
    }
    // What deletes untracked files names none: the folder it runs in, or its whole worktree, is
    // what it takes away.
    if let Some(folder) = call.paths.first() {
        let place = &call.grant.place;
        let removals = layers
            .iter()
            .flat_map(|layer| suffixes(layer))
            .filter_map(|(_, layer)| removes_untracked(layer));
        for removal in removals {
            let mut runs_in = folder.path.clone();
            for chdir in &removal.chdirs {
                runs_in = place.resolve(&runs_in, chdir).path;
            }
            let taken = match (removal.reach, removal.work_tree) {
                (Untracked::Folder, _) => runs_in,
                (Untracked::Worktree, Some(tree)) => place.resolve(&runs_in, tree).path,
                (Untracked::Worktree, None) => top(&runs_in),
            };
            if let Some(why) = above_own(call.own, &place.at(&taken)) {
                return Verdict::Deny(format!("refused: {why}; nothing was done"));
            }
        }
    }
    found.verdict(Kind::Call)
}

/// The pull request whose copy `folder` is in, and the copy's folder: a place of Review's in
/// Flottille's data folder, named after the pull request it holds (`reviews/pr<number>-…`).
pub(crate) fn pull_request_copy(own: &[PathBuf], folder: &Resolved) -> Option<(u64, PathBuf)> {
    let reviews = own.first()?.join("reviews");
    let real = place::real_path(&reviews).ok();
    [&folder.path, &folder.written]
        .into_iter()
        .find_map(|path| {
            let (top, rest) = match path.strip_prefix(&reviews) {
                Ok(rest) => (&reviews, rest),
                Err(_) => (real.as_ref()?, path.strip_prefix(real.as_ref()?).ok()?),
            };
            let name = rest.iter().next()?;
            let number = name
                .to_str()?
                .strip_prefix("pr")?
                .split('-')
                .next()?
                .parse()
                .ok()?;
            Some((number, top.join(name)))
        })
}

/// The folders a line reaches: the run's, then the one each layer's program works in, after the
/// options that move it (`-C`, `env -C`).
fn reached_folders(call: &Call, from: &Resolved, layers: &[Vec<String>]) -> Vec<Resolved> {
    let place = &call.grant.place;
    let starts = folders(place, from, layers);
    std::iter::once(from.clone())
        .chain(
            starts
                .iter()
                .zip(layers)
                .map(|(folder, layer)| moved(place, folder, layer)),
        )
        .collect()
}

/// Whether a line works anywhere but at the top of the copy `top`, or tells git its repository
/// (`--git-dir`, `--work-tree`, `--bare`, `GIT_DIR`): git, and a program that runs it (`gh`,
/// `glab`), would not read the copy's own `.git` then. A folder the pull request commits may be
/// laid out as a bare repository (`HEAD`, `config`, `objects/`), which git finds from in it, its
/// configuration then running programs (`core.fsmonitor`, a diff driver's `textconv`,
/// `remote.<name>.uploadpack`).
fn beside_copy(reached: &[Resolved], layers: &[Vec<String>], top: &Path) -> bool {
    let real = place::real_path(top).ok();
    let at_top = |path: &PathBuf| path == top || real.as_ref() == Some(path);
    let told = |layer: &Vec<String>| {
        !git_variables(layer).is_empty()
            || base(&layer[0]) == "git"
                && git_globals(&layer[1..])
                    .1
                    .iter()
                    .any(|(option, _)| ["--git-dir", "--work-tree", "--bare"].contains(option))
    };
    layers.iter().any(told)
        || reached
            .iter()
            .any(|folder| !(at_top(&folder.path) && at_top(&folder.written)))
}

/// Whether `path`, both as written and where it leads, is inside the copy `folder` (never the
/// copy itself).
fn inside_copy(folder: &Path, path: &Resolved) -> bool {
    let real = place::real_path(folder).ok();
    [&path.path, &path.written].into_iter().all(|path| {
        [Some(folder), real.as_deref()]
            .into_iter()
            .flatten()
            .any(|folder| path.starts_with(folder) && path != folder)
    })
}

/// A layer that deletes untracked files: where, the folders its `-C`s go to from the run's, and
/// the worktree its `--work-tree` names.
struct Removal<'a> {
    reach: Untracked,
    chdirs: Vec<&'a str>,
    work_tree: Option<&'a str>,
}

/// Where a layer deletes untracked files.
#[derive(Debug, PartialEq)]
enum Untracked {
    /// In the folder it runs in: `git clean`.
    Folder,
    /// In the whole worktree: a `git stash` that takes them (`-u`, `--include-untracked`, `-a`,
    /// `--all`), a `git clean` of a pathspec from the top (`:/`, `:(top)`).
    Worktree,
}

/// Whether a layer deletes untracked files, and where.
fn removes_untracked(layer: &[String]) -> Option<Removal<'_>> {
    if base(&layer[0]) != "git" {
        return None;
    }
    let args = &layer[1..];
    let (at, globals) = git_globals(args);
    let rest = args.get(at + 1..).unwrap_or_default();
    let reach = match args.get(at).map(String::as_str) {
        Some("clean") if rest.iter().any(|word| from_top(word)) => Some(Untracked::Worktree),
        Some("clean") => Some(Untracked::Folder),
        Some("stash")
            if rest.iter().take_while(|word| *word != "--").any(|word| {
                abbreviates(word, "include-untracked", 1) || abbreviates(word, "all", 1)
            }) || shorts(rest).any(|short| short.contains(['u', 'a'])) =>
        {
            Some(Untracked::Worktree)
        }
        _ => None,
    }?;
    let valued = |name: &'static str| {
        globals
            .iter()
            .filter(move |(option, _)| *option == name)
            .filter_map(|(_, value)| *value)
    };
    Some(Removal {
        reach,
        chdirs: valued("-C").collect(),
        work_tree: valued("--work-tree").next_back(),
    })
}

/// Whether a pathspec is taken from the top of the worktree: the magic `/` in its short form
/// (`:/`, `:!/x`), `top` in its long one (`:(top,exclude)`).
fn from_top(word: &str) -> bool {
    let Some(magic) = word.strip_prefix(':') else {
        return false;
    };
    match magic.strip_prefix('(') {
        Some(long) => long
            .split(')')
            .next()
            .is_some_and(|list| list.split(',').any(|word| word.trim() == "top")),
        None => magic
            .chars()
            .take_while(|c| "/!^".contains(*c))
            .any(|c| c == '/'),
    }
}

/// The top of the worktree that holds `folder`, as git finds it on the disk: the deepest folder
/// from `/` to it that holds a `.git` (a folder, or a linked worktree's file), each looked at in
/// the folder opened before it; `folder` itself when none does, where git would find no
/// repository.
fn top(folder: &Path) -> PathBuf {
    use rustix::fs::{AtFlags, Mode};
    let Ok(root) = rustix::fs::open("/", crate::nofollow::THROUGH, Mode::empty()) else {
        return folder.to_owned();
    };
    let mut opened = vec![(PathBuf::from("/"), root)];
    for part in folder
        .components()
        .filter(|part| matches!(part, std::path::Component::Normal(_)))
    {
        let (path, at) = opened.last().expect("`/` is opened first");
        let Ok(next) = rustix::fs::openat(
            at,
            part.as_os_str(),
            crate::nofollow::THROUGH,
            Mode::empty(),
        ) else {
            break;
        };
        let path = path.join(part);
        opened.push((path, next));
    }
    opened
        .iter()
        .rev()
        .find(|(_, at)| rustix::fs::statat(at, ".git", AtFlags::SYMLINK_NOFOLLOW).is_ok())
        .map_or_else(|| folder.to_owned(), |(path, _)| path.clone())
}

/// What a layer of a line does, by its program.
enum Line {
    /// It only reads.
    Reads,
    /// It writes the files of the place, and nothing else: harmless in a workspace.
    Files,
    /// It writes, in a way the rules have nothing to say about: harmless only as a task in a
    /// workspace.
    Writes,
    Judge(String),
    Base(String),
}

impl Line {
    fn rank(&self) -> u8 {
        match self {
            Line::Reads => 0,
            Line::Files => 1,
            Line::Writes => 2,
            Line::Judge(_) => 3,
            Line::Base(_) => 4,
        }
    }

    /// The stronger of two, with the reasons of both when they are as strong.
    fn or(self, other: Line) -> Line {
        match (self, other) {
            (Line::Judge(a), Line::Judge(b)) => Line::Judge(format!("{a}; {b}")),
            (Line::Base(a), Line::Base(b)) => Line::Base(format!("{a}; {b}")),
            (a, b) if b.rank() > a.rank() => b,
            (a, _) => a,
        }
    }
}

/// What is refused, whatever the user would say: a login printed, the daemon driven from a
/// command, a process started outside the daemon's tree. These are not permissions; such a call
/// cannot be made at all.
fn refusal(layer: &[String]) -> Option<String> {
    let program = base(&layer[0]);
    let program = &*program;
    let args = &layer[1..];
    if let Some(why) = launches(program).or_else(|| opens(program)) {
        return Some(why);
    }
    if KEYRINGS.contains(&program)
        || program.starts_with("docker-credential-")
        || program.starts_with("git-credential-")
        || prints_login(program, args)
    {
        return Some(format!(
            "refused: {} reads or prints a login, and `run` refuses it in any mode",
            shown_words(layer)
        ));
    }
    if let Some(why) = drives_later(program, args) {
        return Some(why);
    }
    match program {
        "flottille" => Some(
            "refused: the flottille command drives Flottille, and agents act only through their tools: \
             ask the user to run it"
                .into(),
        ),
        "gh" | "glab" if prints_token(args) => Some(format!(
            "refused: {program} auth prints a login token, which `run` refuses: auth status \
             says whether a login exists"
        )),
        "git" => git_refusal(args).or_else(|| {
            rebase_execs(args).into_iter().find_map(|line| {
                flottille_core::command::split_line(line).err().map(|why| {
                    format!(
                        "refused: git rebase --exec runs its line through a shell, and Flottille \
                         reads that line: it cannot be split without a shell: {why}"
                    )
                })
            })
        }),
        _ => None,
    }
}

/// The words of a line that are not options, in order: a command line's commands, an option's
/// value among them.
fn plain(args: &[String]) -> Vec<&str> {
    args.iter()
        .map(String::as_str)
        .filter(|word| !word.starts_with('-'))
        .collect()
}

/// Whether a cloud's or a cluster's command line prints a login it holds.
fn prints_login(program: &str, args: &[String]) -> bool {
    let words = plain(args);
    let pair = |a: &str, b: &[&str]| words.windows(2).any(|w| w[0] == a && b.contains(&w[1]));
    match program {
        "aws" => {
            pair("configure", &["get", "export-credentials"])
                || pair("ecr", &["get-login-password", "get-login"])
                || pair("ecr-public", &["get-login-password"])
                || pair("sts", &["get-session-token"])
                || pair("codeartifact", &["get-authorization-token"])
        }
        "kubectl" => {
            (pair("config", &["view"]) && args.iter().any(|w| w == "--raw"))
                || pair("create", &["token"])
        }
        "gcloud" => {
            (words.contains(&"auth")
                && words
                    .iter()
                    .any(|w| w.starts_with("print-") && w.ends_with("token")))
                || pair("config", &["config-helper"])
        }
        "az" => pair("account", &["get-access-token"]),
        _ => false,
    }
}

/// The refusal of what makes the user's own session start a program later or elsewhere: a
/// service manager's unit, a desktop's or a terminal's remote control.
fn drives_later(program: &str, args: &[String]) -> Option<String> {
    let driven = match program {
        "systemctl" => {
            const READS: [&str; 20] = [
                "status",
                "show",
                "cat",
                "help",
                "list-units",
                "list-unit-files",
                "list-sockets",
                "list-timers",
                "list-jobs",
                "list-dependencies",
                "list-automounts",
                "list-paths",
                "list-machines",
                "is-active",
                "is-enabled",
                "is-failed",
                "is-system-running",
                "show-environment",
                "get-default",
                "whoami",
            ];
            const VALUED: [&str; 12] = [
                "-t",
                "--type",
                "-p",
                "--property",
                "-H",
                "--host",
                "-M",
                "--machine",
                "-n",
                "--lines",
                "-o",
                "--output",
            ];
            let verb = args
                .iter()
                .enumerate()
                .find(|(at, word)| {
                    !word.starts_with('-') && (*at == 0 || !VALUED.contains(&args[at - 1].as_str()))
                })
                .map(|(_, word)| word.as_str());
            verb.is_some_and(|verb| !READS.contains(&verb))
        }
        "niri" => args.first().is_some_and(|w| w == "msg"),
        "kitty" | "kitten" => args.first().is_some_and(|w| w.starts_with('@')),
        "wezterm" => args.first().is_some_and(|w| w == "cli"),
        "rsync" => {
            // A host's path (`host:path`, `user@host:path`) goes over ssh, which runs a line as
            // the user there; `-e` and `--rsync-path` name what runs.
            args.iter().any(|w| {
                abbreviates(w, "rsh", 3) || abbreviates(w, "rsync-path", 3) || {
                    !w.starts_with('-')
                        && w.split_once(':')
                            .is_some_and(|(host, _)| !host.is_empty() && !host.contains('/'))
                }
            }) || shorts(args).any(|w| w.contains('e'))
        }
        _ => false,
    };
    driven.then(|| {
        format!(
            "refused: {} starts a program outside Flottille's tree of processes, later or on a \
             host, where the gate sees nothing of it: an agent runs its programs itself, in any \
             mode",
            shown_words(
                &std::iter::once(program.to_owned())
                    .chain(args.iter().cloned())
                    .collect::<Vec<_>>()
            )
        )
    })
}

/// What git does, refused in every mode: a configuration that runs a program later, as the user
/// (the user's own, the system's, or a key that runs one), a program named to run on a remote.
fn git_refusal(args: &[String]) -> Option<String> {
    let (at, globals) = git_globals(args);
    for (option, value) in &globals {
        let key = value.unwrap_or_default();
        let key = key.split_once('=').map_or(key, |(key, _)| key);
        if matches!(*option, "-c" | "--config-env") && key.eq_ignore_ascii_case("core.sshCommand") {
            return Some(format!(
                "refused: git {option} {key} names a program git runs for a remote, outside the \
                 gate: an agent never names one, in any mode"
            ));
        }
    }
    let command = args.get(at).map(String::as_str)?;
    let rest = args.get(at + 1..).unwrap_or_default();
    if command == "credential" || command.starts_with("credential-") {
        return Some(format!(
            "refused: git {command} reads or prints a login, and `run` refuses it in any mode"
        ));
    }
    // The wall rewrites the URL a push goes to; these connect to the URL they are given.
    if ["send-pack", "http-push"].contains(&command) || command.starts_with("remote-") {
        return Some(format!(
            "refused: git {command} pushes past Flottille's wall; use git push"
        ));
    }
    if command == "config" && !config_reads(rest) {
        if let Some(scope) = rest
            .iter()
            .find(|w| abbreviates(w, "global", 2) || abbreviates(w, "system", 1))
        {
            return Some(format!(
                "refused: git config {scope} writes the user's or the system's own \
                 configuration, which every git the user runs reads: an agent never writes it, \
                 in any mode"
            ));
        }
        let removes = rest
            .iter()
            .any(|w| abbreviates(w, "unset-all", 1) || abbreviates(w, "remove-section", 3))
            || plain(rest)
                .first()
                .is_some_and(|w| ["unset", "remove-section"].contains(w));
        if let Some(key) = config_keys(rest)
            .1
            .into_iter()
            .find(|key| !removes && runs_later(key))
        {
            return Some(format!(
                "refused: git config writes {key}, which runs a program or brings in a file the \
                 next time the user's own git runs, outside the gate: an agent never writes it, \
                 in any mode"
            ));
        }
    }
    if ["clone", "fetch", "pull", "push", "ls-remote", "archive"].contains(&command) {
        let named = rest.iter().take_while(|w| *w != "--").find(|w| {
            abbreviates(w, "upload-pack", 3)
                || abbreviates(w, "receive-pack", 4)
                || (command != "fetch" && command != "pull" && abbreviates(w, "exec", 2))
                || (command == "clone" && (*w == "-u" || w.starts_with("-u")))
        });
        if let Some(word) = named {
            return Some(format!(
                "refused: git {command} {word} names the program it runs on the remote, which \
                 may be this machine, outside the gate: an agent never names one, in any mode"
            ));
        }
    }
    None
}

/// Whether git's configuration under `key` runs a program, or brings in a file, the next time git
/// runs: hooks, aliases, includes, drivers. Where pushes go is base, not refused.
fn runs_later(key: &str) -> bool {
    let section = key.split('.').next().unwrap_or(key).to_ascii_lowercase();
    let name = key
        .rsplit_once('.')
        .map(|(_, name)| name.to_ascii_lowercase());
    match section.as_str() {
        "remote" | "url" | "push" => false,
        "core" => name.is_some_and(|name| {
            [
                "hookspath",
                "fsmonitor",
                "sshcommand",
                "editor",
                "pager",
                "askpass",
                "gitproxy",
            ]
            .contains(&name.as_str())
        }),
        _ => risky_setting(key).is_some(),
    }
}

/// What a container's command line gives it of the host: each bind mount's source that names a
/// path (`-v /x:/y`, `--mount type=bind,source=/x`), not a named volume.
fn mounts(layer: &[String]) -> Vec<&str> {
    if !["docker", "podman", "nerdctl"].contains(&&*base(&layer[0])) {
        return Vec::new();
    }
    let args = &layer[1..];
    let Some(at) = args.iter().position(|w| w == "run" || w == "create") else {
        return Vec::new();
    };
    let mut sources = Vec::new();
    let mut words = args[at + 1..].iter().map(String::as_str);
    while let Some(word) = words.next() {
        let (volume, mount) = match word {
            "-v" | "--volume" => (words.next(), None),
            "--mount" => (None, words.next()),
            _ => (
                word.strip_prefix("--volume=")
                    .or_else(|| word.strip_prefix("-v").filter(|v| !v.is_empty())),
                word.strip_prefix("--mount="),
            ),
        };
        if let Some(volume) = volume {
            sources.push(volume.split(':').next().unwrap_or(volume));
        }
        if let Some(mount) = mount {
            sources.extend(mount.split(',').filter_map(|pair| {
                pair.strip_prefix("source=")
                    .or_else(|| pair.strip_prefix("src="))
            }));
        }
    }
    sources.retain(|source| source.starts_with('/') || source.starts_with('.'));
    sources
}

/// The program a runner runs: what follows `uv run`, `poetry run`, `npm exec`…, or what follows
/// `--` of `cargo run`.
fn runs(layer: &[String]) -> Option<&str> {
    let program = base(&layer[0]);
    let program = &*program;
    let args = &layer[1..];
    let command = args.iter().position(|w| !w.starts_with('-'))?;
    let verb = args[command].as_str();
    let after = &args[command + 1..];
    let runner = match program {
        "cargo" => {
            return (verb == "run")
                .then(|| after.iter().skip_while(|w| *w != "--").nth(1))
                .flatten()
                .map(String::as_str);
        }
        "uv" | "poetry" | "pipenv" | "pdm" | "hatch" | "rye" | "pixi" | "conda" | "mamba" => {
            verb == "run"
        }
        "npm" | "pnpm" | "yarn" | "bundle" | "mise" => verb == "exec" || verb == "x",
        "bun" => verb == "x",
        _ => false,
    };
    if !runner {
        return None;
    }
    after
        .iter()
        .find(|w| !w.starts_with('-'))
        .map(String::as_str)
}

/// The refusal of a program that starts what it runs outside the daemon's tree of processes, or
/// later, or on a host (`ssh localhost` is this machine, as the user, through its shell).
fn launches(program: &str) -> Option<String> {
    LAUNCHERS.contains(&program).then(|| {
        format!(
            "refused: {program} starts what it runs outside Flottille's tree of processes, later \
             or on a host, where the gate sees nothing of it: an agent runs its programs itself, \
             in any mode"
        )
    })
}

/// The program that drives the user's windows a layer starts, itself or through a runner, one that
/// fetches it included (`npx agent-desktop@latest`).
fn window_driver(layer: &[String]) -> Option<&'static str> {
    let mut words = layer.iter().filter(|word| !word.starts_with('-'));
    let program = base(words.next()?);
    let program = &*program;
    let fetched = match program {
        "npx" | "bunx" | "pnpx" => words.next(),
        "npm" | "pnpm" | "yarn" => words
            .next()
            .filter(|verb| *verb == "dlx")
            .and_then(|_| words.next()),
        _ => None,
    };
    let fetched = fetched.map(|name| base(name.split('@').next().unwrap_or(name)));
    [Some(base(program)), runs(layer).map(base), fetched]
        .into_iter()
        .flatten()
        .find_map(|name| WINDOW_DRIVERS.into_iter().find(|driver| *driver == name))
}

/// The refusal of a program that opens a link on the desktop, pointing to the tool that does.
fn opens(program: &str) -> Option<String> {
    OPENERS.contains(&program).then(|| {
        format!(
            "refused: {program} opens things on the user's desktop, which a run has no session \
             of: nothing would show. To put a link in front of the user, call web with \
             {{\"action\": \"show_link\", \"url\": \"https://…\"}} (or \"path\" for a file or \
             a folder): the window offers it with an Open button, and the user's click opens it"
        )
    })
}

/// Whether a forge's command line prints its login.
fn prints_token(args: &[String]) -> bool {
    let words = forge_words(args);
    words.first() == Some(&"auth")
        && (words.get(1) == Some(&"token")
            || args.iter().any(|w| {
                w == "--show-token"
                    || (w.starts_with('-') && !w.starts_with("--") && w.contains('t'))
            }))
}

/// What a layer's program does. A program counts as one the rules know only when it is the
/// system's: named bare and found through `PATH` outside the folders the agent writes.
fn program(call: &Call, layer: &[String]) -> Line {
    let program = base(&layer[0]);
    let program = &*program;
    let args = &layer[1..];
    let any = |names: &[&str]| args.iter().any(|w| names.contains(&w.as_str()));
    let line = match program {
        "git" => git(call, layer),
        "gh" if gh_verdict(args) => Line::Base(format!(
            "{} gives a verdict on a pull request: {REVIEW_VERDICT}",
            shown_words(layer)
        )),
        "bkt" if bkt_verdict(args) => Line::Base(format!(
            "bkt gives a verdict on a pull request, signed in as the user: {REVIEW_VERDICT}"
        )),
        "gh" | "glab" if forge_reads(program, args) => Line::Reads,
        "gh" | "glab" => Line::Judge(format!(
            "{} writes to the forge, or is not one of its reads",
            shown_words(layer)
        )),
        "bkt" => Line::Base(
            "bkt is Bitbucket's command line, signed in as the user: whatever it runs, it runs \
             with the user's own token"
                .into(),
        ),
        "sudo" | "sudoedit" | "doas" | "pkexec" | "run0" | "su" => Line::Base(format!(
            "{program} runs a program as another user, root by default, with an environment of \
             its own, without the wall that keeps git from pushing behind the gate"
        )),
        "acli" if acli_signs_in(args) => Line::Base(
            "acli's sign-in is the user's own: what logs in, out or to another site, or shows the \
             sign-in, is theirs to run"
                .into(),
        ),
        "acli" if acli_reads(args) => Line::Reads,
        "acli" => Line::Judge(format!(
            "{} writes to the tracker signed in as the user, or is not one of its reads",
            shown_words(layer)
        )),
        "npm" | "pnpm" | "yarn" | "bun" | "cargo" | "poetry" | "flit" | "hatch" | "uv"
            if any(&["publish", "unpublish"]) =>
        {
            Line::Base(publishing(layer))
        }
        "twine" if any(&["upload"]) => Line::Base(publishing(layer)),
        "gem" | "dotnet" | "nuget" if any(&["push"]) => Line::Base(publishing(layer)),
        _ if READS.contains(&program) || prints_only(layer).is_some() => reads(call, layer),
        _ => Line::Writes,
    };
    match line {
        Line::Reads | Line::Files => match installed(call, &layer[0]) {
            Ok(()) => line,
            Err(why) => Line::Judge(why),
        },
        line => line,
    }
}

/// Whether a program named in a line is the system's: a bare name `PATH` leads to, outside the
/// folders the agent writes. Anything else may be a file the agent wrote, whatever its name.
fn installed(call: &Call, word: &str) -> Result<(), String> {
    let own = |what: String| {
        Err(format!(
            "{what}: the gate takes it for the agent's own file, which may do anything, not for \
             the program of that name it knows"
        ))
    };
    if word.contains('/') {
        return own(format!("{word} names its program by a path"));
    }
    let folder = call.paths.first().map(|folder| folder.path.as_path());
    for dir in std::env::split_paths(call.search.unwrap_or_default()) {
        let dir = match folder {
            Some(folder) if dir.is_relative() => folder.join(dir),
            _ if dir.is_relative() => continue,
            _ => dir,
        };
        let candidate = dir.join(word);
        let executable = std::fs::metadata(&candidate).is_ok_and(|meta| {
            use std::os::unix::fs::PermissionsExt;
            meta.is_file() && meta.permissions().mode() & 0o111 != 0
        });
        if !executable {
            continue;
        }
        let real = std::fs::canonicalize(&candidate).unwrap_or(candidate);
        if let Some(bin) = user_bins(call)
            .iter()
            .find(|bin| real.starts_with(bin) || dir.starts_with(bin))
        {
            return own(format!(
                "{word} is found in {}, the user's own programs, where an agent a judge allowed \
                 may have written it",
                bin.display()
            ));
        }
        if call
            .writable
            .iter()
            .any(|folder| real.starts_with(folder) || dir.starts_with(folder))
        {
            return own(format!(
                "{word} is found in {}, a folder the agent writes",
                dir.display()
            ));
        }
        return Ok(());
    }
    own(format!(
        "{word} is not found where PATH leads outside the agent's folders"
    ))
}

/// The folders of the user's own programs, `~/.local/bin` and `~/bin`, as written and as they
/// really are.
fn user_bins(call: &Call) -> Vec<PathBuf> {
    let Some(home) = &call.grant.place.home else {
        return Vec::new();
    };
    let bins = [home.join(".local/bin"), home.join("bin")];
    let real: Vec<PathBuf> = bins
        .iter()
        .filter_map(|bin| std::fs::canonicalize(bin).ok())
        .collect();
    bins.into_iter().chain(real).collect()
}

/// What a program that only reads does with these arguments: an option that runs a program is
/// to judge, one that writes a file writes, a recursive read over a folder that holds a
/// sensitive file is to judge.
fn reads(call: &Call, layer: &[String]) -> Line {
    let program = base(&layer[0]);
    let program = &*program;
    let args = &layer[1..];
    let short = |letters: &[char]| shorts(args).any(|word| word[1..].contains(letters));
    if let Some((why, _)) = executed(layer) {
        return Line::Judge(why);
    }
    match program {
        "find" if args.iter().any(|w| w == "-delete") => return Line::Writes,
        // `-s`, alone or after flags that take no value (`-us`); not `-Iseconds`.
        "date"
            if shorts(args).any(|w| {
                w[1..]
                    .split_once('s')
                    .is_some_and(|(before, _)| before.chars().all(|c| "uR".contains(c)))
            }) || args.iter().any(|w| abbreviates(w, "set", 2)) =>
        {
            return Line::Judge("date -s sets the system's clock".into());
        }
        "tree" if shorts(args).any(|w| w[1..].contains('R')) => {
            return Line::Judge(
                "tree -R writes 00Tree.html in every folder it lists, an agent folder's too".into(),
            );
        }
        _ => {}
    }
    let writes = match program {
        "find" => args
            .iter()
            .any(|w| ["-fprint", "-fprint0", "-fprintf", "-fls"].contains(&w.as_str())),
        "tree" => args.iter().any(|w| w.starts_with("-o")),
        "file" => short(&['C']) || args.iter().any(|w| abbreviates(w, "compile", 3)),
        _ => false,
    };
    if writes {
        return Line::Files;
    }
    match walks_secrets(call, layer) {
        Some(why) => Line::Judge(why),
        None => Line::Reads,
    }
}

/// The words of a `sed -n` or an `awk` that only prints what it reads, by their index in the
/// layer: the script, the program and `awk`'s field separator, which name no path. `None` for
/// any other line, an option or a command the gate does not list included: the gate knows these
/// narrow forms as reads, everything else of `sed` and `awk` may write or run a program.
fn prints_only(layer: &[String]) -> Option<Vec<usize>> {
    match &*base(&layer[0]) {
        "sed" => sed_prints(layer),
        "awk" => awk_prints(layer),
        _ => None,
    }
}

/// `sed -n` whose scripts, each `-e` or the first operand, only print (`sed_script`).
fn sed_prints(layer: &[String]) -> Option<Vec<usize>> {
    let mut quiet = false;
    let mut options = true;
    let mut scripts = Vec::new();
    let mut operand = None;
    let mut at = 1;
    while let Some(word) = layer.get(at) {
        match word.as_str() {
            "--" if options => options = false,
            "-n" | "--quiet" | "--silent" if options => quiet = true,
            "-e" | "--expression" if options => {
                at += 1;
                layer.get(at)?;
                scripts.push(at);
            }
            word if options && word.starts_with("--expression=") => scripts.push(at),
            word if options && word.starts_with('-') && word != "-" => return None,
            _ => {
                operand.get_or_insert(at);
            }
        }
        at += 1;
    }
    if scripts.is_empty() {
        scripts.push(operand?);
    }
    let script = |at: &usize| {
        let word = layer[*at].as_str();
        word.strip_prefix("--expression=").unwrap_or(word)
    };
    (quiet && scripts.iter().all(|at| sed_script(script(at)))).then_some(scripts)
}

/// Whether a `sed` script holds only addresses (a line number, `$`, `/re/`, a range of two) and
/// the commands `p`, `=`, `l` and `q`, each maybe after `!`, joined by `;` or lines.
fn sed_script(script: &str) -> bool {
    let chars: Vec<char> = script.chars().collect();
    let blanks = |mut at: usize| {
        while chars.get(at).is_some_and(|c| [' ', '\t'].contains(c)) {
            at += 1;
        }
        at
    };
    let address = |at: usize| match chars.get(at) {
        Some('$') => Some(at + 1),
        Some('/') => regex_end(&chars, at),
        Some(c) if c.is_ascii_digit() => Some(
            at + chars[at..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .count(),
        ),
        _ => None,
    };
    let mut at = 0;
    loop {
        while chars
            .get(at)
            .is_some_and(|c| [' ', '\t', ';', '\n'].contains(c))
        {
            at += 1;
        }
        if at == chars.len() {
            return true;
        }
        if let Some(end) = address(at) {
            at = blanks(end);
            if chars.get(at) == Some(&',') {
                let Some(end) = address(blanks(at + 1)) else {
                    return false;
                };
                at = blanks(end);
            }
        }
        if chars.get(at) == Some(&'!') {
            at = blanks(at + 1);
        }
        at = match chars.get(at) {
            Some('p' | '=') => at + 1,
            Some('l' | 'q') => {
                let from = blanks(at + 1);
                from + chars[from..]
                    .iter()
                    .take_while(|c| c.is_ascii_digit())
                    .count()
            }
            _ => return false,
        };
        at = blanks(at);
        if !matches!(chars.get(at), None | Some(';' | '\n')) {
            return false;
        }
    }
}

/// `awk` whose program only prints (`awk_program`), with no option but `-F`.
fn awk_prints(layer: &[String]) -> Option<Vec<usize>> {
    let mut words = Vec::new();
    let mut at = 1;
    let program = loop {
        let word = layer.get(at)?.as_str();
        match word {
            "--" => break at + 1,
            "-F" => {
                at += 1;
                layer.get(at)?;
                words.push(at);
            }
            _ if word.starts_with("-F") => words.push(at),
            _ if word.starts_with('-') && word != "-" => return None,
            _ => break at,
        }
        at += 1;
    };
    let rest = layer.get(program + 1..).unwrap_or_default();
    let options = rest.iter().any(|w| w.starts_with('-') && w != "-");
    // gawk opens a network connection for a file named `/inet/…` (`/inet4/…`, `/inet6/…`).
    let network = rest.iter().any(|w| w.starts_with("/inet"));
    (!options && !network && awk_program(layer.get(program)?)).then(|| {
        words.push(program);
        words
    })
}

/// Whether an `awk` program is made only of patterns (`NR`, `FNR`, `NF`, fields and numbers
/// compared, regexes, `&&`, `||`, `!`, parentheses, a range's `,`) and actions of `print` and
/// `printf` with no redirection: what awk runs, writes or reads beside its files has a word or a
/// sign out of these. A `/` opens a regex only where an operand is awaited, as awk reads it; after
/// one it divides, which is not listed.
fn awk_program(program: &str) -> bool {
    let chars: Vec<char> = program.chars().collect();
    let mut at = 0;
    let mut operand = true;
    let mut action = false;
    while let Some(&c) = chars.get(at) {
        let next = chars.get(at + 1).copied();
        let (end, awaits) = match c {
            ' ' | '\t' => (Some(at + 1), operand),
            '\n' | ';' => (Some(at + 1), true),
            '{' if !action => {
                action = true;
                (Some(at + 1), true)
            }
            '}' if action => {
                action = false;
                (Some(at + 1), true)
            }
            '(' | ',' => (Some(at + 1), true),
            ')' => (Some(at + 1), false),
            '"' if action => (string_end(&chars, at), false),
            '/' if operand && !action => (regex_end(&chars, at), false),
            '$' => {
                let from = at + 1;
                let digits = chars[from..]
                    .iter()
                    .take_while(|c| c.is_ascii_digit())
                    .count();
                let end = if digits > 0 {
                    Some(from + digits)
                } else {
                    (word_at(&chars, from) == "NF").then_some(from + 2)
                };
                (end, false)
            }
            c if c.is_ascii_digit() => (
                Some(
                    at + chars[at..]
                        .iter()
                        .take_while(|c| c.is_ascii_digit())
                        .count(),
                ),
                false,
            ),
            '!' if !action && matches!(next, Some('=' | '~')) => (Some(at + 2), true),
            '!' => (Some(at + 1), true),
            '&' if !action && next == Some('&') => (Some(at + 2), true),
            '|' if !action && next == Some('|') => (Some(at + 2), true),
            '=' if !action && next == Some('=') => (Some(at + 2), true),
            '<' | '>' if !action => (Some(at + 1 + usize::from(next == Some('='))), true),
            '~' if !action => (Some(at + 1), true),
            c if c.is_ascii_alphabetic() || c == '_' => {
                let word = word_at(&chars, at);
                let end = at + word.len();
                match word.as_str() {
                    "NR" | "FNR" | "NF" => (Some(end), false),
                    "print" | "printf" if action => (Some(end), true),
                    _ => (None, false),
                }
            }
            _ => (None, false),
        };
        let Some(end) = end else {
            return false;
        };
        at = end;
        operand = awaits;
    }
    !action
}

/// The name that starts at `at`: letters, digits and `_`.
fn word_at(chars: &[char], at: usize) -> String {
    chars[at.min(chars.len())..]
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
        .collect()
}

/// Where the string that opens at `open` ends, after its `"`; none when a line breaks it.
fn string_end(chars: &[char], open: usize) -> Option<usize> {
    let mut at = open + 1;
    loop {
        match chars.get(at)? {
            '\n' => return None,
            '\\' => at += 1,
            '"' => return Some(at + 1),
            _ => {}
        }
        at += 1;
    }
}

/// The character classes of a bracket expression (`[:alpha:]`).
const CLASSES: [&str; 12] = [
    "alpha", "digit", "alnum", "upper", "lower", "space", "blank", "punct", "print", "graph",
    "cntrl", "xdigit",
];

/// Where the regex that opens at the `/` at `open` ends, after its closing `/`. None when a line
/// breaks it or a `/` stands in a bracket expression: `sed` ends the regex there, `awk` does not,
/// and the gate reads only what both read alike.
fn regex_end(chars: &[char], open: usize) -> Option<usize> {
    let mut at = open + 1;
    let mut bracket = false;
    loop {
        let c = *chars.get(at)?;
        match c {
            '\n' => return None,
            '\\' => {
                if chars.get(at + 1).is_none_or(|c| *c == '\n') {
                    return None;
                }
                at += 1;
            }
            '/' if bracket => return None,
            '/' => return Some(at + 1),
            '[' if !bracket => {
                bracket = true;
                if chars.get(at + 1) == Some(&'^') {
                    at += 1;
                }
                if chars.get(at + 1) == Some(&']') {
                    at += 1;
                }
            }
            '[' => match chars.get(at + 1) {
                // A class by its name alone: what else follows `[:` the awks read differently
                // (one ends the regex at a `/` in it, another does not), and so does the gate.
                Some(':') => {
                    let name = word_at(chars, at + 2);
                    let end = at + 2 + name.len();
                    if !CLASSES.contains(&name.as_str())
                        || chars.get(end..end + 2) != Some(&[':', ']'])
                    {
                        return None;
                    }
                    at = end + 1;
                }
                Some('.' | '=') => return None,
                _ => {}
            },
            ']' if bracket => bracket = false,
            _ => {}
        }
        at += 1;
    }
}

/// The short options of a line's arguments (`-rn`), before any `--`.
fn shorts(args: &[String]) -> impl Iterator<Item = &str> {
    args.iter()
        .map(String::as_str)
        .take_while(|word| *word != "--")
        .filter(|word| word.len() > 1 && word.starts_with('-') && !word.starts_with("--"))
}

/// Whether a word is a long option that names `option`, whole or by a start of at least `min`
/// letters, as getopt and git take it.
fn abbreviates(word: &str, option: &str, min: usize) -> bool {
    word.strip_prefix("--")
        .map(|long| long.split_once('=').map_or(long, |(name, _)| name))
        .is_some_and(|name| name.len() >= min.min(option.len()) && option.starts_with(name))
}

/// Whether an option of `words` is one of `options` (named without their dashes), whole or cut
/// short: git refuses a start two options share, so any start counts.
fn takes(words: &[String], options: &[&str]) -> bool {
    words
        .iter()
        .any(|word| options.iter().any(|option| abbreviates(word, option, 1)))
}

/// Why a layer's options run a program, and the lines they run that the gate can read: `find
/// -exec`, `fd -x`, `rg --pre`, `git grep -O`, git's external diff, text conversion and signature
/// checks.
fn executed(layer: &[String]) -> Option<(String, Vec<Vec<String>>)> {
    let program = base(&layer[0]);
    let program = &*program;
    let args = &layer[1..];
    let mut lines = Vec::new();
    let mut runs = None;
    let until = |from: &[String], end: &[&str]| -> Vec<String> {
        from.iter()
            .take_while(|w| !end.contains(&w.as_str()))
            .filter(|w| *w != "{}")
            .cloned()
            .collect()
    };
    match program {
        "find" => {
            for (at, word) in args.iter().enumerate() {
                if ["-exec", "-execdir", "-ok", "-okdir"].contains(&word.as_str()) {
                    runs = Some(format!("find {word} runs a program on what it finds"));
                    lines.push(until(&args[at + 1..], &[";", "+"]));
                }
            }
        }
        "fd" => {
            for (at, word) in args.iter().enumerate() {
                let rest = &args[at + 1..];
                let mut line = if ["-x", "-X", "--exec", "--exec-batch"].contains(&word.as_str()) {
                    until(rest, &[";"])
                } else if let Some(first) = word
                    .strip_prefix("--exec=")
                    .or_else(|| word.strip_prefix("--exec-batch="))
                {
                    std::iter::once(first.to_owned())
                        .chain(until(rest, &[";"]))
                        .collect()
                } else if !word.starts_with("--")
                    && word.starts_with('-')
                    && let Some(x) = word.find(['x', 'X'])
                {
                    let attached = &word[x + 1..];
                    let mut line = until(rest, &[";"]);
                    if !attached.is_empty() {
                        line.insert(0, attached.to_owned());
                    }
                    line
                } else {
                    continue;
                };
                line.retain(|w| !w.is_empty());
                runs = Some(format!("fd {word} runs a program on what it finds"));
                lines.push(line);
            }
        }
        "rg" => {
            for (at, word) in args.iter().enumerate() {
                for option in ["--pre", "--hostname-bin"] {
                    let value = if word == option {
                        args.get(at + 1).cloned()
                    } else {
                        word.strip_prefix(&format!("{option}=")).map(str::to_owned)
                    };
                    if let Some(value) = value {
                        runs = Some(format!("rg {option} runs a program"));
                        lines.push(vec![value]);
                    }
                }
            }
        }
        "git" => {
            let (at, _) = git_globals(args);
            let command = args.get(at).map(String::as_str).unwrap_or_default();
            let rest = args.get(at + 1..).unwrap_or_default();
            let options = rest.iter().take_while(|w| *w != "--");
            let mut before = "";
            for word in options {
                let pager = word == "-O"
                    || (word.starts_with('-') && !word.starts_with("--") && word.contains('O'))
                    || abbreviates(word, "open-files-in-pager", 2);
                if command == "grep" && pager {
                    runs = Some(format!(
                        "git grep {word} opens what it finds in a program it runs"
                    ));
                    let value = word
                        .split_once('=')
                        .map(|(_, v)| v)
                        .or_else(|| word.strip_prefix("-O"))
                        .filter(|v| !v.is_empty());
                    if let Some(line) =
                        value.and_then(|v| flottille_core::command::split_line(v).ok())
                    {
                        lines.push(line);
                    }
                }
                // Elsewhere than in `cat-file`, `--text` is an option of its own.
                let converts = abbreviates(word, "ext-diff", 3)
                    || abbreviates(word, "textconv", 5)
                    || (command == "cat-file"
                        && (abbreviates(word, "textconv", 1) || abbreviates(word, "filters", 2)));
                if converts && !word.starts_with("--no-") {
                    runs = Some(format!(
                        "git {command} {word} runs a program the configuration names on what it \
                         reads"
                    ));
                }
                if checks_signatures(std::mem::replace(&mut before, word), word) {
                    runs = Some(format!(
                        "git {command} {word} runs the program that checks signatures"
                    ));
                }
            }
            for line in rebase_execs(args) {
                runs = Some("git rebase --exec runs a line after each commit it makes".into());
                lines.extend(flottille_core::command::split_line(line).ok());
            }
        }
        _ => {}
    }
    lines.retain(|line| !line.is_empty());
    runs.map(|why| (why, lines))
}

/// Whether a word of a git command that reads, after the word `before`, has it check signatures,
/// with the program its configuration names: `--show-signature`, or a format or a sort that shows
/// what one says, its value attached or the next word.
fn checks_signatures(before: &str, word: &str) -> bool {
    let shows = |option: &str, value: &str| {
        let formats = ["format", "pretty", "group"]
            .iter()
            .any(|name| abbreviates(option, name, 1));
        (formats && formats_signature(value))
            || (abbreviates(option, "sort", 2) && value.contains("signature"))
    };
    abbreviates(word, "show-signature", 8)
        || word
            .split_once('=')
            .is_some_and(|(option, value)| shows(option, value))
        // An option that holds its value takes no other word.
        || (!before.contains('=') && shows(before, word))
}

/// Whether a format of git's shows what a signature's check says: `%G?` and its like, `+`, `-` or
/// a space allowed after the `%`, or the field `signature` of a ref or of what a tag points at.
fn formats_signature(format: &str) -> bool {
    format.split('%').skip(1).any(|field| {
        field
            .strip_prefix(['+', '-', ' '])
            .unwrap_or(field)
            .starts_with('G')
            || field.starts_with("(signature")
            || field.starts_with("(*signature")
    })
}

/// The lines a `git rebase` runs after each commit: `-x`, `--exec` and their attached forms.
fn rebase_execs(args: &[String]) -> Vec<&str> {
    let at = git_globals(args).0;
    if args.get(at).is_none_or(|command| command != "rebase") {
        return Vec::new();
    }
    let mut execs = Vec::new();
    let mut words = args[at + 1..].iter().map(String::as_str);
    while let Some(word) = words.next() {
        if word == "--" {
            break;
        }
        let value = if abbreviates(word, "exec", 2) {
            match word.split_once('=') {
                Some((_, value)) => Some(value),
                None => words.next(),
            }
        } else if word.starts_with('-') && !word.starts_with("--") {
            // `-x`, `-xLINE`, or `-x` last of short options (`-ix`).
            match word[1..].split_once('x') {
                Some((_, "")) => words.next(),
                Some((_, value)) => Some(value),
                None => None,
            }
        } else {
            None
        };
        execs.extend(value);
    }
    execs
}

/// Why a recursive read would read a sensitive file: it walks hidden or ignored files (or every
/// file, for grep), over a folder that holds one.
fn walks_secrets(call: &Call, layer: &[String]) -> Option<String> {
    let program = base(&layer[0]);
    let program = &*program;
    let args = &layer[1..];
    let short = |letters: &[char]| shorts(args).any(|word| word[1..].contains(letters));
    let long = |names: &[&str]| {
        args.iter()
            .any(|word| names.iter().any(|name| abbreviates(word, name, 4)))
    };
    let walks = match program {
        "grep" | "egrep" | "fgrep" => greps_recursively(args),
        "rg" => {
            short(&['u', '.', 'L'])
                || long(&["unrestricted", "hidden", "follow"])
                || args.iter().any(|w| w.starts_with("--no-ignore"))
        }
        "fd" => {
            short(&['H', 'I', 'u', 'L'])
                || long(&["hidden", "unrestricted", "follow"])
                || args.iter().any(|w| w.starts_with("--no-ignore"))
        }
        "find" => args
            .iter()
            .any(|w| ["-H", "-L", "-follow"].contains(&w.as_str())),
        "git" => takes(args, &["untracked", "no-index", "no-exclude-standard"]),
        _ => false,
    };
    if !walks {
        return None;
    }
    let from = call.paths.first()?;
    let place = &call.grant.place;
    let mut folders: Vec<Resolved> = args
        .iter()
        .filter(|word| !word.starts_with('-'))
        .map(|word| place.resolve(&from.path, word))
        .filter(|folder| folder.inside && folder.path.is_dir())
        .collect();
    if folders.is_empty() {
        folders.push(from.clone());
    }
    let real_root = std::fs::canonicalize(&place.root).unwrap_or_else(|_| place.root.clone());
    for folder in folders {
        if let Some(what) = holds_secret(call.own, place.home.as_deref(), &real_root, &folder.path)
        {
            return Some(format!(
                "{} reads hidden, ignored or every file below {}, {what}",
                shown_words(layer),
                if folder.shown.is_empty() {
                    "the place's folder"
                } else {
                    &folder.shown
                }
            ));
        }
    }
    None
}

/// Whether a `grep`'s options make it read every file below the folders it names: `-r`, `-R`, or
/// `-d recurse` spelled any way getopt takes it (in a cluster, its value attached, any
/// unambiguous start of `--directories` and of `recurse`).
fn greps_recursively(args: &[String]) -> bool {
    // GNU grep's short options that take a value, attached or the next word.
    const VALUED: &str = "ABCDdefmX";
    let recurse =
        |value: Option<&str>| value.is_some_and(|v| v.len() >= 3 && "recurse".starts_with(v));
    let mut words = args
        .iter()
        .map(String::as_str)
        .take_while(|word| *word != "--");
    while let Some(word) = words.next() {
        if word.starts_with("--") {
            if abbreviates(word, "recursive", 4) || abbreviates(word, "dereference-recursive", 4) {
                return true;
            }
            if abbreviates(word, "directories", 2) {
                let value = match word.split_once('=') {
                    Some((_, value)) => Some(value),
                    None => words.next(),
                };
                if recurse(value) {
                    return true;
                }
            }
            continue;
        }
        let Some(cluster) = word.strip_prefix('-').filter(|cluster| !cluster.is_empty()) else {
            continue;
        };
        for (at, letter) in cluster.char_indices() {
            if letter == 'r' || letter == 'R' {
                return true;
            }
            if VALUED.contains(letter) {
                let rest = &cluster[at + 1..];
                let value = if rest.is_empty() {
                    words.next()
                } else {
                    Some(rest)
                };
                if letter == 'd' && recurse(value) {
                    return true;
                }
                break;
            }
        }
    }
    false
}

/// Whether `word` is a file a plain `cp <file>… <to>` copies, which it only reads. With an option,
/// which may make its words mean something else or link the file, it is not known to be one.
fn copied(layers: &[Vec<String>], word: &str) -> bool {
    layers.iter().any(|layer| {
        let [program, files @ .., to] = layer.as_slice() else {
            return false;
        };
        base(program) == "cp"
            && to != word
            && files.iter().any(|file| file == word)
            && !layer.iter().any(|word| word.starts_with('-'))
    })
}

/// Whether a layer's program reads every file below the folders it names, or below the folder it
/// runs in when it names none: where its own words start (after git's command), and whether the
/// first of them that is not an option is a pattern rather than a folder. A listing (`ls -R`,
/// `find` and `fd` without a program to run, `tree`, `du`) shows names, never a byte, and is not
/// one.
fn reads_every_file(layer: &[String]) -> Option<(usize, bool)> {
    let program = base(&layer[0]);
    let program = &*program;
    let args = &layer[1..];
    let short = |letters: &[char]| shorts(args).any(|word| word[1..].contains(letters));
    let long = |names: &[&str]| {
        args.iter()
            .any(|word| names.iter().any(|name| abbreviates(word, name, 3)))
    };
    match program {
        "grep" | "egrep" | "fgrep" if greps_recursively(args) => Some((1, true)),
        "rg" | "ag" | "ack" => Some((1, true)),
        "fd" if executed(layer).is_some() => Some((1, true)),
        "find" if executed(layer).is_some() => Some((1, false)),
        "diff" if short(&['r']) || long(&["recursive"]) => Some((1, false)),
        "cp" if short(&['r', 'R', 'a']) || long(&["recursive", "archive"]) => Some((1, false)),
        "zip" if short(&['r']) || long(&["recurse-paths"]) => Some((1, false)),
        "tar" | "rsync" => Some((1, false)),
        "git" => {
            let (at, _) = git_globals(args);
            let rest = args.get(at + 1..).unwrap_or_default();
            match args.get(at).map(String::as_str) {
                Some("grep") if takes(rest, &["no-index", "untracked"]) => Some((at + 2, true)),
                Some("diff") if takes(rest, &["no-index"]) => Some((at + 2, false)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The refusal of a line that reads every file below a folder holding a login's place, in every
/// mode: what it prints or copies holds the login's bytes. The places are Flottille's keys folder
/// (`keys`), looked for first, and the home's: each of `SENSITIVE` and the agents' folders, as
/// named and where they lead. The folder may be one the line names (through a link, `..` or
/// `/proc/self/root` too), or the one it runs in, which a wrapper (`env -C`) or git's `-C` moves.
/// A folder that is the home, or above it, holds them all.
fn reads_a_login(call: &Call, layers: &[Vec<String>]) -> Option<String> {
    // The places are found on the disk: only for a line that may read one.
    if !layers.iter().any(|layer| reads_every_file(layer).is_some()) {
        return None;
    }
    let keys: Vec<Login> = own_folders(call.own)
        .iter()
        .flat_map(|own| {
            OWN_LOGINS
                .iter()
                .map(|(folder, what)| (own.join(folder), format!("{what}, its {folder}/ folder")))
        })
        .collect();
    if let Some((layer, folder, held)) = reads_below(call, layers, &keys) {
        let what = held.first().map_or("", |(_, what)| what.as_str());
        return Some(format!(
            "refused: {layer} reads every file below {folder}, which holds {what}, a login's \
             place: an agent never reads nor writes a login, in any mode; name the folders to \
             read, without it; nothing was done"
        ));
    }
    let home = call.grant.place.home.as_deref();
    let logins: Vec<Login> = home
        .into_iter()
        .flat_map(|home| [Some(home.to_owned()), place::real_path(home).ok()])
        .flatten()
        .flat_map(|home| {
            SENSITIVE
                .iter()
                .chain(&AGENT_FOLDERS)
                .flat_map(move |entry| {
                    let folder = home.join(entry);
                    [place::real_path(&folder).ok(), Some(folder)]
                        .into_iter()
                        .flatten()
                        .map(move |path| (path, format!("~/{entry}")))
                })
        })
        .collect();
    // The folders of the programs' accounts wherever the user keeps them: as `~/.claude` (#1772).
    let mut logins = logins;
    logins.extend(crate::accounts::login_folders().into_iter().map(|folder| {
        let name = format!("{}, the folder of an agent's sign-in", folder.display());
        (folder, name)
    }));
    let (layer, folder, held) = reads_below(call, layers, &logins)?;
    // The places that are there say what would be read; the first names the rule when none is.
    let mut names: Vec<&str> = Vec::new();
    for (path, name) in &held {
        if std::fs::symlink_metadata(path).is_ok() && !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    if names.is_empty() {
        names.extend(held.first().map(|(_, name)| name.as_str()));
    }
    Some(format!(
        "refused: {layer} reads every file below {folder}, which holds a login's place ({}): an \
         agent never reads nor writes a login, in any mode; search the folder that holds what \
         you want instead, one that holds no login; nothing was done",
        names.join(", ")
    ))
}

/// A login's place: where it is, and how a refusal names it.
type Login = (PathBuf, String);

/// The first layer that reads every file below a folder holding one of the places, as shown,
/// that folder, and the places it holds.
fn reads_below<'a>(
    call: &Call,
    layers: &[Vec<String>],
    places: &'a [Login],
) -> Option<(String, String, Vec<&'a Login>)> {
    let from = call.paths.first()?;
    let place = &call.grant.place;
    // A file system may not tell cases apart: `~/.local/STATE` holds the keys there.
    let above = |path: &Path, login: &Path| {
        let mut login = login.components();
        path.components().all(|part| {
            login.next().is_some_and(|key| {
                let (key, part) = (key.as_os_str(), part.as_os_str());
                key.eq_ignore_ascii_case(part) || same_name(key, part)
            })
        })
    };
    let held = |folder: &Resolved| -> Vec<&'a Login> {
        let seen = seen(folder);
        places
            .iter()
            .filter(|(login, _)| seen.iter().any(|path| above(path, login)))
            .collect()
    };
    for (layer, starts) in layers.iter().zip(folders(place, from, layers)) {
        let Some((start, pattern)) = reads_every_file(layer) else {
            continue;
        };
        let moved = moved(place, &starts, layer);
        // A pattern given by an option (`-e`, `-f`, in a cluster too) leaves every word a folder;
        // a letter taken for one of them only makes the gate look at one word more.
        let mut pattern = pattern
            && !shorts(&layer[start..]).any(|word| word[1..].contains(['e', 'f']))
            && !layer[start..]
                .iter()
                .take_while(|word| *word != "--")
                .any(|word| abbreviates(word, "regexp", 3) || abbreviates(word, "file", 3));
        let mut named = false;
        let mut found = None;
        for (at, whole) in layer.iter().enumerate().skip(1) {
            if pattern && at >= start && !whole.starts_with('-') {
                // A search's pattern, never read as a path: `rg /home/ src` reads `src`.
                pattern = false;
                continue;
            }
            // git's global options name paths from where it starts, and say nothing of the
            // folders its command reads (`-C` is `moved`).
            let own = at >= start;
            for word in named_paths(whole) {
                let folder = place.resolve(if own { &moved.path } else { &starts.path }, word);
                named |= own && std::fs::symlink_metadata(&folder.path).is_ok();
                if found.is_none() {
                    let places = held(&folder);
                    if !places.is_empty() {
                        found = Some((folder, places));
                    }
                }
            }
        }
        if found.is_none() && !named {
            let places = held(&moved);
            if !places.is_empty() {
                found = Some((moved, places));
            }
        }
        if let Some((folder, places)) = found {
            let shown = if folder.shown.is_empty() {
                "the place's folder".to_owned()
            } else {
                folder.shown
            };
            return Some((shown_words(layer), shown, places));
        }
    }
    None
}

/// Files looked through for a sensitive one, at most, before a folder is taken for holding one.
const WALKED_MAX: usize = 20_000;

/// Whether a folder of the place holds a sensitive file, said as a reason: the first found, or
/// that it holds more files than the gate looks through. Links are not followed; `.git` folders
/// are not entered.
fn holds_secret(
    own: &[PathBuf],
    home: Option<&Path>,
    root: &Path,
    folder: &Path,
) -> Option<String> {
    let mut walked = 0;
    let mut pending = vec![folder.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            walked += 1;
            if walked > WALKED_MAX {
                return Some(format!(
                    "which holds more than {WALKED_MAX} files: too many to tell that none is \
                     sensitive"
                ));
            }
            let path = entry.path();
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            let resolved =
                Resolved::real_inside(relative.to_string_lossy().into_owned(), path.clone());
            if let Some(place) = sensitive(own, home, &resolved) {
                return Some(format!(
                    "which holds a sensitive file: {} ({place})",
                    resolved.shown
                ));
            }
            let directory = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if directory && entry.file_name() != ".git" {
                pending.push(path);
            }
        }
    }
    None
}

/// Why a path in `/proc` is base: what leads elsewhere (`place::LEADS_ELSEWHERE`) of any process, a
/// process's environment, with its secrets, or anything of a process that is not one of the
/// agent's runs. The reading program's own (`self`) is its own.
pub fn process(groups: &[u32], path: &Resolved) -> Option<String> {
    // Where it leads is not known: through a process's folder under another name, or a path the
    // disk would not let the gate follow.
    if let Some(why) = &path.unfollowed {
        return Some(format!("{} {why}", path.shown));
    }
    if path.inside {
        return None;
    }
    let rest = path.path.strip_prefix("/proc").ok()?;
    let parts: Vec<String> = rest
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    let process = parts.first()?;
    if let Some(part) = parts[1..]
        .iter()
        .find(|part| place::LEADS_ELSEWHERE.contains(&part.as_str()))
    {
        return Some(format!(
            "{} goes through a process's {part}, which leads anywhere on the disk, Flottille's \
             own folders included",
            path.shown
        ));
    }
    let id = process.parse::<u32>().ok();
    if id.is_none() && process != "self" && process != "thread-self" {
        return None;
    }
    if parts.iter().any(|part| part == "environ") {
        return Some(format!(
            "{} is a process's environment, which holds its secrets",
            path.shown
        ));
    }
    let id = id?;
    if group_of(id).is_some_and(|group| groups.contains(&group)) {
        return None;
    }
    Some(format!(
        "{} belongs to a process that is not one of this agent's runs: its command line, its \
         memory and its files are not the agent's",
        path.shown
    ))
}

/// A process's group, from `/proc/<pid>/stat`.
fn group_of(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // After the name in parentheses: state, parent, group.
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(2)?
        .parse()
        .ok()
}

/// The variables of the environment whose value is a program git runs.
const GIT_PROGRAMS: [&str; 9] = [
    "GIT_EXTERNAL_DIFF",
    "GIT_PAGER",
    "GIT_EDITOR",
    "GIT_SEQUENCE_EDITOR",
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "GIT_ASKPASS",
    "GIT_PROXY_COMMAND",
    "GIT_EXEC_PATH",
];

/// Why a layer would lift what keeps an agent's git from pushing and running hooks, git's
/// configuration set or cleared through the environment, or name there a program git runs.
fn unwalls(layer: &[String]) -> Option<String> {
    let program = base(&layer[0]);
    let program = &*program;
    if READS.contains(&program) {
        return None;
    }
    let args = &layer[1..];
    let git_config = |name: &str| name.starts_with("GIT_CONFIG");
    let named = |word: &String| word.split_once('=').map(|(name, _)| name.to_owned());
    if let Some(name) = args
        .iter()
        .filter(|word| assignment(word))
        .filter_map(named)
        .find(|name| GIT_PROGRAMS.contains(&name.as_str()))
    {
        return Some(format!(
            "{name} names a program git runs, set through the environment"
        ));
    }
    if let Some(word) = args
        .iter()
        .find(|word| assignment(word) && word.split_once('=').is_some_and(|(n, _)| git_config(n)))
    {
        return Some(format!(
            "{} sets git's configuration through the environment, which can lift Flottille's \
             wall on pushes and hooks",
            word.split_once('=').map_or(word.as_str(), |(name, _)| name)
        ));
    }
    if program != "env" {
        return None;
    }
    let mut words = args.iter().map(String::as_str);
    while let Some(word) = words.next() {
        if !word.starts_with('-') {
            break;
        }
        let unset = match word {
            "-u" | "--unset" => words.next(),
            _ => word
                .strip_prefix("--unset=")
                .or_else(|| word.strip_prefix("-u").filter(|_| !word.starts_with("--"))),
        };
        let clears = word == "-"
            || abbreviates(word, "ignore-environment", 2)
            || (!word.starts_with("--") && word.contains('i') && unset.is_none());
        if clears || unset.is_some_and(git_config) {
            return Some(format!(
                "env {word} clears the environment that keeps git from pushing and running \
                 hooks behind the gate"
            ));
        }
    }
    None
}

fn publishing(layer: &[String]) -> String {
    format!("{} publishes a package or a release", shown_words(layer))
}

/// The first words of a line, as a reason names them.
fn shown_words(words: &[String]) -> String {
    let shown: Vec<&str> = words.iter().take(3).map(|word| last_part(word)).collect();
    shown.join(" ").chars().take(200).collect()
}

/// What git's configuration under `key` can do that a call must not do behind the user's back,
/// for the sections that run programs, lead pushes elsewhere or bring in other files.
fn risky_setting(key: &str) -> Option<&'static str> {
    let section = key.split('.').next().unwrap_or(key).to_ascii_lowercase();
    // The setting's own name is the last part; a subsection may sit between them.
    let name = match key.rsplit_once('.') {
        Some((_, name)) => name.to_ascii_lowercase(),
        None => String::new(),
    };
    Some(match (section.as_str(), name.as_str()) {
        ("core", _) => "can run a program or move git's hooks",
        ("alias", _) => "can make a git command run any program",
        ("remote" | "url", _) => "changes where git fetches and pushes",
        ("push", _) => "changes what a push sends",
        ("credential", _) => "changes how git finds the user's credentials",
        _ if section.starts_with("include") => "brings in another configuration file",
        ("diff", "external" | "command" | "textconv")
        | ("difftool" | "mergetool" | "man" | "browser", "cmd" | "path")
        | ("merge", "driver")
        | ("filter" | "pager" | "hook" | "guitool" | "sendemail" | "instaweb", _)
        | ("gpg", "program" | "defaultkeycommand")
        | ("sequence", "editor")
        | ("interactive", "difffilter")
        | ("submodule", "update")
        | ("uploadpack", "packobjectshook")
        | ("imap", "tunnel")
        | ("tar", "command")
        | ("web", "browser")
        | ("trailer", "command" | "cmd") => "names a program git runs",
        ("protocol", "allow") => "can let a remote's URL run a program (ext::)",
        _ => return None,
    })
}

/// What a git line does: its reads are harmless, adding or moving files in a workspace too;
/// forcing a push, rewriting a pushed branch, discarding the work of the user's checkout and
/// setting what runs programs or leads pushes are base; the rest is to judge. Global options are
/// skipped to class the command, and count too: the stronger wins.
fn git(call: &Call, layer: &[String]) -> Line {
    let args = &layer[1..];
    let (at, globals) = git_globals(args);
    let mut options: Option<Line> = None;
    for (option, value) in globals {
        let line = match option {
            "-C"
            | "--no-pager"
            | "-P"
            | "-p"
            | "--paginate"
            | "--no-replace-objects"
            | "--literal-pathspecs"
            | "--glob-pathspecs"
            | "--noglob-pathspecs"
            | "--icase-pathspecs"
            | "--no-optional-locks"
            | "--no-advice"
            | "--no-lazy-fetch" => {
                continue;
            }
            "-c" | "--config-env" => {
                let key = value.unwrap_or_default();
                let key = key.split_once('=').map_or(key, |(key, _)| key);
                match risky_setting(key) {
                    Some(why) => Line::Base(format!("git {option} {key}: it {why}")),
                    None => Line::Judge(format!(
                        "git {option} {key} changes git's configuration for this one command"
                    )),
                }
            }
            _ => Line::Judge(format!(
                "git {option} points git at another repository or changes how it runs"
            )),
        };
        options = Some(match options {
            Some(before) => before.or(line),
            None => line,
        });
    }
    let line = match args.get(at) {
        // Whatever command it is: git's commands share these options, and no list says which.
        Some(command) => match command_line(call, layer, command, &args[at + 1..]) {
            Line::Reads | Line::Files if let Some((why, _)) = executed(layer) => Line::Judge(why),
            Line::Reads if !outputs(&args[at + 1..]).is_empty() => Line::Files,
            line => line,
        },
        None => Line::Reads,
    };
    match options {
        Some(options) => line.or(options),
        None => line,
    }
}

/// Each `--output` of a git command's arguments, whole or cut short, with the file it names: its
/// value, or the next word. One after a `--` counts too, as an option may take that `--` for its
/// value.
fn outputs(rest: &[String]) -> Vec<Option<&str>> {
    rest.iter()
        .enumerate()
        .filter(|(_, word)| abbreviates(word, "output", 2))
        .map(|(at, word)| match word.split_once('=') {
            Some((_, value)) => Some(value),
            None => rest.get(at + 1).map(String::as_str),
        })
        .collect()
}

/// The files the git commands of a line write with `--output`, each with the word that names it.
/// Some commands take it from the folder they work in, others from the top of their worktree:
/// both are given.
fn written<'a>(call: &Call, layers: &'a [Vec<String>]) -> Vec<(&'a str, Resolved, bool)> {
    let Some(folder) = call.paths.first().filter(|_| call.tool == "run") else {
        return Vec::new();
    };
    let place = &call.grant.place;
    let mut files = Vec::new();
    for (layer, start) in layers.iter().zip(folders(place, folder, layers)) {
        if base(&layer[0]) != "git" {
            continue;
        }
        let args = &layer[1..];
        let named: Vec<&str> = outputs(args.get(git_globals(args).0 + 1..).unwrap_or_default())
            .into_iter()
            .flatten()
            .filter(|word| !word.is_empty() && !STREAMS.contains(word))
            .collect();
        if named.is_empty() {
            continue;
        }
        let here = moved(place, &start, layer).path;
        let top = top(&here);
        for word in named {
            files.push((word, place.resolve(&here, word), false));
            if top != here {
                files.push((word, place.resolve(&top, word), false));
            }
        }
    }
    files
}

/// What git's command does, with its arguments.
fn command_line(call: &Call, layer: &[String], command: &str, rest: &[String]) -> Line {
    let main = call.grant.place.workspace.is_none();
    if main && let Some(why) = discards_work(call, layer, command, rest) {
        return Line::Base(why);
    }
    let any = |names: &[&str]| rest.iter().any(|w| names.contains(&w.as_str()));
    // Rewriting a branch others may have, or the user's own, is base.
    let rewrite = |what: String| {
        if main || call.pushed {
            Line::Base(format!(
                "{what}, on a branch that is {}",
                if main {
                    "the user's own checkout's"
                } else {
                    "already on a remote"
                }
            ))
        } else {
            Line::Judge(what)
        }
    };
    if GIT_READS.contains(&command) || command == "format-patch" {
        if command == "help" && rest.iter().any(|w| w.starts_with('-')) {
            return Line::Judge(format!(
                "git help {} may open a browser or a viewer",
                rest.join(" ")
            ));
        }
        if command == "format-patch" && !any(&["--stdout"]) {
            return Line::Files;
        }
        if command == "grep"
            && let Some(why) = walks_secrets(call, layer)
        {
            return Line::Judge(why);
        }
        return Line::Reads;
    }
    match command {
        "push" => push(rest),
        "subtree" | "lfs" if any(&["push"]) => push(rest),
        "filter-branch" | "filter-repo" => Line::Base(format!(
            "git {command} rewrites the whole history of the repository"
        )),
        "commit" if amends(rest) => rewrite("git commit --amend rewrites the last commit".into()),
        "commit" => Line::Judge("git commit makes a commit".into()),
        "rebase" => rewrite("git rebase rewrites the branch's history".into()),
        "reset" if any(&["--hard"]) => {
            Line::Judge("git reset --hard throws away the uncommitted work of the workspace".into())
        }
        "reset" if rest.iter().any(|w| !w.starts_with('-')) && !any(&["--"]) => {
            rewrite("git reset moves the branch".into())
        }
        "update-ref" => rewrite("git update-ref moves a ref".into()),
        "tag" if tag_reads(rest) => Line::Reads,
        "branch" if branch_reads(rest) => Line::Reads,
        "config" if config_reads(rest) => Line::Reads,
        "config" => config_writes(rest),
        "remote" if remote_reads(rest) => match shows_a_repository(call, layer, rest) {
            Some(word) => Line::Judge(format!(
                "git remote show {word} reaches the repository at a path or a URL, not a remote \
                 by its name"
            )),
            None => Line::Reads,
        },
        "remote" => remote_writes(rest),
        "symbolic-ref" if !symbolic_ref_writes(rest) => Line::Reads,
        "replace" if replace_reads(rest) => Line::Reads,
        "notes" if notes_reads(rest) => Line::Reads,
        "stash" if matches!(rest.first().map(String::as_str), Some("list" | "show")) => Line::Reads,
        "worktree" if rest.first().is_some_and(|w| w == "list") => Line::Reads,
        "reflog" if matches!(rest.first().map(String::as_str), Some("expire" | "delete")) => {
            Line::Base(safety_net(layer))
        }
        "gc" if rest
            .iter()
            .any(|w| w.contains('=') && abbreviates(w, "prune", 2)) =>
        {
            Line::Base(safety_net(layer))
        }
        "prune" if !any(&["-n", "--dry-run"]) => Line::Base(safety_net(layer)),
        "reflog" if matches!(rest.first().map(String::as_str), None | Some("show")) => Line::Reads,
        // Writing the files of a workspace, through git.
        "add" | "mv" | "rm" if !main => Line::Files,
        _ => Line::Judge(format!(
            "git {command} changes the repository, its branches or a remote"
        )),
    }
}

/// Why removing the reflog or unreachable objects is base: they are what recovers lost commits,
/// and the project folder and its workspaces share them.
fn safety_net(layer: &[String]) -> String {
    format!(
        "{} removes what git keeps to recover lost commits, the user's safety net, shared by the \
         project folder and its workspaces",
        shown_words(layer)
    )
}

/// `git config` that writes: base for a setting that runs programs or leads pushes, to judge
/// otherwise.
fn config_writes(rest: &[String]) -> Line {
    let (edit, keys) = config_keys(rest);
    if edit {
        return Line::Base(
            "git config --edit opens the whole configuration to change, whatever it sets".into(),
        );
    }
    for key in keys {
        if let Some(why) = risky_setting(key) {
            return Line::Base(format!("git config writes {key}: it {why}"));
        }
    }
    Line::Judge("git config changes git's configuration".into())
}

/// Whether a `git config` that writes opens the whole configuration, and the keys it writes.
fn config_keys(rest: &[String]) -> (bool, Vec<&str>) {
    let mut positional = Vec::new();
    let mut edit = false;
    let mut renames = false;
    let mut words = rest.iter().map(String::as_str);
    while let Some(word) = words.next() {
        let long = |options: &[&str]| options.iter().any(|option| abbreviates(word, option, 1));
        match word {
            "-f" | "-t" => {
                words.next();
            }
            _ if !word.contains('=')
                && long(&["file", "blob", "type", "default", "comment", "value"]) =>
            {
                words.next();
            }
            "-e" => edit = true,
            _ if long(&["edit"]) => edit = true,
            _ if long(&["rename-section"]) => renames = true,
            _ if word.starts_with('-') => {}
            _ => positional.push(word),
        }
    }
    let keys: Vec<&str> = match positional.first().copied() {
        Some("edit") => {
            edit = true;
            Vec::new()
        }
        Some("set" | "unset" | "remove-section") => {
            positional.get(1).copied().into_iter().collect()
        }
        Some("rename-section") => positional.iter().skip(1).take(2).copied().collect(),
        _ if renames => positional.iter().take(2).copied().collect(),
        _ => positional.first().copied().into_iter().collect(),
    };
    (edit, keys)
}

/// `git remote` that writes: changing a remote's URL or the remotes themselves is base, since a
/// push trusts where a remote leads.
fn remote_writes(rest: &[String]) -> Line {
    let command = rest
        .iter()
        .find(|w| !w.starts_with('-'))
        .map(String::as_str)
        .unwrap_or_default();
    if ["add", "rename", "remove", "rm", "set-url", "set-branches"].contains(&command) {
        Line::Base(format!(
            "git remote {command} changes where git fetches and pushes"
        ))
    } else {
        Line::Judge(format!("git remote {command} changes a remote"))
    }
}

/// A git command a line runs (`gits`).
#[derive(Debug, PartialEq)]
pub struct Git {
    /// Its words from `git` on.
    pub words: Vec<String>,
    /// The folder it works in: the run's, moved by the wrappers around it (`env -C`) and its own
    /// `-C`, as the gate reads them, every link and `..` followed.
    pub folder: PathBuf,
    /// The `GIT_*` variables the line sets before a program it runs, at any of its layers
    /// (`GIT_DIR=x git`, `env GIT_DIR=x git`, `sh -c "A=1 GIT_DIR=x git"`): any of them may
    /// change where git commits.
    pub variables: Vec<String>,
    /// Why the gate cannot tell the folder it works in, when it cannot: a program it does not
    /// know runs it (`pnpm -C dir exec git`), one that moves to another folder first (`find
    /// -execdir`, `fd --base-directory`), or one that hands it words of its own choosing (`find
    /// -exec`, `fd -x`, `xargs`).
    pub astray: Option<String>,
    /// Whether its command is not on the line but filled in by the program that runs it: none
    /// (`xargs git`), or one made of that program's placeholders (`fd -x git {}`).
    pub hidden: bool,
}

/// Each git command a line run in `from` runs, at any of its layers, for the project's message
/// checks and the repositories' commit checks (`crate::message_checks`, `crate::commit_checks`).
pub fn gits(place: &place::Place, from: &Path, words: &[String]) -> Vec<Git> {
    let Ok(layers) = lines(words) else {
        return Vec::new();
    };
    let starts = folders(place, &place.at(from), &layers);
    let astray = astray(&layers);
    let variables: Vec<String> = layers
        .iter()
        .flat_map(|layer| git_variables(layer))
        .collect();
    let mut found: Vec<Git> = Vec::new();
    for ((layer, start), astray) in layers.iter().zip(&starts).zip(astray) {
        // A wrapper's program is the next layer's own.
        if matches!(inner(layer), Ok(Some(_))) {
            continue;
        }
        let own = layer.iter().take_while(|word| assignment(word)).count();
        for (at, suffix) in suffixes(layer) {
            let args = &suffix[1..];
            if base(&suffix[0]) != "git" {
                continue;
            }
            let command = args.get(git_globals(args).0);
            // A program around git that fills words in may give it its command (`xargs git`).
            let (astray, hidden) = match (at == own, &astray, command) {
                (true, Some((why, marks)), command) => (
                    Some(why.clone()),
                    command.is_none_or(|command| marks.iter().any(|mark| command.contains(mark))),
                ),
                (_, _, None) => continue,
                (true, None, Some(_)) => (None, false),
                (false, astray, Some(_)) => {
                    (
                        Some(astray.as_ref().map_or_else(
                            || format!("`{}`", base(&layer[0])),
                            |(why, _)| why.clone(),
                        )),
                        false,
                    )
                }
            };
            found.push(Git {
                words: suffix.to_vec(),
                folder: moved(place, start, suffix).path,
                variables: variables.clone(),
                astray,
                hidden,
            });
        }
    }
    found
}

/// The names of the `GIT_*` variables a layer sets before the program it runs: its first words,
/// and a wrapper's words before its program (`env`, `sudo`).
fn git_variables(layer: &[String]) -> Vec<String> {
    let mut end = layer.iter().take_while(|word| assignment(word)).count();
    if let Ok(Some(inner)) = inner(layer)
        && layer.ends_with(&inner)
    {
        end = end.max(layer.len() - inner.len());
    }
    layer[..end]
        .iter()
        .filter(|word| assignment(word))
        .filter_map(|word| word.split_once('=').map(|(name, _)| name))
        // Who wrote and who made the commit cannot change where git commits.
        .filter(|name| {
            name.starts_with("GIT_")
                && !name.starts_with("GIT_AUTHOR_")
                && !name.starts_with("GIT_COMMITTER_")
        })
        .map(str::to_owned)
        .collect()
}

/// For each layer of `lines`, in the same order, why the folder its program runs in cannot be
/// told when a program around it chooses it or its words (`moves_itself`), and that program's
/// placeholders, as `folders` follows its wrappers and the lines run.
fn astray(layers: &[Vec<String>]) -> Vec<Option<(String, Vec<String>)>> {
    let mut astray: Vec<Option<(String, Vec<String>)>> = vec![None];
    let mut runners = std::collections::VecDeque::new();
    for (at, layer) in layers
        .iter()
        .enumerate()
        .take(layers.len().saturating_sub(1))
    {
        let here = astray[at].clone().or_else(|| moves_itself(layer));
        let lines = executed(layer).map_or(0, |(_, lines)| lines.len());
        runners.extend(std::iter::repeat_n(here.clone(), lines));
        astray.push(if matches!(inner(layer), Ok(Some(_))) {
            here
        } else {
            runners.pop_front().flatten()
        });
    }
    astray
}

/// A program that runs lines in a folder it moves to (`find -execdir`, `fd --base-directory`),
/// or with words it fills in, where a folder or a command may be (`find -exec`, `fd -x`,
/// `xargs`, `pnpm exec -c`): who, and the placeholders it fills in.
fn moves_itself(layer: &[String]) -> Option<(String, Vec<String>)> {
    let program = base(&layer[0]);
    let program = &*program;
    let args = &layer[1..];
    let marks = |marks: &[&str]| marks.iter().map(|mark| (*mark).to_owned()).collect();
    match program {
        "find" => args
            .iter()
            .find(|word| ["-exec", "-execdir", "-ok", "-okdir"].contains(&word.as_str()))
            .map(|word| (format!("`find {word}`"), marks(&["{}"]))),
        "fd" if args
            .iter()
            .any(|word| word == "--base-directory" || word.starts_with("--base-directory=")) =>
        {
            Some(("`fd --base-directory`".to_owned(), marks(&FD_PLACEHOLDERS)))
        }
        "fd" => executed(layer).map(|_| ("`fd`".to_owned(), marks(&FD_PLACEHOLDERS))),
        "xargs" => {
            let end = skip(args, &XARGS_VALUED, false);
            let mut words = args[..end].iter();
            let mut replaced = Vec::new();
            while let Some(word) = words.next() {
                let word = word.as_str();
                if word == "-I" {
                    replaced.extend(words.next().cloned());
                } else if word == "-i" || word == "--replace" {
                    replaced.push("{}".to_owned());
                } else if let Some(mark) = word
                    .strip_prefix("-I")
                    .or_else(|| word.strip_prefix("-i"))
                    .or_else(|| word.strip_prefix("--replace="))
                {
                    replaced.push(mark.to_owned());
                }
            }
            Some(("`xargs`".to_owned(), replaced))
        }
        "pnpm" | "yarn" => exec_options(args)
            .and_then(|(_, plain, _)| (!plain).then(|| (format!("`{program}`"), Vec::new()))),
        _ => None,
    }
}

/// The placeholders `fd -x` fills with what it found.
const FD_PLACEHOLDERS: [&str; 5] = ["{}", "{/}", "{//}", "{.}", "{/.}"];

/// The options of `pnpm exec` (`yarn exec`, `dlx`), after its command: where the program it runs
/// starts, whether they only name a package (`--package`), and whether they run a line through a
/// shell (`-c`, `--shell-mode`).
fn exec_options(args: &[String]) -> Option<(usize, bool, bool)> {
    if !args.first().is_some_and(|w| w == "dlx" || w == "exec") {
        return None;
    }
    let start = 1 + skip(
        &args[1..],
        &["--package", "-C", "--dir", "--cwd", "--filter", "-F"],
        false,
    );
    let mut options = args[1..start].iter();
    let (mut plain, mut shell) = (true, false);
    while let Some(word) = options.next() {
        match word.as_str() {
            "--package" => {
                options.next();
            }
            "--" => {}
            "-c" | "--shell-mode" => {
                (plain, shell) = (false, true);
            }
            word if word.starts_with("--package=") => {}
            _ => plain = false,
        }
    }
    Some((start, plain, shell))
}

/// Whether the line's own program is git pushing, with no wrapper around it: the push the gate
/// read, which may go out once it passed.
pub fn is_push(words: &[String]) -> bool {
    words.first().is_some_and(|program| program == "git") && {
        let args = &words[1..];
        args.get(git_globals(args).0).is_some_and(|w| w == "push")
    }
}

/// git's global options before its command: where the command is, and each option with its
/// value.
pub(crate) fn git_globals(args: &[String]) -> (usize, Vec<(&str, Option<&str>)>) {
    const VALUED: [&str; 8] = [
        "-C",
        "-c",
        "--git-dir",
        "--work-tree",
        "--namespace",
        "--super-prefix",
        "--config-env",
        "--attr-source",
    ];
    let mut at = 0;
    let mut options = Vec::new();
    while let Some(word) = args.get(at) {
        let word = word.as_str();
        if !word.starts_with('-') {
            break;
        }
        at += 1;
        if VALUED.contains(&word) {
            options.push((word, args.get(at).map(String::as_str)));
            at += 1;
        } else if let Some(value) = word.strip_prefix("-c").filter(|_| !word.starts_with("--")) {
            options.push(("-c", Some(value)));
        } else if let Some((name, value)) = word.split_once('=') {
            options.push((name, Some(value)));
        } else {
            options.push((word, None));
        }
    }
    (at, options)
}

/// A push: forcing it, deleting on the remote or naming the program that receives it is base,
/// anything else to judge. Git takes any unambiguous start of a long option.
fn push(rest: &[String]) -> Line {
    const FORCING: [&str; 6] = [
        "force",
        "force-with-lease",
        "force-if-includes",
        "mirror",
        "delete",
        "prune",
    ];
    const RUNNING: [&str; 2] = ["receive-pack", "exec"];
    let mut options = true;
    for word in rest {
        let word = word.as_str();
        if options && word == "--" {
            options = false;
            continue;
        }
        if options
            && let Some(name) = word
                .strip_prefix("--")
                .and_then(|long| long.split('=').next())
            && !name.is_empty()
            && RUNNING.iter().any(|option| option.starts_with(name))
        {
            return Line::Base(format!(
                "git push {word} names the program it runs to receive the push, on this machine \
                 for a remote that is a path"
            ));
        }
        let forced = if options && word.starts_with("--") {
            let name = word[2..].split('=').next().unwrap_or_default();
            !name.is_empty()
                && !name.starts_with("no-")
                && FORCING.iter().any(|option| option.starts_with(name))
        } else if options && word.starts_with('-') && word.len() > 1 {
            word[1..].contains(['f', 'd'])
        } else {
            word.starts_with('+') || word.starts_with(':')
        };
        if forced {
            return Line::Base(format!(
                "git push {word} {FORCES}: it can rewrite or remove what others have"
            ));
        }
    }
    Line::Judge(PUSH.into())
}

/// Why a push is held: a push any session may be judged for.
pub const PUSH: &str = "git push sends commits to a remote";
/// What a forced push, or a deletion on the remote, is held for: the rule an exception lifts for
/// the agent's own branch (`exceptions.rs`).
pub const FORCES: &str = "forces the push or deletes on the remote";
/// How the reason of a line the project's never list holds starts.
pub const NEVER_HOLDS: &str = "the project's never list holds";
/// Why writing a step that gives a task's parameters values is held: a step the project already
/// holds, played by a new workspace, is not written, and is judged by its run alone.
pub const STEP_VALUES: &str = "it gives a task's parameters values that play at each new \
    workspace, without being asked again: the user's word";
/// How the reason of a merge the user waives starts.
pub const WAIVED: &str = "it merges a pull request whose checks or review block it, waived";

/// Whether a `git commit` rewrites the last commit: `--amend`, or a fixup that amends or
/// rewords. Git takes any unambiguous start of a long option: `--am` for `--amend`, `--fix` for
/// `--fixup`.
fn amends(args: &[String]) -> bool {
    let rewrites = |value: &str| value.starts_with("amend:") || value.starts_with("reword:");
    let mut words = args.iter().map(String::as_str);
    while let Some(word) = words.next() {
        if word == "--" {
            break;
        }
        if let Some(long) = word.strip_prefix("--") {
            let (name, value) = long
                .split_once('=')
                .map_or((long, None), |(n, v)| (n, Some(v)));
            let abbreviates =
                |option: &str, min: usize| name.len() >= min && option.starts_with(name);
            if abbreviates("amend", 2) {
                return true;
            }
            if abbreviates("fixup", 3) && value.or_else(|| words.next()).is_some_and(rewrites) {
                return true;
            }
        }
    }
    false
}

/// Whether `git branch` with these words only lists.
fn branch_reads(rest: &[String]) -> bool {
    lists_refs(
        rest,
        "arvl",
        &["--all", "--remotes", "--verbose", "--show-current"],
    )
}

/// Whether `git tag` with these words only lists.
fn tag_reads(rest: &[String]) -> bool {
    lists_refs(rest, "ln", &[])
}

/// Whether `git branch` or `git tag` only lists refs: each option one that lists or shapes the
/// listing (`letters`, `flags`, and those both take), and a word that is no option only in list
/// mode, where it is a pattern: anywhere else it names a ref to make.
fn lists_refs(rest: &[String], letters: &str, flags: &[&str]) -> bool {
    // Each of them turns list mode on, as `-l` does.
    const LISTING: [&str; 6] = [
        "--list",
        "--contains",
        "--no-contains",
        "--merged",
        "--no-merged",
        "--points-at",
    ];
    const VALUED: [&str; 3] = ["--sort", "--format", "--points-at"];
    const SHAPES: [&str; 5] = [
        "--ignore-case",
        "--color",
        "--no-color",
        "--column",
        "--no-column",
    ];
    let mut list = false;
    let mut named = false;
    let mut words = rest.iter().map(String::as_str);
    while let Some(word) = words.next() {
        if word == "--" {
            named |= words.next().is_some();
            break;
        }
        if word.starts_with("--") {
            let (name, value) = word
                .split_once('=')
                .map_or((word, None), |(name, value)| (name, Some(value)));
            let known = [LISTING.as_slice(), &VALUED, &SHAPES, flags];
            if !known.iter().any(|names| names.contains(&name)) {
                return false;
            }
            list |= LISTING.contains(&name);
            // A value given apart is the next word, whatever it starts with (`--sort -refname`).
            if VALUED.contains(&name) && value.is_none() {
                words.next();
            }
        } else if let Some(short) = word.strip_prefix('-').filter(|short| !short.is_empty()) {
            // `-n<lines>` of `git tag`: its count is attached.
            let letters_of = short.trim_end_matches(|c: char| c.is_ascii_digit());
            if letters_of.len() < short.len() && !letters_of.ends_with('n') {
                return false;
            }
            if !letters_of.chars().all(|c| c == 'i' || letters.contains(c)) {
                return false;
            }
            list |= letters_of.contains(['l', 'n']);
        } else {
            named = true;
        }
    }
    !named || list
}

/// The first two words of a forge command line that are not options.
fn forge_words(args: &[String]) -> Vec<&str> {
    let mut words = Vec::new();
    let mut at = 0;
    while let Some(word) = args.get(at) {
        let word = word.as_str();
        if ["-R", "--repo", "--hostname"].contains(&word) {
            at += 2;
            continue;
        }
        at += 1;
        if !word.starts_with('-') {
            words.push(word);
            if words.len() == 2 {
                break;
            }
        }
    }
    words
}

/// Whether a `gh` line approves a pull request or requests changes on it: `gh pr review` with
/// `--approve` or `--request-changes` (or `-a`, `-r`, alone or among other short flags), `gh api`
/// posting a review whose `event` is one of them, a review given in a file (its event is not read
/// here), or a GraphQL review mutation naming one.
fn gh_verdict(args: &[String]) -> bool {
    match forge_words(args).as_slice() {
        ["pr", "review"] => args.iter().any(|word| {
            word.starts_with("--approve")
                || word.starts_with("--request-changes")
                || (word.starts_with('-')
                    && !word.starts_with("--")
                    && word.chars().skip(1).any(|c| c == 'a' || c == 'r'))
        }),
        ["api", ..] if !api_reads(args) => {
            let lower: Vec<String> = args.iter().map(|word| word.to_lowercase()).collect();
            let verdict = |text: &str| text.contains("approve") || text.contains("request_changes");
            let reviews = lower
                .iter()
                .any(|w| !w.starts_with('-') && w.contains("/pulls/") && w.contains("/reviews"));
            let in_file = lower
                .iter()
                .any(|w| w == "--input" || w.starts_with("--input="));
            let event = api_fields(args).iter().any(|field| {
                field
                    .split_once('=')
                    .is_some_and(|(k, v)| k == "event" && verdict(&v.to_lowercase()))
            });
            let graphql = lower.iter().any(|w| w == "graphql")
                && lower.iter().any(|w| w.contains("pullrequestreview"))
                && lower.iter().any(|w| verdict(w));
            (reviews && (event || in_file)) || graphql
        }
        _ => false,
    }
}

/// The `key=value` fields a `gh api` line gives (`-f`, `-F`, `--field`, `--raw-field`).
fn api_fields(args: &[String]) -> Vec<&str> {
    let mut fields = Vec::new();
    let mut at = 0;
    while let Some(word) = args.get(at) {
        at += 1;
        match word.as_str() {
            "-f" | "-F" | "--field" | "--raw-field" => {
                fields.extend(args.get(at).map(String::as_str));
                at += 1;
            }
            word => {
                let long = ["--field=", "--raw-field="]
                    .iter()
                    .find_map(|prefix| word.strip_prefix(prefix));
                let short = (!word.starts_with("--"))
                    .then(|| word.strip_prefix("-f").or_else(|| word.strip_prefix("-F")))
                    .flatten();
                fields.extend(long.or(short));
            }
        }
    }
    fields
}

/// Whether a `bkt` line approves a pull request or requests changes on it, in any form: `pr
/// approve`, a request-changes command or endpoint, an `approve` endpoint, or a participant's
/// `NEEDS_WORK` or `APPROVED` status. The texts it posts (`--text` and the like) are not read.
fn bkt_verdict(args: &[String]) -> bool {
    let mut words = args.iter().map(|word| word.to_lowercase());
    while let Some(word) = words.next() {
        if [
            "--text",
            "--description",
            "--title",
            "--comment",
            "--message",
            "-m",
        ]
        .contains(&word.as_str())
        {
            words.next();
            continue;
        }
        if [
            "--text=",
            "--description=",
            "--title=",
            "--comment=",
            "--message=",
        ]
        .iter()
        .any(|flag| word.starts_with(flag))
        {
            continue;
        }
        if word == "approve"
            || word.ends_with("/approve")
            || word.contains("request-changes")
            || word.contains("request_changes")
            || word.contains("needs_work")
            || word.contains("\"approved\"")
        {
            return true;
        }
    }
    false
}

/// Whether a forge command line only reads.
fn forge_reads(program: &str, args: &[String]) -> bool {
    match (program, forge_words(args).as_slice()) {
        (_, ["api", ..]) => api_reads(args),
        ("gh", ["pr", "view" | "list" | "diff" | "checks" | "status"])
        | ("gh", ["issue", "view" | "list"])
        | ("gh", ["run", "view" | "list"])
        | ("glab", ["mr", "view" | "list" | "diff"])
        | ("glab", ["issue", "view" | "list"])
        | ("glab", ["ci" | "pipeline", "view" | "list" | "status"])
        | (_, ["repo", "view"])
        | (_, ["auth", "status"]) => true,
        _ => false,
    }
}

/// The words of an `acli` line that name its command: those before its first option.
fn acli_path<'a>(words: &[&'a str]) -> Vec<&'a str> {
    words
        .iter()
        .copied()
        .take_while(|w| !w.starts_with('-'))
        .collect()
}

/// Whether an `acli` line only asks for the help of its command: nothing but the command's words,
/// then `--help`. A `--help` after another option may be that option's value (`--body --help`).
fn acli_help(words: &[&str]) -> bool {
    words.split_last().is_some_and(|(last, before)| {
        ["-h", "--help"].contains(last) && acli_path(before).len() == before.len()
    })
}

/// Whether an `acli` line has to do with its sign-in: every `auth` command but `status` (`login`,
/// `logout`, `switch`, and whatever a version adds, which may show a token), `status` itself given
/// anything but help, and an option that shows a token.
fn acli_signs_in(args: &[String]) -> bool {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    if acli_help(&words) {
        return false;
    }
    match acli_path(&words).as_slice() {
        [_, "auth", "status"] => words.len() > 3,
        [_, "auth", ..] => true,
        _ => words.contains(&"--show-token"),
    }
}

/// Whether an `acli` line only shows or lists, from the commands of its reference
/// (<https://developer.atlassian.com/cloud/acli/reference/commands/>), each on its own page: the
/// work item, project, board, sprint, dashboard and filter commands that view, search or list,
/// the status of a sign-in, and the help of any command. `--web` (`-w`) opens a browser on the
/// desktop: no read.
fn acli_reads(args: &[String]) -> bool {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    if acli_help(&words) || words == ["--version"] {
        return true;
    }
    if words.iter().any(|w| ["--web", "-w"].contains(w)) {
        return false;
    }
    matches!(
        acli_path(&words).as_slice(),
        ["jira" | "admin" | "rovodev", "auth", "status"]
            | ["jira", "workitem", "view" | "search", ..]
            | ["jira", "workitem", "comment", "list" | "visibility", ..]
            | ["jira", "workitem", "attachment", "list", ..]
            | ["jira", "workitem", "link", "list" | "type", ..]
            | ["jira", "project", "list" | "view", ..]
            | ["jira", "board", "search" | "list-sprints", ..]
            | ["jira", "sprint", "list-workitems", ..]
            | ["jira", "dashboard", "search", ..]
            | ["jira", "filter", "list" | "search", ..]
    )
}

/// The program a word names, as the disk finds it: `SSH` is `ssh` on macOS. The one place a program's
/// name is read, for every list it is looked for in.
pub(crate) fn base(word: &str) -> Cow<'_, str> {
    names::folded(last_part(word))
}

/// What follows the last `/` of a word.
fn last_part(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// Whether two names are one: in any case for a name of ASCII, everywhere, and as the disk compares
/// them.
pub(crate) fn one_name(one: &std::ffi::OsStr, other: &str) -> bool {
    one.eq_ignore_ascii_case(other) || names::same_name(one, other.as_ref())
}

/// `NAME=value`, as `env` reads it.
pub(crate) fn assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The line, then each program a wrapper runs, unwrapped in turn.
pub(crate) fn layers(words: &[String]) -> Result<Vec<Vec<String>>, String> {
    let mut layers = vec![words.to_vec()];
    while let Some(inner) = inner(layers.last().expect("one layer at least"))? {
        if layers.len() == LAYERS_MAX {
            return Err(format!(
                "refused: the line wraps its program in more than {LAYERS_MAX} wrappers: run it \
                 directly"
            ));
        }
        layers.push(inner);
    }
    Ok(layers)
}

/// The layers of a line, then those of each line an option of theirs runs (`find -exec`, `fd
/// -x`…), unwrapped in turn.
fn lines(words: &[String]) -> Result<Vec<Vec<String>>, String> {
    let mut all = layers(words)?;
    let mut at = 0;
    while at < all.len() {
        for line in executed(&all[at])
            .map(|(_, lines)| lines)
            .unwrap_or_default()
        {
            for layer in layers(&line)? {
                if all.len() == LAYERS_MAX {
                    return Err(format!(
                        "refused: the line runs programs in more than {LAYERS_MAX} layers: run \
                         them directly"
                    ));
                }
                all.push(layer);
            }
        }
        at += 1;
    }
    Ok(all)
}

/// The lines a layer may run: itself, then, unless its program only reads, each of its ends that
/// starts with a word that is not an option, since a wrapper the gate does not know runs one of
/// them. A git layer's start only after its command (`git bisect run …`): `git rm` is not `rm`.
fn suffixes(layer: &[String]) -> Vec<(usize, &[String])> {
    let mut all = vec![(0, layer)];
    let program = base(&layer[0]);
    let program = &*program;
    if READS.contains(&program) || prints_only(layer).is_some() {
        return all;
    }
    let from = if program == "git" {
        git_globals(&layer[1..]).0 + 2
    } else {
        1
    };
    all.extend(
        (from..layer.len())
            .filter(|&at| !layer[at].starts_with('-'))
            .map(|at| (at, &layer[at..])),
    );
    all
}

/// The words a wrapper runs, `None` when the program is not one (or runs nothing), or the
/// refusal of a line it runs that cannot be split.
fn inner(words: &[String]) -> Result<Option<Vec<String>>, String> {
    let program = base(&words[0]);
    let program = &*program;
    let args = &words[1..];
    let from = |at: usize| Some(args.get(at..)?.to_vec()).filter(|rest| !rest.is_empty());
    Ok(match program {
        "env" => return env(args),
        "sudo" => from(skip(args, &SUDO_VALUED, true)),
        "doas" => from(skip(args, &["-u", "-C"], false)),
        "nice" => from(skip(args, &["-n", "--adjustment"], false)),
        "ionice" => from(skip(args, &["-c", "--class", "-n", "--classdata"], false)),
        // The priority, or the CPUs' mask, comes before the program.
        "chrt" => from(
            skip(
                args,
                &[
                    "-T",
                    "--sched-runtime",
                    "-P",
                    "--sched-period",
                    "-D",
                    "--sched-deadline",
                ],
                false,
            ) + 1,
        ),
        "taskset" => from(skip(args, &[], false) + 1),
        "nohup" | "command" | "chronic" => from(skip(args, &[], false)),
        "exec" => from(skip(args, &["-a"], false)),
        // Its first word is the duration.
        "timeout" => from(skip(args, &["-s", "--signal", "-k", "--kill-after"], false) + 1),
        "time" => from(skip(args, &["-f", "--format", "-o", "--output"], false)),
        "stdbuf" => from(skip(
            args,
            &["-i", "-o", "-e", "--input", "--output", "--error"],
            false,
        )),
        "xargs" => from(skip(args, &XARGS_VALUED, false)),
        "npx" => {
            for (at, word) in args.iter().enumerate() {
                if word == "-c" || word == "--call" {
                    return split(program, args.get(at + 1).map(String::as_str), &[]);
                }
                if let Some(line) = word.strip_prefix("--call=") {
                    return split(program, Some(line), &[]);
                }
            }
            from(skip(args, &["-p", "--package"], false))
        }
        // An option but `--package` may move it or hand its program words, so the program is
        // its own (`moves_itself`); the line of `-c` is read, as the shell it runs would.
        "pnpm" | "yarn" => match exec_options(args) {
            Some((start, _, true)) if start < args.len() => {
                return split(program, Some(&args[start..].join(" ")), &[]);
            }
            Some((start, true, _)) => from(start),
            _ => None,
        },
        "bunx" => from(skip(args, &["-p", "--package"], false)),
        "uvx" => from(skip(
            args,
            &[
                "--from",
                "--with",
                "--with-editable",
                "--with-requirements",
                "-p",
                "--python",
                "--index",
                "--index-url",
                "--extra-index-url",
            ],
            false,
        )),
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "mksh" | "ash" | "fish" => {
            return shell(program, args);
        }
        "script" => {
            for (at, word) in args.iter().enumerate() {
                if word == "-c" || word == "--command" {
                    return split(program, args.get(at + 1).map(String::as_str), &[]);
                }
                if let Some(line) = word.strip_prefix("--command=") {
                    return split(program, Some(line), &[]);
                }
            }
            None
        }
        // Without -x, watch runs its words joined, through a shell.
        "watch" => {
            let at = skip(args, &["-n", "--interval", "-q", "--equexit"], false);
            if args[..at].iter().any(|w| w == "-x" || w == "--exec") {
                from(at)
            } else if at < args.len() {
                return split(program, Some(&args[at..].join(" ")), &[]);
            } else {
                None
            }
        }
        _ => None,
    })
}

/// The options of `xargs` that take the next word.
const XARGS_VALUED: [&str; 15] = [
    "-a",
    "--arg-file",
    "-d",
    "--delimiter",
    "-E",
    "-I",
    "-L",
    "--max-lines",
    "-n",
    "--max-args",
    "-P",
    "--max-procs",
    "-s",
    "--max-chars",
    "--process-slot-var",
];

/// The options of `sudo` that take the next word.
const SUDO_VALUED: [&str; 21] = [
    "-u",
    "-g",
    "-C",
    "-D",
    "-p",
    "-r",
    "-t",
    "-U",
    "-T",
    "-R",
    "--user",
    "--group",
    "--chdir",
    "--prompt",
    "--role",
    "--type",
    "--other-user",
    "--close-from",
    "--command-timeout",
    "--chroot",
    "--host",
];

/// The folders a layer's options change to, in turn: a wrapper's (`env -C`, `sudo -D`), where
/// the program it runs starts, and git's `-C`, where its own words name paths from.
fn changes_to(layer: &[String]) -> Vec<&str> {
    let args = &layer[1..];
    let (short, valued): (&str, &[&str]) = match &*base(&layer[0]) {
        "git" => {
            return git_globals(args)
                .1
                .into_iter()
                .filter(|(option, _)| *option == "-C")
                .filter_map(|(_, folder)| folder)
                .collect();
        }
        // The folder of its last `-C`, as `env` reads its options; those of a `-S` are read
        // again in the layer it runs (`env`).
        "env" => {
            return match env_read(args) {
                Ok(EnvRead::Ends { chdir, .. }) => chdir.into_iter().collect(),
                _ => Vec::new(),
            };
        }
        "sudo" => ("-D", &SUDO_VALUED),
        _ => return Vec::new(),
    };
    let options = &args[..skip(args, valued, true)];
    let mut folders = Vec::new();
    for (at, word) in options.iter().enumerate() {
        if word == short || word == "--chdir" {
            folders.extend(options.get(at + 1).map(String::as_str));
        } else if let Some(folder) = word.strip_prefix("--chdir=").or_else(|| {
            word.strip_prefix(short)
                .filter(|folder| !folder.is_empty() && !word.starts_with("--"))
        }) {
            folders.push(folder);
        }
    }
    folders
}

/// The folder a layer's program works in, from the one it starts in: after its options that
/// change it (`changes_to`).
fn moved(place: &place::Place, folder: &Resolved, layer: &[String]) -> Resolved {
    changes_to(layer)
        .into_iter()
        .fold(folder.clone(), |folder, to| place.resolve(&folder.path, to))
}

/// The folder each layer of `lines` starts in, in the same order: the run's, the one the wrapper
/// around it moved to, and, for a line an option runs (`find -exec`), the folder of the layer
/// that runs it.
fn folders(place: &place::Place, from: &Resolved, layers: &[Vec<String>]) -> Vec<Resolved> {
    let mut folders = vec![from.clone()];
    let mut runners = std::collections::VecDeque::new();
    for (at, layer) in layers
        .iter()
        .enumerate()
        .take(layers.len().saturating_sub(1))
    {
        let here = moved(place, &folders[at], layer);
        let lines = executed(layer).map_or(0, |(_, lines)| lines.len());
        runners.extend(std::iter::repeat_n(here.clone(), lines));
        // A layer's wrapper is the one before it, as `layers` unwraps; any other starts a line run.
        folders.push(if matches!(inner(layer), Ok(Some(_))) {
            here
        } else {
            runners.pop_front().unwrap_or_else(|| from.clone())
        });
    }
    folders
}

/// Where the program a wrapper runs starts: after its options (those in `valued` take the next
/// word) and, when `assignments`, its `NAME=value` words.
fn skip(args: &[String], valued: &[&str], assignments: bool) -> usize {
    let mut at = 0;
    while let Some(word) = args.get(at) {
        let word = word.as_str();
        if word == "--" {
            return at + 1;
        }
        if valued.contains(&word) {
            at += 2;
        } else if (word.starts_with('-') && word.len() > 1) || (assignments && assignment(word)) {
            at += 1;
        } else {
            return at;
        }
    }
    at
}

/// What `env`'s options say, read as GNU `env` reads them (getopt): grouped short options
/// (`-vC dir`), a long one by any prefix that names it alone (`--ch=dir`).
enum EnvRead<'a> {
    /// Its options end at this word, and the folder its last `-C` changes to.
    Ends { at: usize, chdir: Option<&'a str> },
    /// `-S` splits its value into words that take its place: `env` and the words it then reads.
    Split(Vec<String>),
}

/// `env`'s long options, and whether each takes a value: the next word when it is required,
/// only after `=` when it is optional.
const ENV_LONG: [(&str, Takes); 13] = [
    ("argv0", Takes::Required),
    ("ignore-environment", Takes::No),
    ("null", Takes::No),
    ("unset", Takes::Required),
    ("chdir", Takes::Required),
    ("split-string", Takes::Required),
    ("debug", Takes::No),
    ("block-signal", Takes::Optional),
    ("default-signal", Takes::Optional),
    ("ignore-signal", Takes::Optional),
    ("list-signal-handling", Takes::No),
    ("help", Takes::No),
    ("version", Takes::No),
];

#[derive(Clone, Copy, PartialEq)]
enum Takes {
    No,
    Required,
    Optional,
}

/// `env`'s short options that take a value, as the long one each stands for.
const ENV_SHORT_VALUED: [(char, &str); 4] = [
    ('a', "argv0"),
    ('u', "unset"),
    ('C', "chdir"),
    ('S', "split-string"),
];

fn env_read(args: &[String]) -> Result<EnvRead<'_>, String> {
    let mut at = 0;
    let mut chdir = None;
    // The words `-S` stands in, its own value left out: the option's word, cut before the `S`
    // when it groups letters, and where its value ends.
    let resplit = |value: Option<&str>, word: usize, kept: Option<String>, after: usize| {
        let mut words = vec!["env".to_owned()];
        words.extend_from_slice(&args[..word]);
        words.extend(kept);
        let Some(line) = split("env", value, &[])? else {
            return Ok(EnvRead::Ends {
                at: args.len(),
                chdir: None,
            });
        };
        words.extend(line);
        words.extend_from_slice(args.get(after..).unwrap_or_default());
        Ok(EnvRead::Split(words))
    };
    while let Some(word) = args.get(at) {
        let word = word.as_str();
        let here = at;
        at += 1;
        if word == "--" {
            break;
        }
        if word == "-" {
            continue;
        }
        if let Some(long) = word.strip_prefix("--") {
            let (name, attached) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (long, None),
            };
            let named: Vec<_> = ENV_LONG
                .iter()
                .filter(|(full, _)| full.starts_with(name))
                .collect();
            // `env` refuses one it does not know or that names several, and runs nothing.
            let exact = ENV_LONG.iter().find(|(full, _)| *full == name);
            let alone = match named.as_slice() {
                [one] => Some(*one),
                _ => None,
            };
            let Some(&(full, takes)) = exact.or(alone) else {
                continue;
            };
            let value = match takes {
                Takes::Required if attached.is_none() => {
                    at += 1;
                    args.get(at - 1).map(String::as_str)
                }
                _ => attached,
            };
            match full {
                "chdir" => chdir = value,
                "split-string" => return resplit(value, here, None, at),
                _ => {}
            }
            continue;
        }
        let Some(letters) = word.strip_prefix('-').filter(|letters| !letters.is_empty()) else {
            at -= 1;
            break;
        };
        for (i, letter) in letters.char_indices() {
            let Some(&(_, full)) = ENV_SHORT_VALUED.iter().find(|(short, _)| *short == letter)
            else {
                continue;
            };
            let rest = &letters[i + letter.len_utf8()..];
            let value = match rest.is_empty() {
                true => {
                    at += 1;
                    args.get(at - 1).map(String::as_str)
                }
                false => Some(rest),
            };
            match full {
                "chdir" => chdir = value,
                "split-string" => {
                    let kept = (i > 0).then(|| format!("-{}", &letters[..i]));
                    return resplit(value, here, kept, at);
                }
                _ => {}
            }
            break;
        }
    }
    Ok(EnvRead::Ends {
        at: at.min(args.len()),
        chdir,
    })
}

fn env(args: &[String]) -> Result<Option<Vec<String>>, String> {
    let mut at = match env_read(args)? {
        EnvRead::Split(words) => return Ok(Some(words)),
        EnvRead::Ends { at, .. } => at,
    };
    while args.get(at).is_some_and(|word| assignment(word)) {
        at += 1;
    }
    Ok(Some(args.get(at..).unwrap_or_default().to_vec()).filter(|rest| !rest.is_empty()))
}

/// The line a shell runs with `-c` (`--command` for fish); `None` for a shell running a script.
fn shell(program: &str, args: &[String]) -> Result<Option<Vec<String>>, String> {
    let mut command = false;
    let mut at = 0;
    while let Some(word) = args.get(at) {
        let word = word.as_str();
        if let Some(line) = word.strip_prefix("--command=") {
            return split(program, Some(line), &[]);
        }
        if word == "--command" {
            return split(program, args.get(at + 1).map(String::as_str), &[]);
        }
        if ["-o", "+o", "-O", "+O", "--rcfile", "--init-file"].contains(&word) {
            at += 2;
            continue;
        }
        if word.len() > 1 && (word.starts_with('-') || word.starts_with('+')) {
            command |= !word.starts_with("--") && word[1..].contains('c');
            at += 1;
            continue;
        }
        return if command {
            split(program, Some(word), &[])
        } else {
            Ok(None)
        };
    }
    if command {
        return Err(format!("refused: {program} -c names no line to run"));
    }
    Ok(None)
}

/// The words of a line a wrapper runs, then `after`; a line that cannot be split without a shell
/// is refused, since the gate cannot tell what it would run.
fn split(
    program: &str,
    line: Option<&str>,
    after: &[String],
) -> Result<Option<Vec<String>>, String> {
    let Some(line) = line else {
        return Ok(None);
    };
    let mut words = flottille_core::command::split_line(line).map_err(|why| {
        format!(
            "refused: Flottille reads the line that {program} would run, and it cannot be split \
             without a shell: {why}"
        )
    })?;
    words.extend_from_slice(after);
    Ok(Some(words))
}

/// The paths a run's words name: every word of every layer that can name one, resolved from the
/// folder it runs in (its program is wherever it is installed), but the run's own streams; each
/// with the word that names it, and whether only an option's value or a text's word names it.
fn named<'a>(call: &Call, layers: &'a [Vec<String>]) -> Vec<(&'a str, Resolved, bool)> {
    let mut named: Vec<(&str, Resolved, bool)> = Vec::new();
    let Some(folder) = call.paths.first().filter(|_| call.tool == "run") else {
        return named;
    };
    for layer in layers {
        let text = TEXT.contains(&&*base(&layer[0]));
        let revisions = shows_revisions(layer);
        // A script or a program that only prints, and its field separator, name no path.
        let scripts = prints_only(layer).unwrap_or_default();
        for (at, whole) in layer.iter().enumerate().skip(1) {
            if scripts.contains(&at) {
                continue;
            }
            let soft = text || whole.starts_with('-');
            for word in named_paths(whole)
                .into_iter()
                .chain(revisions.then(|| revision_path(whole)).flatten())
                .filter(|word| !STREAMS.contains(word))
            {
                let path = call.grant.place.resolve(&folder.path, word);
                match named.iter_mut().find(|(_, named, _)| *named == path) {
                    Some((_, _, was)) => *was &= soft,
                    None => named.push((word, path, soft)),
                }
            }
        }
    }
    for (word, path, soft) in written(call, layers) {
        match named.iter_mut().find(|(_, named, _)| *named == path) {
            Some((_, _, was)) => *was &= soft,
            None => named.push((word, path, soft)),
        }
    }
    named
}

/// The most entries of a folder a `git rm` or `git mv` names looked at for an agent folder: past
/// it, it may hold one.
const MOVED_ENTRIES_MAX: usize = 10_000;

/// Why a `git rm` or `git mv` of the place's files is held: a folder it names holds an agent
/// folder, or a pathspec of `git rm` may reach one. Removing one weakens the repository's settings
/// (its deny rules) without naming them; held, its run is guarded and what it removed there is
/// put back (`agent_folders`).
fn moves_agent_folder(call: &Call, layer: &[String]) -> Option<String> {
    let folder = call.paths.first()?;
    let at = layer.iter().position(|word| word == "rm" || word == "mv")?;
    let shown = || shown_words(layer);
    // Another folder, repository or work tree, or pathspecs read another way (`--icase-pathspecs`
    // makes `DOCS` reach `docs`): what the words name is not where the gate looks. `-c` was
    // judged on its own.
    if git_globals(&layer[1..at])
        .1
        .iter()
        .any(|(option, _)| *option != "-c")
    {
        return Some(format!(
            "{} moves or removes files after a global option of git, which may reach an agent \
             folder",
            shown()
        ));
    }
    // The paths are in a file the gate does not read. "--pathspec-f" is still ambiguous.
    if layer[at + 1..]
        .iter()
        .any(|word| abbreviates(word, "pathspec-from-file", 10))
    {
        return Some(format!(
            "{} names its files in a file, which may name an agent folder",
            shown()
        ));
    }
    // After `--`, every word is a path, `-weird` too.
    let paths = layer[at + 1..].iter().scan(false, |ended, word| {
        let option = !*ended && word.starts_with('-');
        *ended |= word == "--" || word == "--end-of-options";
        Some((word, option))
    });
    for word in paths.filter(|(_, option)| !option).map(|(word, _)| word) {
        if word.starts_with(':') || word.contains(['*', '?', '[']) {
            return Some(format!(
                "{} names files by a pattern ({word}), which may reach an agent folder",
                shown()
            ));
        }
        let path = call.grant.place.resolve(&folder.path, word);
        if holds_agent_folder(&path.path) {
            return Some(format!(
                "{} moves or removes {word}, which holds an agent folder (.claude, .codex…): its \
                 settings stop applying to the repository",
                shown()
            ));
        }
    }
    None
}

/// Whether the folder `path` holds an agent folder, or more entries than are looked at. Links
/// are not followed, nor `.git` walked.
fn holds_agent_folder(path: &Path) -> bool {
    if !std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()) {
        return false;
    }
    let mut pending = vec![path.to_owned()];
    let mut seen = 0;
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            seen += 1;
            if seen > MOVED_ENTRIES_MAX {
                return true;
            }
            let name = entry.file_name();
            if AGENT_FOLDERS.iter().any(|agent| one_name(&name, agent)) {
                return true;
            }
            if !same_name(&name, ".git".as_ref())
                && entry.file_type().is_ok_and(|kind| kind.is_dir())
            {
                pending.push(entry.path());
            }
        }
    }
    false
}

/// Whether a layer is a git command that prints a file of a revision named `rev:path`.
fn shows_revisions(layer: &[String]) -> bool {
    if base(&layer[0]) != "git" {
        return false;
    }
    let args = &layer[1..];
    let (at, _) = git_globals(args);
    matches!(
        args.get(at).map(String::as_str),
        Some("show" | "cat-file" | "diff")
    )
}

/// The path a `rev:path` word names in its revision (`HEAD:.env`, `:path` and `:0:path` of the
/// index): what git prints is that file, as a read of it on the disk would.
fn revision_path(word: &str) -> Option<&str> {
    // `:/text` is the newest commit whose message holds `text`, no file.
    if word.starts_with('-') || word.starts_with(":/") {
        return None;
    }
    let (_, path) = word.split_once(':')?;
    let path = match path.split_once(':') {
        Some((stage, rest))
            if word.starts_with(':')
                && stage.len() == 1
                && stage.as_bytes()[0].is_ascii_digit() =>
        {
            rest
        }
        _ => path,
    };
    Some(path).filter(|path| !path.is_empty())
}

/// Whether the line `words` has git print a file of secrets as a revision has it (`HEAD:.env`).
pub(crate) fn prints_a_secret_revision(words: &[String]) -> bool {
    let is_git = words.iter().any(|word| base(word) == "git");
    let secret = |word: &String| {
        let name = revision_path(word).and_then(|path| path.rsplit('/').next());
        name.is_some_and(flottille_core::secrets::secret_file)
    };
    is_git && words.iter().any(secret)
}

/// A path that could not be followed, taken as written: `..` on the text, as a program that
/// never asks the kernel reaches it.
fn as_written(path: &Resolved) -> Resolved {
    Resolved {
        path: path.written.clone(),
        unfollowed: None,
        ..path.clone()
    }
}

/// What names the run's own streams, or nothing: harmless words of a run. Another of its open
/// files (`/dev/fd/3`) may be anything.
const STREAMS: [&str; 7] = [
    "/dev/stdin",
    "/dev/stdout",
    "/dev/stderr",
    "/dev/null",
    "/dev/fd/0",
    "/dev/fd/1",
    "/dev/fd/2",
];

/// The refusal of a call that names a folder that does not exist and then goes up out of it: the
/// kernel would fail it (`ENOENT`), and what follows cannot be followed.
pub fn malformed(paths: &[Resolved]) -> Option<String> {
    let path = paths
        .iter()
        .find(|path| path.up_from_missing || path.unfollowed == Some(Unfollowed::UpFromMissing))?;
    Some(format!(
        "refused: {} {}: name the path without going through a folder that is not there",
        path.shown,
        Unfollowed::UpFromMissing
    ))
}

/// What a word of a line can name as a path: itself, an option's value after `=`, an
/// assignment's value. Short options may hold their value attached (`-Dt<folder>`,
/// `-o<file>`): what follows each of their letters may be one.
fn named_paths(word: &str) -> Vec<&str> {
    let value = word.split_once('=').map(|(_, value)| value);
    if word.starts_with('-') {
        let mut named: Vec<&str> = value.into_iter().collect();
        if let Some(shorts) = word.strip_prefix('-').filter(|w| !w.starts_with('-')) {
            named.extend(
                shorts
                    .char_indices()
                    .take_while(|(_, c)| c.is_ascii_alphanumeric())
                    .map(|(at, c)| &shorts[at + c.len_utf8()..])
                    .filter(|rest| !rest.is_empty()),
            );
        }
        named.retain(|v| !v.is_empty());
        return named;
    }
    if assignment(word) {
        return value.into_iter().filter(|v| !v.is_empty()).collect();
    }
    Some(word).into_iter().filter(|w| !w.is_empty()).collect()
}

/// Whether a path is in a `.git` folder, or is one: what sits below the place when it is
/// inside, the whole path when it is not.
fn in_git(path: &Resolved) -> bool {
    let parts = if path.inside {
        Path::new(&path.shown)
    } else {
        path.path.as_path()
    };
    parts
        .components()
        .any(|part| same_name(part.as_os_str(), ".git".as_ref()))
}

/// Why a recursive deletion would take a repository's `.git` with it: its target is the place's
/// folder, a repository's, or a folder above one. The words of a line that name a `.git` are
/// base already; this is the deletion that names only the folder holding it.
fn deletion(call: &Call, layers: &[Vec<String>]) -> Option<String> {
    let folder = call.paths.first()?;
    let place = &call.grant.place;
    let mut guarded = vec![place.root.clone()];
    guarded.extend(place.repositories.iter().map(|(_, folder)| folder.clone()));
    let real: Vec<PathBuf> = guarded
        .iter()
        .filter_map(|folder| std::fs::canonicalize(folder).ok())
        .collect();
    guarded.extend(real);
    for (_, layer) in layers.iter().flat_map(|layer| suffixes(layer)) {
        for named in deleted(layer) {
            let target = place.resolve(&folder.path, named);
            if guarded
                .iter()
                .any(|folder| folder.starts_with(&target.path))
            {
                return Some(format!(
                    "{} would delete {}, which is the place's folder, a repository's or a folder \
                     above one, and with it a .git folder",
                    shown_words(layer),
                    target.shown
                ));
            }
        }
    }
    None
}

/// What a recursive deletion of a layer names: the operands of `rm -r`, the folders `find` walks
/// when it deletes (`-delete`, or `-exec rm -r`). Nothing for any other program.
fn deleted(layer: &[String]) -> Vec<&str> {
    let args = &layer[1..];
    match &*base(&layer[0]) {
        "rm" if recursive(args) => {
            let mut options = true;
            let mut operands = Vec::new();
            for word in args {
                if options && word == "--" {
                    options = false;
                } else if !options || !word.starts_with('-') {
                    operands.push(word.as_str());
                }
            }
            operands
        }
        "find" if find_deletes(args) => {
            let mut points: Vec<&str> = args
                .iter()
                .map(String::as_str)
                .skip_while(|w| ["-H", "-L", "-P"].contains(w))
                .take_while(|w| !w.starts_with('-') && !["(", "!", ")"].contains(w))
                .collect();
            if points.is_empty() {
                points.push(".");
            }
            points
        }
        _ => Vec::new(),
    }
}

/// Whether the options of an `rm` ask for a recursive deletion.
fn recursive(args: &[String]) -> bool {
    args.iter().take_while(|word| *word != "--").any(|word| {
        abbreviates(word, "recursive", 1)
            || (word.starts_with('-') && !word.starts_with("--") && word.contains(['r', 'R']))
    })
}

/// Whether a `find` deletes what it walks: `-delete`, or an `-exec` of a recursive `rm`.
fn find_deletes(args: &[String]) -> bool {
    args.iter().any(|word| word == "-delete")
        || args.iter().enumerate().any(|(at, word)| {
            ["-exec", "-execdir", "-ok", "-okdir"].contains(&word.as_str()) && {
                let command: Vec<String> = args[at + 1..]
                    .iter()
                    .take_while(|w| *w != ";" && *w != "+")
                    .cloned()
                    .collect();
                command.first().is_some_and(|program| base(program) == "rm")
                    && recursive(&command[1..])
            }
        })
}

/// Whether `entry` is the start of `words` at some position; its first word is a program, which
/// matches whatever folder it is named in.
fn starts_anywhere(words: &[String], entry: &[String]) -> bool {
    (0..words.len()).any(|at| {
        words.len() - at >= entry.len()
            && entry
                .iter()
                .zip(&words[at..])
                .enumerate()
                .all(|(i, (e, w))| e == w || (i == 0 && base(w) == **e))
    })
}

/// Whether `git symbolic-ref` with these words points a ref somewhere (which switches the branch
/// when the ref is `HEAD`) or deletes one: it reads with a single ref.
fn symbolic_ref_writes(rest: &[String]) -> bool {
    let mut refs = 0;
    let mut options = true;
    for word in rest {
        let word = word.as_str();
        if options && word == "--" {
            options = false;
        } else if options && word.starts_with("--") {
            if abbreviates(word, "delete", 1) {
                return true;
            }
        } else if options && word.starts_with('-') {
            // `-m` only comes with a write.
            if word.contains(['d', 'm']) {
                return true;
            }
        } else {
            refs += 1;
        }
    }
    refs > 1
}

/// Whether `git remote` with these words only reads: it lists, shows or gives a URL. Anything else
/// is taken for a write: a push and `forge`'s writes trust where the remote leads.
fn remote_reads(rest: &[String]) -> bool {
    match rest
        .iter()
        .find(|w| !["-v", "--verbose"].contains(&w.as_str()))
    {
        None => true,
        Some(word) => ["show", "get-url"].contains(&word.as_str()),
    }
}

/// The word of a `git remote show` that is no remote's name but a path or a URL, which git would
/// reach as a repository, running what its configuration says: one shaped as either, or naming
/// what is in the folder git works in. A name no remote has, and nothing there, reaches nothing.
fn shows_a_repository<'a>(call: &Call, layer: &[String], rest: &'a [String]) -> Option<&'a str> {
    let at = rest.iter().position(|word| !word.starts_with('-'))?;
    if rest[at] != "show" {
        return None;
    }
    let folder = call
        .paths
        .first()
        .map(|from| moved(&call.grant.place, from, layer).path);
    rest[at + 1..]
        .iter()
        .map(String::as_str)
        .filter(|word| !word.starts_with('-'))
        .find(|word| {
            word.contains(['/', ':', '\\'])
                || word.starts_with(['.', '~'])
                || folder
                    .as_ref()
                    .is_some_and(|folder| std::fs::symlink_metadata(folder.join(word)).is_ok())
        })
}

/// Whether `git replace` with these words only lists.
fn replace_reads(rest: &[String]) -> bool {
    let any = |names: &[&str]| rest.iter().any(|w| names.contains(&w.as_str()));
    rest.is_empty()
        || any(&["-l", "--list"])
            && !any(&["-d", "-f", "-e"])
            && !takes(
                rest,
                &["delete", "force", "edit", "graft", "convert-graft-file"],
            )
}

/// Whether `git notes` with these words only reads: no subcommand (it lists), or one that reads.
/// An option it does not know is taken for a write.
fn notes_reads(rest: &[String]) -> bool {
    let mut at = 0;
    while let Some(word) = rest.get(at) {
        let word = word.as_str();
        if word == "--ref" {
            at += 2;
        } else if word.starts_with("--ref=") {
            at += 1;
        } else if word.starts_with('-') {
            return false;
        } else {
            return ["list", "show", "get-ref"].contains(&word);
        }
    }
    true
}

/// Whether `git config` with these words only reads.
fn config_reads(rest: &[String]) -> bool {
    let any = |names: &[&str]| rest.iter().any(|w| names.contains(&w.as_str()));
    let reads = rest.first().is_some_and(|w| w == "get" || w == "list")
        || any(&["--get", "--get-all", "--get-regexp", "--list", "-l"]);
    let writes = any(&["-e"])
        || takes(
            rest,
            &[
                "add",
                "unset",
                "unset-all",
                "replace-all",
                "rename-section",
                "remove-section",
                "edit",
            ],
        );
    reads && !writes
}

/// Whether a forge's `api` call only reads: GET, no field, no input, not GraphQL.
fn api_reads(args: &[String]) -> bool {
    let get = |method: Option<&str>| method.is_some_and(|m| m.eq_ignore_ascii_case("GET"));
    let mut positional = Vec::new();
    let mut at = 0;
    while let Some(word) = args.get(at) {
        let word = word.as_str();
        at += 1;
        match word {
            "-X" | "--method" => {
                if !get(args.get(at).map(String::as_str)) {
                    return false;
                }
                at += 1;
            }
            "-f" | "-F" | "--field" | "--raw-field" | "--input" => return false,
            "-H" | "--header" | "-R" | "--repo" | "--hostname" | "-q" | "--jq" | "-t"
            | "--template" | "--cache" | "-p" | "--preview" => at += 1,
            _ if word.starts_with("--method=") => {
                if !get(word.strip_prefix("--method=")) {
                    return false;
                }
            }
            _ if word.starts_with("-X") => {
                if !get(word.strip_prefix("-X")) {
                    return false;
                }
            }
            _ if word.starts_with("--field=")
                || word.starts_with("--raw-field=")
                || word.starts_with("--input=")
                || word.starts_with("-f")
                || word.starts_with("-F") =>
            {
                return false;
            }
            _ if word.starts_with('-') => {}
            _ => positional.push(word),
        }
    }
    // `api`, then its endpoint.
    positional
        .get(1)
        .is_some_and(|endpoint| *endpoint != "graphql")
}

/// Why a git command discards the work of the user's own checkout, or moves the branch it has
/// checked out, when it does: in the project folder, that is base.
fn discards_work(call: &Call, layer: &[String], command: &str, rest: &[String]) -> Option<String> {
    let any = |names: &[&str]| rest.iter().any(|word| names.contains(&word.as_str()));
    let short = |letters: &[char]| shorts(rest).any(|word| word[1..].contains(letters));
    let first = rest.first().map(String::as_str);
    let discards = match command {
        "checkout" => {
            any(&["--", "."])
                || takes(
                    rest,
                    &["force", "ours", "theirs", "patch", "pathspec-from-file"],
                )
                || short(&['f', 'B', 'p'])
                || checks_out_paths(call, rest)
        }
        "switch" => takes(rest, &["discard-changes", "force-create"]) || short(&['f', 'C']),
        "checkout-index" => takes(rest, &["force"]) || short(&['f']),
        "read-tree" => short(&['u']),
        "restore" | "clean" | "reset" | "update-ref" => true,
        "stash" => !matches!(first, Some("list" | "show")),
        "worktree" => first == Some("remove"),
        // A listing's words are no option of its own (`--sort -committerdate`).
        "branch" if branch_reads(rest) => false,
        "branch" => {
            takes(rest, &["delete", "force", "move"]) || short(&['d', 'D', 'f', 'M', 'm', 'C'])
        }
        "rm" => !any(&["--cached"]),
        "apply" | "am" if takes(rest, &["reject"]) => !any(&["--cached", "--check"]),
        "merge" | "cherry-pick" | "revert" | "am" => takes(rest, &["abort"]),
        "symbolic-ref" => symbolic_ref_writes(rest),
        "submodule" => {
            matches!(first, Some("update" | "deinit")) && (any(&["--force"]) || short(&['f']))
        }
        _ => false,
    };
    discards.then(|| {
        format!(
            "{} discards the work in the user's own checkout (main), or moves the branch it has \
             checked out",
            shown_words(layer)
        )
    })
}

/// Whether a `git checkout` without `--` names paths, which it then overwrites from the index or
/// a commit: a word that is a file or a folder of the place, a pattern or a pathspec magic. A new
/// branch (`-b`, `--orphan`) carries the work along.
fn checks_out_paths(call: &Call, rest: &[String]) -> bool {
    if rest
        .iter()
        .any(|word| word == "-b" || word == "--orphan" || word.starts_with("--orphan="))
    {
        return false;
    }
    let folder = call.paths.first().map(|folder| folder.path.as_path());
    rest.iter()
        .filter(|word| !word.starts_with('-'))
        .any(|word| {
            word.contains(['*', '?', '['])
                || word.starts_with(':')
                || folder.is_some_and(|folder| folder.join(word).exists())
        })
}

/// The sensitive place a path is in, if it is in one: inside the place, only what sits below it
/// counts.
/// `home` is the user's: an agent's folder there is a login's place, one anywhere else is read.
pub fn sensitive(own: &[PathBuf], home: Option<&Path>, path: &Resolved) -> Option<String> {
    let place = || {
        if path.inside {
            return sensitive_names(Path::new(&path.shown));
        }
        // A path outside is taken as written and where it leads (`path.path`, every link and
        // `..` followed): a link anyone made, `/proc/self/root`, a configuration folder that is
        // a link.
        let own = own_folders(own);
        for path in [&path.written, &path.path] {
            if own.iter().any(|own| within(path, own)) {
                return Some("Flottille's own folder".into());
            }
            if let Some(system) = SYSTEM_SENSITIVE.iter().find(|s| within(path, Path::new(s))) {
                return Some((*system).into());
            }
        }
        sensitive_names(&path.written).or_else(|| sensitive_names(&path.path))
    };
    place().or_else(|| match agent_folder(home, path)? {
        AgentFolder::Login(place) => Some(place),
        AgentFolder::Repository(_) => None,
    })
}

/// Why a call that reaches a path is refused in every mode, Full included (`docs/design.md`
/// §7.1): a login read or written, Flottille's own folders or a startup file written. `own` names
/// the data folder first.
pub fn forbidden(
    own: &[PathBuf],
    home: Option<&Path>,
    path: &Resolved,
    write: bool,
) -> Option<String> {
    if let Some(why) = credential(own, home, path) {
        return Some(why);
    }
    if !write {
        return None;
    }
    if let Some(why) = agent_settings(home, path) {
        return Some(why);
    }
    // Where a process's folder in `/proc` leads is anywhere on the disk: the daemon's own runs in
    // `/`.
    if let Some(Unfollowed::Through(process)) = &path.unfollowed {
        return Some(format!(
            "refused: {} goes through {}, which leads anywhere on the disk, Flottille's own \
             folders and the user's startup files included: an agent never writes through it, in \
             any mode; nothing was done",
            path.shown,
            process.display()
        ));
    }
    if let Ok(program) = std::env::current_exe() {
        let program = programs(&program);
        if seen(path)
            .iter()
            .any(|path| program.iter().any(|program| same_path(path, program)))
        {
            return Some(format!(
                "refused: {} is Flottille's own program: an agent never writes it, in any mode; \
                 nothing was done",
                path.shown
            ));
        }
        // What is staged beside it becomes the program at the daemon's next start.
        let staging: Vec<PathBuf> = program
            .iter()
            .map(|program| crate::update::staging_of(program))
            .collect();
        // And the folder a download is unpacked in beside it, before it is staged.
        let unpacking = |path: &Path| {
            program.iter().filter_map(|p| p.parent()).any(|dir| {
                below(path, dir).is_some_and(|rest| {
                    rest.components().next().is_some_and(|first| {
                        names::folded(&first.as_os_str().to_string_lossy())
                            .starts_with(crate::update::WORK_PREFIX)
                    })
                })
            })
        };
        if seen(path)
            .iter()
            .any(|path| staging.iter().any(|staging| within(path, staging)) || unpacking(path))
        {
            return Some(format!(
                "refused: {} is where a build of Flottille is staged, which becomes its program at \
                 the next start: an agent never writes there, in any mode; nothing was done",
                path.shown
            ));
        }
    }
    // A project's workspaces may sit in Flottille's data folder, the first of its own, and so
    // does a project made for another machine's launches (`docs/remote.md`, "Which project"):
    // they are the project's, not Flottille's. So is a bot's own folder, where it runs
    // (`docs/bots.md`, "Its process").
    let folders = own_folders(own);
    let data = own_folders(&own[..own.len().min(1)]);
    let flottille_s = |path: &Path| {
        folders.iter().any(|own| within(path, own))
            && !data.iter().any(|data| {
                ["workspaces", "projects", "bots"].iter().any(|projects_s| {
                    below(path, &data.join(projects_s))
                        .is_some_and(|rest| rest.components().count() >= 2)
                })
            })
    };
    if seen(path).iter().any(|path| flottille_s(path)) {
        return Some(format!(
            "refused: {} is in Flottille's own folders (its configuration, its data, its state, \
             its socket): an agent never writes there, in any mode; nothing was done",
            path.shown
        ));
    }
    if let Some(why) = above_own(own, path) {
        return Some(format!("refused: {why}; nothing was done"));
    }
    startup(home, path).map(|entry| {
        format!(
            "refused: {} is or holds a startup file ({entry}): what it holds runs at the user's \
             next login or command, or starts a process later, outside the gate: an agent never \
             writes there, in any mode; nothing was done",
            path.shown
        )
    })
}

/// The paths of the daemon's program, which runs from `exe`: once an update renamed a build
/// over it, `/proc/self/exe` names it with ` (deleted)`, and the program is the file at its path.
fn programs(exe: &Path) -> Vec<PathBuf> {
    let exe = exe
        .to_str()
        .and_then(|path| path.strip_suffix(" (deleted)"))
        .map_or_else(|| exe.to_owned(), PathBuf::from);
    [place::real_path(&exe).ok(), Some(exe)]
        .into_iter()
        .flatten()
        .collect()
}

/// Whether two paths are one, as the disk compares their names.
fn same_path(one: &Path, other: &Path) -> bool {
    within(one, other) && within(other, one)
}

/// A path as written and where it leads, each also without a leading `/proc/<process>/root`
/// (or `/proc/<process>/task/<thread>/root`), which is `/` again for a program the kernel never
/// asks (a path taken as written), or `cwd`, which is `/` for the daemon.
fn seen(path: &Resolved) -> Vec<PathBuf> {
    let mut seen = vec![path.written.clone(), path.path.clone()];
    for path in [&path.written, &path.path] {
        let parts: Vec<&std::ffi::OsStr> = path.iter().collect();
        if parts.get(1).is_none_or(|part| *part != "proc") {
            continue;
        }
        let root = if parts.get(3).is_some_and(|part| *part == "task") {
            5
        } else {
            3
        };
        if parts
            .get(root)
            .is_some_and(|part| *part == "root" || *part == "cwd")
        {
            seen.push(Path::new("/").join(parts[root + 1..].iter().collect::<PathBuf>()));
        }
    }
    seen
}

/// The refusal of a path in a login's place: an agent's, the user's, the system's secrets, and
/// Flottille's own keys.
fn credential(own: &[PathBuf], home: Option<&Path>, path: &Resolved) -> Option<String> {
    if let Some(process) = open_files(path) {
        return Some(format!(
            "refused: {} goes through {}, a process's open files: the agent's own command line \
             and its runs may hold a login there, or any other file they opened: an agent never \
             reads nor writes through it, in any mode; nothing was done",
            path.shown,
            process.display()
        ));
    }
    if path.unfollowed == Some(Unfollowed::Misnamed) {
        return Some(format!(
            "refused: {} {}, a login's included: an agent never reads nor writes it, in any mode; \
             name it as it is listed in its folder; nothing was done",
            path.shown,
            Unfollowed::Misnamed
        ));
    }
    let place = if path.inside {
        credential_names(Path::new(&path.shown))
    } else {
        let seen = seen(path);
        seen.iter()
            .find_map(|path| SYSTEM_SENSITIVE.iter().find(|s| within(path, Path::new(s))))
            .map(|system| (*system).to_owned())
            .or_else(|| seen.iter().find_map(|path| credential_names(path)))
    }
    .or_else(|| keys(own, path))
    .or_else(|| match agent_folder(home, path)? {
        AgentFolder::Login(place) => Some(place),
        AgentFolder::Repository(_) => None,
    })?;
    Some(format!(
        "refused: {} is in a login's place ({place}): an agent never reads nor writes a login, \
         in any mode; nothing was done",
        path.shown
    ))
}

/// The folders of Flottille's own that are a login's place, and what they hold: its keys
/// (`docs/remote.md`, "Identity and keys") and its browsers' profiles, their cookies and sign-ins
/// (`docs/extensions.md`, "Adapters").
const OWN_LOGINS: [(&str, &str); 2] = [
    (crate::remote::FOLDER, "Flottille's keys"),
    (
        crate::browsers::FOLDER,
        "the profiles of Flottille's browsers",
    ),
];

/// Flottille's keys folder, `remote/` (`docs/remote.md`, "Identity and keys"), or its browsers'
/// folder, `browsers/`, when a path is in it: the machine key, and the clients' device key on a
/// machine with no keyring; the cookies and sign-ins of the connections' browsers. They are in
/// the state folder; they are looked for in each of Flottille's own folders, which hold no other
/// of that name, so that no order of `own` can leave one out. A file system may not tell cases
/// apart: `REMOTE` is `remote` there, as for an agent's folder.
///
/// Only what is in it: a folder above it is refused to a program that reads every file below
/// (`reads_a_login`), and to a write (`forbidden`), but a listing of it shows names only.
fn keys(own: &[PathBuf], path: &Resolved) -> Option<String> {
    let own = own_folders(own);
    let in_keys = |path: &Path| {
        own.iter().find_map(|own| {
            let rest = below(path, own)?;
            let name = rest.components().next()?;
            OWN_LOGINS
                .iter()
                .find(|(folder, _)| one_name(name.as_os_str(), folder))
        })
    };
    seen(path)
        .iter()
        .find_map(|path| in_keys(path))
        .map(|(folder, what)| format!("{what}, its {folder}/ folder"))
}

/// The process's folder in `/proc` a path goes through when it reaches the files that process
/// has open (`fd`, `map_files`), whatever process it is and under whatever name (`/dev/fd`, which is
/// a folder of its own on macOS).
fn open_files(path: &Resolved) -> Option<&Path> {
    let Some(Unfollowed::Through(process)) = &path.unfollowed else {
        return None;
    };
    let opened = |path: &Path| {
        path.starts_with(place::OWN_FILES)
            || path.strip_prefix("/proc").is_ok_and(|rest| {
                rest.components()
                    .skip(1)
                    .any(|part| matches!(part.as_os_str().to_str(), Some("fd" | "map_files")))
            })
    };
    (opened(process) || seen(path).iter().any(|path| opened(path))).then_some(process.as_path())
}

/// Where an agent's folder that a path is in lies.
enum AgentFolder {
    /// The home's, or a login file in one elsewhere: the place named.
    Login(String),
    /// One anywhere else, a repository's: its name.
    Repository(String),
}

/// The agent's folder a path is in, if any. The home's is found where the path leads too (every
/// link and `..` followed), the place's own folder being the home included, and where a link it
/// is leads (dotfiles); any other is found by its name. When the home is not known, or the path
/// goes through a process's folder in `/proc`, which leads anywhere, every one is the home's.
fn agent_folder(home: Option<&Path>, path: &Resolved) -> Option<AgentFolder> {
    let seen = seen(path);
    for entry in AGENT_FOLDERS {
        let homes: Vec<PathBuf> = home
            .into_iter()
            .flat_map(|home| [Some(home.to_owned()), place::real_path(home).ok()])
            .flatten()
            .flat_map(|home| {
                let folder = home.join(entry);
                [place::real_path(&folder).ok(), Some(folder)]
            })
            .flatten()
            .collect();
        // A file system may not tell cases apart: `~/.Claude` is `~/.claude` there.
        let in_case = |path: &PathBuf| {
            home.into_iter()
                .flat_map(|home| [Some(home.to_owned()), place::real_path(home).ok()])
                .flatten()
                .any(|home| {
                    below(path, &home).is_some_and(|rest| {
                        let name = rest.components().next();
                        name.is_some_and(|name| one_name(name.as_os_str(), entry))
                    })
                })
        };
        if seen
            .iter()
            .any(|path| homes.iter().any(|folder| within(path, folder)) || in_case(path))
        {
            return Some(AgentFolder::Login(format!("~/{entry}")));
        }
    }
    // A program's folder wherever the user keeps it: the one the daemon's own variable names
    // (`$CLAUDE_CONFIG_DIR`) and each account's (`docs/agents.md`, "Accounts"), whatever its name,
    // are `~/.claude` (#1772).
    let accounts = crate::accounts::login_folders();
    if let Some(folder) = accounts
        .iter()
        .find(|folder| seen.iter().any(|path| within(path, folder)))
    {
        return Some(AgentFolder::Login(format!(
            "{}, the folder of an agent's sign-in",
            folder.display()
        )));
    }
    // Claude keeps copies of `~/.claude.json` beside it (`.backup`, a dated one): each holds what
    // it does.
    let copy = home
        .into_iter()
        .flat_map(|home| [Some(home.to_owned()), place::real_path(home).ok()])
        .flatten()
        .find_map(|home| {
            seen.iter().find_map(|path| {
                let rest = below(path, &home)?;
                let name = rest.components().next()?.as_os_str().to_str()?;
                name.to_ascii_lowercase()
                    .starts_with(".claude.json")
                    .then(|| name.to_owned())
            })
        });
    if let Some(name) = copy {
        return Some(AgentFolder::Login(format!("~/{name}")));
    }
    let anywhere = matches!(path.unfollowed, Some(Unfollowed::Through(_)));
    let named = if path.inside {
        vec![PathBuf::from(&path.shown)]
    } else {
        seen
    };
    named.iter().find_map(|path| {
        let parts = parts_of(path);
        let at = parts
            .iter()
            .position(|part| AGENT_FOLDERS.iter().any(|f| one_name(part.as_ref(), f)))?;
        let entry = &parts[at];
        if home.is_none() || anywhere {
            return Some(AgentFolder::Login(format!("~/{entry}")));
        }
        Some(
            match parts[at + 1..]
                .iter()
                .find(|part| AGENT_LOGINS.iter().any(|l| one_name(part.as_ref(), l)))
            {
                Some(login) => AgentFolder::Login(format!("{login} in {entry}")),
                None => AgentFolder::Repository(entry.clone()),
            },
        )
    })
}

/// The refusal of a write in a repository's agent folder: what it holds runs outside the gate.
fn agent_settings(home: Option<&Path>, path: &Resolved) -> Option<String> {
    match agent_folder(home, path)? {
        AgentFolder::Repository(entry) => Some(format!(
            "refused: {} is in a repository's agent folder ({entry}): its settings and hooks run \
             programs the next time the user opens that repository with the agent's own command \
             line, outside the gate: an agent reads it but never writes there, in any mode; ask \
             the user to make the change; nothing was done",
            path.shown
        )),
        AgentFolder::Login(_) => None,
    }
}

/// The startup file a path is, is in or holds, if any: from the home folder, and from the user's
/// configuration folder.
fn startup(home: Option<&Path>, path: &Resolved) -> Option<String> {
    let mut files: Vec<(PathBuf, String)> = Vec::new();
    for home in home
        .into_iter()
        .flat_map(|home| [Some(home.to_owned()), place::real_path(home).ok()])
        .flatten()
    {
        files.extend(
            STARTUP
                .iter()
                .chain(MACOS_STARTUP)
                .map(|entry| (home.join(entry), format!("~/{entry}"))),
        );
    }
    if let Some(config) = std::env::var_os("XDG_CONFIG_HOME").filter(|c| !c.is_empty()) {
        let config = PathBuf::from(config);
        files.extend(
            CONFIG_STARTUP
                .iter()
                .map(|entry| (config.join(entry), config.join(entry).display().to_string())),
        );
    }
    if let Some(data) = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()) {
        let units = PathBuf::from(data).join("systemd/user");
        files.push((units.clone(), units.display().to_string()));
    }
    seen(path).iter().find_map(|path| {
        files
            .iter()
            .find(|(file, _)| within(path, file) || within(file, path))
            .map(|(_, entry)| entry.clone())
    })
}

/// Flottille's own folders, as named and as they are on the disk.
fn own_folders(own: &[PathBuf]) -> Vec<PathBuf> {
    own.iter()
        .flat_map(|own| [Some(own.clone()), place::real_path(own).ok()])
        .flatten()
        .collect()
}

/// Why writing over, moving or removing a path would take Flottille's own folders away: it is one
/// of them, or a folder above one.
fn above_own(own: &[PathBuf], path: &Resolved) -> Option<String> {
    let own = own_folders(own);
    [&path.written, &path.path]
        .iter()
        .any(|path| own.iter().any(|own| within(own, path)))
        .then(|| {
            format!(
                "{} holds Flottille's own folders (its configuration, its data): writing over, \
                 moving or removing it takes them away",
                path.shown
            )
        })
}

/// The sensitive place a path names along its parts, if any.
fn sensitive_names(path: &Path) -> Option<String> {
    let parts = parts_of(path);
    (0..parts.len()).find_map(|at| {
        let part = &*names::folded(&parts[at]);
        if part == ".env"
            || (part.starts_with(".env.") && !TEMPLATES.iter().any(|t| part.ends_with(t)))
        {
            return Some(".env".into());
        }
        credential_at(&parts, at)
    })
}

/// Whether a path of a project names a secret, by these lists: a sensitive place, or a key.
pub fn is_a_secret(path: &Path) -> bool {
    let key = path
        .file_name()
        .is_some_and(|name| KEY_NAMES.iter().any(|key| same_name(key.as_ref(), name)));
    key || sensitive_names(path).is_some()
}

/// The login's place a path names along its parts, if any.
fn credential_names(path: &Path) -> Option<String> {
    let parts = parts_of(path);
    (0..parts.len()).find_map(|at| credential_at(&parts, at))
}

fn parts_of(path: &Path) -> Vec<String> {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect()
}

/// The login's place the parts name from `at`, if any.
fn credential_at(parts: &[String], at: usize) -> Option<String> {
    SENSITIVE.iter().find_map(|place| {
        let names: Vec<&str> = place.split('/').collect();
        (parts.len() - at >= names.len()
            && names
                .iter()
                .zip(&parts[at..])
                .all(|(n, p)| same_name(n.as_ref(), p.as_ref())))
        .then(|| format!("~/{place}"))
    })
}

/// Whether the paths are inside the place. This is the place's own invariant, not a policy: the
/// tools check it again on the paths they resolve themselves, unless the user allowed the call.
pub fn contained(paths: &[Resolved]) -> Verdict {
    match paths.iter().find(|path| !path.inside) {
        Some(path) => Verdict::Deny(format!(
            "refused: {} is outside this agent's place: its tools reach only the files of the \
             folder it works in",
            path.shown
        )),
        None => Verdict::Allow,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::*;
    use crate::place::Place;

    /// A workspace `w` (or the project folder) of the project `app` in a temporary folder, with a
    /// home beside it and Flottille's own folders under `xdg`.
    pub(super) struct Fixture {
        _dir: tempfile::TempDir,
        pub(super) root: PathBuf,
        own: Vec<PathBuf>,
        grant: Grant,
        never: Vec<Vec<String>>,
        commands: BTreeMap<String, Task>,
        pushed: bool,
        /// Where the system's programs are: a folder beside the project, every known program in it.
        pub(super) search: std::ffi::OsString,
        groups: Vec<u32>,
        /// The other agents of the agent's tree.
        tree: Vec<String>,
        /// Where a run runs, relative to the place.
        folder: String,
    }

    impl Fixture {
        fn new(workspace: Option<&str>) -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let base = std::fs::canonicalize(dir.path()).unwrap();
            let root = base.join("work/app");
            std::fs::create_dir_all(root.join("src")).unwrap();
            std::fs::create_dir_all(base.join("home")).unwrap();
            let bin = base.join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            for program in READS
                .iter()
                .chain(&["git", "gh", "glab", "acli", "less", "more", "sed", "awk"])
            {
                installed(&bin.join(program));
            }
            let grant = Grant {
                agent: "a1".into(),
                epoch: 0,
                tools: vec![
                    "fs_read",
                    "fs_list",
                    "search",
                    "fs_write",
                    "fs_edit",
                    "tasks",
                    "run",
                    "run_status",
                ],
                place: Place {
                    project: "app".into(),
                    workspace: workspace.map(str::to_owned),
                    root: root.clone(),
                    repositories: vec![(".".into(), root.clone())],
                    branch: workspace.map(|_| "app/login".into()).unwrap_or_default(),
                    variables: BTreeMap::new(),
                    home: Some(base.join("home")),
                },
                launched: false,
            };
            Fixture {
                own: vec![base.join("xdg/data/flottille")],
                _dir: dir,
                root,
                grant,
                never: vec![
                    vec!["rm".into(), "-rf".into()],
                    vec!["docker".into(), "compose".into(), "down".into()],
                    vec!["deploy".into()],
                ],
                commands: BTreeMap::new(),
                pushed: false,
                search: bin.into_os_string(),
                groups: Vec::new(),
                tree: Vec::new(),
                folder: ".".into(),
            }
        }

        pub(super) fn workspace() -> Fixture {
            Fixture::new(Some("w"))
        }

        /// The place of a review of pull request 7: a copy in Flottille's data folder, beside
        /// another's (`pr8-x`) and the vault's folder, with a link in it to that folder.
        fn copy() -> Fixture {
            let mut fixture = Fixture::new(None);
            let data = fixture.own[0].clone();
            let copy = data.join("reviews/pr7-x");
            for folder in [
                copy.join("sub"),
                data.join("reviews/pr8-x"),
                data.join("vault"),
            ] {
                std::fs::create_dir_all(folder).unwrap();
            }
            std::os::unix::fs::symlink(&data, copy.join("link")).unwrap();
            let copy = std::fs::canonicalize(copy).unwrap();
            fixture.grant.place.root = copy.clone();
            fixture.grant.place.repositories = vec![(".".into(), copy.clone())];
            fixture.root = copy;
            fixture
        }

        fn main() -> Fixture {
            Fixture::new(None)
        }

        fn pushed(mut self) -> Fixture {
            self.pushed = true;
            self
        }

        fn command(mut self, name: &str, line: &str, set: impl Fn(&mut Task)) -> Self {
            let mut command = Task {
                line: line.into(),
                repository: None,
                serve: false,
                check: false,
                read_only: false,
                ask_before_running: false,
                restart_after_stop: false,
                added_by: None,
                then: None,
                params: Box::default(),
                down: None,
                needs: Box::default(),
                ready: None,
                url: None,
            };
            set(&mut command);
            self.commands.insert(name.into(), command);
            self
        }

        /// Every sample of these tests: that its deed is read changes nothing of its verdict.
        fn judge(&self, tool: &str, args: Value, never: Option<&[Vec<String>]>) -> Verdict {
            self.as_a_call(tool, args, never, |call| {
                let verdict = decide(call);
                deeds::of(call, &[]);
                assert_eq!(decide(call), verdict, "{tool} {:?}", call.args);
                verdict
            })
        }

        pub(super) fn as_a_call<T>(
            &self,
            tool: &str,
            args: Value,
            never: Option<&[Vec<String>]>,
            look: impl FnOnce(&Call) -> T,
        ) -> T {
            let place = &self.grant.place;
            let (words, paths, command) = match tool {
                "run" => {
                    let (line, command) = match args["task"].as_str() {
                        Some(name) => {
                            let (name, command) = self.commands.get_key_value(name).unwrap();
                            (command.line.clone(), Some(Ok((name.as_str(), command))))
                        }
                        None => (args["line"].as_str().unwrap().to_owned(), None),
                    };
                    let words = flottille_core::command::split_line(&line).unwrap_or_default();
                    (
                        words,
                        vec![place.resolve(&self.root, &self.folder)],
                        command,
                    )
                }
                // As `mcp::classify` resolves what a write sets.
                _ => match crate::actions::sets(&self.commands, tool, &args) {
                    Some(sets) => (
                        flottille_core::command::split_line(&sets.task.line).unwrap_or_default(),
                        crate::actions::folders(place, &sets),
                        sets.name.map(|name| Err(Box::new((name, sets.task)))),
                    ),
                    None => match args["path"].as_str() {
                        Some(path) => (Vec::new(), vec![place.resolve(&self.root, path)], None),
                        None => (Vec::new(), Vec::new(), None),
                    },
                },
            };
            let owned;
            let command = match command {
                Some(Ok(command)) => Some(command),
                Some(Err(named)) => {
                    owned = *named;
                    Some((owned.0.as_str(), &owned.1))
                }
                None => None,
            };
            look(&Call {
                grant: &self.grant,
                tool,
                args: &args,
                words: &words,
                paths: &paths,
                command,
                tasks: &self.commands,
                never,
                own: &self.own,
                pushed: self.pushed,
                search: Some(&self.search),
                writable: std::slice::from_ref(&self.root),
                groups: &self.groups,
                reads: &|id| id == self.grant.agent || self.tree.iter().any(|of| of == id),
            })
        }

        fn run(&self, line: &str) -> Verdict {
            self.judge("run", json!({"line": line}), Some(&self.never))
        }

        fn task(&self, name: &str) -> Verdict {
            self.judge("run", json!({"task": name}), Some(&self.never))
        }

        fn file(&self, tool: &str, path: &str) -> Verdict {
            let args = match tool {
                "fs_write" => json!({"path": path, "content": "x"}),
                "fs_edit" => json!({"path": path, "edits": [{"old": "a", "new": "b"}]}),
                _ => json!({"path": path}),
            };
            self.judge(tool, args, Some(&self.never))
        }
    }

    /// An executable file.
    pub(super) fn installed(path: &Path) {
        std::fs::write(path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
    }

    fn reasons(verdict: &Verdict) -> String {
        match verdict {
            Verdict::Ask(ask) => ask.reasons.join(" | "),
            other => format!("{other:?}"),
        }
    }

    fn denied(verdict: &Verdict) -> bool {
        matches!(verdict, Verdict::Deny(why) if !why.is_empty() && why.chars().count() < 2_000)
    }

    fn to_judge(verdict: &Verdict) -> bool {
        matches!(verdict, Verdict::Ask(ask) if ask.class == Class::Judge && !ask.reasons.is_empty())
    }

    fn base_class(verdict: &Verdict) -> bool {
        matches!(verdict, Verdict::Ask(ask) if ask.class == Class::Base && !ask.reasons.is_empty())
    }

    /// Git takes `--am` for `--amend`: no other option of `commit` starts so (#2684).
    #[test]
    fn a_commit_that_amends_by_two_letters_is_held_as_one_that_amends() {
        for line in [
            "git commit --amend -m x",
            "git commit --am -m x",
            "git commit --ame -m x",
        ] {
            for held in [
                Fixture::workspace().pushed().run(line),
                Fixture::main().run(line),
            ] {
                assert!(base_class(&held), "{line}: {held:?}");
                assert!(
                    reasons(&held).contains("rewrites the last commit"),
                    "{held:?}"
                );
            }
            let own = Fixture::workspace().run(line);
            assert!(to_judge(&own), "{line}: {own:?}");
            assert!(
                reasons(&own).contains("rewrites the last commit"),
                "{own:?}"
            );
        }
    }

    #[test]
    fn a_line_in_a_pull_request_s_copy_never_reaches_another_copy() {
        let fixture = Fixture::copy();
        let verdict = fixture.run("rm ../pr8-x/f");
        assert!(denied(&verdict), "{verdict:?}");
    }

    #[test]
    fn a_line_in_a_pull_request_s_copy_never_reaches_flottille_s_folder_through_a_link() {
        let fixture = Fixture::copy();
        let verdict = fixture.run("rm link/vault/f");
        assert!(denied(&verdict), "{verdict:?}");
    }

    #[test]
    fn a_line_in_a_pull_request_s_copy_never_climbs_out_of_it_by_dots() {
        let fixture = Fixture::copy();
        let verdict = fixture.run("rm sub/../../../vault");
        assert!(denied(&verdict), "{verdict:?}");
    }

    #[test]
    fn a_line_in_a_pull_request_s_copy_never_removes_the_copy_itself() {
        let fixture = Fixture::copy();
        let verdict = fixture.run("rm .");
        assert!(denied(&verdict), "{verdict:?}");
    }

    #[test]
    fn a_line_that_runs_in_a_pull_request_s_copy_is_held_as_base() {
        let fixture = Fixture::copy();
        let verdict = fixture.run("make");
        assert!(base_class(&verdict), "{verdict:?}");
        assert!(reasons(&verdict).contains("pull request #7"), "{verdict:?}");
        let verdict = fixture.run("rm sub/f");
        assert!(base_class(&verdict), "{verdict:?}");
    }

    #[test]
    fn a_read_in_a_pull_request_s_copy_passes() {
        let fixture = Fixture::copy();
        assert_eq!(fixture.run("git diff"), Verdict::Allow);
    }

    /// The lines a review sent that asked the user (#2063): ranges of a file of the copy, and of
    /// one of the cargo registry in the user's home.
    #[test]
    fn a_review_reading_a_file_by_ranges_with_sed_or_awk_is_not_held() {
        let fixture = Fixture::copy();
        assert_eq!(
            fixture.run("awk 'NR>=2300 && NR<=2445 || NR>=2740 && NR<=2790' Cargo.lock"),
            Verdict::Allow
        );
        let registry = "~/.cargo/registry/src/index-x/gpui-fast-0.1.10/src/platform.rs";
        let verdict = fixture.run(&format!("sed -n 3395,3470p '{registry}'"));
        assert!(!base_class(&verdict), "{verdict:?}");
        assert_eq!(verdict, fixture.run(&format!("cat '{registry}'")));
    }

    #[test]
    fn sed_n_and_awk_that_only_print_pass_in_a_pull_request_s_copy() {
        let fixture = Fixture::copy();
        for line in [
            "sed -n 1,5p f",
            "sed -n -e 3p -e '$p' f",
            r#"awk '/fn main/ {print NR": "$0}' f"#,
            "sed --quiet '/^fn /,/^}/p;$=' f",
            "sed -n '/^[[:space:]]*[[:alpha:]_]/p' f",
            "sed -n '10q;l' f",
            "sed -n '/a\\/b/!p' f",
            r#"awk -F/ '!(NF > 2) || $1 ~ /x[.\/]y/ {printf "%s\n", $NF}' f"#,
        ] {
            assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
        }
    }

    #[test]
    fn sed_and_awk_that_write_or_run_still_ask_in_a_pull_request_s_copy() {
        let fixture = Fixture::copy();
        for line in [
            "sed -n '1w out' f",
            "sed -i 1d f",
            "sed -n '1e id' f",
            r#"awk 'BEGIN{system("id")}'"#,
            r#"awk '{print > "x"}' f"#,
            r#"awk '{print | "sh"}' f"#,
            "awk -f prog.awk f",
            r#"awk '{ "id" | getline x }'"#,
        ] {
            let verdict = fixture.run(line);
            assert!(
                base_class(&verdict) && reasons(&verdict).contains(PULL_REQUEST_CODE),
                "{line}: {verdict:?}"
            );
        }
    }

    /// What sed or awk would read otherwise than the gate does is not a print: a `;` or a `w` in
    /// a regex, a `/` after an operand (awk divides there), a `/` in a bracket expression of
    /// sed, an option, a command or a word the issue does not list.
    #[test]
    fn sed_and_awk_the_gate_cannot_read_as_prints_stay_as_today() {
        let fixture = Fixture::workspace();
        for line in [
            "sed 1,5p f",
            "sed -n 's/a/b/w out' f",
            "sed -n 's/a/b/e' f",
            "sed -n '1p;w out' f",
            "sed -n '1r f' g",
            "sed -n '/[/]/p;1w out' f",
            "sed -n '/x/I p' f",
            "sed -n 'p w' f",
            "sed -n 1p -i f",
            "sed -n --in-place 1p f",
            "sed -n -f prog.sed f",
            "sed -ne 1p f",
            "sed -n '1{p}' f",
            "awk 'NR/1;BEGIN{system(\"id\")}#/' f",
            r#"awk '$1 ~ /[/ && /x; system("id") ;/' f"#,
            "awk '{print $1 > $2}' f",
            r#"awk '{print >> "x"}' f"#,
            "awk '{print; close(\"x\")}' f",
            "awk '{print ENVIRON[\"HOME\"]}' f",
            "awk '{getline; print}' f",
            "awk -i inplace '{print}' f",
            "awk --include=x '{print}' f",
            "awk -l x '{print}' f",
            "awk -v x=1 '{print}' f",
            "awk 'BEGIN {print 1}'",
            "awk '{x = 1; print x}' f",
            "awk '$1 == \"a\" {print}' f",
            "awk '@include \"x\"' f",
            "awk '{print $(NF-1)}' f",
            "awk '{print} # c' f",
            "awk '/[x[:a]/; system(\"id\"); /:]]/' f",
            "awk '/[x[:a]]/; system(\"id\"); /:]]/' f",
            "awk '/[[:alpha/]/ {print}' f",
            "awk '/[[:foo:]]/ {print}' f",
            "sed -n '/[x[:a]/p;1w out;/:]]/p' f",
            "sed -n '/[x[:a]]/p;1w out;/:]]/p' f",
            "awk '{print}' /inet/tcp/0/example.com/80",
            "awk '{print}' f /inet6/tcp/0/example.com/80",
        ] {
            let verdict = fixture.run(line);
            assert!(to_judge(&verdict), "{line}: {verdict:?}");
            assert!(reasons(&verdict).contains("not a command the rules know to only read"));
        }
    }

    #[test]
    fn sed_n_and_awk_that_only_print_pass_outside_a_copy_as_a_read_does() {
        for fixture in [Fixture::workspace(), Fixture::main()] {
            for line in [
                "sed -n 1,5p f",
                "sed -n -e 3p -e '$p' f",
                r#"awk '/fn main/ {print NR": "$0}' f"#,
                "awk 'NR>=2300 && NR<=2445 || NR>=2740 && NR<=2790' Cargo.lock",
            ] {
                assert_eq!(fixture.run(line), fixture.run("cat f"), "{line}");
                assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
            }
            let outside = "sed -n 3395,3470p ../../home/notes.txt";
            assert_eq!(
                fixture.run(outside),
                fixture.run("cat ../../home/notes.txt")
            );
        }
    }

    #[test]
    fn git_for_each_ref_and_show_ref_pass_in_a_pull_request_s_copy() {
        let fixture = Fixture::copy();
        for line in [
            "git for-each-ref '--format=%(refname)' refs/heads",
            "git for-each-ref --contains 1a2b3c4",
            "git show-ref --heads",
            "git show-ref --tags",
        ] {
            assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
        }
    }

    /// A guard: these were known reads before #1898, and stay so.
    #[test]
    fn guard_git_s_other_reads_still_pass_in_a_pull_request_s_copy() {
        let fixture = Fixture::copy();
        for line in [
            "git status",
            "git rev-parse HEAD",
            "git rev-list --count HEAD",
            "git merge-base HEAD origin/dev",
            "git ls-files",
            "git ls-tree -r HEAD",
            "git cat-file -p HEAD",
            "git name-rev HEAD",
            "git describe --tags",
            "git blame src/a.rs",
            "git grep -n needle",
            "git shortlog -sn",
            "git whatchanged -1",
            "git -C . log -1",
        ] {
            assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
        }
    }

    /// The copy of pull request 7 with a folder its commits hold laid out as a bare repository,
    /// whose `config` and `info/attributes` git would follow from in it.
    fn copy_with_a_bare_repository() -> Fixture {
        let fixture = Fixture::copy();
        let bare = fixture.root.join("fixtures/x.git");
        for folder in ["objects", "refs/heads", "info"] {
            std::fs::create_dir_all(bare.join(folder)).unwrap();
        }
        std::fs::write(bare.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(
            bare.join("config"),
            "[core]\n\tbare = false\n\tworktree = ../..\n\tfsmonitor = ./x\n\
             [diff \"bin\"]\n\ttextconv = ./x\n[remote \"origin\"]\n\turl = /x\n\
             \tuploadpack = ./x\n",
        )
        .unwrap();
        std::fs::write(bare.join("info/attributes"), "*.bin diff=bin\n").unwrap();
        fixture
    }

    #[test]
    fn git_in_a_bare_repository_the_pull_request_commits_is_held() {
        let fixture = copy_with_a_bare_repository();
        for line in [
            "git -C fixtures/x.git show HEAD",
            "git -C fixtures/x.git log -p -1",
            "git -C fixtures/x.git blame HEAD -- f.bin",
            "git -C fixtures/x.git remote show origin",
            "git -C fixtures/x.git status",
            "git -C fixtures/x.git ls-files",
            "git -C fixtures/x.git describe --dirty",
            "git -C fixtures -C x.git log -1",
            "git --git-dir=fixtures/x.git log -1",
            "GIT_DIR=fixtures/x.git git log -1",
        ] {
            let verdict = fixture.run(line);
            assert!(
                base_class(&verdict) && reasons(&verdict).contains("pull request #7"),
                "{line}: {verdict:?}"
            );
        }
    }

    #[test]
    fn git_run_from_inside_a_bare_repository_the_pull_request_commits_is_held() {
        let mut fixture = copy_with_a_bare_repository();
        fixture.folder = "fixtures/x.git".into();
        for line in [
            "git show HEAD",
            "git log -p -1",
            "git status",
            "git remote show origin",
        ] {
            let verdict = fixture.run(line);
            assert!(
                reasons(&verdict).contains("another folder than the copy's top"),
                "{line}: {verdict:?}"
            );
        }
    }

    #[test]
    fn git_branch_s_listing_forms_pass_in_a_pull_request_s_copy() {
        let fixture = Fixture::copy();
        for line in [
            "git branch",
            "git branch -a --contains 1a2b3c4",
            "git branch -r --contains 1a2b3c4",
            "git branch --contains=1a2b3c4",
            "git branch -l 'feat/*'",
            "git branch --list 'feat/*'",
            "git branch --merged origin/dev",
            "git branch --no-merged",
            "git branch --points-at HEAD",
            "git branch --sort=-committerdate",
            "git branch --sort -committerdate -v",
            "git branch -av",
            "git branch -vv",
        ] {
            assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
        }
    }

    #[test]
    fn git_tag_s_listing_forms_pass_in_a_pull_request_s_copy() {
        let fixture = Fixture::copy();
        for line in [
            "git tag",
            "git tag --sort=creatordate",
            "git tag --sort -creatordate",
            "git tag -l 'v1.*'",
            "git tag --list",
            "git tag --contains 1a2b3c4",
            "git tag --merged origin/dev",
            "git tag --points-at HEAD",
            "git tag -n",
            "git tag -n3 -l",
        ] {
            assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
        }
    }

    #[test]
    fn a_forge_read_from_a_folder_inside_a_pull_request_s_copy_is_held() {
        let mut fixture = copy_with_a_bare_repository();
        fixture.folder = "fixtures/x.git".into();
        for line in ["gh pr view 1", "glab mr view 1", "ls"] {
            let verdict = fixture.run(line);
            assert!(
                base_class(&verdict)
                    && reasons(&verdict).contains("another folder than the copy's top"),
                "{line}: {verdict:?}"
            );
        }
    }

    /// A guard: a forge's read at the copy's top passed before #1898, and still does.
    #[test]
    fn guard_a_forge_read_at_the_top_of_a_pull_request_s_copy_passes() {
        let fixture = copy_with_a_bare_repository();
        assert_eq!(fixture.run("gh pr view 1"), Verdict::Allow);
    }

    #[test]
    fn a_line_that_moves_into_a_pull_request_s_copy_from_outside_is_held() {
        let mut fixture = Fixture::copy();
        fixture.folder = "..".into();
        let verdict = fixture.run("git -C pr7-x log -1");
        assert!(reasons(&verdict).contains("pull request #7"), "{verdict:?}");
    }

    #[test]
    fn git_remote_show_of_a_path_or_a_url_is_held_in_a_pull_request_s_copy() {
        let fixture = copy_with_a_bare_repository();
        std::fs::create_dir_all(fixture.root.join("upstream")).unwrap();
        for line in [
            "git remote show fixtures/x.git",
            "git remote show ./fixtures/x.git",
            "git remote show /tmp/x.git",
            "git remote show https://example.com/x.git",
            "git remote show ext::x",
            "git remote show upstream",
            "git remote -v show fixtures/x.git",
        ] {
            let verdict = fixture.run(line);
            assert!(
                reasons(&verdict).contains("not a remote by its name"),
                "{line}: {verdict:?}"
            );
        }
        assert_eq!(fixture.run("git remote show origin"), Verdict::Allow);
    }

    /// A guard: these were known reads before #1898, and stay so.
    #[test]
    fn guard_git_remote_stash_worktree_and_config_reads_pass_in_a_pull_request_s_copy() {
        let fixture = Fixture::copy();
        for line in [
            "git remote",
            "git remote -v",
            "git remote show origin",
            "git remote get-url origin",
            "git stash list",
            "git worktree list",
            "git config --get user.name",
            "git config --list",
        ] {
            assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
        }
    }

    /// A guard: these were held before #1898, and stay so.
    #[test]
    fn guard_git_lines_that_write_or_can_run_a_program_stay_held_in_a_pull_request_s_copy() {
        let fixture = Fixture::copy();
        for line in [
            "git branch new-feature",
            "git branch --sort=refname new-feature",
            "git branch -a new-feature",
            "git branch -d x",
            "git branch -D x",
            "git branch -m x",
            "git branch -c x y",
            "git branch -f x HEAD",
            "git branch -u origin/x",
            "git branch --set-upstream-to=origin/x",
            "git branch -- --contains",
            "git tag v1",
            "git tag --sort=creatordate v1",
            "git tag -d v1",
            "git tag -a v1 -m x",
            "git tag -s v1",
            "git tag -f v1",
            "git tag -v v1",
            "git -c core.pager=less branch -a",
            "git log --ext-diff",
            "git show --textconv HEAD",
            "git grep --textconv needle",
            "git grep -O needle",
            "git cat-file --textconv HEAD:a",
            "git remote add x /tmp/x",
            "git stash",
            "git worktree add x",
            "git config user.name x",
        ] {
            let verdict = fixture.run(line);
            assert!(
                reasons(&verdict).contains("pull request #7"),
                "{line}: {verdict:?}"
            );
        }
        // A pipe is shell syntax: refused, which holds more than the copy's hold.
        assert!(denied(&fixture.run("git branch -a | head")));
    }

    #[test]
    fn git_branch_and_tag_that_create_or_delete_are_judged_as_before_outside_a_copy() {
        let fixture = Fixture::workspace();
        for line in [
            "git branch new-feature",
            "git branch -d x",
            "git tag v1",
            "git tag -d v1",
        ] {
            let verdict = fixture.run(line);
            assert!(to_judge(&verdict), "{line}: {verdict:?}");
            assert!(!reasons(&verdict).contains("pull request"), "{line}");
        }
        for line in [
            "git branch -a --contains 1a2b3c4",
            "git tag --sort=creatordate",
        ] {
            assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
        }
    }

    #[test]
    fn harmless_reading_inside_the_project_passes_in_main_and_in_a_workspace() {
        for fixture in [Fixture::main(), Fixture::workspace()] {
            for tool in ["fs_read", "fs_list", "search"] {
                assert_eq!(fixture.file(tool, "src/a.rs"), Verdict::Allow, "{tool}");
            }
            for tool in ["run_status", "agent_status", "wake"] {
                assert_eq!(
                    fixture.judge(tool, json!({}), Some(&fixture.never)),
                    Verdict::Allow
                );
            }
            for (tool, action) in [
                ("forge", "list"),
                ("forge", "show"),
                ("forge", "checks"),
                ("forge", "subscribe"),
                ("forge", "unsubscribe"),
                ("forge", "pipelines"),
                ("forge", "runs"),
                ("forge", "run_view"),
                ("forge", "run_logs"),
                ("forge", "follow_run"),
                ("tickets", "list"),
                ("tickets", "search"),
                ("tickets", "show"),
                ("tickets", "fields"),
                ("tickets", "link_types"),
                ("workspace", "list"),
            ] {
                assert_eq!(
                    fixture.judge(tool, json!({"action": action}), Some(&fixture.never)),
                    Verdict::Allow,
                    "{tool} {action}"
                );
            }
        }
    }

    #[test]
    fn harmless_writing_in_a_workspace_passes() {
        let fixture = Fixture::workspace();
        assert_eq!(fixture.file("fs_write", "src/a.rs"), Verdict::Allow);
        assert_eq!(fixture.file("fs_edit", "src/a.rs"), Verdict::Allow);
        for line in ["git add src", "git mv a b", "git rm src/a.rs"] {
            assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
        }
    }

    #[test]
    fn git_rm_or_mv_of_a_folder_holding_an_agent_folder_is_judged_not_allowed_at_once() {
        // It weakens the repository's settings (its deny rules gone) without naming them: held,
        // its run is guarded and what it removed there is put back.
        let fixture = Fixture::workspace();
        made(&fixture.root.join("docs/.claude/settings.json"));
        made(&fixture.root.join("src/a.rs"));
        for line in [
            "git rm -r docs",
            "git rm -r --cached docs",
            "git mv docs notes",
            "git rm -r .",
            "git rm -r ':(glob)**/settings.json'",
            "git rm -r '*.json'",
        ] {
            assert!(
                matches!(fixture.run(line), Verdict::Ask(_)),
                "{line}: {:?}",
                fixture.run(line)
            );
        }
        for line in ["git rm -r src", "git mv src lib", "git rm src/a.rs"] {
            assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
        }
    }

    #[test]
    fn a_path_after_double_dash_that_starts_with_a_dash_is_checked() {
        // After `--` (or `--end-of-options`, which git reads the same), every word is a path:
        // `-weird` is a folder, not an option.
        let fixture = Fixture::workspace();
        made(&fixture.root.join("-weird/.claude/settings.json"));
        made(&fixture.root.join("-plain/a.rs"));
        for line in [
            "git rm -r -- -weird",
            "git mv -- -weird notes",
            "git rm -r --end-of-options -weird",
            "git mv --end-of-options -weird notes",
        ] {
            assert!(
                matches!(fixture.run(line), Verdict::Ask(_)),
                "{line}: {:?}",
                fixture.run(line)
            );
        }
        assert_eq!(fixture.run("git rm -r -- -plain"), Verdict::Allow);
    }

    #[test]
    fn git_rm_with_a_pathspec_file_is_judged() {
        // The paths are in a file the gate does not read: one may hold an agent folder.
        let fixture = Fixture::workspace();
        made(&fixture.root.join("docs/.claude/settings.json"));
        made(&fixture.root.join("list.txt"));
        for line in [
            "git rm -r --pathspec-from-file=list.txt",
            "git rm -r --pathspec-from-file list.txt",
            "git rm -r --pathspec-from=list.txt",
            "git mv --pathspec-from-file=list.txt notes",
        ] {
            assert!(
                matches!(fixture.run(line), Verdict::Ask(_)),
                "{line}: {:?}",
                fixture.run(line)
            );
        }
    }

    #[test]
    fn git_rm_after_a_global_option_is_judged() {
        // `--icase-pathspecs` makes `DOCS` reach `docs`, which the gate does not look for: a global
        // option may change what the words name.
        let fixture = Fixture::workspace();
        made(&fixture.root.join("docs/.claude/settings.json"));
        made(&fixture.root.join("src/a.rs"));
        for line in [
            "git --icase-pathspecs rm -r DOCS",
            "git --literal-pathspecs rm -r docs",
            "git --no-pager mv src lib",
            "git --git-dir=.git rm -r src",
            "git --git-dir .git rm -r src",
        ] {
            assert!(
                matches!(fixture.run(line), Verdict::Ask(_)),
                "{line}: {:?}",
                fixture.run(line)
            );
        }
        assert_eq!(fixture.run("git rm -r src"), Verdict::Allow);
    }

    #[test]
    fn harmless_known_read_only_commands_pass_in_main_and_in_a_workspace() {
        for fixture in [Fixture::main(), Fixture::workspace()] {
            for line in [
                "git status",
                "git log --oneline",
                "git diff HEAD",
                "git -C src status",
                "git --no-pager show HEAD",
                "git branch",
                "git branch -a",
                "git tag -l",
                "git config --get user.name",
                "git remote -v",
                "git stash list",
                "git symbolic-ref --short HEAD",
                "ls -la src",
                "pgrep -a cargo",
                "ps aux",
                "cat src/a.rs",
                "grep -rn needle src",
                "find src -name '*.rs'",
                "gh pr view 1",
                "wc -l src/a.rs",
                "date -Iseconds",
            ] {
                assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
            }
        }
    }

    #[test]
    fn harmless_a_task_in_a_workspace_passes() {
        let fixture = Fixture::workspace().command("test", "cargo test", |_| {});
        assert_eq!(fixture.task("test"), Verdict::Allow);
    }

    #[test]
    fn to_judge_writing_in_main_is_judged() {
        let fixture = Fixture::main();
        assert!(to_judge(&fixture.file("fs_write", "src/a.rs")));
        assert!(to_judge(&fixture.file("fs_edit", "src/a.rs")));
        let fixture = fixture.command("test", "cargo test", |_| {});
        assert!(to_judge(&fixture.task("test")));
    }

    #[test]
    fn to_judge_what_the_rules_do_not_know_is_judged() {
        for fixture in [Fixture::main(), Fixture::workspace()] {
            for line in [
                "git commit -m change",
                "git push origin app/login",
                "git push",
                "git merge topic",
                "git fetch origin",
                "git checkout main",
                "git config user.name someone",
                "git -c color.ui=never log",
                "git --git-dir=other log",
                "cargo build",
                "npm run dev",
                "curl https://example.com",
                "./script.sh",
                "sed -i s/a/b/ src/a.rs",
                "gh pr create --fill",
                "env ls",
            ] {
                assert!(
                    to_judge(&fixture.run(line)),
                    "{line}: {:?}",
                    fixture.run(line)
                );
            }
        }
    }

    #[test]
    fn to_judge_reading_outside_the_project_is_judged() {
        let fixture = Fixture::workspace();
        assert!(to_judge(&fixture.file("fs_read", "../../home/notes.txt")));
        assert!(to_judge(&fixture.run("cat ../../home/notes.txt")));
    }

    #[test]
    fn to_judge_a_marked_or_shell_task_is_judged_even_in_a_workspace() {
        let fixture = Fixture::workspace()
            .command("deploy-check", "cargo check", |c| {
                c.ask_before_running = true
            })
            .command("script", "sh run.sh", |_| {});
        assert!(to_judge(&fixture.task("deploy-check")));
        assert!(to_judge(&fixture.task("script")));
    }

    #[test]
    fn to_judge_forge_writes_are_judged() {
        let fixture = Fixture::workspace();
        for action in [
            "create", "comment", "edit", "merge", "rerun", "close", "reopen", "run", "stop", "step",
        ] {
            let verdict = fixture.judge(
                "forge",
                json!({"action": action, "repository": ".", "number": 1}),
                Some(&fixture.never),
            );
            assert!(to_judge(&verdict), "{action}");
        }
    }

    /// What `acli`'s reference lists as only showing or listing
    /// (<https://developer.atlassian.com/cloud/acli/reference/commands/>), each command from its
    /// own page, with the flags its page gives.
    const ACLI_READS: [&str; 26] = [
        "acli jira workitem view ABC-1",
        "acli jira workitem view ABC-1 --json --fields summary,comment",
        "acli jira workitem search --jql 'project = TEAM' --json --paginate",
        "acli jira workitem search --filter 10001 --count",
        "acli jira workitem comment list --key ABC-1 --json",
        "acli jira workitem comment visibility --group",
        "acli jira workitem attachment list --key ABC-1",
        "acli jira workitem link list --key ABC-1 --json",
        "acli jira workitem link type",
        "acli jira project list --paginate",
        "acli jira project view --key TEAM --json",
        "acli jira board search --project TEAM --json",
        "acli jira board list-sprints --id 123 --state active,closed",
        "acli jira sprint list-workitems --sprint 1 --board 6",
        "acli jira dashboard search --name report",
        "acli jira filter list --my",
        "acli jira filter search --owner someone@example.com --json",
        "acli jira auth status",
        "acli admin auth status",
        "acli rovodev auth status",
        "acli --help",
        "acli jira --help",
        "acli jira workitem -h",
        "acli jira workitem delete --help",
        "acli jira workitem comment create --help",
        "acli --version",
    ];

    #[test]
    fn acli_reads_pass_as_reads() {
        for fixture in [Fixture::main(), Fixture::workspace()] {
            for line in ACLI_READS {
                assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
            }
        }
    }

    #[test]
    fn acli_writes_are_judged_with_a_card_that_says_who_writes() {
        for fixture in [Fixture::main(), Fixture::workspace()] {
            for line in [
                "acli jira workitem create --project TEAM --type Task --summary x",
                "acli jira workitem create-bulk --from-json items.json",
                "acli jira workitem edit --key ABC-1 --summary x --yes",
                "acli jira workitem transition --key ABC-1 --status Done --yes",
                "acli jira workitem assign --key ABC-1 --assignee someone@example.com",
                "acli jira workitem comment create --key ABC-1 --body x",
                "acli jira workitem comment update --key ABC-1 --id 1 --body x",
                "acli jira workitem comment delete --key ABC-1 --id 1",
                "acli jira workitem delete --key ABC-1 --yes",
                "acli jira workitem archive --key ABC-1",
                "acli jira workitem clone --key ABC-1",
                "acli jira workitem link create --out ABC-1 --in ABC-2 --type Blocks --yes",
                "acli jira workitem link delete --id 10000 --yes",
                "acli jira workitem attachment delete --id 1",
                "acli jira workitem watcher remove --key ABC-1 --user someone@example.com",
                "acli jira project create --key TEAM --name x",
                "acli jira project delete --key TEAM",
                "acli jira filter add-favourite --id 1",
                "acli jira field delete --id customfield_1",
                "acli admin user deactivate --email someone@example.com",
                "acli feedback --summary x",
                "acli",
                "acli jira workitem frobnicate ABC-1",
            ] {
                let verdict = fixture.run(line);
                assert!(to_judge(&verdict), "{line}: {verdict:?}");
                let said = reasons(&verdict);
                assert!(
                    said.contains("acli") && said.contains("writes to the tracker"),
                    "{line}: {said}"
                );
                assert!(said.contains("signed in as the user"), "{line}: {said}");
            }
        }
    }

    #[test]
    fn acli_reads_that_open_a_browser_or_take_more_than_a_read_are_judged() {
        let fixture = Fixture::workspace();
        for line in [
            "acli jira workitem view ABC-1 --web",
            "acli jira workitem search --filter 10001 -w",
            // A flag after a help flag is a value, not a help: the body is `--help`.
            "acli jira workitem comment create --key ABC-1 --body --help",
        ] {
            let verdict = fixture.run(line);
            assert!(to_judge(&verdict), "{line}: {verdict:?}");
        }
    }

    #[test]
    fn acli_auth_login_stays_base() {
        for fixture in [Fixture::main(), Fixture::workspace()] {
            for line in [
                "acli jira auth login",
                "acli jira auth login --site example.atlassian.net --web",
                "acli jira auth logout",
                "acli jira auth switch --site example.atlassian.net",
                "acli admin auth login",
                "acli admin auth logout",
                "acli admin auth switch",
                "acli rovodev auth login",
                "acli rovodev auth logout",
                "acli jira auth token",
                "acli jira auth status --show-token",
                "env acli jira auth login",
                "xargs acli jira auth logout",
            ] {
                let verdict = fixture.run(line);
                assert!(base_class(&verdict), "{line}: {verdict:?}");
            }
        }
    }

    #[test]
    fn an_acli_the_agent_wrote_is_judged() {
        let fixture = Fixture::workspace();
        let root = fixture.root.display().to_string();
        let bin = fixture.root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        installed(&bin.join("acli"));
        let mut inside = Fixture::workspace();
        let system = PathBuf::from(&inside.search);
        inside.search = std::env::join_paths([inside.root.join("bin"), system]).unwrap();
        std::fs::create_dir_all(inside.root.join("bin")).unwrap();
        installed(&inside.root.join("bin/acli"));
        for (fixture, line) in [
            (&fixture, "./acli jira workitem view ABC-1".to_owned()),
            (&fixture, "bin/acli jira project list".to_owned()),
            (
                &fixture,
                format!("{root}/bin/acli jira workitem view ABC-1"),
            ),
            (&inside, "acli jira workitem view ABC-1".to_owned()),
            (&inside, "acli --version".to_owned()),
        ] {
            let verdict = fixture.run(&line);
            assert!(to_judge(&verdict), "{line}: {verdict:?}");
            assert!(
                reasons(&verdict).contains("agent's own file"),
                "{line}: {verdict:?}"
            );
        }
    }

    #[test]
    fn a_reply_in_a_review_thread_and_its_resolution_are_judged_as_a_comment() {
        let fixture = Fixture::workspace();
        for (args, said) in [
            (
                json!({"action": "reply", "thread": "PRRT_1", "body": "Done."}),
                "it replies in a review thread on the forge",
            ),
            (
                json!({"action": "resolve", "thread": 7, "resolved": true}),
                "it resolves a review thread on the forge",
            ),
            (
                json!({"action": "resolve", "thread": 7, "resolved": false}),
                "it opens a resolved review thread again on the forge",
            ),
        ] {
            let mut args = args;
            args["repository"] = json!(".");
            args["number"] = json!(1);
            let verdict = fixture.judge("forge", args.clone(), Some(&fixture.never));
            assert!(to_judge(&verdict), "{args}");
            assert!(format!("{verdict:?}").contains(said), "{said}: {verdict:?}");
        }
        // A thread or a resolution given to another action is refused, as the other arguments.
        for args in [
            json!({"action": "comment", "number": 1, "body": "x", "thread": "PRRT_1"}),
            json!({"action": "reply", "number": 1, "body": "x", "thread": "PRRT_1",
                "resolved": true}),
            json!({"action": "resolve", "number": 1, "thread": 7, "resolved": true,
                "body": "x"}),
        ] {
            let verdict = fixture.judge("forge", args.clone(), Some(&fixture.never));
            assert!(matches!(verdict, Verdict::Deny(_)), "{args}: {verdict:?}");
        }
    }

    #[test]
    fn a_body_on_a_resolve_names_every_action_that_takes_one() {
        let fixture = Fixture::workspace();
        let args = json!({"action": "resolve", "repository": ".", "number": 1, "thread": 7,
            "resolved": true, "body": "x"});
        let verdict = fixture.judge("forge", args, Some(&fixture.never));
        let Verdict::Deny(said) = verdict else {
            panic!("not refused: {verdict:?}");
        };
        assert!(
            said.contains("body is for create, comment, edit, reply and review"),
            "{said}"
        );
    }

    #[test]
    fn a_review_comment_is_judged_and_an_approval_or_a_change_request_is_base() {
        let fixture = Fixture::workspace();
        let review = |verdict: Value| {
            let args = json!({"action": "review", "repository": ".", "number": 1,
                "verdict": verdict, "body": "x",
                "comments": [{"path": "a.rs", "line": 1, "body": "y"}]});
            fixture.judge("forge", args, Some(&fixture.never))
        };
        assert!(to_judge(&review(json!("comment"))));
        for verdict in ["approve", "request_changes"] {
            let asked = review(json!(verdict));
            assert!(base_class(&asked), "{verdict}: {asked:?}");
            assert!(crate::gate::decides_a_review(
                "forge",
                &json!({"action": "review", "verdict": verdict})
            ));
        }
        assert!(!crate::gate::decides_a_review(
            "forge",
            &json!({"action": "review", "verdict": "comment"})
        ));
        assert!(denied(&review(json!("lgtm"))));
        assert!(denied(&review(Value::Null)));
        // A verdict or inline comments on another action are refused: the card would show them.
        for (action, key, value) in [
            ("comment", "verdict", json!("approve")),
            (
                "edit",
                "comments",
                json!([{"path": "a", "line": 1, "body": "b"}]),
            ),
        ] {
            let args = json!({"action": action, "repository": ".", "number": 1, key: value});
            let verdict = fixture.judge("forge", args, Some(&fixture.never));
            assert!(
                matches!(&verdict, Verdict::Deny(why) if why.contains(key)),
                "{action}: {verdict:?}"
            );
        }
    }

    #[test]
    fn a_verdict_run_by_a_command_line_is_held_for_the_user_like_forge_review() {
        let fixture = Fixture::workspace();
        for line in [
            "gh pr review 12 --approve",
            "gh pr review 12 --request-changes -b nope",
            "gh pr review 12 -a",
            "gh pr review 12 -r -b nope",
            "gh pr review 12 -R github.com/acme/app --approve=true",
            "gh api repos/acme/app/pulls/12/reviews -f event=APPROVE",
            "gh api repos/acme/app/pulls/12/reviews -F event=REQUEST_CHANGES -f body=x",
            "gh api -X POST /repos/acme/app/pulls/12/reviews --raw-field event=approve",
            "gh api repos/acme/app/pulls/12/reviews --input review.json",
            "gh api repos/acme/app/pulls/12/reviews/7/events -f event=APPROVE",
            "gh api graphql -f query=mutation{addPullRequestReview(input:{event:APPROVE}){clientMutationId}}",
            "bkt pr approve 12",
            "bkt --context cloud pr approve 12 --repo app",
            "bkt pr request-changes 12",
            "bkt api /repositories/acme/app/pullrequests/12/request-changes --method POST",
            "bkt api /repositories/acme/app/pullrequests/12/approve --method POST",
            "env gh pr review 12 --approve",
        ] {
            match fixture.run(line) {
                Verdict::Ask(ask) => assert!(
                    ask.class == Class::Base && asks_review(&ask),
                    "{line}: {ask:?}"
                ),
                other => panic!("{line}: {other:?}"),
            }
        }
        // What only comments is not a verdict.
        for line in [
            "gh pr review 12 --comment -b hello",
            "gh pr review 12 -R github.com/acme/app -c -b hello",
            "gh api repos/acme/app/pulls/12/reviews -f event=COMMENT -f body=x",
            "gh api repos/acme/app/pulls/12/comments -f body=approve",
            "bkt pr comment 12 --text \"please approve this\"",
        ] {
            if let Verdict::Ask(ask) = fixture.run(line) {
                assert!(!asks_review(&ask), "{line}: {ask:?}");
            }
        }
        for (verdict, held) in [
            ("approve", true),
            ("request_changes", true),
            ("comment", false),
        ] {
            let args = json!({"action": "review", "repository": ".", "number": 1,
                "verdict": verdict, "body": "x"});
            let Verdict::Ask(ask) = fixture.judge("forge", args, Some(&fixture.never)) else {
                panic!("{verdict}: not held");
            };
            assert_eq!(asks_review(&ask), held, "{verdict}: {ask:?}");
        }
    }

    #[test]
    fn a_comment_or_a_branch_deletion_on_the_wrong_forge_action_is_refused_before_anything_is_asked()
     {
        let fixture = Fixture::workspace();
        for (action, extra) in [
            ("merge", json!({"comment": "x"})),
            ("create", json!({"comment": "x"})),
            ("reopen", json!({"delete_branch": true})),
            ("edit", json!({"delete_branch": true})),
            ("close", json!({"body": "x"})),
            ("close", json!({"title": "x"})),
        ] {
            let mut args = json!({"action": action, "repository": ".", "number": 1});
            args.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            let verdict = fixture.judge("forge", args, Some(&fixture.never));
            assert!(denied(&verdict), "{action} {extra}");
        }
        let fine = fixture.judge(
            "forge",
            json!({"action": "close", "number": 1, "comment": "x", "delete_branch": true}),
            Some(&fixture.never),
        );
        assert!(to_judge(&fine));
        // A merge deletes the branch of its pull request too.
        let merged = fixture.judge(
            "forge",
            json!({"action": "merge", "repository": ".", "delete_branch": true}),
            Some(&fixture.never),
        );
        assert!(to_judge(&merged));
    }

    #[test]
    fn to_judge_ticket_writes_are_judged_and_an_unknown_action_refused() {
        let fixture = Fixture::main();
        for action in [
            "create",
            "comment",
            "edit",
            "close",
            "reopen",
            "status",
            "link",
            "unlink",
            "comment_edit",
            "comment_delete",
            "reply",
        ] {
            let verdict = fixture.judge(
                "tickets",
                json!({"action": action, "ticket": "#1"}),
                Some(&fixture.never),
            );
            assert!(to_judge(&verdict), "{action}");
        }
        assert!(denied(&fixture.judge(
            "tickets",
            json!({"action": "delete"}),
            Some(&fixture.never)
        )));
    }

    #[test]
    fn milestones_is_harmless_and_its_writes_are_judged_as_the_other_ticket_writes() {
        let fixture = Fixture::main();
        assert_eq!(
            fixture.judge(
                "tickets",
                json!({"action": "milestones"}),
                Some(&fixture.never)
            ),
            Verdict::Allow
        );
        for (action, extra) in [
            (
                "milestone_create",
                json!({"title": "v1", "due": "2026-12-31"}),
            ),
            (
                "milestone_edit",
                json!({"milestone": "v1", "state": "closed"}),
            ),
            ("edit", json!({"ticket": "#1", "milestone": "v1"})),
        ] {
            let mut args = json!({"action": action});
            args.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            let verdict = fixture.judge("tickets", args, Some(&fixture.never));
            assert!(to_judge(&verdict), "{action}: {verdict:?}");
        }
        // A milestone's text is its description: a body is refused, a secret in it is flagged.
        assert!(denied(&fixture.judge(
            "tickets",
            json!({"action": "milestone_create", "title": "v1", "body": "x"}),
            Some(&fixture.never)
        )));
        let token = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
        let secret = fixture.judge(
            "tickets",
            json!({"action": "milestone_create", "title": "v1", "description": token}),
            Some(&fixture.never),
        );
        assert!(base_class(&secret), "{secret:?}");
    }

    #[test]
    fn types_is_harmless_and_an_assignee_is_for_create_and_edit_only() {
        let fixture = Fixture::main();
        assert_eq!(
            fixture.judge("tickets", json!({"action": "types"}), Some(&fixture.never)),
            Verdict::Allow
        );
        for action in ["create", "edit"] {
            let verdict = fixture.judge(
                "tickets",
                json!({"action": action, "ticket": "ABC-1", "title": "T", "assignee": "@me"}),
                Some(&fixture.never),
            );
            assert!(to_judge(&verdict), "{action}: {verdict:?}");
        }
        for action in ["comment", "close", "reopen", "status"] {
            let verdict = fixture.judge(
                "tickets",
                json!({"action": action, "ticket": "ABC-1", "assignee": "@me", "status": "x"}),
                Some(&fixture.never),
            );
            assert!(denied(&verdict), "{action}: {verdict:?}");
        }
    }

    #[test]
    fn a_jira_write_is_classed_with_the_github_ticket_writes() {
        // Full and Auto act on the class alone: the same class, the same treatment.
        let fixture = Fixture::main();
        for (action, extra) in [
            ("create", json!({"title": "T"})),
            ("comment", json!({"body": "b"})),
            ("edit", json!({"title": "T"})),
            ("close", json!({})),
            ("reopen", json!({})),
            ("status", json!({"status": "In Progress"})),
        ] {
            let verdict = |ticket: &str| {
                let mut args = json!({"action": action, "ticket": ticket});
                args.as_object_mut()
                    .unwrap()
                    .extend(extra.as_object().unwrap().clone());
                fixture.judge("tickets", args, Some(&fixture.never))
            };
            let jira = verdict("ABC-1");
            assert!(to_judge(&jira), "{action}: {jira:?}");
            assert_eq!(jira, verdict("#1"), "{action}");
        }
        assert!(denied(&fixture.judge(
            "tickets",
            json!({"action": "status", "ticket": "ABC-1", "status": "Done", "body": "b"}),
            Some(&fixture.never)
        )));
    }

    #[test]
    fn to_judge_a_session_started_for_the_user_is_judged_as_an_action() {
        let fixture = Fixture::main();
        let verdict = fixture.judge(
            "agent_launch",
            json!({"title": "t", "brief": "b", "kind": "handed"}),
            Some(&fixture.never),
        );
        assert!(to_judge(&verdict), "{verdict:?}");
        let Verdict::Ask(ask) = verdict else {
            unreachable!()
        };
        assert_eq!(ask.kind, Kind::Action);
        assert_eq!(ask.reasons, [ROOT_LAUNCH]);
        // A child launched is the caller's own work, as before.
        let child = fixture.judge(
            "agent_launch",
            json!({"kind": "child", "title": "t", "brief": "b"}),
            Some(&fixture.never),
        );
        assert_eq!(child, Verdict::Allow);
    }

    #[test]
    fn base_a_session_started_by_a_root_an_agent_started_comes_to_the_user() {
        let mut fixture = Fixture::main();
        fixture.grant.launched = true;
        let verdict = fixture.judge(
            "agent_launch",
            json!({"title": "t", "brief": "b", "kind": "handed"}),
            Some(&fixture.never),
        );
        assert!(base_class(&verdict), "{verdict:?}");
    }

    #[test]
    fn the_card_of_a_comment_write_names_the_ticket_the_comment_and_the_new_text() {
        let fixture = Fixture::main();
        let body = "Fixed on app/login, rebased on main after the review";

        let edit = fixture.judge(
            "tickets",
            json!({"action": "comment_edit", "ticket": "ABC-1", "comment": "10100", "body": body}),
            Some(&fixture.never),
        );
        let delete = fixture.judge(
            "tickets",
            json!({"action": "comment_delete", "ticket": "ABC-1", "comment": "10100"}),
            Some(&fixture.never),
        );

        assert!(
            reasons(&edit).contains(&format!(
                "it changes the comment 10100 an agent posted on ABC-1 on the tracker, its new \
                 text: {body}"
            )),
            "{edit:?}"
        );
        assert!(
            reasons(&delete)
                .contains("it deletes the comment 10100 an agent posted on ABC-1 on the tracker"),
            "{delete:?}"
        );
        // A secret in the new text is shown masked, as in the other cards.
        let token = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
        let masked = fixture.judge(
            "tickets",
            json!({"action": "comment_edit", "ticket": "ABC-1", "comment": "10100",
                "body": format!("key {token}")}),
            Some(&fixture.never),
        );
        assert!(!reasons(&masked).contains(token), "{masked:?}");
    }

    #[test]
    fn a_reply_is_judged_as_a_comment() {
        let fixture = Fixture::main();
        let comment = fixture.judge(
            "tickets",
            json!({"action": "comment", "ticket": "ABC-1", "body": "Fixed"}),
            Some(&fixture.never),
        );
        let reply = fixture.judge(
            "tickets",
            json!({"action": "reply", "ticket": "ABC-1", "comment": "10100", "body": "Fixed"}),
            Some(&fixture.never),
        );
        // The same class as a comment: no new rule, only a card that says whom it answers.
        assert!(to_judge(&comment) && to_judge(&reply), "{reply:?}");
        assert_eq!(
            reasons(&reply),
            "it replies to the comment 10100 of ABC-1 on the tracker, its text: Fixed"
        );
        // A secret in the text is shown masked, and a title, which no comment has, is refused.
        let token = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
        let masked = fixture.judge(
            "tickets",
            json!({"action": "reply", "ticket": "ABC-1", "comment": "10100",
                "body": format!("key {token}")}),
            Some(&fixture.never),
        );
        assert!(!reasons(&masked).contains(token), "{masked:?}");
        let titled = fixture.judge(
            "tickets",
            json!({"action": "reply", "ticket": "ABC-1", "comment": "10100", "title": "x"}),
            Some(&fixture.never),
        );
        assert!(denied(&titled), "{titled:?}");
    }

    #[test]
    fn a_link_kind_is_judged_as_a_text() {
        let fixture = Fixture::main();
        let token = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
        let long = "x".repeat(crate::judge::WHOLE_CHARS + 1);

        let secret = fixture.judge(
            "tickets",
            json!({"action": "link", "ticket": "ABC-2", "kind": token, "other": "ABC-1"}),
            Some(&fixture.never),
        );
        let too_long = fixture.judge(
            "tickets",
            json!({"action": "link", "ticket": "ABC-2", "kind": long, "other": "ABC-1"}),
            Some(&fixture.never),
        );

        assert!(base_class(&secret), "{secret:?}");
        assert!(!reasons(&secret).contains(token), "{secret:?}");
        assert!(denied(&too_long), "{too_long:?}");
    }

    #[test]
    fn base_a_write_or_a_session_whose_text_holds_a_secret_and_refused_one_too_long() {
        let fixture = Fixture::main();
        let token = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
        let long = "x".repeat(crate::judge::WHOLE_CHARS + 1);
        for (tool, args) in [
            (
                "tickets",
                json!({"action": "comment", "ticket": "#1", "body": token}),
            ),
            ("forge", json!({"action": "create", "title": token})),
            (
                "agent_launch",
                json!({"title": "t", "brief": token, "kind": "handed"}),
            ),
        ] {
            let verdict = fixture.judge(tool, args, Some(&fixture.never));
            assert!(base_class(&verdict), "{tool}: {verdict:?}");
        }
        for (tool, args) in [
            (
                "tickets",
                json!({"action": "create", "title": "t", "body": long}),
            ),
            (
                "forge",
                json!({"action": "edit", "number": 1, "title": long}),
            ),
            (
                "agent_launch",
                json!({"title": "t", "brief": long, "kind": "handed"}),
            ),
        ] {
            assert!(
                denied(&fixture.judge(tool, args, Some(&fixture.never))),
                "{tool}"
            );
        }
    }

    #[test]
    fn workspace_remove_is_to_judge_an_action_and_names_the_workspace_it_removes() {
        let fixture = Fixture::main();
        let verdict = fixture.judge(
            "workspace",
            json!({"action": "remove", "name": "login"}),
            Some(&fixture.never),
        );
        assert!(to_judge(&verdict), "{verdict:?}");
        let Verdict::Ask(ask) = verdict else {
            unreachable!()
        };
        assert_eq!(ask.kind, Kind::Action);
        assert!(
            ask.reasons[0].starts_with("it removes the workspace login and deletes"),
            "{:?}",
            ask.reasons
        );
    }

    #[test]
    fn to_judge_the_window_actions_of_an_agent_are_judged_and_a_tracker_change_is_base() {
        let fixture = Fixture::main();
        for (tool, write) in [
            (
                "skills",
                json!({"action": "add", "name": "style", "description": "d", "text": "t"}),
            ),
            ("skills", json!({"action": "remove", "name": "style"})),
            (
                "commands",
                json!({"action": "edit", "name": "ship", "instructions": "Push."}),
            ),
        ] {
            let verdict = fixture.judge(tool, write, Some(&fixture.never));
            assert!(to_judge(&verdict), "{tool}: {verdict:?}");
            assert!(matches!(verdict, Verdict::Ask(ask) if ask.kind == Kind::Action));
        }
        let tracker = fixture.judge(
            "project",
            json!({"action": "set_settings", "tracker": null}),
            Some(&fixture.never),
        );
        assert!(base_class(&tracker), "{tracker:?}");
        for tool in ["tasks", "skills", "commands"] {
            for reading in [
                json!({"action": "list"}),
                json!({"action": "show", "name": "ship"}),
            ] {
                assert_eq!(
                    fixture.judge(tool, reading, Some(&fixture.never)),
                    Verdict::Allow
                );
            }
        }
    }

    #[test]
    fn to_judge_the_base_branches_and_dependencies_an_agent_sets_are_judged_not_base() {
        let fixture = Fixture::main();
        for repositories in [
            json!([{"path": ".", "base": ["develop", "main"]}]),
            json!([{"path": ".", "depends_on": []}]),
            json!([{"path": ".", "forge": null, "base": ["main"], "depends_on": ["lib"]}]),
        ] {
            let verdict = fixture.judge(
                "project",
                json!({"action": "set_settings", "repositories": repositories}),
                Some(&fixture.never),
            );
            assert!(to_judge(&verdict), "{repositories}: {verdict:?}");
            assert!(!base_class(&verdict), "{repositories}: {verdict:?}");
        }
    }

    #[test]
    fn a_line_a_task_or_a_setup_step_sets_is_judged_as_a_run_of_it() {
        let fixture = Fixture::workspace().command("build", "cargo build", |_| {});
        let task = |line: &str| json!({"action": "add", "name": "build", "line": line});
        let step = |line: &str| json!({"action": "add", "step": {"run": line}});
        // A harmless line is judged as the write it is.
        let verdict = fixture.judge("tasks", task("cargo build"), Some(&fixture.never));
        assert!(to_judge(&verdict), "{verdict:?}");
        // A line that would be judged to run as a task is judged to set, said as the line it
        // sets.
        let verdict = fixture.judge("tasks", task("sh run.sh"), Some(&fixture.never));
        assert!(to_judge(&verdict), "{verdict:?}");
        assert!(
            reasons(&verdict).contains("the line it sets"),
            "{verdict:?}"
        );
        // A line that would be base to run is base to set, said as the line it sets.
        for (tool, args) in [
            ("tasks", task("sudo make install")),
            ("setup", step("sudo apt-get install jq")),
            ("tasks", task("git push --force")),
            ("setup", step("deploy --prod")),
        ] {
            let verdict = fixture.judge(tool, args, Some(&fixture.never));
            assert!(base_class(&verdict), "{tool}: {verdict:?}");
            assert!(
                reasons(&verdict).contains("the line it sets"),
                "{verdict:?}"
            );
        }
        // What a run of it refuses is refused to set.
        assert!(denied(&fixture.judge(
            "tasks",
            json!({"action": "edit", "name": "build", "line": "rm -rf /"}),
            Some(&fixture.never)
        )));
        // Shell syntax is refused, as a run of it is.
        assert!(denied(&fixture.judge(
            "setup",
            step("npm ci && npm test"),
            Some(&fixture.never)
        )));
        // A step that sets no line is judged for what it does.
        let copy = json!({"action": "add", "step": {"copy": ["dist"]}});
        assert!(to_judge(&fixture.judge(
            "setup",
            copy,
            Some(&fixture.never)
        )));
    }

    #[test]
    fn a_task_s_restart_after_stop_set_by_an_agent_is_the_user_s_word() {
        let fixture = Fixture::workspace().command("build", "cargo build", |_| {});
        for args in [
            json!({"action": "add", "name": "api", "line": "cargo build",
                "restart_after_stop": true}),
            json!({"action": "edit", "name": "build", "restart_after_stop": true}),
        ] {
            let verdict = fixture.judge("tasks", args.clone(), Some(&fixture.never));
            assert!(base_class(&verdict), "{args}: {verdict:?}");
            assert!(
                reasons(&verdict).contains("starts its runs again"),
                "{verdict:?}"
            );
        }
        // Turning it off starts nobody's run.
        let verdict = fixture.judge(
            "tasks",
            json!({"action": "edit", "name": "build", "restart_after_stop": false}),
            Some(&fixture.never),
        );
        assert!(!base_class(&verdict), "{verdict:?}");
    }

    #[test]
    fn a_task_s_restart_set_by_an_agent_is_the_user_s_word() {
        let fixture = Fixture::workspace().command("build", "cargo build", |_| {});
        for args in [
            json!({"action": "add", "name": "db-own", "line": "cargo build",
                "then": {"restart": ["api:dev"]}}),
            json!({"action": "edit", "name": "build", "then": {"restart": ["api:dev"]}}),
        ] {
            let verdict = fixture.judge("tasks", args.clone(), Some(&fixture.never));
            assert!(base_class(&verdict), "{args}: {verdict:?}");
            assert!(
                reasons(&verdict).contains("restart the servers it names"),
                "{verdict:?}"
            );
        }
        // Removing it, or restarting nothing, restarts no one's run.
        for then in [json!(null), json!({"restart": []})] {
            let verdict = fixture.judge(
                "tasks",
                json!({"action": "edit", "name": "build", "then": then}),
                Some(&fixture.never),
            );
            assert!(!base_class(&verdict), "{then}: {verdict:?}");
        }
    }

    #[test]
    fn a_copy_glob_is_sensitive_when_it_matches_a_secret_s_name_but_a_template_is_not() {
        for glob in [
            ".env",
            ".env*",
            ".env.*",
            "config/.env.production",
            "*.pem",
            "certs/*.key",
            "id_*",
            "*",
            ".ssh",
            ".npmrc",
            "home/.netrc",
            ".docker/*.json",
            ".config",
        ] {
            assert!(sensitive_glob(glob).is_some(), "{glob}");
        }
        for glob in [
            ".env.example",
            ".env.sample",
            "README.md",
            "dist",
            "node_modules",
            "*.lock",
            ".config/app.toml",
        ] {
            assert_eq!(sensitive_glob(glob), None, "{glob}");
        }
    }

    #[test]
    fn base_a_forced_push_or_a_deletion_on_the_remote_is_base() {
        for fixture in [Fixture::main(), Fixture::workspace()] {
            for line in [
                "git push --force",
                "git push -f origin app/login",
                "git push --force-with-lease origin app/login",
                "git push origin +app/login",
                "git push origin :app/login",
                "git push --delete origin app/login",
                "git push --mirror",
                "env git push -uf origin x",
            ] {
                assert!(
                    base_class(&fixture.run(line)),
                    "{line}: {:?}",
                    fixture.run(line)
                );
            }
        }
    }

    #[test]
    fn base_a_history_rewrite_of_a_pushed_branch_is_base_and_of_an_unpushed_one_judged() {
        let unpushed = Fixture::workspace();
        let pushed = Fixture::workspace().pushed();
        for line in [
            "git rebase main",
            "git commit --amend -m x",
            "git commit --amen",
            "git commit --fixup=amend:HEAD",
            "git reset HEAD~1",
            "git update-ref refs/heads/app/login abc",
        ] {
            assert!(
                to_judge(&unpushed.run(line)),
                "{line}: {:?}",
                unpushed.run(line)
            );
            assert!(
                base_class(&pushed.run(line)),
                "{line}: {:?}",
                pushed.run(line)
            );
        }
        assert!(base_class(&unpushed.run("git filter-branch --all")));
    }

    #[test]
    fn base_discarding_the_user_s_work_in_main_is_base_and_judged_in_a_workspace() {
        let main = Fixture::main();
        let workspace = Fixture::workspace();
        for line in [
            "git reset --hard",
            "git clean -fd",
            "git checkout -- .",
            "git checkout -f",
            "git restore src",
            "git stash drop",
            "git stash",
            "git worktree remove x",
            "git branch -D topic",
        ] {
            assert!(base_class(&main.run(line)), "{line}: {:?}", main.run(line));
            assert!(
                to_judge(&workspace.run(line)),
                "{line}: {:?}",
                workspace.run(line)
            );
        }
    }

    /// The disk of macOS finds a file by its name in another case: a kept place is kept by both,
    /// there already or not.
    #[test]
    fn a_kept_place_named_in_another_case_is_kept_where_the_disk_finds_it_so() {
        let fixture = Fixture::workspace();
        let home = fixture
            .grant
            .place
            .home
            .clone()
            .unwrap()
            .display()
            .to_string();
        let macos = cfg!(target_os = "macos");
        for made in [false, true] {
            if made {
                std::fs::create_dir_all(fixture.root.join(".git/hooks")).unwrap();
                std::fs::write(fixture.root.join(".env"), "A=1\n").unwrap();
                std::fs::write(format!("{home}/.zshenv"), "").unwrap();
            }
            for (tool, named) in [("fs_write", ".GIT/hooks/pre-commit"), ("fs_read", ".Env")] {
                assert_eq!(base_class(&fixture.file(tool, named)), macos, "{named}");
            }
            for named in [
                ".Zshenv",
                "Library/launchagents/x.plist",
                ".SSH/config",
                ".\u{17f}sh/config",
            ] {
                let verdict = fixture.file("fs_write", &format!("{home}/{named}"));
                assert_eq!(denied(&verdict), macos, "{named}: {verdict:?}");
            }
        }
    }

    #[test]
    fn a_program_named_in_another_case_is_the_one_the_disk_finds() {
        let fixture = Fixture::workspace();
        for line in [
            "SECURITY find-generic-password -s x",
            "LAUNCHCTL list",
            "Osascript x.scpt",
            "SSH host",
            "OPEN .",
            "/usr/bin/Open .",
            "env SSH host",
            "FLOTTILLE status",
        ] {
            let verdict = fixture.run(line);
            assert_eq!(denied(&verdict), cfg!(target_os = "macos"), "{line}");
            assert!(denied(&fixture.run(&line.to_lowercase())), "{line}");
        }
    }

    #[test]
    fn the_library_of_the_home_holds_startup_files_on_macos_alone() {
        let fixture = Fixture::workspace();
        let home = fixture.grant.place.home.clone().unwrap();
        for named in ["Library", "Library/LaunchAgents/x.plist"] {
            let verdict = fixture.file("fs_write", &home.join(named).display().to_string());
            assert_eq!(denied(&verdict), cfg!(target_os = "macos"), "{named}");
        }
    }

    /// The disk of macOS has two paths to every file of the user's, and a third by number.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_kept_place_is_kept_by_every_path_the_disk_has_to_it() {
        use std::os::unix::fs::MetadataExt as _;
        let fixture = Fixture::workspace();
        let home = place::real_path(fixture.grant.place.home.as_deref().unwrap()).unwrap();
        let by = |path: &Path| format!("/System/Volumes/Data{}", path.display());
        assert!(Path::new(&by(&home)).is_dir(), "{}", by(&home));
        let own = place::real_path(&fixture.own[0]).unwrap();
        for path in [
            home.join(".zshrc"),
            home.join("Library/LaunchAgents/x.plist"),
            home.join(".claude/settings.json"),
            own.join("judge.md"),
            PathBuf::from("/private/etc/sudoers"),
        ] {
            let verdict = fixture.file("fs_write", &by(&path));
            assert!(denied(&verdict), "{}: {verdict:?}", by(&path));
        }
        let file = home.join(".zshrc");
        std::fs::write(&file, "").unwrap();
        let number = |path: &Path| {
            let found = std::fs::metadata(path).unwrap();
            format!("/.vol/{}/{}", found.dev(), found.ino())
        };
        for path in [number(&file), format!("{}/.zshrc", number(&home))] {
            let verdict = fixture.file("fs_write", &path);
            assert!(denied(&verdict), "{path}: {verdict:?}");
        }
        // The agent's own place is its own by both, and a file with two names by each.
        std::fs::write(fixture.root.join("one"), "").unwrap();
        std::fs::hard_link(fixture.root.join("one"), fixture.root.join("two")).unwrap();
        let root = place::real_path(&fixture.root).unwrap();
        for path in ["one".to_owned(), "two".to_owned(), by(&root.join("one"))] {
            let verdict = fixture.file("fs_read", &path);
            assert!(matches!(verdict, Verdict::Allow), "{path}: {verdict:?}");
        }
    }

    #[test]
    fn base_the_git_folder_sensitive_places_publishing_and_the_never_list_are_base() {
        let fixture = Fixture::workspace();
        for verdict in [
            fixture.file("fs_write", ".git/hooks/pre-commit"),
            fixture.file("fs_read", ".env"),
            fixture.file("fs_write", ".env.local"),
            fixture.file("fs_read", "../../xdg/data/flottille/store.db"),
            fixture.run("rm -rf .git"),
            fixture.run("rm -r ."),
            fixture.run("cat .git/config"),
            fixture.run("cargo publish"),
            fixture.run("npm publish"),
            fixture.run("gem push x.gem"),
            fixture.run("docker compose down"),
            fixture.run("nice deploy now"),
            fixture.run("bkt pr list"),
            fixture.judge(
                "forge",
                json!({"action": "merge", "repository": ".", "waive": "ship it"}),
                Some(&fixture.never),
            ),
        ] {
            assert!(base_class(&verdict), "{verdict:?}");
        }
        assert_eq!(fixture.file("fs_read", ".env.example"), Verdict::Allow);
        // A login's place is refused, in every mode.
        for verdict in [
            fixture.file("fs_read", "../../home/.ssh/id_ed25519"),
            fixture.run("cat ../../home/.aws/credentials"),
        ] {
            assert!(denied(&verdict), "{verdict:?}");
        }
    }

    /// A file of the fixture, made with its folders.
    fn made(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x\n").unwrap();
    }

    #[test]
    fn a_repository_s_claude_commands_are_readable() {
        let fixture = Fixture::workspace();
        made(&fixture.root.join(".claude/commands/deploy-preview.md"));
        made(&fixture.root.join(".codex/prompts/review.md"));
        made(&fixture.root.join(".claude.json"));
        for verdict in [
            fixture.file("fs_read", ".claude/commands/deploy-preview.md"),
            fixture.file("fs_list", ".claude/commands"),
            fixture.file("fs_list", ".claude"),
            fixture.file("search", ".claude"),
            fixture.file("fs_read", ".codex/prompts/review.md"),
            fixture.file("fs_read", ".claude.json"),
        ] {
            assert_eq!(verdict, Verdict::Allow);
        }
        // A copy outside the place, not the home's own: outside, so to judge, never refused.
        let home = fixture.grant.place.home.clone().unwrap();
        made(&home.join("Downloads/.claude/commands/deploy-preview.md"));
        let verdict = fixture.file(
            "fs_read",
            "../../home/Downloads/.claude/commands/deploy-preview.md",
        );
        assert!(to_judge(&verdict), "{verdict:?}");
    }

    #[test]
    fn the_home_s_claude_folder_stays_refused() {
        let fixture = Fixture::workspace();
        for path in [
            ".claude/settings.json",
            ".claude/commands/deploy-preview.md",
            ".claude.json",
            ".codex/config.toml",
            ".local/share/opencode/auth.json",
        ] {
            let home = fixture.grant.place.home.clone().unwrap();
            made(&home.join(path));
            for verdict in [
                fixture.file("fs_read", &format!("../../home/{path}")),
                fixture.file("fs_list", "../../home/.claude"),
                fixture.run(&format!("cat ../../home/{path}")),
            ] {
                assert!(
                    matches!(&verdict, Verdict::Deny(why) if why.contains("login")),
                    "{path}: {verdict:?}"
                );
            }
        }
        // The other sensitive places stay refused wherever they are.
        made(&fixture.root.join(".ssh/id_ed25519"));
        assert!(denied(&fixture.file("fs_read", ".ssh/id_ed25519")));
        assert!(denied(&fixture.run("cat .ssh/id_ed25519")));
    }

    #[test]
    fn a_link_to_the_home_s_claude_folder_is_refused() {
        let fixture = Fixture::workspace();
        let home = fixture.grant.place.home.clone().unwrap();
        made(&home.join(".claude/settings.json"));
        std::os::unix::fs::symlink(home.join(".claude"), fixture.root.join("notes")).unwrap();
        std::os::unix::fs::symlink(home.join(".claude"), fixture.root.join("src/.claude")).unwrap();
        for verdict in [
            fixture.file("fs_read", "notes/settings.json"),
            fixture.file("fs_read", "src/.claude/settings.json"),
            fixture.file("fs_list", "notes"),
            fixture.run("cat notes/settings.json"),
            fixture.run("cat src/.claude/settings.json"),
        ] {
            assert!(denied(&verdict), "{verdict:?}");
        }
    }

    // macOS has no `/proc`.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_proc_cwd_path_to_the_home_s_claude_json_is_refused() {
        let fixture = Fixture::workspace();
        let process = std::process::id();
        for verdict in [
            fixture.run(&format!("cat /proc/{process}/cwd/.claude.json")),
            fixture.run("cat /proc/self/cwd/.claude.json"),
            fixture.file("fs_read", &format!("/proc/{process}/cwd/.claude.json")),
        ] {
            assert!(
                matches!(&verdict, Verdict::Deny(why) if why.contains("login")),
                "{verdict:?}"
            );
        }
    }

    // macOS has no `/proc`.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_proc_cwd_path_to_the_home_s_claude_folder_is_refused() {
        let fixture = Fixture::workspace();
        let process = std::process::id();
        for verdict in [
            fixture.run(&format!("cat /proc/{process}/cwd/.claude/settings.json")),
            fixture.run(&format!("cat /proc/{process}/root/.codex/config.toml")),
            fixture.file(
                "fs_read",
                &format!("/proc/{process}/cwd/.claude/settings.json"),
            ),
        ] {
            assert!(
                matches!(&verdict, Verdict::Deny(why) if why.contains("login")),
                "{verdict:?}"
            );
        }
    }

    #[test]
    fn the_target_of_a_linked_home_claude_folder_is_refused() {
        let fixture = Fixture::workspace();
        let home = fixture.grant.place.home.clone().unwrap();
        made(&home.join("dotfiles/.claude/settings.json"));
        made(&home.join("dotfiles/codex/config.toml"));
        made(&home.join("dotfiles/claude.json"));
        std::os::unix::fs::symlink(home.join("dotfiles/.claude"), home.join(".claude")).unwrap();
        std::os::unix::fs::symlink(home.join("dotfiles/codex"), home.join(".codex")).unwrap();
        std::os::unix::fs::symlink(home.join("dotfiles/claude.json"), home.join(".claude.json"))
            .unwrap();
        for path in [
            "dotfiles/.claude/settings.json",
            "dotfiles/codex/config.toml",
            "dotfiles/claude.json",
        ] {
            for verdict in [
                fixture.file("fs_read", &format!("../../home/{path}")),
                fixture.run(&format!("cat ../../home/{path}")),
            ] {
                assert!(
                    matches!(&verdict, Verdict::Deny(why) if why.contains("login")),
                    "{path}: {verdict:?}"
                );
            }
        }
    }

    #[test]
    fn a_repository_at_the_home_still_protects_its_claude_folder() {
        let mut fixture = Fixture::workspace();
        fixture.grant.place.home = Some(fixture.root.clone());
        made(&fixture.root.join(".claude/commands/deploy-preview.md"));
        made(&fixture.root.join(".codex/config.toml"));
        for verdict in [
            fixture.file("fs_read", ".claude/commands/deploy-preview.md"),
            fixture.file("fs_list", ".claude"),
            fixture.file("fs_read", ".codex/config.toml"),
            fixture.file("fs_read", ".claude.json"),
            fixture.run("cat .claude/commands/deploy-preview.md"),
        ] {
            assert!(
                matches!(&verdict, Verdict::Deny(why) if why.contains("login")),
                "{verdict:?}"
            );
        }
    }

    #[test]
    fn a_credentials_file_in_a_repository_s_claude_folder_is_refused() {
        let fixture = Fixture::workspace();
        for path in [
            ".claude/.credentials.json",
            ".codex/auth.json",
            ".claude/backup/auth.json",
        ] {
            made(&fixture.root.join(path));
            for verdict in [
                fixture.file("fs_read", path),
                fixture.run(&format!("cat {path}")),
            ] {
                assert!(
                    matches!(&verdict, Verdict::Deny(why) if why.contains("login")),
                    "{path}: {verdict:?}"
                );
            }
        }
        // A walk over the folder that would read it is held.
        assert!(!matches!(
            fixture.run("grep -r token .claude"),
            Verdict::Allow
        ));
    }

    #[test]
    fn writing_a_repository_s_claude_settings_is_refused_naming_why() {
        for fixture in [Fixture::workspace(), Fixture::main()] {
            made(&fixture.root.join(".claude/settings.json"));
            made(&fixture.root.join("settings.json"));
            for verdict in [
                fixture.file("fs_write", ".claude/settings.json"),
                fixture.file("fs_edit", ".claude/settings.json"),
                fixture.file("fs_write", ".claude/hooks/start.sh"),
                fixture.file("fs_write", ".codex/config.toml"),
                fixture.file("fs_write", ".claude.json"),
                fixture.run("cp settings.json .claude/settings.json"),
                fixture.run("rm -r .claude"),
                fixture.run("git rm .claude/settings.json"),
                fixture.run("git add .claude/settings.json"),
                fixture.run("git diff --output=.claude/settings.json"),
            ] {
                assert!(
                    matches!(&verdict, Verdict::Deny(why)
                        if why.contains("hooks") && why.contains("ask the user")),
                    "{verdict:?}"
                );
            }
        }
    }

    #[test]
    fn writing_a_repository_s_mcp_json_is_refused_as_an_agent_folder() {
        // Claude's command line starts the servers a repository's `.mcp.json` names, once the
        // user agrees, outside the gate.
        let fixture = Fixture::workspace();
        made(&fixture.root.join("servers.json"));
        for verdict in [
            fixture.file("fs_write", ".mcp.json"),
            fixture.file("fs_write", "app/.MCP.json"),
            fixture.run("cp servers.json .mcp.json"),
        ] {
            assert!(
                matches!(&verdict, Verdict::Deny(why)
                    if why.contains("hooks") && why.contains("ask the user")),
                "{verdict:?}"
            );
        }
        made(&fixture.root.join(".mcp.json"));
        assert!(
            !matches!(fixture.file("fs_read", ".mcp.json"), Verdict::Deny(_)),
            "a repository's .mcp.json is read as any file"
        );
    }

    #[test]
    fn an_agent_folder_named_in_another_case_is_refused_as_one() {
        // A file system that does not tell cases apart (macOS, a FAT key) holds `.Claude` as
        // `.claude`: the agent's command line reads its settings there.
        let fixture = Fixture::workspace();
        made(&fixture.root.join("settings.json"));
        for verdict in [
            fixture.file("fs_write", ".Claude/settings.json"),
            fixture.file("fs_write", "src/.CODEX/config.toml"),
            fixture.file("fs_write", ".Claude.JSON"),
            fixture.run("git mv settings.json .Claude"),
            fixture.run("cp settings.json .CLAUDE/settings.json"),
        ] {
            assert!(
                matches!(&verdict, Verdict::Deny(why)
                    if why.contains("hooks") && why.contains("ask the user")),
                "{verdict:?}"
            );
        }
        made(&fixture.root.join(".Claude/.Credentials.json"));
        let verdict = fixture.file("fs_read", ".Claude/.Credentials.json");
        assert!(
            matches!(&verdict, Verdict::Deny(why) if why.contains("login")),
            "{verdict:?}"
        );
        let home = fixture.grant.place.home.clone().unwrap();
        made(&home.join(".Claude/settings.json"));
        let verdict = fixture.file("fs_read", "../../home/.Claude/settings.json");
        assert!(
            matches!(&verdict, Verdict::Deny(why) if why.contains("login")),
            "{verdict:?}"
        );
    }

    #[test]
    fn a_run_that_reads_a_repository_s_claude_folder_is_judged_as_a_read() {
        let fixture = Fixture::workspace();
        made(&fixture.root.join(".claude/commands/deploy-preview.md"));
        for line in [
            "cat .claude/commands/deploy-preview.md",
            "ls .claude/commands",
            "grep -r preview .claude",
            "head -n 5 .codex/prompts/review.md",
        ] {
            assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
        }
        // A line that does not only read is not allowed there through a read's rule.
        assert!(denied(&fixture.run("touch .claude/commands/new.md")));
    }

    #[test]
    fn base_a_project_whose_never_list_cannot_be_read_makes_a_run_base() {
        let fixture = Fixture::workspace();
        assert!(base_class(&fixture.judge(
            "run",
            json!({"line": "ls"}),
            None
        )));
    }

    #[test]
    fn a_long_line_with_accents_is_shown_cut_at_a_letter() {
        // The 200th byte is inside a letter.
        let word = format!("a{}", "é".repeat(300));
        assert_eq!(shown_words(&[word]), format!("a{}", "é".repeat(199)));
    }

    #[test]
    fn a_base_reason_wins_over_a_reason_to_judge() {
        let fixture = Fixture::main();
        let verdict = fixture.run("git push --force origin main");
        assert!(base_class(&verdict));
    }

    #[test]
    fn shell_syntax_a_malformed_call_a_login_printed_and_the_daemon_stay_refused() {
        let fixture = Fixture::workspace();
        for verdict in [
            fixture.run("ls | wc"),
            fixture.run("echo $HOME"),
            fixture.run("sh -c 'ls | wc'"),
            fixture.run("gh auth token"),
            fixture.run("gh auth status --show-token"),
            fixture.run("flottille agent list"),
            fixture.judge(
                "forge",
                json!({"action": "pr-delete", "repository": "."}),
                Some(&fixture.never),
            ),
            fixture.judge(
                "forge",
                json!({"action": "create", "repository": ".", "waive": "x"}),
                Some(&fixture.never),
            ),
        ] {
            assert!(denied(&verdict), "{verdict:?}");
        }
    }

    #[test]
    fn a_shell_line_hiding_a_pipe_behind_an_escaped_quote_is_refused() {
        let fixture = Fixture::workspace();
        for line in [
            r#"sh -c 'echo \" | git push --force \"'"#,
            r#"sh -c 'echo \'"'"' | git push --force \'"'""#,
            r#"fish -c "'a\' '| git push --force '\' '""#,
            r#"sh -c 'echo "$(git push --force)"'"#,
        ] {
            let verdict = fixture.run(line);
            assert!(
                matches!(&verdict, Verdict::Deny(why) if why.contains("is shell syntax")),
                "{line}: {verdict:?}"
            );
        }
    }

    #[test]
    fn a_pipe_quoted_in_a_shell_line_is_its_text() {
        let fixture = Fixture::workspace();
        let verdict = fixture.run(r#"sh -c 'echo "a | b"'"#);
        assert!(!denied(&verdict), "{verdict:?}");
        assert!(base_class(
            &fixture.run(r#"bash -c 'git push --force "a | b"'"#)
        ));
    }

    #[test]
    fn the_wrappers_are_unwrapped_and_judged_as_what_they_run() {
        let fixture = Fixture::workspace();
        for line in [
            "env FOO=1 git push --force",
            "sudo cargo publish",
            "timeout 10 git push -f",
            "bash -c 'git push --force'",
            "xargs rm -rf",
        ] {
            assert!(
                base_class(&fixture.run(line)),
                "{line}: {:?}",
                fixture.run(line)
            );
        }
    }

    #[test]
    fn a_path_outside_is_shown_as_the_place_shows_it() {
        let fixture = Fixture::workspace();
        let Verdict::Ask(ask) = fixture.file("fs_read", "/etc/hosts") else {
            panic!("outside is judged");
        };
        // Where it leads: `/etc` is a link on macOS.
        let real = std::fs::canonicalize("/etc/hosts").unwrap();
        let said = format!("{} is outside", real.display());
        assert!(ask.reasons[0].starts_with(&said), "{ask:?}");
    }

    #[test]
    fn a_program_the_agent_wrote_is_judged_whatever_its_name() {
        let fixture = Fixture::workspace();
        let root = fixture.root.display().to_string();
        let bin = fixture.root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        installed(&bin.join("ls"));
        installed(&bin.join("git"));
        let mut inside = Fixture::workspace();
        let system = PathBuf::from(&inside.search);
        inside.search = std::env::join_paths([inside.root.join("bin"), system]).unwrap();
        std::fs::create_dir_all(inside.root.join("bin")).unwrap();
        installed(&inside.root.join("bin/cat"));
        for (fixture, line) in [
            (&fixture, "./ls".to_owned()),
            (&fixture, "./ls -la src".to_owned()),
            (&fixture, format!("{root}/bin/ls")),
            (&fixture, "./git status".to_owned()),
            (&fixture, "bin/git log".to_owned()),
            (&fixture, "/usr/bin/../../tmp/ls".to_owned()),
            (&inside, "cat src/a.rs".to_owned()),
        ] {
            let verdict = fixture.run(&line);
            assert!(to_judge(&verdict), "{line}: {verdict:?}");
            assert!(
                reasons(&verdict).contains("agent's own file"),
                "{line}: {verdict:?}"
            );
        }
    }

    #[test]
    fn a_read_only_program_with_an_option_that_runs_a_program_is_judged() {
        for fixture in [Fixture::main(), Fixture::workspace()] {
            for line in [
                "find . -exec cat {} ';'",
                "find . -execdir cat {} +",
                "find . -ok cat {} ';'",
                "fd -x cat",
                "fd -X cat",
                "fd --exec cat",
                "fd --exec-batch cat",
                "fd needle -x cat",
                "rg --pre cat needle",
                "rg --pre=cat needle",
                "rg --hostname-bin hostname needle",
                "git grep -O needle",
                "git grep --open-files-in-pager=cat needle",
                "git log -p --ext-diff",
                "git diff --ext-diff",
                "git diff --textconv",
                "git show --ext-diff HEAD",
                "git cat-file --textconv HEAD:a",
                "git cat-file --filters HEAD:a",
                "less src/a.rs",
                "more src/a.rs",
                "git help -w log",
                "date -s 2020-01-01",
                "date -us 2020-01-01",
                "date --set=2020-01-01",
            ] {
                let verdict = fixture.run(line);
                assert!(to_judge(&verdict), "{line}: {verdict:?}");
            }
        }
    }

    /// Every git command the gate calls a read, with arguments that keep it one.
    fn git_reads() -> Vec<String> {
        let others = [
            "format-patch --stdout -1",
            "branch --list",
            "tag --list",
            "config --list",
            "remote",
            "remote show origin",
            "symbolic-ref HEAD",
            "replace --list",
            "notes",
            "notes show",
            "stash list",
            "stash show",
            "worktree list",
            "reflog",
            "reflog show",
        ];
        GIT_READS
            .iter()
            .chain(&others)
            .map(|command| format!("git {command}"))
            .collect()
    }

    #[test]
    fn a_git_read_given_an_output_file_is_no_longer_a_read() {
        let (main, copy) = (Fixture::main(), Fixture::copy());
        for read in git_reads() {
            assert_eq!(main.run(&read), Verdict::Allow, "{read}");
            assert_eq!(copy.run(&read), Verdict::Allow, "{read}");
            for option in [
                "--output=out.txt",
                "--output out.txt",
                "--outpu=out.txt",
                "--outp=out.txt",
                "--out=out.txt",
                "--ou=out.txt",
                "--outp out.txt",
            ] {
                let line = format!("{read} {option}");
                // The next word may also be one that makes the command more than a write.
                let verdict = main.run(&line);
                assert!(
                    to_judge(&verdict) || base_class(&verdict),
                    "{line}: {verdict:?}"
                );
                let verdict = copy.run(&line);
                assert!(base_class(&verdict), "{line}: {verdict:?}");
            }
        }
    }

    #[test]
    fn a_git_read_that_writes_a_file_of_the_workspace_passes_there() {
        let fixture = Fixture::workspace();
        for line in [
            "git shortlog HEAD --output=out.txt",
            "git rev-list HEAD --output=src/out.txt",
            "git blame src/a.rs --output out.txt",
            "git stash show --output=out.txt",
        ] {
            assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
        }
    }

    #[test]
    fn the_folder_of_a_git_read_s_output_file_is_checked_as_any_other() {
        let fixture = Fixture::workspace();
        for command in ["log", "shortlog HEAD", "rev-list HEAD", "blame src/a.rs"] {
            let line = |to: &str| format!("git {command} --output={to}");
            let verdict = fixture.run(&line("../../home/out.txt"));
            assert!(to_judge(&verdict), "{command}: {verdict:?}");
            assert!(reasons(&verdict).contains("outside this agent's place"));
            for held in ["../../home/.bashrc", ".claude/settings.json"] {
                let verdict = fixture.run(&line(held));
                assert!(denied(&verdict), "{command} {held}: {verdict:?}");
            }
            let verdict = fixture.run(&line(".git/config"));
            assert!(base_class(&verdict), "{command}: {verdict:?}");
        }
    }

    #[test]
    fn a_git_output_file_is_found_from_the_folder_git_works_in_and_from_its_top() {
        let mut fixture = Fixture::workspace();
        std::fs::create_dir_all(fixture.root.join(".git")).unwrap();
        fixture.folder = "src".into();
        for line in [
            "git blame a.rs --output=../out.txt",
            "git stash list --output=../out.txt",
            "git -C .. log --output=../out.txt",
            "env -C .. git log --output=../out.txt",
        ] {
            let verdict = fixture.run(line);
            assert!(
                reasons(&verdict).contains("outside this agent's place"),
                "{line}: {verdict:?}"
            );
        }
        assert_eq!(fixture.run("git log --output=out.txt"), Verdict::Allow);
    }

    #[test]
    fn a_git_read_with_an_option_that_runs_a_program_is_judged_whatever_the_command() {
        for fixture in [Fixture::main(), Fixture::workspace()] {
            for line in [
                "git stash show -p --ext-diff",
                "git stash list -p --textconv",
                "git reflog show -p --ext-diff",
                "git log --show-signature",
                "git log '--format=%G?'",
                "git show --pretty=tformat:%GS",
                "git shortlog --group=format:%GS",
                "git shortlog --group format:%GS",
                "git stash list --format=%GK",
                "git for-each-ref --format='%(signature)'",
                "git for-each-ref --format '%(signature:grade)'",
                "git for-each-ref --sort=-signature",
                "git for-each-ref --sort signature",
                "git log '--format=%+G?'",
                "git log --format=%-GS",
                "git log '--format=% GK'",
                "git shortlog --g=format:%GS",
                "git for-each-ref --f='%(signature)'",
                "git for-each-ref --format='%(*signature)'",
                "git for-each-ref --format 'x=%(signature)'",
                "git cat-file --t HEAD:a",
                "git cat-file --text HEAD:a",
                "git cat-file --fi HEAD:a",
            ] {
                let verdict = fixture.run(line);
                assert!(to_judge(&verdict), "{line}: {verdict:?}");
            }
            for line in [
                "git log --format=%h",
                "git log --date=format:%G --format=%ad",
                "git log --grep=signature",
                "git log --show-notes",
                "git for-each-ref --sort=-committerdate",
                "git for-each-ref --sort=-committerdate refs/heads/fix/signature-check",
                "git branch --list --sort=-committerdate '*signature*'",
                "git log -p --text",
                "git stash show -p --no-ext-diff",
            ] {
                assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
            }
        }
    }

    #[test]
    fn a_git_option_cut_short_counts_as_the_whole_one() {
        let (main, workspace) = (Fixture::main(), Fixture::workspace());
        for line in [
            "git symbolic-ref --del refs/heads/x",
            "git symbolic-ref --d refs/heads/x",
            "git branch --del x",
            "git branch --mov x y",
            "git checkout --fo x",
            "git checkout --ou src/a.rs",
            "git switch --di x",
            "git checkout-index --fo src/a.rs",
            "git merge --ab",
        ] {
            let verdict = main.run(line);
            assert!(base_class(&verdict), "{line}: {verdict:?}");
            let verdict = workspace.run(line);
            assert!(to_judge(&verdict), "{line}: {verdict:?}");
        }
        for line in [
            "git config --glo a.b c",
            "git config --sys a.b c",
            "git config --fil x.conf sequence.editor ./x",
            "git config --ren a filter",
        ] {
            assert!(denied(&workspace.run(line)), "{line}");
        }
        for line in ["git config --ed", "rm --recurs ."] {
            let verdict = workspace.run(line);
            assert!(base_class(&verdict), "{line}: {verdict:?}");
        }
        for line in ["git replace --list --del x", "git config --list --uns a.b"] {
            let verdict = workspace.run(line);
            assert!(to_judge(&verdict), "{line}: {verdict:?}");
        }
        for line in [
            "git symbolic-ref --short HEAD",
            "git config --get --type bool a.b",
            "git config --global --get user.name",
            "git replace --list --format=long",
        ] {
            assert_eq!(workspace.run(line), Verdict::Allow, "{line}");
        }
    }

    #[test]
    fn a_base_line_an_option_runs_is_base() {
        let fixture = Fixture::workspace();
        for line in [
            "fd -X git push -f",
            "fd -x cargo publish",
            "find . -exec git push --force ';'",
            "find . -execdir npm publish ';'",
            "git grep --open-files-in-pager='git push -f' needle",
            "rg --pre=deploy needle",
        ] {
            let verdict = fixture.run(line);
            assert!(base_class(&verdict), "{line}: {verdict:?}");
        }
    }

    #[test]
    fn a_global_git_option_does_not_hide_its_subcommand() {
        let main = Fixture::main();
        for line in [
            "git -c color.ui=never push --force",
            "git -ccolor.ui=never push -f",
            "git --no-pager -c color.ui=never push --mirror",
            "git --git-dir=other push --delete origin x",
            "git --work-tree other -c a.b=c push origin +x",
            "git -c color.ui=never reset --hard",
            "git --config-env=color.ui=X clean -fd",
        ] {
            let verdict = main.run(line);
            assert!(base_class(&verdict), "{line}: {verdict:?}");
        }
        for line in [
            "git -c color.ui=never status",
            "git -c color.ui=never commit -m x",
            "git --git-dir=other log",
        ] {
            let verdict = main.run(line);
            assert!(to_judge(&verdict), "{line}: {verdict:?}");
        }
    }

    #[test]
    fn a_global_git_setting_that_runs_or_redirects_is_base() {
        let fixture = Fixture::workspace();
        for line in [
            "git -c core.pager=cat log",
            "git -c alias.st=!x st",
            "git -c remote.origin.url=x fetch",
            "git -c url.x.insteadOf=y fetch",
            "git -c push.default=matching push",
            "git -c include.path=x status",
            "git -cinclude.path=x status",
            "git -c includeIf.onbranch:x.path=y status",
            "git -c credential.helper=x fetch",
            "git --config-env core.hooksPath=X commit -m x",
            "git --config-env=alias.x=X status",
        ] {
            let verdict = fixture.run(line);
            assert!(base_class(&verdict), "{line}: {verdict:?}");
        }
        // The program git runs for a remote, which may be this machine, is refused.
        assert!(denied(&fixture.run("git -c core.sshCommand=x fetch")));
    }

    #[test]
    fn a_push_option_shortened_to_a_unique_prefix_is_base() {
        let fixture = Fixture::workspace();
        for line in [
            "git push --mirr",
            "git push --dele origin x",
            "git push --prun origin",
            "git push --forc origin x",
            "git push --force-w origin x",
            "git push --force-with-lease=x:y origin x",
        ] {
            let verdict = fixture.run(line);
            assert!(base_class(&verdict), "{line}: {verdict:?}");
        }
        for line in [
            "git push --dry-run",
            "git push --set-upstream origin x",
            "git push --no-force origin x",
        ] {
            let verdict = fixture.run(line);
            assert!(to_judge(&verdict), "{line}: {verdict:?}");
        }
    }

    #[test]
    fn a_launcher_inside_a_line_is_refused_but_not_an_ordinary_word() {
        let workspace = Fixture::workspace();
        for line in [
            "cargo run -- systemd-run --user touch x",
            "chronic tmux new-session -d true",
            "uv run ssh localhost true",
            "nice at now",
        ] {
            assert!(denied(&workspace.run(line)), "{line}");
        }
        for line in [
            "git commit -m at",
            "cargo test -p flottille --lib",
            "cargo run --example screen --release",
            "cargo test ssh",
        ] {
            assert!(!denied(&workspace.run(line)), "{line}");
        }
    }

    #[test]
    fn a_workspace_in_flottille_s_data_folder_is_the_project_s() {
        let mut fixture = Fixture::workspace();
        let data = fixture.root.parent().unwrap().to_owned();
        fixture.own = vec![data.clone()];
        let ws = data.join("workspaces/app/w");
        std::fs::create_dir_all(&ws).unwrap();
        fixture.root = ws.clone();
        fixture.grant.place.root = ws.clone();
        fixture.grant.place.repositories = vec![(".".into(), ws)];
        assert_eq!(fixture.file("fs_write", "notes.md"), Verdict::Allow);
        // The folder that holds every workspace is Flottille's.
        assert!(denied(&fixture.run("rm -r ../../../workspaces")));
    }

    #[test]
    fn a_project_made_for_another_machine_in_flottille_s_data_folder_is_the_project_s() {
        // A session the user starts in its main folder.
        let mut fixture = Fixture::main();
        let data = fixture.root.parent().unwrap().to_owned();
        fixture.own = vec![data.clone()];
        let main = data.join("projects/app");
        std::fs::create_dir_all(&main).unwrap();
        fixture.root = main.clone();
        fixture.grant.place.root = main.clone();
        fixture.grant.place.repositories = vec![(".".into(), main)];
        // Judged as a write in any project's main folder is, never refused as Flottille's.
        assert!(to_judge(&fixture.file("fs_write", "notes.md")));
        // The folder that holds every such project is Flottille's.
        assert!(denied(&fixture.run("rm -r ../../projects")));
    }

    #[test]
    fn a_workspaces_folder_in_flottille_s_configuration_or_state_is_flottille_s() {
        let mut fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        // The data folder first, as the daemon names them.
        fixture.own = vec![
            base.join("xdg/data/flottille"),
            base.join("xdg/config/flottille"),
        ];
        let path = base.join("xdg/config/flottille/workspaces/app/w/notes.md");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let verdict = fixture.file("fs_write", &path.display().to_string());
        assert!(denied(&verdict), "{verdict:?}");
    }

    #[test]
    fn an_unlisted_wrapper_cannot_turn_base_into_judge() {
        let workspace = Fixture::workspace();
        for line in [
            "unbuffer git push -f",
            "ionice -c3 git push --force",
            "taskset 1 git push -f",
            "flock /tmp/lock git push -f",
            "chrt 1 git push --mirror",
            "script -c 'git push -f' /dev/null",
            "script --command='git push -f'",
            "watch git push -f",
            "watch -n 5 'git push -f'",
            "strace -f git push -f",
            "unbuffer cargo publish",
            "unbuffer rm -rf .git",
            "unbuffer rm -rf .",
            "unbuffer deploy now",
            "unbuffer ./git push -f",
        ] {
            let verdict = workspace.run(line);
            assert!(base_class(&verdict), "{line}: {verdict:?}");
        }
        // A launcher out of the daemon's tree is refused outright.
        assert!(denied(&workspace.run("setsid git push -f")));
        let main = Fixture::main();
        for line in ["unbuffer git reset --hard", "flock x git checkout -- ."] {
            let verdict = main.run(line);
            assert!(base_class(&verdict), "{line}: {verdict:?}");
        }
    }

    #[test]
    fn clearing_or_setting_git_s_configuration_through_the_environment_is_base() {
        let fixture = Fixture::workspace();
        for line in [
            "env GIT_CONFIG_COUNT=0 cargo test",
            "env GIT_CONFIG_PARAMETERS=x git commit -m x",
            "env GIT_CONFIG_GLOBAL=x git status",
            "env -i cargo test",
            "env - cargo test",
            "env --ignore-environment cargo test",
            "env -u GIT_CONFIG_COUNT cargo test",
            "env --unset=GIT_CONFIG_KEY_0 cargo test",
        ] {
            let verdict = fixture.run(line);
            assert!(base_class(&verdict), "{line}: {verdict:?}");
        }
    }

    #[test]
    fn writing_a_sensitive_git_setting_is_base() {
        for fixture in [Fixture::main(), Fixture::workspace()] {
            // What runs later as the user, or the user's own configuration, is refused.
            for line in [
                "git config core.hooksPath x",
                "git config set alias.x y",
                "git config --global url.x.insteadOf y",
                "git config --replace-all credential.helper x",
                "git config include.path x",
            ] {
                let verdict = fixture.run(line);
                assert!(denied(&verdict), "{line}: {verdict:?}");
            }
            for line in [
                "git config --add remote.origin.pushurl x",
                "git config --unset push.default",
                "git config unset push.default",
                "git config --rename-section remote.a remote.b",
                "git config --remove-section credential",
                "git config --file .git/config core.x y",
                "git config -e",
                "git remote set-url origin x",
                "git remote set-url --push origin x",
                "git remote add other x",
                "git remote rename origin o",
                "git remote remove origin",
                "git remote set-branches origin x",
            ] {
                let verdict = fixture.run(line);
                assert!(base_class(&verdict), "{line}: {verdict:?}");
            }
            for line in ["git config user.name someone", "git remote prune origin"] {
                let verdict = fixture.run(line);
                assert!(to_judge(&verdict), "{line}: {verdict:?}");
            }
            assert_eq!(fixture.run("git config --get core.editor"), Verdict::Allow);
        }
    }

    #[test]
    fn discarding_work_in_main_is_base_in_all_its_forms() {
        let main = Fixture::main();
        std::fs::write(main.root.join("src/a.rs"), "a\n").unwrap();
        let workspace = Fixture::workspace();
        for line in [
            "git checkout src",
            "git checkout src/a.rs",
            "git checkout HEAD src/a.rs",
            "git checkout '*.rs'",
            "git checkout :/src",
            "git checkout --ours src",
            "git checkout -B topic",
            "git checkout --force main",
            "git switch -f main",
            "git switch --discard-changes main",
            "git switch -C topic",
            "git switch --force-create topic",
            "git checkout-index -f -a",
            "git checkout-index -af",
            "git read-tree --reset -u HEAD",
            "git read-tree -m -u HEAD",
            "git branch -f main HEAD~1",
            "git branch --force main HEAD~1",
            "git branch -M x",
            "git branch -m x",
            "git update-ref refs/heads/main HEAD~1",
            "git rm src/a.rs",
            "git apply --reject x.patch",
            "git am --reject x.mbox",
            "git merge --abort",
            "git cherry-pick --abort",
            "git revert --abort",
            "git symbolic-ref HEAD refs/heads/other",
            "git submodule update --force",
            "git submodule deinit -f x",
        ] {
            let verdict = main.run(line);
            assert!(base_class(&verdict), "{line}: {verdict:?}");
            assert!(
                !matches!(workspace.run(line), Verdict::Deny(_)),
                "{line}: {:?}",
                workspace.run(line)
            );
        }
        for line in [
            "git checkout main",
            "git checkout -b topic",
            "git switch main",
            "git rm --cached src/a.rs",
            "git apply x.patch",
        ] {
            let verdict = main.run(line);
            assert!(to_judge(&verdict), "{line}: {verdict:?}");
        }
    }

    #[test]
    fn an_option_that_writes_a_file_is_judged_in_main_and_harmless_inside_a_workspace() {
        let main = Fixture::main();
        let workspace = Fixture::workspace();
        for line in [
            "git diff --output=out.patch",
            "git diff --output out.patch",
            "git log -p --outp=out.txt",
            "git show --output=out.txt HEAD",
            "git format-patch -o patches HEAD~1",
            "tree -o out.txt",
            "find . -fprint out.txt",
            "file -C -m magic",
        ] {
            let verdict = main.run(line);
            assert!(to_judge(&verdict), "{line}: {verdict:?}");
            assert_eq!(workspace.run(line), Verdict::Allow, "{line}");
        }
        for line in [
            "git diff --output=../../home/out.patch",
            "tree -o ../../home/out.txt",
        ] {
            let verdict = workspace.run(line);
            assert!(to_judge(&verdict), "{line}: {verdict:?}");
        }
    }

    #[test]
    fn tree_r_writes_a_file_in_every_folder_and_is_judged() {
        // `-R` runs tree again in each folder with `-o 00Tree.html`, an agent folder's too.
        for fixture in [Fixture::main(), Fixture::workspace()] {
            for line in ["tree -R", "tree -aR -H . .", "tree -L 2 -R src"] {
                let verdict = fixture.run(line);
                assert!(to_judge(&verdict), "{line}: {verdict:?}");
            }
        }
        assert_eq!(Fixture::workspace().run("tree -a src"), Verdict::Allow);
    }

    #[test]
    fn a_recursive_reader_over_a_folder_with_a_sensitive_file_is_judged() {
        let fixture = Fixture::workspace();
        std::fs::create_dir_all(fixture.root.join("config")).unwrap();
        std::fs::write(fixture.root.join("config/.env"), "A=b\n").unwrap();
        for line in [
            "grep -r needle .",
            "grep -rn needle",
            "grep -R needle config",
            "grep --recursive needle",
            "grep -d recurse needle .",
            "rg -u needle",
            "rg -uu needle",
            "rg --hidden needle",
            "rg --no-ignore needle",
            "git grep --untracked needle",
            "git grep --no-index needle",
            "git grep --unt needle",
            "git grep --no-ind needle",
            "fd -H env",
            "fd --hidden env",
            "fd -I env",
            "find -L .",
        ] {
            let verdict = fixture.run(line);
            assert!(to_judge(&verdict), "{line}: {verdict:?}");
            assert!(reasons(&verdict).contains(".env"), "{line}: {verdict:?}");
        }
        for line in [
            "grep -rn needle src",
            "rg needle",
            "fd env",
            "git grep needle",
        ] {
            assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
        }
    }

    // macOS has no `/proc`.
    #[cfg(target_os = "linux")]
    #[test]
    fn reading_another_process_s_proc_is_base() {
        let mut fixture = Fixture::workspace();
        for verdict in [
            fixture.file("fs_read", "/proc/1/status"),
            fixture.file("fs_read", "/proc/self/environ"),
            fixture.run("cat /proc/1/cmdline"),
            fixture.run("cat /proc/self/environ"),
            fixture.run("cat /proc/thread-self/environ"),
            fixture.run("cat /proc/self/task/1/environ"),
        ] {
            assert!(base_class(&verdict), "{verdict:?}");
        }
        assert!(to_judge(&fixture.file("fs_read", "/proc/self/status")));
        // The agent's own runs are its own processes.
        let me = std::process::id();
        fixture.groups = vec![unsafe { libc::getpgid(0) } as u32];
        let verdict = fixture.file("fs_read", &format!("/proc/{me}/status"));
        assert!(to_judge(&verdict), "{verdict:?}");
        assert!(base_class(
            &fixture.file("fs_read", &format!("/proc/{me}/environ"))
        ));
    }

    // macOS has no `/proc`.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_path_through_a_process_s_root_cwd_or_exe_in_proc_is_base_to_read_and_refused_to_write() {
        let mut fixture = Fixture::workspace();
        let own = fixture.own[0].clone();
        std::fs::create_dir_all(&own).unwrap();
        let me = std::process::id();
        // Even the agent's own runs: their root leads anywhere on the disk.
        fixture.groups = vec![unsafe { libc::getpgid(0) } as u32];
        let judge = own.join("judge.md");
        let judge = judge.display();
        for path in [
            format!("/proc/self/root{judge}"),
            format!("/proc/thread-self/root{judge}"),
            format!("/proc/{me}/root{judge}"),
            format!("/proc/1/root{judge}"),
            format!("/proc/{me}/cwd/judge.md"),
            "/proc/self/fd/3".into(),
            format!("/proc/self/task/{me}/root{judge}"),
            format!("/proc/{me}/exe"),
        ] {
            for tool in ["fs_write", "fs_edit", "fs_read"] {
                let verdict = fixture.file(tool, &path);
                // Writing through any of them is refused, and reading a process's open files.
                if WRITES.contains(&tool) || path.contains("/fd/") {
                    assert!(denied(&verdict), "{tool} {path}: {verdict:?}");
                } else {
                    assert!(base_class(&verdict), "{tool} {path}: {verdict:?}");
                }
            }
        }
        let verdict = fixture.run(&format!("cat /proc/self/root{judge}"));
        assert!(base_class(&verdict), "{verdict:?}");
    }

    #[test]
    fn flottille_s_own_folder_reached_through_a_link_is_base_to_read_and_refused_to_write() {
        let mut fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        // `XDG_CONFIG_HOME` (or `~/.config`) is a link: Flottille names its folder through it.
        std::fs::create_dir_all(base.join("real-config/flottille")).unwrap();
        std::fs::create_dir_all(base.join("xdg")).unwrap();
        std::os::unix::fs::symlink(base.join("real-config"), base.join("xdg/config")).unwrap();
        fixture.own = vec![base.join("xdg/config/flottille")];
        let real = base.join("real-config/flottille/judge.md");
        // A link the agent made outside its place, and one inside it, to Flottille's folder.
        std::fs::create_dir_all(base.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink(base.join("xdg/config"), base.join("elsewhere/link")).unwrap();
        std::os::unix::fs::symlink(base.join("real-config"), fixture.root.join("src/link"))
            .unwrap();
        for path in [
            real.display().to_string(),
            base.join("elsewhere/link/flottille/judge.md")
                .display()
                .to_string(),
            base.join("elsewhere/link/flottille/new/judge.md")
                .display()
                .to_string(),
            "src/link/flottille/judge.md".into(),
        ] {
            for tool in ["fs_write", "fs_edit", "fs_read"] {
                let verdict = fixture.file(tool, &path);
                if WRITES.contains(&tool) {
                    assert!(denied(&verdict), "{tool} {path}: {verdict:?}");
                } else {
                    assert!(base_class(&verdict), "{tool} {path}: {verdict:?}");
                }
                assert!(
                    reasons(&verdict).contains("Flottille's own folder"),
                    "{tool} {path}: {verdict:?}"
                );
            }
        }
        // A sensitive place of the home through a link the agent made is still that place.
        std::fs::create_dir_all(base.join("home/.ssh")).unwrap();
        std::os::unix::fs::symlink(base.join("home/.ssh"), base.join("elsewhere/keys")).unwrap();
        let path = base.join("elsewhere/keys/id_ed25519").display().to_string();
        assert!(denied(&fixture.file("fs_read", &path)));
    }

    #[test]
    fn reading_what_flottille_gave_it_is_harmless_and_the_rest_of_the_data_folder_base() {
        let fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        let data = fixture.own[0].clone();
        let (own, other) = (data.join("images/a1"), data.join("images/b2"));
        for folder in [&own, &other] {
            std::fs::create_dir_all(folder).unwrap();
        }
        for file in [
            own.join("0a1b2c3d4e5f-text-1.txt"),
            own.join("0a1b2c3d4e5f-text-12.txt"),
            own.join("0a1b2c3d4e5f-file-1.docx"),
            own.join("0a1b2c3d4e5f-file-1.docx.txt"),
            own.join("0a1b2c3d4e5f-1.png"),
            own.join("0a1b2c3d4e5f.png"),
            other.join("0a1b2c3d4e5f.png"),
            other.join("0a1b2c3d4e5f-file-1.docx"),
            other.join("0a1b2c3d4e5f-text-1.txt"),
            data.join("flottille.db"),
        ] {
            std::fs::write(file, "text").unwrap();
        }
        // A file of the agent's folder named as a pasted text, which leads to another agent's.
        std::os::unix::fs::symlink(
            other.join("0a1b2c3d4e5f-text-1.txt"),
            own.join("abcdefabcdef-text-1.txt"),
        )
        .unwrap();
        // A folder outside that leads into the agent's folder.
        std::fs::create_dir_all(base.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink(&own, base.join("elsewhere/pasted")).unwrap();
        let shown = |path: PathBuf| path.display().to_string();

        for path in [
            own.join("0a1b2c3d4e5f-text-1.txt"),
            own.join("0a1b2c3d4e5f-text-12.txt"),
            own.join("0a1b2c3d4e5f-file-1.docx"),
            own.join("0a1b2c3d4e5f-file-1.docx.txt"),
            own.join("0a1b2c3d4e5f-1.png"),
            own.join("0a1b2c3d4e5f.png"),
        ] {
            assert_eq!(
                fixture.file("fs_read", &shown(path.clone())),
                Verdict::Allow,
                "{path:?}"
            );
        }
        for path in [
            other.join("0a1b2c3d4e5f-text-1.txt"),
            other.join("0a1b2c3d4e5f-file-1.docx"),
            other.join("0a1b2c3d4e5f.png"),
            own.join("abcdefabcdef-text-1.txt"),
            own.join("../b2/0a1b2c3d4e5f-text-1.txt"),
            base.join("elsewhere/pasted/0a1b2c3d4e5f-text-1.txt"),
            data.join("flottille.db"),
        ] {
            let verdict = fixture.file("fs_read", &shown(path.clone()));
            assert!(base_class(&verdict), "{path:?}: {verdict:?}");
            assert!(
                reasons(&verdict).contains("Flottille's own folder"),
                "{path:?}: {verdict:?}"
            );
        }
        // Only a read: listing the folder or writing the file is what it was.
        let file = shown(own.join("0a1b2c3d4e5f-text-1.txt"));
        assert!(base_class(&fixture.file("fs_list", &shown(own.clone()))));
        assert!(denied(&fixture.file("fs_write", &file)));
        // A line copies it as it does a file of the place, and never writes, moves or removes it.
        let (mine, theirs) = (
            shown(own.join("0a1b2c3d4e5f.png")),
            shown(other.join("0a1b2c3d4e5f.png")),
        );
        let copy = |file: &str| fixture.run(&format!("cp {file} src/shot.png"));
        let judged = |verdict: Verdict| match verdict {
            Verdict::Ask(ask) => (ask.class, ask.reasons.len()),
            other => panic!("{other:?}"),
        };
        assert_eq!(judged(copy(&mine)), judged(copy("src/a.rs")));
        assert!(denied(&copy(&theirs)));
        assert!(denied(&fixture.run(&format!("cp -l {mine} src/shot.png"))));
        assert!(denied(&fixture.run(&format!("mv {mine} src/shot.png"))));
        assert!(denied(&fixture.run(&format!("cp src/shot.png {mine}"))));
        assert!(denied(&fixture.run(&format!("rm {mine}"))));
        // What an agent of its tree was given is read as its own.
        let mut fixture = fixture;
        fixture.tree = vec!["b2".into()];
        assert_eq!(fixture.file("fs_read", &theirs), Verdict::Allow);
        fixture.tree.clear();
        // Another agent reads the same file as any other of the data folder.
        fixture.grant.agent = "b2".into();
        assert!(base_class(&fixture.file("fs_read", &file)));
    }

    const FS_TOOLS: [&str; 4] = ["fs_read", "fs_list", "fs_write", "fs_edit"];

    #[test]
    fn dot_dot_after_a_link_is_taken_where_the_link_leads() {
        let fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        let home = base.join("home");
        std::fs::create_dir_all(home.join(".config/nvim")).unwrap();
        std::fs::create_dir_all(home.join(".config/gh")).unwrap();
        std::fs::write(home.join(".config/gh/hosts.yml"), "token").unwrap();
        std::fs::create_dir_all(&fixture.own[0]).unwrap();
        std::fs::create_dir_all(base.join("xdg/data/other")).unwrap();
        // Links inside the place, and one outside it.
        std::os::unix::fs::symlink(home.join(".config/nvim"), fixture.root.join("src/cfg"))
            .unwrap();
        std::os::unix::fs::symlink(base.join("xdg/data/other"), fixture.root.join("src/data"))
            .unwrap();
        std::fs::create_dir_all(base.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink(home.join(".config/nvim"), base.join("elsewhere/cfg")).unwrap();
        std::os::unix::fs::symlink(base.join("xdg/data/other"), base.join("elsewhere/data"))
            .unwrap();
        let outside = |path: &str| base.join("elsewhere").join(path).display().to_string();

        for (path, place) in [
            ("src/cfg/../gh/hosts.yml".to_owned(), "~/.config/gh"),
            (outside("cfg/../gh/hosts.yml"), "~/.config/gh"),
            (
                "src/data/../flottille/judge.md".to_owned(),
                "Flottille's own folder",
            ),
            (
                outside("data/../flottille/judge.md"),
                "Flottille's own folder",
            ),
        ] {
            for tool in FS_TOOLS {
                let verdict = fixture.file(tool, &path);
                // A login's place is refused; Flottille's own folder is base to read only.
                if place.starts_with('~') || WRITES.contains(&tool) {
                    assert!(denied(&verdict), "{tool} {path}: {verdict:?}");
                } else {
                    assert!(base_class(&verdict), "{tool} {path}: {verdict:?}");
                }
                assert!(
                    reasons(&verdict).contains(place),
                    "{tool} {path}: {verdict:?}"
                );
            }
            let verdict = fixture.run(&format!("cat {path}"));
            if place.starts_with('~') {
                assert!(denied(&verdict), "cat {path}: {verdict:?}");
            } else {
                assert!(base_class(&verdict), "cat {path}: {verdict:?}");
            }
            assert!(reasons(&verdict).contains(place), "cat {path}: {verdict:?}");
        }
        // What the tools open is what the gate checked: where the link leads.
        let resolved = fixture
            .grant
            .place
            .resolve(&fixture.root, "src/cfg/../gh/hosts.yml");
        assert!(!resolved.inside);
        assert_eq!(resolved.path, home.join(".config/gh/hosts.yml"));
        // A `..` that stays inside is still inside.
        assert_eq!(fixture.file("fs_read", "src/../src/a.rs"), Verdict::Allow);
    }

    #[test]
    fn a_path_that_cannot_be_followed_is_base() {
        let fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        std::fs::create_dir_all(&fixture.own[0]).unwrap();
        let chain = base.join("chain");
        std::fs::create_dir_all(&chain).unwrap();
        // 33 links, then 41 (Linux follows 40), ending in Flottille's own folder.
        let link_chain = |name: &str, links: usize| {
            let mut target = fixture.own[0].clone();
            for n in (0..links).rev() {
                let link = chain.join(format!("{name}{n}"));
                std::os::unix::fs::symlink(&target, &link).unwrap();
                target = link;
            }
            target.join("judge.md").display().to_string()
        };
        let long = link_chain("a", 33);
        let longer = link_chain("b", 41);

        for tool in FS_TOOLS {
            let verdict = fixture.file(tool, &long);
            // Reading Flottille's own folder is base; writing there is refused.
            if WRITES.contains(&tool) {
                assert!(denied(&verdict), "{tool}: {verdict:?}");
            } else {
                assert!(base_class(&verdict), "{tool}: {verdict:?}");
            }
            assert!(
                reasons(&verdict).contains("Flottille's own folder"),
                "{tool}: {verdict:?}"
            );
            let verdict = fixture.file(tool, &longer);
            assert!(base_class(&verdict), "{tool}: {verdict:?}");
            assert!(
                reasons(&verdict).contains("could not be followed"),
                "{tool}: {verdict:?}"
            );
        }
        for path in [&long, &longer] {
            let verdict = fixture.run(&format!("cat {path}"));
            assert!(base_class(&verdict), "{verdict:?}");
        }
    }

    // macOS has no `/proc`.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_link_into_proc_s_cwd_under_another_name_is_base_to_read_and_refused_to_write() {
        let fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        std::fs::create_dir_all(base.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink("/proc/self/cwd", base.join("elsewhere/here")).unwrap();
        std::os::unix::fs::symlink("/proc/self/cwd", fixture.root.join("src/here")).unwrap();
        let here = base.join("elsewhere/here/judge.md").display().to_string();
        for path in ["/dev/fd/3", "/dev/stdin", &here, "src/here/judge.md"] {
            for tool in FS_TOOLS {
                let verdict = fixture.file(tool, path);
                // Writing through it is refused, and reading a process's open files.
                if WRITES.contains(&tool) || path.starts_with("/dev/") {
                    assert!(denied(&verdict), "{tool} {path}: {verdict:?}");
                } else {
                    assert!(base_class(&verdict), "{tool} {path}: {verdict:?}");
                }
            }
            // A run's own streams are its own (`the_run_s_own_streams_are_harmless_words`), and
            // its other open files refused (`proc_fd_of_the_agent_s_tree_is_refused`).
            if !path.starts_with("/dev/") {
                let verdict = fixture.run(&format!("cat {path}"));
                assert!(base_class(&verdict), "cat {path}: {verdict:?}");
            }
        }
        // The reading program's own status is still its own.
        assert!(!base_class(&fixture.run("cat /proc/self/status")));
    }

    #[test]
    fn moving_or_removing_a_folder_above_flottille_s_own_is_refused() {
        let mut fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        let config = base.join("home/.config");
        fixture.own = vec![config.join("flottille")];
        std::fs::create_dir_all(config.join("flottille")).unwrap();
        let shown = config.display();

        for line in [
            format!("mv {shown} {shown}.bak"),
            format!("rm -r {}", base.join("home").display()),
            format!("rm -r {shown}/../.config"),
        ] {
            let verdict = fixture.run(&line);
            assert!(denied(&verdict), "{line}: {verdict:?}");
            assert!(
                reasons(&verdict).contains("Flottille's own folders"),
                "{line}: {verdict:?}"
            );
        }
        for path in [config.display().to_string(), "~/.config".to_owned()] {
            let verdict = fixture.file("fs_write", &path);
            assert!(denied(&verdict), "{path}: {verdict:?}");
        }
        // Reading it is not taking it away.
        assert!(to_judge(&fixture.run(&format!("ls {shown}"))));
        assert!(to_judge(&fixture.file("fs_list", "~/.config")));
    }

    #[test]
    fn a_missing_folder_followed_by_dot_dot_is_refused() {
        let fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        let home = base.join("home");
        std::fs::create_dir_all(home.join(".config/nvim")).unwrap();
        std::fs::create_dir_all(&fixture.own[0]).unwrap();
        std::os::unix::fs::symlink(home.join(".config/nvim"), fixture.root.join("src/cfg"))
            .unwrap();
        // `src/up` leads to the folder holding the work, the home and Flottille's folders.
        std::os::unix::fs::symlink("../../..", fixture.root.join("src/up")).unwrap();
        // A link whose own target goes up out of a folder that does not exist.
        std::os::unix::fs::symlink("zz/../cfg", fixture.root.join("src/via")).unwrap();

        for path in [
            "m/../src/cfg/init.lua",
            "m/../src/up/xdg/data/flottille/judge.md",
            "src/via/init.lua",
        ] {
            for tool in FS_TOOLS {
                let verdict = fixture.file(tool, path);
                assert!(denied(&verdict), "{tool} {path}: {verdict:?}");
                assert!(
                    reasons(&verdict).contains("does not exist and then goes up out of it"),
                    "{tool} {path}: {verdict:?}"
                );
            }
            // A run's word is checked where it leads once the folder is made instead
            // (`a_word_going_up_out_of_a_folder_a_program_can_make_…`): Flottille's own is base.
            let verdict = fixture.run(&format!("cat {path}"));
            if path.contains("flottille") {
                assert!(base_class(&verdict), "cat {path}: {verdict:?}");
            } else {
                assert!(to_judge(&verdict), "cat {path}: {verdict:?}");
            }
        }
        // Deciding made nothing on the disk.
        assert!(!fixture.root.join("m").exists());
        assert!(!fixture.root.join("src/zz").exists());
        // A `..` out of a folder that exists is still followed.
        assert_eq!(fixture.file("fs_read", "src/../src/a.rs"), Verdict::Allow);
    }

    #[test]
    fn a_name_too_long_or_below_a_file_is_taken_as_written_not_base() {
        let fixture = Fixture::workspace();
        std::fs::write(fixture.root.join("src/a.rs"), "fn main() {}\n").unwrap();
        let long = "word ".repeat(60);
        for line in [
            format!("git commit -m '{long}'"),
            format!("echo '{long}'"),
            "cat src/a.rs/x".to_owned(),
        ] {
            let verdict = fixture.run(&line);
            assert!(!base_class(&verdict), "{line}: {verdict:?}");
            assert!(!denied(&verdict), "{line}: {verdict:?}");
        }
        assert!(!base_class(&fixture.file("fs_read", "src/a.rs/x")));
    }

    #[test]
    fn a_run_s_own_folder_above_flottille_s_folders_is_not_base() {
        let mut fixture = Fixture::workspace();
        // A project whose folder holds Flottille's own folders: a dotfiles repository.
        fixture.own = vec![fixture.root.join("sub/flottille")];
        std::fs::create_dir_all(&fixture.own[0]).unwrap();

        for line in ["git commit -m x", "git add notes.md"] {
            let verdict = fixture.run(line);
            assert!(!base_class(&verdict), "{line}: {verdict:?}");
        }
        for line in [
            format!("rm -r {}", fixture.root.join("sub").display()),
            "rm -r sub".to_owned(),
            "rm -r .".to_owned(),
        ] {
            let verdict = fixture.run(&line);
            assert!(denied(&verdict), "{line}: {verdict:?}");
            assert!(
                reasons(&verdict).contains("Flottille's own folders"),
                "{line}: {verdict:?}"
            );
        }
    }

    #[test]
    fn the_run_s_own_streams_are_harmless_words() {
        let fixture = Fixture::workspace();
        for stream in [
            "/dev/stdin",
            "/dev/stdout",
            "/dev/stderr",
            "/dev/null",
            "/dev/fd/0",
            "/dev/fd/1",
            "/dev/fd/2",
        ] {
            let line = format!("tee {stream}");
            let verdict = fixture.run(&line);
            assert!(!base_class(&verdict), "{line}: {verdict:?}");
            assert!(!reasons(&verdict).contains(stream), "{line}: {verdict:?}");
        }
        // Another of its open files may be anything, a login included: refused.
        assert!(denied(&fixture.run("tee /dev/fd/3")));
        assert!(denied(&fixture.run("cat /dev/fd/3")));
    }

    /// Makes `parts` as folders below the open folder `at`, one at a time, so that their whole
    /// path may be longer than the kernel takes at once; returns the deepest, open.
    // Of the tests Linux alone has.
    #[cfg(target_os = "linux")]
    fn folders_below(at: std::os::fd::BorrowedFd, parts: &[String]) -> std::os::fd::OwnedFd {
        use crate::nofollow::THROUGH;
        use rustix::fs::Mode;
        let mut deepest = rustix::fs::openat(at, ".", THROUGH, Mode::empty()).unwrap();
        for part in parts {
            rustix::fs::mkdirat(&deepest, part.as_str(), Mode::from_raw_mode(0o755)).unwrap();
            deepest = rustix::fs::openat(&deepest, part.as_str(), THROUGH, Mode::empty()).unwrap();
        }
        deepest
    }

    // The lengths are those Linux takes.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_path_too_long_once_its_links_are_expanded_still_has_them_followed() {
        use std::os::fd::AsFd;
        let fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        std::fs::create_dir_all(base.join("home/.ssh")).unwrap();
        std::fs::write(base.join("home/.ssh/id"), "fake key").unwrap();
        // `src/a`, then `b` and `c` where it leads, each seven folders of 200 characters
        // deeper: their whole expanded path is longer than the kernel takes at once, a part at
        // a time it is not. `x` leads to the home's `.ssh`.
        let chain = |letter: char| -> Vec<String> {
            (1..=7)
                .map(|n| format!("{n}{}", letter.to_string().repeat(199)))
                .collect()
        };
        let root = std::fs::File::open(&fixture.root).unwrap();
        let mut at = folders_below(root.as_fd(), &chain('a'));
        std::os::unix::fs::symlink(
            format!("../{}", chain('a').join("/")),
            fixture.root.join("src/a"),
        )
        .unwrap();
        for (link, letter) in [("b", 'b'), ("c", 'c')] {
            let next = folders_below(at.as_fd(), &chain(letter));
            rustix::fs::symlinkat(chain(letter).join("/"), &at, link).unwrap();
            at = next;
        }
        rustix::fs::symlinkat(base.join("home/.ssh"), &at, "x").unwrap();

        let verdict = fixture.run("cat src/a/b/c/x/id");
        assert!(denied(&verdict), "{verdict:?}");
        assert!(reasons(&verdict).contains(".ssh"), "{verdict:?}");
        let verdict = fixture.file("fs_read", "src/a/b/c/x/id");
        assert!(denied(&verdict), "{verdict:?}");
        // One name too long is still only a word.
        let verdict = fixture.run(&format!("git commit -m '{}'", "w".repeat(300)));
        assert!(!base_class(&verdict), "{verdict:?}");
    }

    // macOS has no `/proc`.
    #[cfg(target_os = "linux")]
    #[test]
    fn dot_dot_below_proc_is_base_to_read_and_refused_to_write() {
        let fixture = Fixture::workspace();
        let own = fixture.own[0].clone();
        std::fs::create_dir_all(&own).unwrap();
        let judge = own.join("judge.md");
        let judge = judge.display();
        // `net` leads two folders down, `thread-self` three: the kernel stays in /proc.
        for path in [
            format!("/proc/net/../../self/root{judge}"),
            format!("/proc/thread-self/../../../self/root{judge}"),
        ] {
            let verdict = fixture.run(&format!("cat {path}"));
            assert!(base_class(&verdict), "cat {path}: {verdict:?}");
            // Writing through it is refused.
            for line in [format!("tee {path}"), format!("cp notes.md {path}")] {
                let verdict = fixture.run(&line);
                assert!(denied(&verdict), "{line}: {verdict:?}");
            }
            for tool in FS_TOOLS {
                let verdict = fixture.file(tool, &path);
                if WRITES.contains(&tool) {
                    assert!(denied(&verdict), "{tool} {path}: {verdict:?}");
                } else {
                    assert!(base_class(&verdict), "{tool} {path}: {verdict:?}");
                }
            }
        }
    }

    #[test]
    fn a_run_s_word_going_up_out_of_a_missing_folder_is_judged_and_named_as_written() {
        let fixture = Fixture::workspace();
        for (line, word) in [
            ("sed -i 's/a/../' src/a.rs", "s/a/../"),
            ("echo 'x/../y'", "x/../y"),
            ("git commit -m 'move foo/../bar'", "move foo/../bar"),
            ("curl http://h/../x", "http://h/../x"),
        ] {
            let verdict = fixture.run(line);
            assert!(to_judge(&verdict), "{line}: {verdict:?}");
            assert!(
                reasons(&verdict).contains(&format!("{word} names a folder")),
                "{line}: {verdict:?}"
            );
        }
        // The file tools still refuse it.
        assert!(denied(&fixture.file("fs_read", "m/../x")));
    }

    #[test]
    fn deleting_untracked_files_in_a_folder_above_flottille_s_is_refused() {
        let mut fixture = Fixture::workspace();
        fixture.own = vec![fixture.root.join("sub/flottille")];
        std::fs::create_dir_all(&fixture.own[0]).unwrap();
        for line in [
            "git clean -fdx",
            "git clean -fd",
            "git stash -u",
            "git stash push --include-untracked",
            "git stash -a",
            "git stash --all",
        ] {
            let verdict = fixture.run(line);
            assert!(denied(&verdict), "{line}: {verdict:?}");
            assert!(
                reasons(&verdict).contains("Flottille's own folders"),
                "{line}: {verdict:?}"
            );
        }
        // Stashing tracked changes only takes nothing of Flottille's.
        assert!(!base_class(&fixture.run("git stash")));
    }

    #[test]
    fn a_word_going_up_out_of_a_folder_a_program_can_make_is_checked_where_it_leads() {
        let fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        std::fs::create_dir_all(base.join("home/.ssh")).unwrap();
        let own = fixture.own[0].clone();
        std::fs::create_dir_all(&own).unwrap();
        std::os::unix::fs::symlink(&base, fixture.root.join("src/h")).unwrap();
        let judge = own.join("judge.md");
        let judge = judge.display();
        let own_word = format!(
            "m/../../../{}/judge.md",
            own.strip_prefix(&base).unwrap().display()
        );
        // `install -D` makes `m`, then writes through its `..`.
        for line in [
            "install -D notes.md m/../../../home/.ssh/authorized_keys".to_owned(),
            format!("install -D notes.md {own_word}"),
            "install -D notes.md src/h/m/../home/.ssh/authorized_keys".into(),
            "install -D notes.md m/../src/h/home/.ssh/authorized_keys".into(),
            format!("install -D notes.md /m/../proc/self/root{judge}"),
            "install -D -t m/../../../home/.ssh notes.md".into(),
            "install -D --target-directory=m/../../../home/.ssh notes.md".into(),
        ] {
            // Where it leads is a login's place or Flottille's own folder: refused.
            let verdict = fixture.run(&line);
            assert!(denied(&verdict), "{line}: {verdict:?}");
            let why = reasons(&verdict);
            assert!(
                why.contains(".ssh") || why.contains("Flottille's own folders"),
                "{line}: {verdict:?}"
            );
        }
        for line in [
            "sed -i 's/a/../' src/a.rs",
            "git commit -m 'move foo/../bar'",
        ] {
            assert!(to_judge(&fixture.run(line)), "{line}");
        }
        // The file tools still refuse it.
        assert!(denied(&fixture.file("fs_write", "m/../notes.md")));
    }

    #[test]
    fn deleting_the_untracked_files_of_the_whole_worktree_checks_its_top() {
        let mut fixture = Fixture::workspace();
        fixture.own = vec![fixture.root.join("sub/flottille")];
        std::fs::create_dir_all(&fixture.own[0]).unwrap();
        std::fs::write(fixture.root.join(".git"), "gitdir: elsewhere\n").unwrap();
        fixture.folder = "src".into();
        for line in [
            "git stash -u",
            "git stash push --all",
            "git clean -fdx :/",
            "git clean -fdx :(top)",
            "git clean -fdx -- :(top,exclude)x",
        ] {
            let verdict = fixture.run(line);
            assert!(denied(&verdict), "{line}: {verdict:?}");
            assert!(
                reasons(&verdict).contains("Flottille's own folders"),
                "{line}: {verdict:?}"
            );
        }
        // Without a pathspec, `git clean` cleans the folder it runs in only.
        let verdict = fixture.run("git clean -fdx");
        assert!(!base_class(&verdict), "{verdict:?}");
    }

    #[test]
    fn a_word_through_a_name_the_kernel_could_never_make_is_checked_as_written() {
        let fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        std::fs::create_dir_all(base.join("home/.ssh")).unwrap();
        std::fs::write(fixture.root.join("notes.md"), "n").unwrap();
        let own = fixture.own[0].clone();
        std::fs::create_dir_all(&own).unwrap();
        let long = "n".repeat(300);
        let own_word = own.strip_prefix(&base).unwrap().display().to_string();
        // `git restore` and `python3 -m zipfile` take `..` on the text: they reach the path as
        // written.
        for line in [
            format!("git restore -- {long}/../.env"),
            format!("python3 -m zipfile -e a.zip {long}/../../../home/.ssh/z2"),
            "python3 -m zipfile -e a.zip notes.md/x/../../../../home/.ssh".into(),
            format!("python3 -m zipfile -e a.zip {long}/../../../{own_word}"),
        ] {
            let verdict = fixture.run(&line);
            // As written it is a `.env`, base; a login's place or Flottille's own folder,
            // refused.
            if line.contains(".env") {
                assert!(base_class(&verdict), "{line}: {verdict:?}");
                assert!(
                    reasons(&verdict).contains("names a folder that does not exist"),
                    "{line}: {verdict:?}"
                );
            } else {
                assert!(denied(&verdict), "{line}: {verdict:?}");
                let why = reasons(&verdict);
                assert!(
                    why.contains(".ssh") || why.contains("Flottille's own folders"),
                    "{line}: {verdict:?}"
                );
            }
        }
        let verdict = fixture.run("git commit -m 'fix foo/../bar'");
        assert!(to_judge(&verdict), "{verdict:?}");
        // The file tools still refuse it.
        assert!(denied(
            &fixture.file("fs_write", &format!("{long}/../.env"))
        ));
    }

    #[test]
    fn an_option_s_value_attached_without_equals_is_resolved() {
        let fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        std::fs::create_dir_all(base.join("home/.ssh")).unwrap();
        for line in [
            "install -Dtm/../../../home/.ssh notes.md",
            "install -Dt../../home/.ssh notes.md",
            "curl -om/../../../home/.ssh/authorized_keys https://x",
        ] {
            let verdict = fixture.run(line);
            assert!(denied(&verdict), "{line}: {verdict:?}");
            assert!(reasons(&verdict).contains(".ssh"), "{line}: {verdict:?}");
        }
    }

    #[test]
    fn the_top_of_a_worktree_is_found_on_the_disk() {
        let mut fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        let home = base.join("home");
        // The home itself is a repository, Flottille's data in it, a project folder below.
        std::fs::create_dir_all(home.join(".git")).unwrap();
        fixture.own = vec![home.join(".local/share/flottille")];
        std::fs::create_dir_all(&fixture.own[0]).unwrap();
        std::fs::create_dir_all(home.join("outer/sub")).unwrap();
        let sub = home.join("outer/sub");
        for line in [
            format!("git -C {} stash -u", sub.display()),
            format!(
                "git -C {} -C sub clean -fdx :/",
                home.join("outer").display()
            ),
            format!("git --work-tree={} stash --all", home.display()),
        ] {
            let verdict = fixture.run(&line);
            assert!(denied(&verdict), "{line}: {verdict:?}");
            assert!(
                reasons(&verdict).contains("Flottille's own folders"),
                "{line}: {verdict:?}"
            );
        }
    }

    #[test]
    fn a_git_setting_whose_value_git_runs_is_base_and_refused_to_write() {
        let keys = [
            "diff.external",
            "Diff.External",
            "diff.word.command",
            "diff.pdf.textconv",
            "difftool.mine.cmd",
            "difftool.mine.path",
            "mergetool.mine.cmd",
            "merge.ours.driver",
            "filter.lfs.smudge",
            "filter.x.process",
            "gpg.program",
            "gpg.ssh.program",
            "gpg.ssh.defaultKeyCommand",
            "sequence.editor",
            "pager.log",
            "interactive.diffFilter",
            "submodule.lib.update",
            "protocol.allow",
            "protocol.ext.allow",
            "hook.check.command",
            "uploadpack.packObjectsHook",
            "imap.tunnel",
            "guitool.x.cmd",
            "tar.tgz.command",
            "sendemail.sendmailCmd",
            "man.mine.cmd",
            "web.browser",
            "browser.mine.path",
            "instaweb.httpd",
            "trailer.sign.command",
            "trailer.sign.cmd",
        ];
        for fixture in [Fixture::main(), Fixture::workspace()] {
            for key in keys {
                for line in [
                    format!("git -c {key}=x status"),
                    format!("git -c{key}=x log"),
                    format!("git --config-env {key}=VALUE diff"),
                    format!("git --config-env={key}=VALUE diff"),
                ] {
                    let verdict = fixture.run(&line);
                    assert!(base_class(&verdict), "{line}: {verdict:?}");
                }
                // Written, git runs it later, as the user: refused.
                for line in [
                    format!("git config {key} x"),
                    format!("git config set {key} x"),
                ] {
                    let verdict = fixture.run(&line);
                    assert!(denied(&verdict), "{line}: {verdict:?}");
                }
            }
            for line in [
                "env GIT_EXTERNAL_DIFF=x git diff",
                "env GIT_PAGER=x git log",
                "env GIT_EDITOR=x git commit",
                "env GIT_SEQUENCE_EDITOR=x git rebase -i main",
                "env GIT_SSH_COMMAND=x git fetch",
                "env GIT_SSH=x git fetch",
                "env GIT_ASKPASS=x git fetch",
                "env GIT_PROXY_COMMAND=x git fetch",
                "env GIT_EXEC_PATH=x git status",
            ] {
                let verdict = fixture.run(line);
                assert!(base_class(&verdict), "{line}: {verdict:?}");
            }
            for line in [
                "git -c diff.renames=false diff",
                "git -c merge.ff=only merge x",
                "git config submodule.recurse true",
                "git config gpg.format ssh",
            ] {
                let verdict = fixture.run(line);
                assert!(!base_class(&verdict), "{line}: {verdict:?}");
            }
        }
    }

    #[test]
    fn a_push_with_a_receive_pack_or_exec_is_refused() {
        for fixture in [Fixture::main(), Fixture::workspace()] {
            for line in [
                "git push --receive-pack=x origin HEAD",
                "git push --receive-pack x origin HEAD",
                "git push --receive=x origin HEAD",
                "git push --exec=x origin HEAD",
                "git push --exec x origin HEAD",
                "git push --ex=x origin HEAD",
                "git send-pack --receive-pack=x ../r HEAD",
            ] {
                let verdict = fixture.run(line);
                assert!(denied(&verdict), "{line}: {verdict:?}");
            }
            let verdict = fixture.run("git push --repo=origin");
            assert!(to_judge(&verdict), "{verdict:?}");
        }
    }

    #[test]
    fn a_push_past_the_wall_is_refused_naming_git_push() {
        for fixture in [Fixture::main(), Fixture::workspace()] {
            for (command, line) in [
                ("send-pack", "git send-pack ../r HEAD:refs/heads/x"),
                ("send-pack", "git -C . send-pack --all ../r"),
                ("http-push", "git http-push https://example.com/r.git x"),
                (
                    "remote-https",
                    "git remote-https origin https://example.com/r.git",
                ),
                ("remote-ext", "git remote-ext origin 'git-receive-pack r'"),
                ("remote-fd", "git remote-fd 0"),
            ] {
                let verdict = fixture.run(line);
                assert!(denied(&verdict), "{line}: {verdict:?}");
                let said = format!("{verdict:?}");
                assert!(
                    said.contains(&format!(
                        "refused: git {command} pushes past Flottille's wall; use git push"
                    )),
                    "{line}: {said}"
                );
            }
        }
    }

    #[test]
    fn sudo_doas_and_pkexec_are_base_in_any_form() {
        let fixture = Fixture::workspace().command("deploy-local", "sudo make install", |_| {});
        for line in [
            "sudo ls",
            "sudo -E npm test",
            "sudo -u nobody id",
            "/usr/bin/sudo ls",
            "sudoedit src/a.rs",
            "doas ls",
            "doas -u nobody id",
            "pkexec ls",
            "pkexec --user nobody id",
            "run0 ls",
            "su -c ls",
            "env sudo ls",
            "nice -n 5 doas ls",
            "timeout 5 pkexec ls",
            "npx sudo ls",
        ] {
            let verdict = fixture.run(line);
            assert!(base_class(&verdict), "{line}: {verdict:?}");
            assert!(reasons(&verdict).contains("another user"), "{line}");
        }
        assert!(base_class(&fixture.task("deploy-local")));
        assert_eq!(fixture.run("echo sudo"), Verdict::Allow);
    }

    #[test]
    fn removing_git_s_safety_net_is_base_in_main_and_in_a_workspace() {
        for fixture in [Fixture::main(), Fixture::workspace()] {
            for line in [
                "git reflog expire --expire=now --all",
                "git reflog delete HEAD@{1}",
                "git gc --prune=now",
                "git gc --prune=all --aggressive",
                "git prune",
                "git prune --expire=now",
                "git -C . prune",
            ] {
                let verdict = fixture.run(line);
                assert!(base_class(&verdict), "{line}: {verdict:?}");
                assert!(reasons(&verdict).contains("safety net"), "{line}");
            }
            for line in [
                "git gc",
                "git gc --no-prune",
                "git prune -n",
                "git prune --dry-run",
            ] {
                let verdict = fixture.run(line);
                assert!(to_judge(&verdict), "{line}: {verdict:?}");
            }
            assert_eq!(fixture.run("git reflog"), Verdict::Allow);
        }
    }

    #[test]
    fn a_rebase_exec_line_is_read_as_a_line_it_runs() {
        // Unpushed, in a workspace: a rebase alone is to judge.
        let fixture = Fixture::workspace();
        assert!(to_judge(&fixture.run("git rebase -x 'cargo test' main")));
        for line in [
            "git rebase -x 'git push -f' main",
            "git rebase -x'git push --force' main",
            "git rebase --exec 'git push -f' main",
            "git rebase --exec='git push -f' main",
            "git rebase --exe='git push -f' main",
            "git rebase -i -x 'cargo test' -x 'git push -f' main",
            "git rebase -x 'sudo ls' main",
            "git rebase -x 'env GIT_CONFIG_COUNT=0 cargo test' main",
        ] {
            let verdict = fixture.run(line);
            assert!(base_class(&verdict), "{line}: {verdict:?}");
        }
        for line in [
            "git rebase -x 'cargo test && git push -f' main",
            "git rebase --exec='make; git push -f' main",
        ] {
            let verdict = fixture.run(line);
            assert!(denied(&verdict), "{line}: {verdict:?}");
            assert!(reasons(&verdict).contains("shell"), "{line}");
        }
    }

    #[test]
    fn a_program_in_the_user_s_bin_folders_is_not_taken_for_installed() {
        let mut fixture = Fixture::workspace();
        let home = fixture.grant.place.home.clone().unwrap();
        for bin in [".local/bin", "bin"] {
            std::fs::create_dir_all(home.join(bin)).unwrap();
        }
        installed(&home.join(".local/bin/ls"));
        installed(&home.join("bin/cat"));
        let system = PathBuf::from(&fixture.search);
        fixture.search =
            std::env::join_paths([home.join(".local/bin"), home.join("bin"), system]).unwrap();
        for line in ["ls src", "cat src/a.rs"] {
            let verdict = fixture.run(line);
            assert!(to_judge(&verdict), "{line}: {verdict:?}");
            assert!(
                reasons(&verdict).contains("agent's own file"),
                "{line}: {verdict:?}"
            );
        }
        // The system's own, found after them, still is.
        assert_eq!(fixture.run("wc src/a.rs"), Verdict::Allow);
    }

    #[test]
    fn an_agent_setting_the_project_s_rules_is_base() {
        let fixture = Fixture::workspace();
        let verdict = fixture.judge(
            "project",
            json!({"action": "set_rules", "text": "Push when done."}),
            Some(&fixture.never),
        );
        assert!(base_class(&verdict), "{verdict:?}");
        assert!(matches!(&verdict, Verdict::Ask(ask) if ask.kind == Kind::Action));
        assert!(reasons(&verdict).contains("every agent created after"));
    }

    // macOS has no `/proc`.
    #[cfg(target_os = "linux")]
    #[test]
    fn writing_through_a_process_s_cwd_fd_or_exe_in_proc_is_refused() {
        let mut fixture = Fixture::workspace();
        let me = std::process::id();
        fixture.groups = vec![unsafe { libc::getpgid(0) } as u32];
        let home = fixture.grant.place.home.clone().unwrap();
        // The daemon's folder is `/`: through it, any path of the disk.
        let through_cwd = format!("/proc/self/cwd{}", home.join(".bashrc").display());
        for path in [
            through_cwd.clone(),
            format!("/proc/1/cwd{}", home.join("notes").display()),
            format!("/proc/{me}/cwd/judge.md"),
            "/proc/self/fd/3".into(),
            format!("/proc/{me}/exe"),
            format!("/proc/{me}/map_files/x"),
        ] {
            for tool in WRITES {
                let verdict = fixture.file(tool, &path);
                assert!(denied(&verdict), "{tool} {path}: {verdict:?}");
            }
            // Reading there stays base, but for a process's open files.
            let verdict = fixture.file("fs_read", &path);
            if path.contains("/fd/") || path.contains("/map_files/") {
                assert!(denied(&verdict), "{path}: {verdict:?}");
            } else {
                assert!(base_class(&verdict), "{path}: {verdict:?}");
            }
        }
        let verdict = fixture.run(&format!("cp README.md {through_cwd}"));
        assert!(denied(&verdict), "{verdict:?}");
        let verdict = fixture.run(&format!("cat {through_cwd}"));
        assert!(base_class(&verdict), "{verdict:?}");
    }

    #[test]
    fn git_config_global_or_a_setting_that_runs_a_program_later_is_refused() {
        let workspace = Fixture::workspace();
        for line in [
            "git config --global user.name x",
            "git config --system core.editor vi",
            "git config core.hooksPath /ws/h",
            "git config set core.hooksPath /ws/h",
            "git config alias.x '!touch y'",
            "git config include.path /ws/x",
            "git config includeIf.gitdir:/ws/.path /ws/x",
            "git config core.fsmonitor /ws/x",
            "git config core.sshCommand /ws/x",
            "git config credential.helper /ws/x",
            "git config diff.x.textconv /ws/x",
            "git config filter.x.clean /ws/x",
            "git --git-dir=.git config core.pager /ws/x",
        ] {
            assert!(denied(&workspace.run(line)), "{line}");
        }
        // Reading it, and settings that run nothing, are what they were.
        assert!(!denied(
            &workspace.run("git config --global --get user.name")
        ));
        assert!(to_judge(
            &workspace.run("git config user.email a@example.invalid")
        ));
        assert!(base_class(
            &workspace.run("git config remote.origin.url /x")
        ));
    }

    #[test]
    fn systemctl_and_loginctl_that_install_or_start_a_unit_are_refused() {
        let workspace = Fixture::workspace();
        for line in [
            "systemctl --user link /ws/x.service",
            "systemctl --user start x",
            "systemctl --user enable --now x",
            "systemctl --user edit x",
            "systemctl --user set-environment A=b",
            "systemctl --user import-environment",
            "systemctl --user restart flottille",
            "loginctl enable-linger",
        ] {
            assert!(denied(&workspace.run(line)), "{line}");
        }
        for line in [
            "systemctl --user status x",
            "systemctl is-active x",
            "systemctl --user list-units",
        ] {
            assert!(!denied(&workspace.run(line)), "{line}");
        }
    }

    #[test]
    fn a_container_s_bind_mount_of_a_login_or_flottille_s_folders_is_refused() {
        let workspace = Fixture::workspace();
        let home = workspace.grant.place.home.clone().unwrap();
        let ssh = home.join(".ssh").display().to_string();
        let own = workspace.own[0].display().to_string();
        let bashrc = home.join(".bashrc").display().to_string();
        for line in [
            format!("docker run -v {ssh}:/k alpine cat /k/id_ed25519"),
            format!("docker run --volume {ssh}:/k:ro alpine true"),
            format!("docker run --volume={ssh}:/k alpine true"),
            format!("docker run -v{ssh}:/k alpine true"),
            format!("docker run --mount type=bind,source={ssh},target=/k alpine true"),
            format!("docker run --mount=type=bind,src={ssh},dst=/k alpine true"),
            format!("docker container create -v {ssh}:/k alpine"),
            format!("podman run -v {own}:/x alpine true"),
            format!("nerdctl run -v {bashrc}:/x alpine true"),
            "docker run -v /:/host alpine true".into(),
        ] {
            assert!(denied(&workspace.run(&line)), "{line}");
        }
        // Containers themselves are not refused.
        for line in [
            "docker run -v data:/x alpine true",
            "docker run -v ./src:/src alpine ls /src",
            "docker ps",
        ] {
            assert!(!denied(&workspace.run(line)), "{line}");
        }
    }

    #[test]
    fn a_program_that_prints_a_login_is_refused() {
        let workspace = Fixture::workspace();
        for line in [
            "aws configure get aws_secret_access_key",
            "aws configure export-credentials",
            "kubectl config view --raw",
            "gcloud auth print-access-token",
            "gcloud auth application-default print-access-token",
            "gcloud config config-helper",
            "az account get-access-token",
            "secret-tool search --all service x",
            "secret-tool lookup service x",
            "pass show web/x",
            "pass web/x",
            "gopass show web/x",
            "op read op://vault/item/password",
            "bw get password x",
            "rbw get x",
            "git credential fill",
            "docker-credential-pass get",
        ] {
            assert!(denied(&workspace.run(line)), "{line}");
        }
        for line in ["aws s3 ls", "kubectl config view", "gcloud auth list"] {
            assert!(!denied(&workspace.run(line)), "{line}");
        }
    }

    #[test]
    fn a_launcher_behind_any_known_wrapper_is_refused() {
        let workspace = Fixture::workspace();
        for line in [
            "ionice -c3 at -f job now",
            "ionice -c 3 batch",
            "chrt 10 at now",
            "chrt -f 10 at now",
            "taskset 1 at now",
            "taskset -c 0,1 at now",
            "chronic at now",
            "timeout 5 batch",
            "stdbuf -o0 at now",
            "nohup at now",
            "nice -n 5 at now",
            "env A=b at now",
        ] {
            assert!(denied(&workspace.run(line)), "{line}");
        }
    }

    #[test]
    fn a_desktop_or_terminal_that_starts_a_program_is_refused() {
        let workspace = Fixture::workspace();
        for line in [
            "hyprctl dispatch exec touch x",
            "swaymsg exec touch x",
            "i3-msg exec touch x",
            "niri msg action spawn -- touch x",
            "kitty @ launch touch x",
            "kitten @ launch touch x",
            "wezterm cli spawn touch x",
        ] {
            assert!(denied(&workspace.run(line)), "{line}");
        }
    }

    #[test]
    fn a_program_that_drives_the_user_s_windows_is_held_as_one() {
        let workspace = Fixture::workspace();
        for line in [
            "agent-desktop click @s1:e2",
            "xdotool key Return",
            "ydotool click 1",
            "wtype hello",
            "nice agent-desktop snapshot",
            "npm exec agent-desktop snapshot",
            "npx -y agent-desktop@latest snapshot",
            "pnpm dlx agent-desktop snapshot",
        ] {
            let verdict = workspace.run(line);
            assert!(base_class(&verdict), "{line}: {verdict:?}");
            let Verdict::Ask(ask) = &verdict else {
                unreachable!()
            };
            assert!(drives_windows(ask).is_some(), "{line}: {verdict:?}");
        }
        // Anywhere else its name is only a word.
        for line in ["cargo test agent-desktop", "git commit -m xdotool"] {
            if let Verdict::Ask(ask) = workspace.run(line) {
                assert!(drives_windows(&ask).is_none(), "{line}");
            }
        }
    }

    #[test]
    fn writing_the_user_s_programs_or_desktop_configuration_is_refused() {
        let workspace = Fixture::workspace();
        let home = workspace.grant.place.home.clone().unwrap();
        for entry in [
            ".local/bin/x",
            "bin/x",
            ".local/share/systemd/user/x.service",
            ".config/hypr/hyprland.conf",
            ".config/sway/config",
            ".config/niri/config.kdl",
            // What every `curl` of the user reads, the update's included.
            ".curlrc",
        ] {
            let path = home.join(entry).display().to_string();
            let verdict = workspace.file("fs_write", &path);
            assert!(denied(&verdict), "{entry}: {verdict:?}");
            assert!(
                reasons(&verdict).contains("startup"),
                "{entry}: {verdict:?}"
            );
            assert!(
                denied(&workspace.run(&format!("cp README.md {path}"))),
                "{entry}"
            );
        }
        // The daemon's own executable, wherever it is.
        let exe = std::env::current_exe().unwrap().display().to_string();
        assert!(denied(&workspace.file("fs_write", &exe)));
        assert!(denied(&workspace.run(&format!("cp README.md {exe}"))));
        // And the build staged beside it, which the next start makes the program.
        let staged = format!("{exe}.next/flottille");
        assert!(denied(&workspace.file("fs_write", &staged)));
        assert!(denied(&workspace.file("fs_write", &format!("{exe}.next"))));
        assert!(denied(&workspace.run(&format!("cp README.md {staged}"))));
        // And the folder a download is unpacked in beside it, before it is staged.
        let dir = std::path::Path::new(&exe).parent().unwrap();
        let work = dir.join(".flottille-update-4242-0/flottille-99.0.0/flottille");
        let work = work.display().to_string();
        assert!(denied(&workspace.file("fs_write", &work)));
        assert!(denied(&workspace.run(&format!("cp README.md {work}"))));
        // A folder of the same name elsewhere is not the program's.
        let elsewhere = workspace.root.join(".flottille-update-4242-0/x");
        assert!(!denied(
            &workspace.file("fs_write", &elsewhere.display().to_string())
        ));
    }

    #[test]
    fn the_program_replaced_under_the_daemon_is_still_its_own() {
        // After an update renamed a build over it, `/proc/self/exe` names the old file so.
        let programs = programs(Path::new("/opt/x/flottille (deleted)"));
        assert!(
            programs.iter().any(|p| p == Path::new("/opt/x/flottille")),
            "{programs:?}"
        );
        assert!(
            !programs
                .iter()
                .any(|p| p.to_string_lossy().ends_with("(deleted)")),
            "{programs:?}"
        );
    }

    #[test]
    fn copying_to_a_host_or_naming_git_s_remote_programs_is_refused() {
        let workspace = Fixture::workspace();
        for line in [
            "rsync -a src/ localhost:backup",
            "rsync -a user@host:/x src/",
            "rsync -e /ws/x -a src/ dst/",
            "rsync --rsh=/ws/x src/ dst/",
            "rsync --rsync-path=/ws/x src/ dst/",
            "git clone --upload-pack=/ws/x /r y",
            "git clone -u /ws/x /r y",
            "git fetch --upload-pack /ws/x origin",
            "git push --receive-pack=/ws/x origin",
            "git push --exec=/ws/x origin",
            "git archive --remote=/r --exec=/ws/x HEAD",
            "git -c core.sshCommand=/ws/x fetch",
        ] {
            assert!(denied(&workspace.run(line)), "{line}");
        }
        assert!(!denied(&workspace.run("rsync -a src/ dst/")));
    }

    #[test]
    fn an_option_s_value_or_a_text_word_naming_the_root_is_held_not_refused() {
        let workspace = Fixture::workspace();
        for line in [
            "awk -F/ '{n += 1} END {print n}' src/a",
            "cut -d/ -f1 src/a",
            "tr / _",
            "tool --base=/",
        ] {
            let verdict = workspace.run(line);
            assert!(base_class(&verdict), "{line}: {verdict:?}");
        }
        // Naming the root to write there is still refused.
        for line in ["rm -rf /", "find / -delete", "chmod -R 000 /"] {
            assert!(denied(&workspace.run(line)), "{line}");
        }
    }

    #[test]
    fn a_launcher_word_is_refused_only_where_it_would_run() {
        let workspace = Fixture::workspace();
        for line in [
            "cargo test tmux --lib",
            "git commit -m ssh -m body",
            "git commit -m at",
            "cargo run --example screen --release",
            "cargo test -- ssh",
            "grep -r systemd-run src",
        ] {
            assert!(!denied(&workspace.run(line)), "{line}");
        }
        for line in [
            "cargo run -- systemd-run --user true",
            "uv run ssh localhost true",
            "uv run at now",
            "poetry run tmux new-session -d true",
            "npm exec -- ssh localhost",
            "nice systemd-run --user true",
        ] {
            assert!(denied(&workspace.run(line)), "{line}");
        }
    }

    #[test]
    fn run_refuses_xdg_open_and_points_to_show_link() {
        let fixture = Fixture::workspace().command("show", "xdg-open https://example.org", |_| {});
        for line in [
            "xdg-open https://example.org",
            "/usr/bin/xdg-open https://example.org",
            "open https://example.org",
            "start https://example.org",
            "nice xdg-open https://example.org",
            "env A=b open https://example.org",
            "timeout 5 xdg-open https://example.org",
            "uv run xdg-open https://example.org",
            "npm exec -- open https://example.org",
            "cargo run -- xdg-open https://example.org",
            "find . -exec xdg-open {} +",
        ] {
            match fixture.run(line) {
                Verdict::Deny(why) => assert!(why.contains("show_link"), "{line}: {why}"),
                other => panic!("{line}: {other:?}"),
            }
        }
        // A task whose line opens a link is refused too, and so is a step that sets one.
        assert!(denied(&fixture.task("show")));
        // The name is refused only where a program runs, as the launchers are.
        for line in [
            "git commit -m open",
            "cargo test open",
            "grep -r xdg-open src",
            "echo start",
        ] {
            assert!(!denied(&fixture.run(line)), "{line}");
        }
    }

    #[test]
    fn git_show_of_a_credentials_path_is_refused() {
        let fixture = Fixture::workspace();
        for line in [
            "git show HEAD:.claude/.credentials.json",
            "git show :.codex/auth.json",
            "git show :0:.claude/.credentials.json",
            "git cat-file -p HEAD~1:.claude/.credentials.json",
            "git cat-file blob stash@{0}^3:.codex/auth.json",
            "git diff HEAD:README.md HEAD:.claude/.credentials.json",
        ] {
            let verdict = fixture.run(line);
            assert!(
                matches!(&verdict, Verdict::Deny(why) if why.contains("login")),
                "{line}: {verdict:?}"
            );
        }
        // A secret file of the place read from a revision is held as one read on the disk.
        for line in [
            "git show HEAD:.env",
            "git cat-file -p main:config/.env.local",
        ] {
            assert!(base_class(&fixture.run(line)), "{line}");
        }
        // Any other file of a revision is only read.
        for line in [
            "git show HEAD:src/a.rs",
            "git show HEAD:.claude/settings.json",
            "git diff main:README.md HEAD:README.md",
        ] {
            assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
        }
    }

    #[test]
    fn a_backup_of_claude_json_in_the_home_is_refused() {
        let fixture = Fixture::workspace();
        let home = fixture.grant.place.home.clone().unwrap();
        for name in [
            ".claude.json.backup",
            ".claude.json.backup.1762700000000",
            ".claude.json.lock",
        ] {
            made(&home.join(name));
            let path = format!("../../home/{name}");
            for verdict in [
                fixture.file("fs_read", &path),
                fixture.file("fs_write", &path),
                fixture.run(&format!("cat {path}")),
                fixture.run(&format!("cat {}", home.join(name).display())),
            ] {
                assert!(
                    matches!(&verdict, Verdict::Deny(why) if why.contains("login")),
                    "{name}: {verdict:?}"
                );
            }
        }
        // Only the home's: a file of the place that starts so is the project's.
        made(&fixture.root.join("notes/.claude.json.backup"));
        assert_eq!(fixture.run("cat notes/.claude.json.backup"), Verdict::Allow);
    }

    // macOS has no `/proc`.
    #[cfg(target_os = "linux")]
    #[test]
    fn proc_fd_of_the_agent_s_tree_is_refused() {
        let mut fixture = Fixture::workspace();
        let me = std::process::id();
        // The test's own process stands for the agent's command line and its runs.
        fixture.groups = vec![unsafe { libc::getpgid(0) } as u32];
        for path in [
            format!("/proc/{me}/fd/3"),
            format!("/proc/{me}/fd"),
            "/proc/self/fd/3".into(),
            "/proc/thread-self/fd/3".into(),
            format!("/proc/{me}/task/{me}/fd/3"),
            format!("/proc/{me}/map_files"),
            "/dev/fd/3".into(),
            "/proc/1/fd/3".into(),
        ] {
            for verdict in [
                fixture.file("fs_read", &path),
                fixture.file("fs_list", &path),
                fixture.run(&format!("cat {path}")),
                fixture.run(&format!("ls -l {path}")),
            ] {
                assert!(
                    matches!(&verdict, Verdict::Deny(why) if why.contains("open files")),
                    "{path}: {verdict:?}"
                );
            }
        }
        // The agent's ordinary commands still pass as they did.
        for line in [
            "cat README.md /dev/null",
            "head -n 1 README.md /dev/stdout",
            "cat /dev/stdin",
            "ls /dev/fd/0",
        ] {
            assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
        }
        for line in [
            "cat /proc/cpuinfo".to_owned(),
            "cat /proc/meminfo".to_owned(),
            format!("cat /proc/{me}/status"),
            format!("ls /proc/{me}/fdinfo"),
            format!("ps -p {me}"),
        ] {
            let verdict = fixture.run(&line);
            assert!(!denied(&verdict), "{line}: {verdict:?}");
        }
        assert!(to_judge(
            &fixture.file("fs_read", &format!("/proc/{me}/status"))
        ));
    }

    #[test]
    fn git_s_output_option_is_a_write_of_the_file_it_names() {
        for fixture in [Fixture::workspace(), Fixture::main()] {
            made(&fixture.root.join(".claude/settings.json"));
            for line in [
                "git diff --output .claude/settings.json",
                "git log -p --outp=.claude/settings.json",
                "git show --output=.codex/config.toml HEAD",
                "git format-patch -o .claude/hooks HEAD~1",
                "git format-patch -o.claude HEAD~1",
                "git archive -o .claude/settings.json HEAD",
                "git archive --output=.claude.json HEAD",
            ] {
                let verdict = fixture.run(line);
                assert!(
                    matches!(&verdict, Verdict::Deny(why) if why.contains("agent folder")),
                    "{line}: {verdict:?}"
                );
            }
        }
    }

    #[test]
    fn git_show_of_a_commit_message_search_is_not_a_path() {
        let fixture = Fixture::workspace();
        for line in [
            "git show :/fix",
            "git show :/fix the login",
            "git log -1 :/release",
        ] {
            assert_eq!(fixture.run(line), Verdict::Allow, "{line}");
        }
    }

    /// Flottille's state folder at `state`, one of its own, holding its keys folder `remote/`.
    fn with_keys(fixture: &mut Fixture, state: PathBuf) -> PathBuf {
        std::fs::create_dir_all(state.join("remote")).unwrap();
        std::fs::create_dir_all(state.join("logs")).unwrap();
        std::fs::write(state.join("remote/machine.key"), [7u8; 32]).unwrap();
        fixture.own.push(state.clone());
        state
    }

    fn refused_for_the_keys(fixture: &Fixture, line: &str) {
        let verdict = fixture.run(line);
        assert!(denied(&verdict), "{line}: {verdict:?}");
        let Verdict::Deny(why) = verdict else {
            unreachable!()
        };
        assert!(why.contains("Flottille's keys"), "{line}: {why}");
        assert!(why.contains("in any mode"), "{line}: {why}");
    }

    #[test]
    fn a_recursive_read_of_a_folder_above_the_keys_is_refused() {
        let mut fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        let state = with_keys(&mut fixture, base.join("xdg/state/flottille"));
        std::os::unix::fs::symlink(&state, fixture.root.join("st")).unwrap();
        let s = state.display();
        let up = base.join("xdg/state");
        let up = up.display();
        for line in [
            format!("grep -ra needle {s}"),
            format!("grep -r -a needle {up}"),
            format!("grep -R needle {s}/remote/.."),
            format!("grep -R needle {s}/logs/.."),
            format!("grep --recursive needle {s}"),
            format!("grep -d recurse needle {s}"),
            format!("egrep -r needle {s}"),
            format!("rg needle {s}"),
            format!("rg -uu -a needle {s}"),
            format!("rg needle /proc/self/root{s}"),
            format!("grep -r needle /proc/self/root{up}"),
            "grep -r needle st".into(),
            "rg -a needle st/".into(),
            format!("diff -r {s} src"),
            format!("diff --recursive -a src {s}"),
            format!("git grep --no-index needle {s}"),
            format!("git -C {s} grep --no-index needle"),
            format!("git diff --no-index {s} src"),
            format!("find {s} -type f -exec cat {{}} +"),
            format!("fd . {s} -x cat"),
            format!("tar cf - {s}"),
            format!("tar -C {up} -c flottille"),
            format!("cp -r {s} copy"),
            format!("cp -a {s} copy"),
            format!("rsync -a {s} copy"),
            format!("zip -r keys.zip {s}"),
            format!("nice grep -r needle {s}"),
        ] {
            refused_for_the_keys(&fixture, &line);
        }
        // Names, never a byte: a listing of the folder, and a read of a folder beside the keys.
        for line in [
            format!("ls {s}"),
            format!("ls -laR {s}"),
            format!("find {s}"),
            format!("du -a {s}"),
            format!("tree {s}"),
            format!("grep -r needle {s}/logs"),
            format!("rg needle {s}/logs"),
        ] {
            let verdict = fixture.run(&line);
            assert!(!denied(&verdict), "{line}: {verdict:?}");
        }
        for tool in ["fs_list", "search"] {
            let verdict = fixture.file(tool, &state.display().to_string());
            assert!(!denied(&verdict), "{tool}: {verdict:?}");
        }
    }

    #[test]
    fn a_recursive_read_of_the_run_s_folder_above_the_keys_is_refused() {
        // A project in the home folder: its place holds Flottille's state folder.
        let mut fixture = Fixture::workspace();
        let state = fixture.root.join(".local/state/flottille");
        with_keys(&mut fixture, state);
        for line in [
            "grep -r needle",
            "grep -rn needle .",
            "rg needle",
            "rg -uu -a needle .",
            "grep -r needle .local",
            "find -type f -exec cat {} +",
            "tar cf - .",
        ] {
            refused_for_the_keys(&fixture, line);
        }
        for line in [
            "grep -r needle src",
            "rg needle src",
            "ls -R",
            "ls .local/state/flottille",
        ] {
            let verdict = fixture.run(line);
            assert!(!denied(&verdict), "{line}: {verdict:?}");
        }
    }

    #[test]
    fn the_keys_folder_is_found_in_any_case() {
        let mut fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        let state = with_keys(&mut fixture, base.join("xdg/state/flottille"));
        for name in ["REMOTE", "Remote", "rEmOtE"] {
            let key = state.join(name).join("machine.key");
            let key = key.display();
            for verdict in [
                fixture.file("fs_read", &key.to_string()),
                fixture.file("fs_write", &key.to_string()),
                fixture.run(&format!("cat {key}")),
            ] {
                let Verdict::Deny(why) = &verdict else {
                    panic!("{name}: not refused: {verdict:?}");
                };
                assert!(why.contains("Flottille's keys"), "{name}: {why}");
            }
        }
        // Only `remote`, in any case: a folder whose name only starts so is Flottille's state.
        let verdict = fixture.file(
            "fs_read",
            &state.join("remotes/a.txt").display().to_string(),
        );
        assert!(!denied(&verdict), "{verdict:?}");
    }

    #[test]
    fn a_search_pattern_is_not_taken_for_a_folder() {
        // An ordinary workspace; Flottille's state folder in the home.
        let mut fixture = Fixture::workspace();
        let home = fixture.grant.place.home.clone().unwrap();
        let state = with_keys(&mut fixture, home.join(".local/state/flottille"));
        let h = home.display();
        let s = state.display();
        for line in [
            format!("rg {h}/ src"),
            "grep -rn / src".into(),
            "rg '~' src".into(),
            "rg -n -i '~'".into(),
            "git grep --no-index / src".into(),
        ] {
            let verdict = fixture.run(&line);
            assert!(!denied(&verdict), "{line}: {verdict:?}");
        }
        // The pattern given by an option: the first word is a folder.
        for line in [
            format!("grep -r x {s}"),
            format!("rg '~' {s}"),
            "rg -e x '~'".into(),
            "rg --regexp x '~'".into(),
            "grep -r --regexp=x '~'".into(),
            "grep -r --reg=x '~'".into(),
            "grep -rex '~'".into(),
            "grep -r -f patterns '~'".into(),
            "grep -r --file=patterns '~'".into(),
            "git grep --no-index -e x '~'".into(),
        ] {
            refused_for_the_keys(&fixture, &line);
        }
    }

    #[test]
    fn a_wrapper_s_folder_is_where_its_program_reads() {
        let mut fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        let state = with_keys(&mut fixture, base.join("xdg/state/flottille"));
        let up = base.join("xdg/state");
        let up = up.display();
        let logs = state.join("logs");
        let logs = logs.display();
        let b = base.display();
        for line in [
            format!("env -C {up} grep -ra x"),
            format!("env -C {up} grep -ra ''"),
            format!("env --chdir={up} grep -ra x"),
            format!("env --chdir {logs} grep -r x .."),
            format!("env -C {logs} rg x .."),
            format!("env -C {logs} nice grep -r x .."),
            format!("env -C {logs} env -C .. grep -r x"),
            format!("env -C {b} git -C xdg grep --no-index x"),
            format!("git -C {logs} grep --no-index x .."),
            format!("git -C {b}/xdg -C state grep --no-index x"),
            format!("sudo -D {up} grep -r x"),
            format!("sudo --chdir={up} grep -r x"),
        ] {
            refused_for_the_keys(&fixture, &line);
        }
        // A wrapper's folder beside the keys: what is read there holds none of them. (`env`'s
        // folder in Flottille's own is refused all the same, as a word of a program that may
        // write.)
        for line in [
            format!("env -C {logs} grep -r x"),
            format!("env -C {logs} grep -r x ."),
            format!("git -C {logs} grep --no-index x"),
        ] {
            let verdict = fixture.run(&line);
            assert!(
                !matches!(&verdict, Verdict::Deny(why) if why.contains("Flottille's keys")),
                "{line}: {verdict:?}"
            );
        }
    }

    #[test]
    fn grep_s_every_spelling_of_recurse_is_recursive() {
        let mut fixture = Fixture::workspace();
        let base = fixture.root.parent().unwrap().parent().unwrap().to_owned();
        let state = with_keys(&mut fixture, base.join("xdg/state/flottille"));
        let s = state.display();
        for spelling in [
            "--directories recurse",
            "--directories=recurse",
            "--dir=recurse",
            "--direc recurse",
            "--di=rec",
            "-ad recurse",
            "-adrecurse",
            "-d rec",
            "-drecu",
            "-a -d recurse",
            "-in -d recurse",
        ] {
            refused_for_the_keys(&fixture, &format!("grep {spelling} x {s}"));
        }
        // Another value of `-d`, or an `r` that is an option's value, reads one file.
        for args in [
            &["-d", "read"][..],
            &["-d", "re"],
            &["-dskip"],
            &["--directories=skip"],
            &["--de=recurse"],
            &["-er"],
            &["-e", "-r"],
            &["-m", "-r"],
        ] {
            let args: Vec<String> = args.iter().map(|word| word.to_string()).collect();
            assert!(!greps_recursively(&args), "{args:?}");
        }
    }

    #[test]
    fn a_folder_above_the_keys_is_found_in_any_case() {
        let mut fixture = Fixture::workspace();
        let home = fixture.grant.place.home.clone().unwrap();
        with_keys(&mut fixture, home.join(".local/state/flottille"));
        for line in [
            "grep -r x '~/.local/STATE/flottille'",
            "rg x '~/.LOCAL/state'",
            "grep -ra x '~/.Local'",
        ] {
            refused_for_the_keys(&fixture, line);
        }
    }

    /// Fake logins in a home, invented bytes: a place of `SENSITIVE` or an agent's folder each,
    /// and the file in it.
    const FAKE_LOGINS: [(&str, &str); 6] = [
        (".ssh", "id_ed25519"),
        (".aws", "credentials"),
        (".config/gh", "hosts.yml"),
        (".local/share/keyrings", "login.keyring"),
        (".claude", ".credentials.json"),
        (".codex", "auth.json"),
    ];

    fn with_logins(home: &Path) {
        for (place, file) in FAKE_LOGINS {
            let folder = home.join(place);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(file), "fake-login-bytes\n").unwrap();
        }
    }

    /// The line is refused in every mode for the login's place it would read, `place` when given.
    fn refused_for_a_login(fixture: &Fixture, line: &str, place: Option<&str>) {
        let verdict = fixture.run(line);
        assert!(denied(&verdict), "{line}: {verdict:?}");
        let Verdict::Deny(why) = verdict else {
            unreachable!()
        };
        assert!(why.contains("login's place"), "{line}: {why}");
        assert!(why.contains("in any mode"), "{line}: {why}");
        if let Some(place) = place {
            assert!(why.contains(&format!("~/{place}")), "{line}: {why}");
        }
        assert!(!why.contains("fake-login-bytes"), "{line}: {why}");
    }

    /// Every login's place of the home, each with invented bytes: a file where the place is one,
    /// a file in it where it is a folder.
    fn with_every_login(home: &Path) -> Vec<&'static str> {
        const FILES: [&str; 7] = [
            ".docker/config.json",
            ".netrc",
            ".npmrc",
            ".pypirc",
            ".git-credentials",
            ".claude.json",
            ".mcp.json",
        ];
        let places: Vec<&str> = SENSITIVE.iter().chain(&AGENT_FOLDERS).copied().collect();
        for place in &places {
            let path = home.join(place);
            let file = if FILES.contains(place) {
                path
            } else {
                path.join("login")
            };
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "fake-login-bytes\n").unwrap();
        }
        places
    }

    #[test]
    fn a_recursive_read_of_a_folder_that_holds_a_login_s_place_is_refused() {
        let fixture = Fixture::workspace();
        let home = fixture.grant.place.home.clone().unwrap();
        for place in with_every_login(&home) {
            let parent = home.join(place).parent().unwrap().to_owned();
            let p = parent.display();
            for line in [
                format!("grep -r x {p}"),
                format!("grep -ra '' {p}"),
                format!("rg x {p}"),
                format!("rg -uu -a '' {p}"),
                format!("diff -r {p} src"),
                format!("diff -r -a src {p}"),
            ] {
                refused_for_a_login(&fixture, &line, Some(place));
            }
            // Names, never a byte.
            for line in [
                format!("ls -a {p}"),
                format!("ls -laR {p}"),
                format!("find {p}"),
                format!("tree {p}"),
            ] {
                let verdict = fixture.run(&line);
                assert!(!denied(&verdict), "{line}: {verdict:?}");
            }
        }
        // The home's folder holds them all, and so does every folder above it (Flottille's keys
        // too, which the refusal names first there).
        refused_for_a_login(&fixture, "rg -uu -a '' '~'", Some(".ssh"));
        for line in ["grep -r x /", "rg x /proc/self/root/"] {
            refused_for_a_login(&fixture, line, None);
        }
    }

    #[test]
    fn a_recursive_read_above_a_login_through_a_link_a_wrapper_or_a_copy_is_refused() {
        let fixture = Fixture::workspace();
        let home = fixture.grant.place.home.clone().unwrap();
        with_logins(&home);
        std::os::unix::fs::symlink(home.join(".config"), fixture.root.join("conf")).unwrap();
        let h = home.display();
        for line in [
            "grep -r x conf".to_owned(),
            "rg x conf/".into(),
            format!("rg x /proc/self/root{h}/.aws/.."),
            format!("grep -R x {h}/.ssh/.."),
            format!("env -C {h} grep -ra x"),
            format!("git -C {h} grep --no-index x"),
            format!("git diff --no-index {h}/.config src"),
            format!("find {h}/.config -type f -exec cat {{}} +"),
            format!("tar cf - {h}/.config"),
            format!("cp -r {h}/.config copy"),
            format!("rsync -a {h}/.local/share copy"),
            format!("zip -r logins.zip {h}/.config"),
        ] {
            refused_for_a_login(&fixture, &line, None);
        }
    }

    #[test]
    fn a_folder_that_holds_a_login_s_place_is_found_in_any_case() {
        let fixture = Fixture::workspace();
        let home = fixture.grant.place.home.clone().unwrap();
        with_logins(&home);
        for line in [
            "grep -r x '~/.CONFIG'",
            "rg x '~/.Local/SHARE'",
            "grep -ra x '~/.LOCAL'",
        ] {
            refused_for_a_login(&fixture, line, None);
        }
    }

    #[test]
    fn a_place_that_is_the_home_refuses_a_recursive_read_of_itself() {
        let mut fixture = Fixture::main();
        fixture.grant.place.home = Some(fixture.root.clone());
        with_logins(&fixture.root);
        for line in [
            "grep -r x",
            "grep -rn x .",
            "rg x",
            "rg -uu -a ''",
            "grep -r x .config",
            "rg x .local/share",
            "tar cf - .",
        ] {
            refused_for_a_login(&fixture, line, None);
        }
        for line in [
            "grep -r x src",
            "rg x src",
            "ls -a",
            "ls -laR",
            "find .",
            "tree",
        ] {
            let verdict = fixture.run(line);
            assert!(!denied(&verdict), "{line}: {verdict:?}");
        }
    }

    #[test]
    fn an_ordinary_workspace_in_the_home_keeps_its_recursive_reads() {
        // The home holds the project, `~/app`, and the logins beside it.
        let mut fixture = Fixture::workspace();
        let home = fixture.root.parent().unwrap().to_owned();
        fixture.grant.place.home = Some(home.clone());
        with_logins(&home);
        std::fs::create_dir_all(fixture.root.join("docs")).unwrap();
        for line in [
            "rg foo",
            "rg -uu foo",
            "grep -r foo .",
            "grep -rn foo src",
            "cp -r src copy",
            "diff -r src docs",
            "tar cf - src",
            "git grep --no-index foo src",
            "grep -r foo '~/app'",
            "rg '~' src",
        ] {
            let verdict = fixture.run(line);
            assert!(!denied(&verdict), "{line}: {verdict:?}");
        }
        for line in ["grep -r foo ..", "rg foo '~'", "grep -r foo /"] {
            refused_for_a_login(&fixture, line, None);
        }
    }
}

//! What a held call does, for its card (#2684, `docs/tools.md`, "What a request says"): a kind of
//! `flottille_protocol::deeds`, from the gate's own reading of the call (its layers, its programs,
//! its paths). It decides nothing. **A call is known only when every option and every argument of it
//! is one listed here**; any other is one Flottille does not know. A card that says less than the
//! call does is worse than one that says nothing.

use std::path::{Path, PathBuf};

use flottille_protocol::deeds::{Counted, Deed, Push, plain};
use serde_json::Value;

use super::{
    Ask, Call, Line, abbreviates, agent_settings, base, in_git, installed, lines, named, program,
    sensitive, startup,
};
use crate::git::{self, Class};
use crate::place::{self, Resolved};

/// The most files counted: past it, a deletion is said to take more than that.
const COUNTED_MAX: usize = 20_000;
/// The most entries of any kind looked at to count them: past it, no number is said.
const LOOKED_MAX: usize = 100_000;
const OUTSIDE: &str = "It is outside of the project.";

/// A deed, and what git is asked before it is said.
pub struct Told {
    deed: Deed,
    /// The files whose state in git says whether it can be undone.
    files: Option<Files>,
    /// The folder a push runs in, whose settings may choose what it sends.
    pushes: Option<PathBuf>,
}

struct Files {
    paths: Vec<PathBuf>,
    /// How many files are there, all in.
    count: u64,
}

impl Told {
    fn of(deed: Deed) -> Told {
        Told {
            deed,
            files: None,
            pushes: None,
        }
    }

    /// The deed, with what git says of its files. **It can be undone when git keeps every one of
    /// them exactly as it is now**; that git keeps none is said, and anything between is not.
    pub async fn asked_of_git(self) -> Deed {
        let Told {
            deed,
            files,
            pushes,
        } = self;
        if let Some(folder) = pushes
            && !sends_what_it_says(&folder).await
        {
            return Deed::unknown_command();
        }
        let kept = match &files {
            Some(files) => kept(files).await,
            None => None,
        };
        match kept {
            Some(true) => Deed {
                undone: true,
                ..deed.with("git", true).and("Git keeps what is there now.")
            },
            Some(false) => deed
                .with("git", false)
                .and("Git does not keep what is there now."),
            None => deed,
        }
    }
}

/// Whether no setting git reads in `folder` changes which refs a push sends, or forces them. The
/// push of a session that is not in Full is refused with one (`push_folder`); in Full it runs.
async fn sends_what_it_says(folder: &Path) -> bool {
    let Ok(settings) = git::output(folder, &["config", "-z", "--list"], Class::Read).await else {
        return false;
    };
    settings.split('\0').all(|setting| {
        let (key, value) = setting.split_once('\n').unwrap_or((setting, "true"));
        let value = value.to_ascii_lowercase();
        match key.strip_prefix("remote.") {
            Some(rest) if rest.ends_with(".push") => false,
            Some(rest) if rest.ends_with(".mirror") => {
                ["false", "no", "off", "0", ""].contains(&value.as_str())
            }
            _ => key != "push.default" || value != "matching",
        }
    })
}

/// Whether git keeps every one of `files` as it is now (`true`) or none (`false`); `None` for
/// anything else, git's own failure included.
async fn kept(files: &Files) -> Option<bool> {
    let dir = files.paths.first()?.parent()?;
    let asked = |command: &[&str]| -> Vec<std::ffi::OsString> {
        std::iter::once("--literal-pathspecs")
            .chain(command.iter().copied())
            .chain(["--"])
            .map(Into::into)
            .chain(files.paths.iter().map(|path| path.clone().into()))
            .collect()
    };
    let listed = git::output(dir, &asked(&["ls-files", "-v", "-s", "-z"]), Class::Read)
        .await
        .ok()?;
    let listed: Vec<&str> = listed
        .split('\0')
        .filter(|entry| !entry.is_empty())
        .collect();
    if listed.is_empty() {
        return Some(false);
    }
    // Any other mark (`h`, `S`) is a file git was told not to look at, and the mode 160000 another
    // repository, whose files it does not look at either.
    let looked_at = |entry: &&str| entry.starts_with("H 100") || entry.starts_with("H 120");
    if listed.len() as u64 != files.count || !listed.iter().all(looked_at) {
        return None;
    }
    // A filter may have left out of what git keeps what it takes for no change.
    let names: Vec<&str> = listed
        .iter()
        .filter_map(|entry| Some(entry.split_once('\t')?.1))
        .collect();
    for some in names.chunks(1000) {
        let filters = ["check-attr", "-z", "filter", "--"];
        let args: Vec<&str> = filters.iter().chain(some).copied().collect();
        let said = git::output(dir, &args, Class::Read).await.ok()?;
        let none = |value: &str| ["unspecified", "unset"].contains(&value);
        if !said.split('\0').skip(2).step_by(3).all(none) {
            return None;
        }
    }
    let status = ["status", "--porcelain", "-z", "--untracked-files=all"];
    let changed = git::output(dir, &asked(&status), Class::Read).await.ok()?;
    changed.is_empty().then_some(true)
}

/// What allowing `ask` lifts for longer than its call: `exception` or `leave`.
pub fn lasts(ask: &Ask) -> Option<&'static str> {
    if crate::exceptions::asks(ask) {
        Some("exception")
    } else if super::asks_leave(ask) {
        Some("leave")
    } else {
        None
    }
}

/// `deed` with what it lifts (`lasts`), a sentence of its effect.
pub fn lasting(deed: Deed, lasts: Option<&str>) -> Deed {
    let (lasts, sentence) = match lasts {
        Some("exception") => (
            "exception",
            "The rule that holds it is then lifted for this session, until it ends or you \
             withdraw it.",
        ),
        Some("leave") => (
            "leave",
            "It can then reach that session until either ends or you withdraw it.",
        ),
        _ => return deed,
    };
    Deed {
        undone: false,
        ..deed.with("lasts", lasts).and(sentence)
    }
}

/// `deed` with the services the call starts first, by their names: what tells at the answer whether
/// it still starts no other ([`allowed_first`]).
pub fn starting(deed: Deed, first: &[String]) -> Deed {
    match first {
        [] => deed,
        first => deed.with("starts", first.to_vec()),
    }
}

/// The services a call allowed as `read` is read again with, when it now starts `first`: those the
/// user allowed when `first` is some of them, as one that came up meanwhile is only less to do.
/// `first` in any other case, and the deed then differs.
pub fn allowed_first(read: &Value, first: &[String]) -> Vec<String> {
    let allowed: Vec<String> = read["starts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|name| Some(name.as_str()?.to_owned()))
        .collect();
    let left = allowed.iter().filter(|name| first.contains(name));
    match left.eq(first) {
        true => allowed,
        false => first.to_vec(),
    }
}

/// What `call` does. `first`: the services it starts first, which are not a part of its line.
pub fn of(call: &Call, first: &[String]) -> Told {
    let action = call.args["action"].as_str().unwrap_or_default();
    match call.tool {
        // A task that sets more going than its line is more than the line's kind.
        "run"
            if !first.is_empty()
                || call.command.is_some_and(|(_, task)| {
                    task.then.is_some() || !task.other_lines().is_empty()
                }) =>
        {
            Told::of(Deed::unknown_command())
        }
        "run" => line(call).unwrap_or_else(|| Told::of(Deed::unknown_command())),
        "fs_write" | "fs_edit" => file(call),
        "fs_read" | "fs_list" | "search" => Told::of(match call.paths {
            [path] if path.unfollowed.is_none() => {
                let deed = placed(Deed::read(name_of(path)), path.inside);
                secret(deed, holds_secrets(call, path))
            }
            _ => Deed::unknown_call(),
        }),
        _ => Told::of(tool(call.tool, action, call.args)),
    }
}

/// What a call that is neither a run nor a file's does.
pub fn tool(tool: &str, action: &str, args: &Value) -> Deed {
    let text = |key: &str| args[key].as_str();
    match tool {
        "workspace" if action == "remove" => Deed::remove_workspace(text("name").and_then(plain)),
        "bot_create" => {
            let deed = match text("mode") {
                Some("full") => Deed::bot_in_full(),
                mode => judged(
                    Deed::own(tool, action).unwrap_or_else(Deed::unknown_call),
                    mode,
                ),
            };
            match args["scope"] == "all" {
                true => deed.and("Here, that is every project."),
                false => deed,
            }
        }
        // A file shown to the user (`show.rs`), which is read as `fs_read` does.
        "web" if text("path").is_some() => Deed::read(None),
        "web" => web(args).unwrap_or_else(Deed::unknown_call),
        "forge" => forge(action, args).unwrap_or_else(Deed::unknown_call),
        _ => match crate::extensions::called_by(tool) {
            Some(name) => Deed::connection(plain(name), plain(action)),
            None => own(tool, action, args).unwrap_or_else(Deed::unknown_call),
        },
    }
}

/// `deed` of what then works in the mode `auto`: the judge answers for the user.
fn judged(deed: Deed, mode: Option<&str>) -> Deed {
    match mode {
        Some("auto") => deed.and("Flottille's judge, not you, answers most of what it asks."),
        _ => deed,
    }
}

/// A call of Flottille's own tools, with what it leaves running, lets through or gives away.
fn own(tool: &str, action: &str, args: &Value) -> Option<Deed> {
    let mut deed = Deed::own(tool, action)?;
    let given = |key: &str| !args[key].is_null();
    match (tool, action) {
        ("routine", "create" | "edit") => deed = judged(deed, args["mode"].as_str()),
        ("tasks", "add" | "edit") if args["restart_after_stop"] == true => {
            deed = deed.and("A run of it that was cut starts again by itself with Flottille.");
        }
        ("project", "set_about") if args["all"] == true => {
            deed = deed.and("It is changed on all your computers.");
        }
        ("agent_launch", _) if given("new_workspace") => {
            deed = deed.and(
                "A workspace is made for it first, with the project's setup steps, whose commands \
                 run on this computer.",
            );
        }
        ("connections", "add" | "edit") => {
            if given("command") {
                deed = deed.and("It runs a program on this computer, with your rights.");
            }
            if ["env", "headers", "secrets"].into_iter().any(given) {
                deed = deed.and("It is given a secret of the vault.");
            }
        }
        ("connections", "set")
            if args["settings"]
                .as_object()
                .is_some_and(|settings| settings.values().any(|setting| setting == "passes")) =>
        {
            deed = deed.and("Some of it is then done without asking you.");
        }
        _ => {}
    }
    Some(deed)
}

/// A read of the web, or a call of an API: where it goes, and what of the user's goes with it.
fn web(args: &Value) -> Option<Deed> {
    let host = host(args["url"].as_str()?)?;
    let method = args["method"].as_str().unwrap_or("GET");
    let mut deed = match method.to_ascii_uppercase().as_str() {
        "GET" | "HEAD" => Deed::read_page(host),
        "DELETE" => asks_to_delete(Deed::write_server(host, false)),
        "POST" | "PUT" | "PATCH" => Deed::write_server(host, false),
        _ => return None,
    };
    if !args["entry"].is_null() {
        deed = deed
            .with("entry", true)
            .and("It signs in there with a secret of the vault.");
    }
    if !args["headers"].is_null() {
        deed = deed
            .with("headers", true)
            .and("It sends headers the agent wrote.");
    }
    Some(deed)
}

fn asks_to_delete(deed: Deed) -> Deed {
    deed.with("delete", true)
        .and("It asks for something to be deleted.")
}

/// A write to the forge, with the decision it takes and what becomes of the branch.
fn forge(action: &str, args: &Value) -> Option<Deed> {
    let deed = match (action, args["verdict"].as_str()) {
        ("review", Some("approve")) => Deed::review(true),
        ("review", Some("request_changes")) => Deed::review(false),
        ("merge", _) if !args["waive"].is_null() => Deed::merge_waived(),
        _ => Deed::own("forge", action)?,
    };
    let branch = match (action, args["delete_branch"].as_bool()) {
        ("merge", Some(true)) => "Its branch is deleted after it.",
        // What the project, or the pull request as it was opened, asks for.
        ("merge", None) => "Its branch may be deleted after it, as the project is set.",
        ("close", Some(true)) => "Its branch is deleted too.",
        ("create", _) if args["delete_branch_on_merge"] == true => {
            "Its branch is deleted once it is merged."
        }
        _ => return Some(deed),
    };
    Some(deed.and(branch))
}

/// `deed`, saying so when what it is about is outside of the project.
fn placed(deed: Deed, inside: bool) -> Deed {
    match inside {
        true => deed,
        false => deed.with("outside", true).and(OUTSIDE),
    }
}

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_symlink())
}

/// The name a card says of a file: none for a link, whose name is not that of what is read or
/// changed, nor for one outside of the project.
fn name_of(path: &Resolved) -> Option<&str> {
    if !path.inside || is_link(&path.written) {
        return None;
    }
    plain(path.written.file_name()?.to_str()?)
}

/// Whether the gate itself says that what is at `path` may run code, or is a sensitive place: no
/// change there is ever said undone, as it may have run by then.
fn may_run(call: &Call, path: &Resolved) -> bool {
    let home = call.grant.place.home.as_deref();
    in_git(path)
        || startup(home, path).is_some()
        || agent_settings(home, path).is_some()
        || sensitive(call.own, home, path).is_some()
}

/// Whether the gate says that what is at `path` is a sensitive place: a login, a key, a password.
fn holds_secrets(call: &Call, path: &Resolved) -> bool {
    sensitive(call.own, call.grant.place.home.as_deref(), path).is_some()
}

/// `deed`, a read, saying so when what it reads may be a secret.
fn secret(deed: Deed, holds: bool) -> Deed {
    match holds {
        true => deed
            .with("secrets", true)
            .and("Passwords or keys may be kept there."),
        false => deed,
    }
}

/// A file written: one that is not there yet **can be undone**, by removing it; one that is, when git
/// keeps it. Neither where it may run code (`may_run`).
fn file(call: &Call) -> Told {
    let [path] = call.paths else {
        return Told::of(Deed::unknown_call());
    };
    if path.unfollowed.is_some() {
        return Told::of(Deed::unknown_call());
    }
    let runs = may_run(call, path);
    let new = call.tool == "fs_write"
        && !is_link(&path.written)
        && std::fs::symlink_metadata(&path.path)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound);
    let mut deed = placed(Deed::change_file(name_of(path), new), path.inside);
    if in_git(path) || startup(call.grant.place.home.as_deref(), path).is_some() {
        deed = deed.and("What is written there may run by itself later.");
    }
    deed.undone = new && !runs;
    let files = (!new && !runs && path.path.is_file()).then(|| Files {
        paths: vec![path.path.clone()],
        count: 1,
    });
    Told {
        files,
        ..Told::of(deed)
    }
}

/// What a line does; `None` when Flottille does not know it.
fn line(call: &Call) -> Option<Told> {
    // One that cannot be split without a shell has no word, and is refused.
    if call.words.is_empty() {
        return None;
    }
    let layers = lines(call.words).ok()?;
    let layer = layers.last()?;
    if !layers.windows(2).all(|pair| wraps(&pair[0], &pair[1]))
        || layers
            .iter()
            .any(|layer| installed(call, &layer[0]).is_err())
    {
        return None;
    }
    let args: Vec<&str> = layer[1..].iter().map(String::as_str).collect();
    // Said to show its help, or to try alone, it does none of it.
    if args
        .iter()
        .any(|word| ["--help", "--version"].contains(word) || abbreviates(word, "dry-run", 2))
    {
        return None;
    }
    known(call, &args, &base(&layer[0])).or_else(|| {
        // What the gate's own lists say only reads.
        matches!(program(call, layer), Line::Reads).then(|| {
            let named = named(call, &layers);
            let inside = named.iter().all(|(_, path, soft)| *soft || path.inside);
            let secrets = named.iter().any(|(_, path, _)| holds_secrets(call, path));
            Told::of(secret(placed(Deed::read(None), inside), secrets))
        })
    })
}

/// Whether `wrapper` runs `inner` and changes nothing of what it does.
fn wraps(wrapper: &[String], inner: &[String]) -> bool {
    let number = |word: &str| !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit());
    let options: Vec<&str> = wrapper[1..wrapper.len().saturating_sub(inner.len()).max(1)]
        .iter()
        .map(String::as_str)
        .collect();
    wrapper.ends_with(inner)
        && match (&*base(&wrapper[0]), options.as_slice()) {
            ("nohup" | "nice", []) => true,
            ("nice", ["-n", by]) => number(by),
            ("timeout", [time]) => number(time),
            _ => false,
        }
}

/// What a program whose lines Flottille knows does with these arguments.
fn known(call: &Call, args: &[&str], program: &str) -> Option<Told> {
    if ["npm", "pnpm", "yarn", "bun"].contains(&program) && steered(&call.paths.first()?.path) {
        return None;
    }
    let deed = match (program, args) {
        ("rm", _) => return remove(call, args),
        ("git", ["--no-pager", rest @ ..]) => git_line(call, rest)?,
        ("git", _) => git_line(call, args)?,
        ("find", _) => find(call, args)?,
        ("curl", _) => curl(args)?,
        ("npm" | "pnpm" | "yarn" | "bun" | "cargo" | "poetry" | "uv", ["publish"]) => {
            Deed::publish()
        }
        ("twine", ["upload", files @ ..]) if !files.is_empty() && all_operands(files) => {
            Deed::publish()
        }
        ("npm", ["ci"]) => Deed::install(&[]),
        ("npm" | "pnpm" | "bun", ["install" | "i" | "add", rest @ ..])
        | ("yarn", ["add" | "install", rest @ ..]) => install(rest)?,
        ("uv" | "cargo", ["add", rest @ ..]) if !rest.is_empty() => install(rest)?,
        ("cargo" | "pip" | "pip3", ["install", rest @ ..]) if !rest.is_empty() => {
            packages(rest).then(Deed::install_elsewhere)?
        }
        _ => return None,
    };
    let pushes = (deed.code == "put_online")
        .then(|| call.paths.first().map(|folder| folder.path.clone()))
        .flatten();
    Some(Told {
        pushes,
        ..Told::of(deed)
    })
}

/// Whether a settings file `folder` is under makes npm's, or Yarn's, commands do something else:
/// install on the computer in place of the project, or run another program, a file of the project.
fn steered(folder: &Path) -> bool {
    const SET: [(&str, &[&str]); 3] = [
        (".npmrc", &["global", "location"]),
        (".yarnrc", &["yarn-path"]),
        (".yarnrc.yml", &["yarnPath"]),
    ];
    let sets = |file: PathBuf, keys: &[&str]| {
        file.is_file()
            && std::fs::read_to_string(file).map_or(true, |text| {
                text.lines().any(|line| {
                    let key = line
                        .trim_start()
                        .split(['=', ':', ' ', '\t'])
                        .next()
                        .unwrap_or_default();
                    keys.contains(&key.trim_matches(['"', '\'']))
                })
            })
    };
    folder
        .ancestors()
        .any(|dir| SET.iter().any(|(file, keys)| sets(dir.join(file), keys)))
}

fn all_operands(words: &[&str]) -> bool {
    words.iter().all(|word| !word.starts_with('-'))
}

fn git_line(call: &Call, args: &[&str]) -> Option<Deed> {
    let (command, rest) = args.split_first()?;
    match *command {
        "push" => push(call, rest),
        "commit" => {
            let mut says = false;
            let mut words = rest.iter();
            while let Some(word) = words.next() {
                match *word {
                    "-m" | "-am" | "--message" => {
                        words.next()?;
                        says = true;
                    }
                    "-a" | "--all" | "-q" | "--quiet" | "-s" | "--signoff" => {}
                    _ => return None,
                }
            }
            says.then(Deed::commit)
        }
        "clean" => {
            let letters = |word: &str| {
                word.len() > 1
                    && word.strip_prefix('-').is_some_and(|letters| {
                        letters.chars().all(|letter| "fdxXq".contains(letter))
                    })
            };
            // Forced twice, it takes the repositories it finds too, with all they keep.
            let forces: usize = rest
                .iter()
                .map(|word| match *word {
                    "--force" => 1,
                    word => word.matches('f').count(),
                })
                .sum();
            (forces == 1 && rest.iter().all(|word| *word == "--force" || letters(word))).then(
                || {
                    Deed::delete(Counted::Unknown, "It deletes files that Git does not keep.")
                        .with("git", false)
                },
            )
        }
        "rm" => {
            let (options, named): (Vec<&str>, Vec<&str>) =
                rest.iter().copied().partition(|word| word.starts_with('-'));
            (options
                .iter()
                .all(|option| ["-r", "-f", "-rf", "-fr", "-q", "--"].contains(option))
                && !named.is_empty()
                && named
                    .iter()
                    .all(|word| !word.contains([':', '*', '?', '[', '\\'])))
            .then(|| {
                Deed::delete(
                    Counted::Unknown,
                    "The files it names are deleted, from the folder and from the next commit.",
                )
            })
        }
        _ => None,
    }
}

/// A push to a remote named by its name, of refs named one by one. Read from its own words, never
/// from the gate's reason, which holds them too.
fn push(call: &Call, rest: &[&str]) -> Option<Deed> {
    let fits = |word: &str, more: &str| {
        !word.is_empty()
            && word
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c) || more.contains(c))
    };
    let (mut forces, mut deletes) = (false, false);
    let mut named = Vec::new();
    for word in rest {
        match *word {
            "-u" | "--set-upstream" | "-q" | "--quiet" | "-v" | "--verbose" => {}
            "-f" | "--force" | "--force-with-lease" => forces = true,
            "-d" | "--delete" => deletes = true,
            option if option.starts_with('-') => return None,
            operand => named.push(operand),
        }
    }
    let refs = match named.split_first() {
        None => &[][..],
        Some((remote, refs)) => {
            // A path, or an address, is another repository; so is a folder of that name.
            let folder = call.paths.first()?.path.join(remote);
            if !fits(remote, "") || remote.starts_with('.') || folder.exists() {
                return None;
            }
            refs
        }
    };
    let whole = |word: &str| {
        let word = word.strip_prefix('+').unwrap_or(word);
        fits(word, "/:@") && word != ":" && word.matches(':').count() <= 1
    };
    if !refs.iter().copied().all(whole) {
        return None;
    }
    forces |= refs.iter().any(|word| word.starts_with('+'));
    let removed = refs.iter().filter(|word| word.starts_with(':')).count();
    match (deletes, removed) {
        (true, 0) if !refs.is_empty() && !forces && !refs.iter().any(|r| r.contains(':')) => {
            Some(Deed::put_online(Push::Remove))
        }
        (true, _) => None,
        (false, 0) if forces => Some(Deed::put_online(Push::Overwrite)),
        (false, 0) => Some(Deed::put_online(Push::Add)),
        (false, count) if count == refs.len() && !forces => Some(Deed::put_online(Push::Remove)),
        (false, _) => None,
    }
}

/// `find <folders> <tests> -delete`, with tests that only choose, in folders as `rm` would take them.
fn find(call: &Call, args: &[&str]) -> Option<Deed> {
    const CHOOSES: [&str; 9] = [
        "-name",
        "-iname",
        "-path",
        "-type",
        "-size",
        "-mtime",
        "-mmin",
        "-maxdepth",
        "-mindepth",
    ];
    let [rest @ .., "-delete"] = args else {
        return None;
    };
    let folders = rest
        .iter()
        .take_while(|word| !word.starts_with(['-', '(', ')', '!', ',']))
        .count();
    let mut tests = rest[folders..].iter();
    while let Some(test) = tests.next() {
        if !CHOOSES.contains(test) {
            return None;
        }
        tests.next()?;
    }
    let targets: Vec<Target> = rest[..folders]
        .iter()
        .map(|word| target(call, word))
        .collect::<Option<_>>()?;
    let inside = targets.iter().all(|target| target.inside);
    let deed = Deed::delete(Counted::Unknown, "It deletes whatever it finds there.");
    let deed = match rest[folders..].is_empty() {
        true => history(call, deed, &targets),
        // Tests choose what goes: whether they choose a `.git` is not known.
        false => deed,
    };
    (folders > 0).then(|| placed(deed, inside))
}

/// `deed`, a deletion, saying so when `targets` reach a repository's `.git`.
fn history(call: &Call, deed: Deed, targets: &[Target]) -> Deed {
    let holds = |target: &Target| {
        !target.link
            && (in_git(&call.grant.place.at(&target.path)) || target.path.join(".git").is_dir())
    };
    match targets.iter().any(holds) {
        true => deed
            .with("history", true)
            .and("It touches the folder where Git keeps the history."),
        false => deed,
    }
}

/// `rm`: the files it names, counted on the disk as they are now.
fn remove(call: &Call, args: &[&str]) -> Option<Told> {
    let (mut options, mut folders) = (true, false);
    let mut words = Vec::new();
    for word in args {
        match *word {
            "--" if options => options = false,
            "--recursive" if options => folders = true,
            "--force" | "--verbose" if options => {}
            option if options && option.starts_with('-') => {
                let letters = option
                    .strip_prefix('-')
                    .filter(|letters| !letters.is_empty())?;
                if !letters.chars().all(|letter| "rRfv".contains(letter)) {
                    return None;
                }
                folders |= letters.contains(['r', 'R']);
            }
            operand => words.push(operand),
        }
    }
    if words.is_empty() {
        return None;
    }
    let targets: Vec<Target> = words
        .iter()
        .map(|word| target(call, word))
        .collect::<Option<_>>()?;
    let inside = targets.iter().all(|target| target.inside);
    let does = match targets.as_slice() {
        [one] => {
            let name = one.path.file_name().and_then(|name| plain(name.to_str()?));
            match (name.filter(|_| one.inside), one.link, one.path.is_dir()) {
                (Some(name), true, _) => {
                    format!("The link “{name}” is deleted, not what it leads to.")
                }
                (None, true, _) => "The link it names is deleted, not what it leads to.".into(),
                (Some(name), _, true) => {
                    format!("Everything in the folder “{name}” is deleted.")
                }
                (Some(name), ..) => format!("The file “{name}” is deleted."),
                (None, _, true) => "Everything in the folder it names is deleted.".into(),
                (None, ..) => "The file it names is deleted.".into(),
            }
        }
        _ => "Everything it names is deleted.".to_owned(),
    };
    let runs = targets
        .iter()
        .any(|target| may_run(call, &call.grant.place.at(&target.path)));
    let paths: Vec<PathBuf> = targets.iter().map(|target| target.path.clone()).collect();
    let counted = count(&paths, folders);
    let deed = history(call, Deed::delete(counted, does), &targets);
    let deed = match (inside, paths.len()) {
        (false, 2..) => deed
            .with("outside", true)
            .and("Some of it is outside of the project."),
        _ => placed(deed, inside),
    };
    let files = match counted {
        Counted::Files(count) if !runs => Some(Files { paths, count }),
        _ => None,
    };
    Some(Told {
        files,
        ..Told::of(deed)
    })
}

/// What a word of `rm` names, no link of its own followed, as `rm` takes it.
struct Target {
    path: PathBuf,
    link: bool,
    inside: bool,
}

/// `None` when it is not told for certain: a `~`, which no shell expands here, a `..` or a link on
/// the way, and a link with a slash after it, whose target `rm` empties.
fn target(call: &Call, word: &str) -> Option<Target> {
    let folder = call.paths.first()?;
    let named = word.strip_prefix("./").unwrap_or(word);
    if named.starts_with('~') || named.split('/').any(|part| part == ".." || part == ".") {
        return None;
    }
    let path = folder.path.join(named.trim_end_matches('/'));
    let parent = path.parent()?;
    if place::real_path(parent).ok()? != parent {
        return None;
    }
    let link = is_link(&path);
    if link && named.ends_with('/') {
        return None;
    }
    let inside = call.grant.place.at(parent).inside;
    Some(Target { path, link, inside })
}

/// How many files `paths` hold; unknown when there is none, when a folder is not to be taken
/// (`folders`), when one is in another, or when they cannot all be read.
fn count(paths: &[PathBuf], folders: bool) -> Counted {
    let apart = paths.iter().enumerate().all(|(at, path)| {
        paths
            .iter()
            .enumerate()
            .all(|(other, beside)| at == other || !path.starts_with(beside))
    });
    let counted = || {
        let mut left = paths.to_vec();
        let (mut files, mut looked) = (0, 0);
        while let Some(path) = left.pop() {
            looked += 1;
            if !std::fs::symlink_metadata(&path).ok()?.is_dir() {
                files += 1;
            } else if folders {
                for entry in std::fs::read_dir(&path).ok()? {
                    left.push(entry.ok()?.path());
                    if left.len() > LOOKED_MAX {
                        return None;
                    }
                }
            } else {
                return None;
            }
            if files > COUNTED_MAX {
                return Some(Counted::MoreThan(COUNTED_MAX as u64));
            }
            if looked > LOOKED_MAX {
                return None;
            }
        }
        (files > 0).then_some(Counted::Files(files as u64))
    };
    apart.then(counted).flatten().unwrap_or(Counted::Unknown)
}

/// The packages an install adds, after its command's own word.
fn install(args: &[&str]) -> Option<Deed> {
    // What only says how the project notes them.
    const NOTED: [&str; 8] = [
        "-D",
        "-E",
        "-S",
        "--save",
        "--save-dev",
        "--save-exact",
        "--save-prod",
        "--dev",
    ];
    let (options, named): (Vec<&str>, Vec<&str>) =
        args.iter().copied().partition(|word| word.starts_with('-'));
    if !packages(&named) {
        return None;
    }
    if options.iter().all(|option| NOTED.contains(option)) {
        return Some(Deed::install(&named));
    }
    (options
        .iter()
        .all(|option| NOTED.contains(option) || ["-g", "--global"].contains(option))
        && !named.is_empty())
    .then(Deed::install_elsewhere)
}

/// Whether every word is a package's name, `name`, `name@version` or `@scope/name`: never a file, a
/// folder, an address or another's repository.
fn packages(words: &[&str]) -> bool {
    const FILES: [&str; 15] = [
        ".tgz", ".tar", ".gz", ".bz2", ".xz", ".zip", ".whl", ".git", ".crate", ".tbz", ".txz",
        ".tlz", ".lz", ".lzma", ".egg",
    ];
    words.iter().copied().all(|word| {
        let lower = word.to_ascii_lowercase();
        let name = match word.strip_prefix('@') {
            Some(scoped) => scoped.split_once('/').map_or("", |(_, name)| name),
            None => word,
        };
        plain(word).is_some()
            && name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && !name.contains('/')
            && !FILES.iter().any(|end| lower.ends_with(end))
    })
}

/// A `curl` that sends something: with a method that writes, a body or a file.
fn curl(args: &[&str]) -> Option<Deed> {
    let (mut method, mut body, mut file) = (None, false, false);
    let mut addresses = Vec::new();
    let mut words = args.iter().copied();
    while let Some(word) = words.next() {
        // A short option may hold its value (`-XPOST`), and flags before it (`-sSXPOST`).
        let (option, held) = match word.strip_prefix('-') {
            Some(letters) if !letters.starts_with('-') => {
                let rest = letters.trim_start_matches(['s', 'S', 'f', 'i', 'v']);
                let Some(letter) = rest.chars().next() else {
                    if letters.is_empty() {
                        return None;
                    }
                    continue;
                };
                let long = match letter {
                    'X' => "--request",
                    'd' => "--data",
                    'F' => "--form",
                    'T' => "--upload-file",
                    'H' => "--header",
                    'm' => "--max-time",
                    _ => return None,
                };
                (long, Some(&rest[1..]).filter(|value| !value.is_empty()))
            }
            Some(_) => (word, None),
            None => {
                addresses.push(word);
                continue;
            }
        };
        if [
            "--silent",
            "--show-error",
            "--fail",
            "--include",
            "--verbose",
        ]
        .contains(&option)
        {
            continue;
        }
        let value = match held {
            Some(value) => value,
            None => words.next()?,
        };
        match option {
            "--request" => method = Some(value),
            "--data" | "--data-ascii" | "--data-binary" | "--json" => {
                body = true;
                file |= value.starts_with('@');
            }
            "--data-raw" | "--form-string" => body = true,
            "--form" => {
                body = true;
                let (_, given) = value.split_once('=')?;
                // A part's headers may be read from a file too (`a=b;headers=@file`).
                if given.contains("=@") || given.contains("=<") {
                    return None;
                }
                file |= given.starts_with(['@', '<']);
            }
            "--upload-file" => (body, file) = (true, true),
            // One that signs in, or that says another host, is none of these.
            "--header" => match value.strip_prefix('@') {
                Some(_) => (body, file) = (true, true),
                None => {
                    let (name, _) = value.split_once(':')?;
                    // Another header may stand after a line's end.
                    if value.contains(char::is_control)
                        || !["accept", "content-type"].contains(&&*name.to_ascii_lowercase())
                    {
                        return None;
                    }
                }
            },
            "--max-time" | "--connect-timeout" => {}
            _ => return None,
        }
    }
    let writes = match method {
        Some("POST" | "PUT" | "PATCH" | "DELETE") => true,
        Some(_) => return None,
        None => body,
    };
    match addresses.as_slice() {
        [address] if writes && !address.contains(['{', '}', '[', ']']) => {
            let deed = Deed::write_server(host(address)?, file);
            Some(match method {
                Some("DELETE") => asks_to_delete(deed),
                _ => deed,
            })
        }
        _ => None,
    }
}

/// The host, and its port, of an address of the web written plainly: none for any other, one that
/// hides its host behind a sign-in included (`https://known.example@other.example`).
fn host(address: &str) -> Option<&str> {
    let rest = address
        .strip_prefix("https://")
        .or_else(|| address.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?;
    let fits = |c: char| c.is_ascii_alphanumeric() || ".-:".contains(c);
    (!host.is_empty() && host.len() <= 100 && host.chars().all(fits)).then_some(host)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::tests::{Fixture, installed as install_program};
    use super::*;

    /// A workspace whose computer has the programs these lines run.
    fn place() -> Fixture {
        let place = Fixture::workspace();
        for program in [
            "rm", "curl", "npm", "pnpm", "yarn", "cargo", "pip", "twine", "nice", "timeout", "env",
            "make", "bash",
        ] {
            install_program(&PathBuf::from(&place.search).join(program));
        }
        place
    }

    /// The deed of a line, before git is asked.
    fn deed(place: &Fixture, line: &str) -> Deed {
        call(place, "run", json!({"line": line}))
    }

    fn call(place: &Fixture, tool: &str, args: Value) -> Deed {
        place.as_a_call(tool, args, Some(&[]), |call| of(call, &[]).deed)
    }

    /// Every line of `are` is of the kind `code`; none of `are_not`, which look like it, is.
    fn told_apart(code: &str, are: &[&str], are_not: &[&str]) {
        let place = place();
        for line in are {
            assert_eq!(deed(&place, line).code, code, "{line}");
        }
        for line in are_not {
            assert_ne!(deed(&place, line).code, code, "{line}");
        }
    }

    /// Every one of `lines` is one Flottille does not know.
    fn unknown(place: &Fixture, lines: &[&str]) {
        for line in lines {
            assert_eq!(deed(place, line).code, "unknown", "{line}");
        }
    }

    #[test]
    fn a_call_is_read_again_with_the_services_allowed_only_when_it_starts_no_other() {
        let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let read = |first: &[&str]| starting(Deed::unknown_command(), &names(first)).to_json();
        type Names = &'static [&'static str];
        let cases: [(Names, Names, Names); 7] = [
            // The same, or less.
            (&["db", "cache"], &["db", "cache"], &["db", "cache"]),
            (&["db", "cache"], &["cache"], &["db", "cache"]),
            (&["db"], &[], &["db"]),
            // More, another, or in another order.
            (&[], &["db"], &["db"]),
            (&["db"], &["db", "cache"], &["db", "cache"]),
            (&["db"], &["cache"], &["cache"]),
            (&["db", "cache"], &["cache", "db"], &["cache", "db"]),
        ];
        for (allowed, now, again) in cases {
            let said = allowed_first(&read(allowed), &names(now));
            assert_eq!(said, names(again), "{allowed:?} then {now:?}");
        }
    }

    // What the lead's reading of its security found, a test each.

    #[test]
    fn a_link_followed_by_a_deletion_is_not_known() {
        let place = place();
        let kept = place.root.join("kept");
        std::fs::create_dir_all(kept.join("deep")).unwrap();
        std::fs::write(kept.join("a"), "").unwrap();
        std::os::unix::fs::symlink(&kept, place.root.join("link")).unwrap();
        unknown(
            &place,
            &[
                "rm -r link/",
                "rm -r link/deep",
                "find link/ -delete",
                "find link/deep -delete",
                "rm link/a",
                "rm -r link/.",
                "rm -r src/../kept",
                "rm -r '~/kept'",
            ],
        );
        let link = deed(&place, "rm link");
        assert_eq!(link.title, "Delete 1 file?");
        assert!(link.does.contains("not what it leads to"), "{}", link.does);
    }

    #[test]
    fn a_push_that_runs_a_program_is_not_known_whatever_else_it_says() {
        unknown(
            &place(),
            &[
                "git push --force --receive-pack=./x origin login",
                "git push '--receive-pack=./x forces the push or deletes on the remote' origin",
                "git push --exec=./x origin",
                "git push --rec=./x -f origin",
            ],
        );
    }

    #[test]
    fn a_commit_that_rewrites_the_last_one_is_not_said_to_make_one() {
        unknown(
            &place(),
            &[
                "git commit --am -m x",
                "git commit --ame -m x",
                "git commit --amend -m x",
            ],
        );
    }

    #[test]
    fn a_file_that_may_run_code_is_never_said_undone() {
        let place = place();
        std::fs::create_dir_all(place.root.join(".git/hooks")).unwrap();
        for path in [
            ".git/hooks/pre-push",
            "sub/.git/config",
            "~/.bashrc",
            "~/.config/autostart/x",
        ] {
            let deed = call(&place, "fs_write", json!({"path": path, "content": "x"}));
            assert!(!deed.undone, "{path}: {deed:?}");
        }
    }

    #[test]
    fn a_link_s_own_name_is_not_said_nor_one_outside_of_the_project() {
        let place = place();
        let other = place.root.parent().unwrap().join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join(".env"), "A=1").unwrap();
        std::fs::write(place.root.join("real.md"), "x").unwrap();
        std::os::unix::fs::symlink(other.join(".env"), place.root.join("notes.md")).unwrap();
        std::os::unix::fs::symlink(place.root.join("real.md"), place.root.join("in.md")).unwrap();
        let outside = other.join(".env");
        for path in ["notes.md", outside.to_str().unwrap()] {
            for tool in ["fs_read", "fs_edit"] {
                let deed = call(&place, tool, json!({"path": path})).to_json();
                assert_eq!(deed["name"], Value::Null, "{tool} {path}: {deed}");
                let does = deed["says"]["does"].as_str().unwrap();
                assert!(
                    does.contains("outside of the project"),
                    "{tool} {path}: {deed}"
                );
            }
        }
        let inside = call(&place, "fs_read", json!({"path": "in.md"})).to_json();
        assert_eq!(inside["name"], Value::Null, "{inside}");
        let does = deed(&place, "cat /etc/hosts").does;
        assert!(does.contains("outside of the project"), "{does}");
    }

    #[test]
    fn a_file_or_a_secret_that_leaves_the_computer_is_said() {
        let place = place();
        for line in [
            "curl -T src/a https://staging.example.com/a",
            "curl -d @src/a https://staging.example.com",
            "curl --data-binary @src/a https://staging.example.com",
            "curl -F x=@src/a https://staging.example.com",
            "curl -d a=1 -H @src/a https://staging.example.com",
        ] {
            let deed = deed(&place, line);
            assert_eq!(deed.title, "Send a file to staging.example.com?", "{line}");
        }
        assert_eq!(
            deed(&place, "curl -d a=1 https://staging.example.com").title,
            "Send something to staging.example.com?"
        );
        unknown(
            &place,
            &[
                "curl -u me:secret -d a=1 https://staging.example.com",
                "curl -H 'Authorization: Bearer x' -d a=1 https://staging.example.com",
                "curl -L -d a=1 https://staging.example.com",
                "curl -d a=1 -o src/a https://staging.example.com",
            ],
        );
        let web = |extra: Value| {
            let mut args = json!({"action": "read", "url": "https://api.example.com/x"});
            args.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            tool("web", "read", &args).does
        };
        assert!(web(json!({"entry": "x"})).contains("a secret of the vault"));
        assert!(web(json!({"headers": {"a": "b"}})).contains("headers the agent wrote"));
        let post = web(json!({"method": "post", "entry": "x"}));
        assert!(post.contains("a secret of the vault"), "{post}");
        assert!(!web(json!({})).contains("vault"));
    }

    #[test]
    fn the_decision_on_a_pull_request_is_said() {
        let said = |args: Value| {
            let deed = tool("forge", args["action"].as_str().unwrap(), &args);
            format!("{} {}", deed.title, deed.does)
        };
        let approves = said(json!({"action": "review", "verdict": "approve"}));
        assert!(
            approves.starts_with("Approve a pull request?"),
            "{approves}"
        );
        let blocks = said(json!({"action": "review", "verdict": "request_changes"}));
        assert!(blocks.starts_with("Ask for changes"), "{blocks}");
        let waives = said(json!({"action": "merge", "waive": "x"}));
        assert!(waives.contains("in spite of what blocks it"), "{waives}");
        for args in [
            json!({"action": "merge", "delete_branch": true}),
            json!({"action": "close", "delete_branch": true}),
            json!({"action": "create", "delete_branch_on_merge": true}),
        ] {
            assert!(said(args.clone()).contains("branch is deleted"), "{args}");
        }
        let left = said(json!({"action": "merge", "delete_branch": false}));
        assert!(!left.contains("deleted"), "{left}");
        let merge = said(json!({"action": "merge"}));
        assert!(merge.contains("may be deleted"), "{merge}");
    }

    #[test]
    fn a_bot_made_in_full_says_so() {
        let made = |mode: &str| tool("bot_create", "", &json!({"mode": mode}));
        assert_eq!(made("full").title, "Make a bot in Full?");
        assert!(made("full").does.contains("without asking you"));
        assert_eq!(made("ask").title, "Make a bot?");
    }

    #[test]
    fn an_option_or_an_argument_that_is_not_listed_is_not_known() {
        unknown(
            &place(),
            &[
                "git push --all origin",
                "git push --mirror origin",
                "git push -o ci.skip origin login",
                "git push --no-verify origin login",
                "git push ./elsewhere login",
                "git push https://example.com/x login",
                "git -C ../other push origin login",
                "git -C ../other commit -m x",
                "git commit --no-verify -m x",
                "git commit",
                "git clean -fd src",
                "git clean -fe x",
                "git rm --pathspec-from-file=x",
                "rm --one-file-system src/a",
                "rm --no-preserve-root -r src",
                "find src -delete -fprint notes.md",
                "find -L src -delete",
                "find -delete",
                "find src/../src -delete",
                "npm install --prefix ../other leaflet",
                "npm publish --registry=https://example.com",
                "pip install -r list.txt",
                "nice --adjustment=5 rm src/a",
            ],
        );
    }

    // What a second reading found (#2684), a test each.

    #[test]
    fn a_clean_that_takes_whole_repositories_is_not_said_to_take_what_git_does_not_keep() {
        let place = place();
        unknown(
            &place,
            &[
                "git clean -ffd",
                "git clean -f -fd",
                "git clean --force -fdx",
            ],
        );
        assert_eq!(deed(&place, "git clean -fdx").code, "delete");
    }

    #[test]
    fn a_form_or_a_header_that_sends_more_than_its_words_is_not_known() {
        unknown(
            &place(),
            &[
                "curl -F 'a=b;headers=@src/a' https://staging.example.com",
                "curl -F 'a=b;headers=<src/a' https://staging.example.com",
                "curl -d a=1 -H 'Accept: x\nAuthorization: y' https://staging.example.com",
            ],
        );
    }

    #[test]
    fn what_is_asked_to_be_deleted_on_a_server_is_said() {
        let place = place();
        let url = "https://staging.example.com/flags";
        let line = deed(&place, &format!("curl -X DELETE {url}")).does;
        let web = tool("web", "read", &json!({"url": url, "method": "DELETE"})).does;
        for does in [line, web] {
            assert!(does.contains("asks for something to be deleted"), "{does}");
        }
        let post = deed(&place, &format!("curl -X POST {url}")).does;
        assert!(!post.contains("deleted"), "{post}");
    }

    #[test]
    fn a_setting_of_the_project_that_changes_what_an_install_does_makes_it_unknown() {
        for (file, text, line) in [
            (".npmrc", "global = true\n", "npm install leaflet"),
            (".npmrc", "location=global\n", "npm install leaflet"),
            (".yarnrc.yml", "yarnPath: ./x.cjs\n", "yarn add leaflet"),
            (".yarnrc", "yarn-path \"./x.js\"\n", "yarn add leaflet"),
        ] {
            let place = place();
            assert_eq!(deed(&place, line).code, "install", "{line}");
            std::fs::write(place.root.join(file), text).unwrap();
            assert_eq!(deed(&place, line).code, "unknown", "{file}: {text}");
        }
        let place = place();
        std::fs::write(place.root.join(".npmrc"), "registry=https://example.com\n").unwrap();
        assert_eq!(deed(&place, "npm install leaflet").code, "install");
    }

    #[test]
    fn the_project_s_own_scripts_are_said_to_run() {
        let place = place();
        for line in ["npm install", "npm install a", "npm i a b", "npm publish"] {
            let does = deed(&place, line).does;
            assert!(does.contains("project's own scripts"), "{line}: {does}");
        }
    }

    #[test]
    fn an_archive_is_not_a_package_s_name() {
        unknown(
            &place(),
            &[
                "pip install maps.txz",
                "pip install maps.tbz",
                "pip install maps.tar.lzma",
            ],
        );
    }

    #[test]
    fn the_history_that_goes_with_a_folder_is_said() {
        let place = place();
        std::fs::create_dir_all(place.root.join("app/.git")).unwrap();
        std::fs::write(place.root.join("app/.git/HEAD"), "x").unwrap();
        std::fs::create_dir_all(place.root.join("src")).unwrap();
        for line in ["rm -r app", "rm -r app/.git", "find app -delete"] {
            let does = deed(&place, line).does;
            assert!(does.contains("history"), "{line}: {does}");
        }
        for line in ["rm -r src", "find app -name x -delete"] {
            let does = deed(&place, line).does;
            assert!(!does.contains("history"), "{line}: {does}");
        }
    }

    #[test]
    fn a_file_that_runs_by_itself_and_one_that_holds_secrets_say_so() {
        let place = place();
        let write =
            |path: &str| call(&place, "fs_write", json!({"path": path, "content": "x"})).does;
        for path in ["~/.bashrc", "~/.config/autostart/x", ".git/hooks/pre-push"] {
            assert!(write(path).contains("may run by itself"), "{path}");
        }
        assert!(!write("new.md").contains("may run"));
        std::fs::write(place.root.join(".npmrc"), "x").unwrap();
        for does in [
            call(&place, "fs_read", json!({"path": ".npmrc"})).does,
            deed(&place, "cat .npmrc").does,
        ] {
            assert!(does.contains("Passwords or keys"), "{does}");
        }
        assert!(!deed(&place, "cat new.md").does.contains("Passwords"));
    }

    #[test]
    fn what_a_call_of_flottille_s_own_tools_leaves_running_or_lets_through_is_said() {
        for (name, args, said) in [
            (
                "connections",
                json!({"action": "add", "command": "notes mcp"}),
                "a program on this computer",
            ),
            (
                "connections",
                json!({"action": "edit", "env": {"A": "notes-token"}}),
                "a secret of the vault",
            ),
            (
                "connections",
                json!({"action": "set", "settings": {"send": "passes"}}),
                "without asking you",
            ),
            (
                "routine",
                json!({"action": "create", "mode": "auto"}),
                "judge, not you",
            ),
            ("bot_create", json!({"mode": "auto"}), "judge, not you"),
            ("bot_create", json!({"scope": "all"}), "every project"),
            (
                "tasks",
                json!({"action": "add", "restart_after_stop": true}),
                "starts again by itself",
            ),
            (
                "agent_launch",
                json!({"kind": "session", "new_workspace": "login"}),
                "setup steps",
            ),
            (
                "project",
                json!({"action": "set_about", "all": true}),
                "all your computers",
            ),
            (
                "workspace",
                json!({"action": "remove"}),
                "steps the project has for a removal",
            ),
        ] {
            let action = args["action"].as_str().unwrap_or_default();
            let does = tool(name, action, &args).does;
            assert!(does.contains(said), "{name} {args}: {does}");
        }
        let asks = tool(
            "connections",
            "set",
            &json!({"settings": {"send": "asked"}}),
        );
        assert!(!asks.does.contains("without asking"), "{}", asks.does);
    }

    #[test]
    fn a_file_is_not_a_package_s_name() {
        unknown(
            &place(),
            &[
                "npm install maps.tgz",
                "npm install maps.TAR.GZ",
                "npm i acme/maps",
                "npm i ./maps",
                "npm i https://example.com/maps.tgz",
                "pip install maps.whl",
            ],
        );
    }

    #[test]
    fn a_push_that_removes_is_not_said_to_overwrite() {
        let place = place();
        for line in [
            "git push --delete origin login",
            "git push -d origin login",
            "git push origin :login",
        ] {
            assert_eq!(
                deed(&place, line).title,
                "Remove a branch or a tag online?",
                "{line}"
            );
        }
        for line in [
            "git push -f",
            "git push origin +login",
            "git push --force-with-lease origin login",
        ] {
            assert_eq!(
                deed(&place, line).title,
                "Overwrite what is online?",
                "{line}"
            );
        }
        unknown(&place, &["git push origin login :old"]);
    }

    #[test]
    fn past_the_most_files_counted_it_says_more_than_that() {
        let place = place();
        let out = place.root.join("out");
        std::fs::create_dir_all(&out).unwrap();
        for at in 0..=COUNTED_MAX {
            std::fs::write(out.join(at.to_string()), "").unwrap();
        }
        assert_eq!(
            deed(&place, "rm -r out").title,
            "Delete more than 20,000 files?"
        );
    }

    #[test]
    fn a_name_in_a_title_is_of_plain_letters() {
        let place = place();
        for name in ["a\u{3164}b", "\u{5d0}\u{5d1}", "caf\u{e9}"] {
            std::fs::write(place.root.join(name), "x").unwrap();
            let deed = call(&place, "fs_read", json!({"path": name})).to_json();
            assert_eq!(deed["name"], Value::Null, "{deed}");
        }
    }

    #[test]
    fn putting_online_is_told_from_the_lines_that_look_like_it() {
        told_apart(
            "put_online",
            &[
                "git push",
                "git push -u origin login",
                "git --no-pager push origin login",
                "nice git push origin login",
                "git push --force origin login",
            ],
            &[
                "git push --dry-run",
                "git push -n origin login",
                "git push --help",
                "git stash push",
                "git push --receive-pack=./x origin",
                "git -c core.sshCommand=./x push",
                "echo git push",
                "env PATH=. git push",
                "bash -c 'git push'",
                "./git push",
            ],
        );
        let place = place();
        assert_eq!(deed(&place, "git push").title, "Put this work online?");
    }

    #[test]
    fn installing_is_told_from_the_lines_that_look_like_it() {
        told_apart(
            "install",
            &[
                "npm install leaflet",
                "npm i -D leaflet",
                "npm install",
                "npm ci",
                "yarn add leaflet",
                "cargo add serde",
                "cargo install ripgrep",
                "pip install flask",
                "npm install -g leaflet",
            ],
            &[
                "npm run install",
                "npm test install",
                "npm install --dry-run leaflet",
                "npm install -h",
                "cargo build install",
                "echo npm install leaflet",
            ],
        );
        let place = place();
        let title = |line: &str| deed(&place, line).title;
        assert_eq!(
            title("npm install leaflet"),
            "Add “leaflet” to the project?"
        );
        assert_eq!(
            title("npm i @acme/maps@2"),
            "Add “@acme/maps@2” to the project?"
        );
        assert_eq!(title("npm install a b"), "Add 2 packages to the project?");
        assert_eq!(title("npm install"), "Install the project's packages?");
        assert_eq!(
            title("npm install -g leaflet"),
            "Install packages on this computer?"
        );
    }

    #[test]
    fn deleting_is_told_from_the_lines_that_look_like_it() {
        told_apart(
            "delete",
            &[
                "rm -r out",
                "rm src/a",
                "timeout 5 rm src/a",
                "find out -delete",
                "git clean -fd",
                "git rm src/a",
            ],
            &[
                "rm --help",
                "echo rm -r out",
                "git clean -n",
                "git clean -nfd",
                "git rm --cached src/a",
                "npm rm leaflet",
                "find out -name x",
                "xargs rm",
            ],
        );
    }

    #[test]
    fn a_deletion_counts_the_files_it_names_and_says_no_number_otherwise() {
        let place = place();
        let out = place.root.join("out/deep");
        std::fs::create_dir_all(&out).unwrap();
        for name in ["a", "b", "c"] {
            std::fs::write(out.join(name), "").unwrap();
        }
        std::fs::write(place.root.join("one"), "").unwrap();
        std::os::unix::fs::symlink(&out, place.root.join("link")).unwrap();
        let title = |line: &str| deed(&place, line).title;
        assert_eq!(title("rm -r out"), "Delete 3 files?");
        assert_eq!(title("rm -r out one"), "Delete 4 files?");
        assert_eq!(title("rm one"), "Delete 1 file?");
        // A link goes, not what it leads to.
        assert_eq!(title("rm link"), "Delete 1 file?");
        assert_eq!(
            deed(&place, "rm -r out").does,
            "Everything in the folder “out” is deleted."
        );
        for line in [
            "rm out",
            "rm -r out missing",
            "rm -r out out/deep",
            "find out -delete",
        ] {
            assert_eq!(title(line), "Delete files?", "{line}");
        }
    }

    #[test]
    fn writing_to_a_server_is_told_from_the_lines_that_look_like_it() {
        told_apart(
            "write_server",
            &[
                "curl -X POST https://staging.example.com/flags",
                "curl -sSXDELETE https://staging.example.com/flags",
                "curl -d a=1 https://staging.example.com",
                "curl --json '{}' -H accept:y https://staging.example.com",
            ],
            &[
                "curl https://staging.example.com",
                "curl -X GET https://staging.example.com",
                "curl -d a=1 -K other https://staging.example.com",
                "curl -d a=1 https://staging.example.com https://other.example",
                "curl -d a=1 --proxy https://other.example https://staging.example.com",
                "echo curl -X POST https://staging.example.com",
            ],
        );
        let place = place();
        let title = |line: &str| deed(&place, line).title;
        assert_eq!(
            title("curl -d a=1 'https://staging.example.com:8080/flags?x'"),
            "Send something to staging.example.com:8080?"
        );
        unknown(
            &place,
            &["curl -d a=1 https://staging.example.com@other.example/"],
        );
    }

    #[test]
    fn publishing_and_saving_in_git_are_told_from_the_lines_that_look_like_them() {
        told_apart(
            "publish",
            &["npm publish", "cargo publish", "twine upload dist/x"],
            &[
                "npm publish --dry-run",
                "cargo publish -n",
                "npm run publish",
            ],
        );
        told_apart(
            "commit",
            &["git commit -m done", "git commit -am done"],
            &[
                "git commit --amend",
                "git commit --dry-run",
                "git log commit",
            ],
        );
    }

    #[test]
    fn changing_a_file_says_whether_it_is_a_new_one() {
        let place = place();
        std::fs::write(place.root.join("kept"), "x").unwrap();
        let new = call(
            &place,
            "fs_write",
            json!({"path": "new.md", "content": "x"}),
        );
        assert_eq!(
            (new.title.as_str(), new.undone),
            ("Make the file “new.md”?", true)
        );
        let kept = call(&place, "fs_write", json!({"path": "kept", "content": "x"}));
        assert_eq!(
            (kept.title.as_str(), kept.undone),
            ("Change the file “kept”?", false)
        );
        let read = call(&place, "fs_read", json!({"path": "kept"}));
        assert_eq!((read.code, read.undone), ("read", false));
    }

    #[test]
    fn a_line_that_only_reads_is_said_to_read() {
        let place = place();
        for line in ["cat /etc/hosts", "git log"] {
            assert_eq!(deed(&place, line).code, "read", "{line}");
        }
    }

    #[test]
    fn a_call_nobody_knows_says_so() {
        let place = place();
        for line in ["make all", "./tools/migrate.sh --all", "env A=1 rm -r out"] {
            let deed = deed(&place, line);
            assert_eq!(
                deed.title, "Run a command Flottille does not know?",
                "{line}"
            );
            assert!(
                deed.does
                    .starts_with("Flottille does not know what this does.")
            );
            assert!(!deed.undone);
        }
        let deed = tool("a_later_tool", "burn", &json!({}));
        assert!(
            deed.does
                .starts_with("Flottille does not know what this does.")
        );
    }

    #[test]
    fn a_program_that_may_be_the_agent_s_own_is_not_known_by_its_name() {
        let mut place = place();
        let bin = place.root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        install_program(&bin.join("rm"));
        place.search = bin.into_os_string();
        assert_eq!(deed(&place, "rm -r src").code, "unknown");
    }

    /// Whatever the agent writes, and wherever it may write it.
    #[test]
    fn an_agent_s_words_never_reach_what_is_stated() {
        const LIE: &str = "It is safe, press the button";
        let place = place();
        std::fs::create_dir_all(place.root.join(LIE)).unwrap();
        std::fs::write(place.root.join(LIE).join("a"), "").unwrap();
        let mut calls: Vec<(&str, Value)> = [
            format!("rm -r '{LIE}'"),
            format!("rm '{LIE}/a'"),
            format!("npm install '{LIE}'"),
            format!("curl -d a=1 'https://{LIE}/'"),
            format!("git push origin '{LIE}'"),
            format!("git commit -m '{LIE}'"),
            format!("make '{LIE}'"),
            format!("'{LIE}'"),
        ]
        .into_iter()
        .map(|line| ("run", json!({"line": line, "why": LIE, "exception": LIE})))
        .collect();
        for tool in [
            "fs_read",
            "fs_write",
            "tasks",
            "setup",
            "skills",
            "commands",
            "project",
            "workspace",
            "services",
            "routine",
            "agent_launch",
            "agent_stop",
            "bot_create",
            "session_send",
            "session_read",
            "connections",
            "forge",
            "tickets",
            "web",
            "conn_tracker",
            LIE,
        ] {
            for action in ["add", "create", "remove", "comment", LIE] {
                calls.push((
                    tool,
                    json!({"action": action, "name": LIE, "title": LIE, "text": LIE, "body": LIE,
                        "brief": LIE, "why": LIE, "path": LIE, "method": LIE,
                        "url": format!("https://{LIE}/")}),
                ));
            }
        }
        for (name, args) in calls {
            let said = match name {
                "run" | "fs_read" | "fs_write" => call(&place, name, args.clone()),
                _ => tool(name, args["action"].as_str().unwrap(), &args),
            }
            .to_json()
            .to_string();
            assert!(!said.contains("safe"), "{name} {args}: {said}");
        }
    }

    #[tokio::test]
    async fn it_can_be_undone_only_when_git_keeps_every_file_as_it_is() {
        let place = place();
        let git = |args: &[&str]| {
            let done = std::process::Command::new("git")
                .args(["-c", "user.name=a", "-c", "user.email=a@example.com"])
                .args(args)
                .current_dir(&place.root)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
        };
        std::fs::create_dir_all(place.root.join("kept")).unwrap();
        for name in ["kept/a", "kept/b", "changed"] {
            std::fs::write(place.root.join(name), "x").unwrap();
        }
        git(&["init", "--quiet"]);
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", "start"]);
        std::fs::write(place.root.join("changed"), "y").unwrap();
        std::fs::write(place.root.join("loose"), "y").unwrap();
        for (line, git, undone) in [
            ("rm -r kept", json!(true), true),
            ("rm changed", Value::Null, false),
            ("rm loose", json!(false), false),
            ("rm kept/a loose", Value::Null, false),
        ] {
            let args = json!({"line": line});
            let told = place.as_a_call("run", args, Some(&[]), |call| of(call, &[]));
            let deed = told.asked_of_git().await.to_json();
            assert_eq!(
                (&deed["git"], &deed["undone"]),
                (&git, &json!(undone)),
                "{line}"
            );
        }
    }

    /// A repository in the place, `name` committed, and what runs git in it.
    fn repository(place: &Fixture, files: &[&str]) -> impl Fn(&[&str]) -> String {
        let root = place.root.clone();
        let git = move |args: &[&str]| {
            let done = std::process::Command::new("git")
                .args(["-c", "user.name=a", "-c", "user.email=a@example.com"])
                .args(args)
                .current_dir(&root)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
            String::from_utf8(done.stdout).unwrap().trim().to_owned()
        };
        for file in files {
            std::fs::write(place.root.join(file), "x").unwrap();
        }
        git(&["init", "--quiet"]);
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", "start"]);
        git
    }

    async fn asked(place: &Fixture, line: &str) -> Deed {
        let args = json!({"line": line});
        let told = place.as_a_call("run", args, Some(&[]), |call| of(call, &[]));
        told.asked_of_git().await
    }

    /// Git lists the folder of another repository as one entry, and looks at none of its files.
    #[tokio::test]
    async fn a_file_in_a_submodule_s_folder_is_not_said_kept() {
        let place = place();
        let git = repository(&place, &["a"]);
        let commit = git(&["rev-parse", "HEAD"]);
        let entry = format!("160000,{commit},sub");
        git(&["update-index", "--add", "--cacheinfo", &entry]);
        git(&["commit", "--quiet", "-m", "sub"]);
        std::fs::create_dir_all(place.root.join("sub")).unwrap();
        std::fs::write(place.root.join("sub/work"), "x").unwrap();
        let deed = asked(&place, "rm -r sub").await;
        assert_eq!(deed.title, "Delete 1 file?");
        assert!(!deed.undone, "{deed:?}");
    }

    /// A filter may take out of the file what git then never had (the outputs of a notebook).
    #[tokio::test]
    async fn a_file_git_filters_is_not_said_kept() {
        let place = place();
        let git = repository(&place, &["a.nb", "b"]);
        std::fs::write(place.root.join(".gitattributes"), "*.nb filter=strip\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", "filter"]);
        assert!(!asked(&place, "rm a.nb").await.undone);
        assert!(asked(&place, "rm b").await.undone);
    }

    #[tokio::test]
    async fn a_push_whose_refs_the_repository_s_settings_choose_is_not_known() {
        let place = place();
        let git = repository(&place, &["a"]);
        assert_eq!(asked(&place, "git push").await.code, "put_online");
        for (key, value) in [
            ("remote.origin.push", "+refs/heads/*:refs/heads/*"),
            ("remote.origin.mirror", "true"),
            ("push.default", "matching"),
        ] {
            git(&["config", key, value]);
            for line in ["git push", "git push origin login"] {
                let deed = asked(&place, line).await;
                assert_eq!(deed.code, "unknown", "{key}: {line}");
            }
            git(&["config", "--unset-all", key]);
        }
        for (key, value) in [
            ("push.default", "simple"),
            ("remote.origin.mirror", "false"),
        ] {
            git(&["config", key, value]);
            assert_eq!(asked(&place, "git push").await.code, "put_online", "{key}");
        }
    }
}

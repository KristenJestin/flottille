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

/// A deed, and the files whose state in git says whether it can be undone.
pub struct Told {
    deed: Deed,
    files: Option<Files>,
}

struct Files {
    paths: Vec<PathBuf>,
    /// How many files are there, all in.
    count: u64,
}

impl Told {
    fn of(deed: Deed) -> Told {
        Told { deed, files: None }
    }

    /// The deed, with what git says of its files. **It can be undone when git keeps every one of
    /// them exactly as it is now**; that git keeps none is said, and anything between is not.
    pub async fn asked_of_git(self) -> Deed {
        let Told { deed, files } = self;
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
    let listed = git::output(dir, &asked(&["ls-files", "-v", "-z"]), Class::Read)
        .await
        .ok()?;
    let listed: Vec<&str> = listed
        .split('\0')
        .filter(|entry| !entry.is_empty())
        .collect();
    if listed.is_empty() {
        return Some(false);
    }
    // Any other mark (`h`, `S`) is a file git was told not to look at.
    if listed.len() as u64 != files.count || !listed.iter().all(|entry| entry.starts_with("H ")) {
        return None;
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
            [path] if path.unfollowed.is_none() => placed(Deed::read(name_of(path)), path.inside),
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
        "bot_create" if text("mode") == Some("full") => Deed::bot_in_full(),
        // A file shown to the user (`show.rs`), which is read as `fs_read` does.
        "web" if text("path").is_some() => Deed::read(None),
        "web" => web(args).unwrap_or_else(Deed::unknown_call),
        "forge" => forge(action, args).unwrap_or_else(Deed::unknown_call),
        _ => match crate::extensions::connection_of(tool) {
            Some(name) => Deed::connection(plain(name), plain(action)),
            None => Deed::own(tool, action).unwrap_or_else(Deed::unknown_call),
        },
    }
}

/// A read of the web, or a call of an API: where it goes, and what of the user's goes with it.
fn web(args: &Value) -> Option<Deed> {
    let host = host(args["url"].as_str()?)?;
    let method = args["method"].as_str().unwrap_or("GET");
    let mut deed = match method.to_ascii_uppercase().as_str() {
        "GET" | "HEAD" => Deed::read_page(host),
        "POST" | "PUT" | "PATCH" | "DELETE" => Deed::write_server(host, false),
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
    if in_git(path) {
        deed = deed.and("What is in a .git folder may run at Git's next command.");
    }
    deed.undone = new && !runs;
    let files = (!new && !runs && path.path.is_file()).then(|| Files {
        paths: vec![path.path.clone()],
        count: 1,
    });
    Told { deed, files }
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
            let inside = named(call, &layers)
                .iter()
                .all(|(_, path, soft)| *soft || path.inside);
            Told::of(placed(Deed::read(None), inside))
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
    Some(Told::of(deed))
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
            let forces = rest
                .iter()
                .any(|word| *word == "--force" || (letters(word) && word.contains('f')));
            (forces && rest.iter().all(|word| *word == "--force" || letters(word))).then(|| {
                Deed::delete(Counted::Unknown, "It deletes files that Git does not keep.")
                    .with("git", false)
            })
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
    (folders > 0).then(|| placed(deed, inside))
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
    let paths: Vec<PathBuf> = targets.into_iter().map(|target| target.path).collect();
    let counted = count(&paths, folders);
    let deed = match (inside, paths.len()) {
        (false, 2..) => Deed::delete(counted, does)
            .with("outside", true)
            .and("Some of it is outside of the project."),
        _ => placed(Deed::delete(counted, does), inside),
    };
    let files = match counted {
        Counted::Files(count) if !runs => Some(Files { paths, count }),
        _ => None,
    };
    Some(Told { deed, files })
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
    const FILES: [&str; 9] = [
        ".tgz", ".tar", ".gz", ".bz2", ".xz", ".zip", ".whl", ".git", ".crate",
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
                file |= given.starts_with(['@', '<']);
            }
            "--upload-file" => (body, file) = (true, true),
            // One that signs in, or that says another host, is none of these.
            "--header" => match value.strip_prefix('@') {
                Some(_) => (body, file) = (true, true),
                None => {
                    let (name, _) = value.split_once(':')?;
                    if !["accept", "content-type"].contains(&&*name.to_ascii_lowercase()) {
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
            Some(Deed::write_server(host(address)?, file))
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
                "Remove a branch online?",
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
            assert_eq!(deed.does, "Flottille does not know what this does.");
            assert!(!deed.undone);
        }
        let deed = tool("a_later_tool", "burn", &json!({}));
        assert_eq!(deed.does, "Flottille does not know what this does.");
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
}

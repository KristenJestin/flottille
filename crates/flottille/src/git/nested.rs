//! What a repository standing in a workspace holds that is nowhere else (`docs/workspaces.md`,
//! "What a removal says it would lose"). Whatever made it wrote its settings, which may name a
//! program: git never reads them. It is given a git folder of Flottille's own, made for the read,
//! and takes from the repository its objects and its files alone; the refs, the index, the shallow
//! commits and the ignored patterns are read here, as data, and laid in that folder.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::OsString;
use std::io::{ErrorKind, Read as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use super::Class;
use super::held::{is_folder, leads, plain, read_in, small};

/// What a repository holds that is nowhere else; nothing in any of the three when it goes for free.
pub struct Found {
    /// The commits on none of its remote-tracking refs, those stashed first: `<hash> <title>`.
    pub commits: Vec<String>,
    /// The files whose content is not the one of its `HEAD`, in its index or in its folder.
    pub changed: Vec<String>,
    /// The files it neither tracks nor ignores.
    pub new: Vec<String>,
    /// The files of its `HEAD`, as `git ls-files -z` lists them.
    pub tracked: String,
}

/// The most read of one file of the repository's, and of its index.
const MOST: u64 = 32 * 1024 * 1024;
const MOST_INDEX: u64 = 512 * 1024 * 1024;

/// The git folder of the repository at `at`: its own `.git`, or, for a submodule, one of those in
/// `modules`. None for one that is elsewhere, which is not followed.
pub fn git_of(at: &Path, modules: Option<&Path>) -> Option<PathBuf> {
    let file = at.join(".git");
    let meta = std::fs::symlink_metadata(&file).ok()?;
    if meta.is_dir() {
        return file.canonicalize().ok();
    }
    if !meta.is_file() {
        return None;
    }
    let (said, modules) = (modules?, modules?.canonicalize().ok()?);
    let to = plain(&at.canonicalize().ok()?.join(leads(&small(&file)?)?));
    // Judged as it is written first: elsewhere may be a disk that is gone.
    if !to.starts_with(said) && !to.starts_with(&modules) {
        return None;
    }
    let git = to.canonicalize().ok()?;
    (git != modules && git.starts_with(&modules)).then_some(git)
}

/// The git folders in `modules` that are none of `known`, each by its path there: those of
/// submodules taken out of the files, whose commits stay. A folder that cannot be read is one.
pub fn left_in(modules: &Path, known: &HashSet<PathBuf>) -> Vec<String> {
    let mut left = Vec::new();
    let mut folders: Vec<PathBuf> = modules.canonicalize().into_iter().collect();
    let top = folders.first().cloned().unwrap_or_default();
    while let Some(folder) = folders.pop() {
        let named = folder.strip_prefix(&top).unwrap_or(&folder);
        if folder != top && std::fs::symlink_metadata(folder.join("HEAD")).is_ok() {
            if !known.contains(&folder) {
                left.push(named.display().to_string());
            }
            continue;
        }
        let entries = std::fs::read_dir(&folder).and_then(Iterator::collect::<Result<Vec<_>, _>>);
        match entries {
            Ok(entries) => folders.extend(
                entries
                    .iter()
                    .map(std::fs::DirEntry::path)
                    .filter(|path| is_folder(path)),
            ),
            Err(_) => left.push(named.display().to_string()),
        }
    }
    left.sort();
    left
}

/// What the repository at `at`, whose git folder is `git`, holds that is nowhere else. `linked` is
/// the commit the project linked there before the workspace was made, which is not its work. An
/// error for anything that cannot be known, which says nothing of what it holds, and for a remote
/// that goes too, being in one of `going`.
pub async fn read(
    at: &Path,
    git: &Path,
    linked: Option<&str>,
    going: &[PathBuf],
) -> Result<Found, String> {
    let of = (at.to_owned(), git.to_owned());
    let apart = read_in(at, Class::Work, move || lay(&of.0, &of.1)).await??;
    let settings = apart.dir.path().join(SETTINGS);
    let settings = settings.to_string_lossy();
    // Its settings as text: a file named so is parsed, and applies to nothing.
    let addresses = [
        "config",
        "--file",
        settings.as_ref(),
        "--no-includes",
        "--null",
        "--get-regexp",
        r"^(remote\..*\.(url|pushurl)|url\..*\.(insteadof|pushinsteadof))$",
    ];
    let addresses = super::entries(&apart.run(MADE, &addresses, None).await?);
    let (of, going) = (at.to_owned(), going.to_vec());
    let safe = move || remotes_stay(&of, &addresses, &going);
    if !read_in(at, Class::Read, safe).await? {
        return Err(format!("{}: a remote of its own is not kept", at.display()));
    }

    // An index made here from `HEAD`: every file is read, whatever the repository's own index says
    // is unchanged, and compared with what is committed.
    let head = match &apart.refs.head {
        Some(_) => "HEAD",
        None => "--empty",
    };
    apart.run(MADE, &["read-tree", head], None).await?;
    let status = ["status", "--porcelain=v1", "-z", "--no-renames"];
    let files = [&status[..], &["--untracked-files=all"]].concat();
    let files = apart.run(MADE, &files, None).await?;
    let tracked = apart.run(MADE, &["ls-files", "-z"], None).await?;
    let mut changed: BTreeSet<&str> = BTreeSet::new();
    let (mut new, mut gone) = (Vec::new(), Vec::new());
    for (code, path) in entries(&files) {
        match code {
            "?? " => new.push(path),
            " D " => gone.push(path),
            _ => _ = changed.insert(path),
        }
    }
    // What is staged is in the repository's own index alone.
    let staged = [&status[..], &["--untracked-files=no"]].concat();
    let (staged, sparse) = match apart.index {
        true => (
            apart.run(OWN, &staged, None).await?,
            match gone.is_empty() {
                true => String::new(),
                false => apart.run(OWN, &["ls-files", "-t", "-z"], None).await?,
            },
        ),
        false => Default::default(),
    };
    changed.extend(
        entries(&staged)
            .filter(|(code, _)| !code.starts_with([' ', '?']))
            .map(|(_, path)| path),
    );
    // One left out of a sparse checkout is not there, and was not deleted.
    let sparse: HashSet<&str> = sparse
        .split('\0')
        .filter_map(|entry| entry.strip_prefix("S "))
        .collect();
    changed.extend(gone.into_iter().filter(|path| !sparse.contains(path)));
    new.retain(|path| !changed.contains(path));

    let mut commits = Vec::new();
    let refs = &apart.refs;
    if !refs.stashes.is_empty() {
        let args = ["log", "--no-walk=unsorted", "--format=%h %s", "--stdin"];
        commits.push(
            apart
                .run(MADE, &args, Some(lines(&refs.stashes, "", "")))
                .await?,
        );
    }
    // The commit a stash was made on may be on no branch any more.
    let mut asked = lines(&refs.tips, "", "") + &lines(&refs.stashes, "", "^1");
    let mut kept = lines(&refs.remotes, "^", "");
    if let Some(linked) = linked
        && apart
            .run(MADE, &["cat-file", "-e", linked], None)
            .await
            .is_ok()
    {
        kept.push_str(&format!("^{linked}\n"));
    }
    asked.push_str(&kept);
    if !(refs.tips.is_empty() && refs.stashes.is_empty()) {
        let args = ["log", "--format=%h %s", "--stdin"];
        commits.push(apart.run(MADE, &args, Some(asked)).await?);
    }
    // Those left behind, which only a log still names. Git may have deleted some since: the refs,
    // of which none may be missing, were read above.
    if !refs.logged.is_empty() {
        let asked = lines(&refs.logged, "", "")
            + &lines(&refs.tips, "^", "")
            + &lines(&refs.stashes, "^", "")
            + &kept;
        let args = ["log", "--format=%h %s", "--ignore-missing", "--stdin"];
        commits.push(apart.run(MADE, &args, Some(asked)).await?);
    }
    Ok(Found {
        commits: commits
            .iter()
            .flat_map(|said| said.lines())
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect(),
        changed: changed.into_iter().map(str::to_owned).collect(),
        new: new.into_iter().map(str::to_owned).collect(),
        tracked,
    })
}

/// The indexes of [`Apart`]: the one made from `HEAD`, and the copy of the repository's own.
const MADE: &str = "made";
const OWN: &str = "own";
/// The copy of the repository's settings there, which git is given to parse and never to follow.
const SETTINGS: &str = "settings";

/// Whether the remotes of the repository at `at`, by its settings `addresses` (each a key and its
/// value), outlive it: each on another machine, or at a path that is there and in none of `going`.
fn remotes_stay(at: &Path, addresses: &[(String, String)], going: &[PathBuf]) -> bool {
    let going: Vec<PathBuf> = going
        .iter()
        .map(|folder| folder.canonicalize().unwrap_or_else(|_| folder.clone()))
        .collect();
    let stays = |address: &str| match super::protocol(address) {
        "ssh" | "https" | "http" | "git" => true,
        "file" => {
            let path = at.join(address.strip_prefix("file://").unwrap_or(address));
            // Git finds a repository without its `.git` too.
            let mut named = path.clone().into_os_string();
            named.push(".git");
            [path, named.into()]
                .iter()
                .find_map(|path| path.canonicalize().ok())
                .is_some_and(|path| !going.iter().any(|folder| path.starts_with(folder)))
        }
        _ => false,
    };
    addresses.iter().any(|(key, _)| key.starts_with("remote."))
        && addresses.iter().all(|(key, value)| {
            // What an address is rewritten to is in the key.
            let base = key
                .strip_prefix("url.")
                .and_then(|key| key.rsplit_once('.'))
                .map(|(base, _)| base);
            stays(base.unwrap_or(value))
        })
}

/// The entries of a `git status --porcelain=v1 -z --no-renames`: each its code (`XY `) and its path.
fn entries(status: &str) -> impl Iterator<Item = (&str, &str)> {
    status
        .split('\0')
        .filter_map(|entry| entry.split_at_checked(3))
}

/// `commits` a line each, as `git log --stdin` takes them.
fn lines(commits: &[String], before: &str, after: &str) -> String {
    commits
        .iter()
        .map(|commit| format!("{before}{commit}{after}\n"))
        .collect()
}

/// A git folder of Flottille's own over a repository's objects, gone once it is dropped.
struct Apart {
    /// The repository's folder, and its git folder.
    at: PathBuf,
    git: PathBuf,
    dir: tempfile::TempDir,
    refs: Refs,
    /// The repository has an index, copied there.
    index: bool,
}

impl Apart {
    /// The output of `git <args>` with one of the indexes. Whatever the repository says, git keeps to
    /// this folder: no settings but its own, not even the user's, whose filters the repository's
    /// attributes would choose from.
    async fn run(
        &self,
        index: &str,
        args: &[&str],
        input: Option<String>,
    ) -> Result<String, String> {
        let env: Vec<(&str, OsString)> = vec![
            ("GIT_DIR", self.dir.path().into()),
            ("GIT_WORK_TREE", self.at.clone().into()),
            ("GIT_OBJECT_DIRECTORY", self.git.join("objects").into()),
            ("GIT_INDEX_FILE", self.dir.path().join(index).into()),
            ("GIT_CONFIG_GLOBAL", "/dev/null".into()),
            ("GIT_CONFIG_SYSTEM", "/dev/null".into()),
            ("GIT_CONFIG_NOSYSTEM", "1".into()),
            ("GIT_CONFIG_COUNT", "0".into()),
            ("GIT_NO_REPLACE_OBJECTS", "1".into()),
            ("GIT_OPTIONAL_LOCKS", "0".into()),
        ];
        super::output_apart(&self.at, args, &env, input.map(String::into_bytes)).await
    }
}

/// Lays the git folder that reads the repository at `at`, whose git folder is `git`.
fn lay(at: &Path, git: &Path) -> Result<Apart, String> {
    let refs = refs(git)?;
    let cannot = |error: std::io::Error| format!("cannot read {} apart: {error}", git.display());
    let dir = tempfile::Builder::new()
        .prefix("flottille-read-")
        .tempdir()
        .map_err(cannot)?;
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text);
    for folder in ["objects", "refs", "info"] {
        std::fs::create_dir(dir.path().join(folder)).map_err(cannot)?;
    }
    let head = refs.head.as_deref().unwrap_or("ref: refs/heads/none");
    write("HEAD", &format!("{head}\n")).map_err(cannot)?;
    // What the commit graph says of a commit's parents is not checked against the commit.
    let mut config = "[core]\n\trepositoryformatversion = 1\n\tbare = false\n\tcommitGraph = \
                      false\n"
        .to_owned();
    if refs.remotes.iter().any(|commit| commit.len() == 64) {
        config.push_str("[extensions]\n\tobjectformat = sha256\n");
    }
    write("config", &config).map_err(cannot)?;
    let settings = text(&git.join("config"))?.unwrap_or_default();
    write(SETTINGS, &settings).map_err(cannot)?;
    if let Some(patterns) = text(&git.join("info/exclude"))? {
        write("info/exclude", &patterns).map_err(cannot)?;
    }
    if let Some(shallow) = text(&git.join("shallow"))? {
        for commit in shallow.lines() {
            hash(commit)?;
        }
        write("shallow", &shallow).map_err(cannot)?;
    }
    let index = match open(&git.join("index"), MOST_INDEX)? {
        Some(own) => {
            let mut copy = std::fs::File::create(dir.path().join(OWN)).map_err(cannot)?;
            std::io::copy(&mut own.take(MOST_INDEX), &mut copy).map_err(cannot)?;
            true
        }
        None => false,
    };
    Ok(Apart {
        at: at.to_owned(),
        git: git.to_owned(),
        dir,
        refs,
        index,
    })
}

/// Where the refs of a repository lead, each a hash.
struct Refs {
    /// None on a branch with no commit.
    head: Option<String>,
    remotes: Vec<String>,
    /// `HEAD`, the branches, the tags, and any other but the stash.
    tips: Vec<String>,
    stashes: Vec<String>,
    /// Where `HEAD` and the branches were, by their logs, and no ref is.
    logged: Vec<String>,
}

/// What git leaves in its folder while an operation is under way, which may hold work of its own (the
/// stash of a rebase).
const UNDER_WAY: [&str; 7] = [
    "rebase-merge",
    "rebase-apply",
    "sequencer",
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "BISECT_LOG",
];

/// The refs of the repository whose git folder is `git`, read as files. An error for one laid out in
/// a way this does not read, whose objects are partly elsewhere, which other copies are made of, in
/// the middle of an operation, or with no remote-tracking ref: all it holds is its own.
fn refs(git: &Path) -> Result<Refs, String> {
    let refused = |why: &str| Err(format!("{}: {why}", git.display()));
    for other in ["reftable", "commondir"] {
        if std::fs::symlink_metadata(git.join(other)).is_ok() {
            return refused("its refs are not files of its own");
        }
    }
    for operation in UNDER_WAY {
        if std::fs::symlink_metadata(git.join(operation)).is_ok() {
            return refused("an operation is under way");
        }
    }
    let copies = match std::fs::read_dir(git.join("worktrees")) {
        Ok(mut copies) => copies.next().is_some(),
        Err(error) => error.kind() != ErrorKind::NotFound,
    };
    if copies {
        return refused("it has worktrees");
    }
    if !is_folder(&git.join("objects")) {
        return refused("its objects are not in it");
    }
    let alternates = text(&git.join("objects/info/alternates"))?;
    if alternates.is_some_and(|others| !others.trim().is_empty()) {
        return refused("it borrows objects from elsewhere");
    }

    let mut all: BTreeMap<String, String> = BTreeMap::new();
    for line in text(&git.join("packed-refs"))?.unwrap_or_default().lines() {
        if line.starts_with(['#', '^']) {
            continue;
        }
        let Some((commit, name)) = line.split_once(' ') else {
            return refused("its packed refs cannot be read");
        };
        all.insert(name.to_owned(), hash(commit)?);
    }
    let mut folders = vec![git.join("refs")];
    while let Some(folder) = folders.pop() {
        let cannot = |error: std::io::Error| format!("cannot read {}: {error}", folder.display());
        for entry in std::fs::read_dir(&folder).map_err(cannot)? {
            let path = entry.map_err(cannot)?.path();
            if is_folder(&path) {
                folders.push(path);
                continue;
            }
            let name = path.strip_prefix(git).ok().and_then(Path::to_str);
            let Some(name) = name else {
                return refused("a ref's name cannot be read");
            };
            if name.ends_with(".lock") {
                continue;
            }
            let leads = text(&path)?.unwrap_or_default();
            // One that names another leads to nothing of its own.
            match leads.starts_with("ref:") {
                true => _ = all.remove(name),
                false => _ = all.insert(name.to_owned(), hash(leads.trim_end())?),
            }
        }
    }
    let Some(head) = text(&git.join("HEAD"))? else {
        return refused("it has no HEAD");
    };
    let head = match head.strip_prefix("ref:") {
        Some(name) => all.get(name.trim()).cloned(),
        None => Some(hash(head.trim_end())?),
    };

    let mut refs = Refs {
        tips: head.iter().cloned().collect(),
        head,
        remotes: Vec::new(),
        stashes: Vec::new(),
        logged: Vec::new(),
    };
    // The older ones are in the log alone, which ends with the last.
    for line in text(&git.join("logs/refs/stash"))?
        .unwrap_or_default()
        .lines()
        .rev()
    {
        refs.stashes
            .push(hash(line.split(' ').nth(1).unwrap_or_default())?);
    }
    for (name, commit) in all {
        if name.starts_with("refs/remotes/") {
            refs.remotes.push(commit);
        } else if name != "refs/stash" {
            refs.tips.push(commit);
        } else if !refs.stashes.contains(&commit) {
            refs.stashes.push(commit);
        }
    }
    if refs.remotes.is_empty() {
        return refused("it has no remote");
    }
    let mut logged = logged(git)?;
    for commit in refs.tips.iter().chain(&refs.remotes) {
        logged.remove(commit);
    }
    refs.logged = logged.into_iter().collect();
    Ok(refs)
}

/// The commits the logs of a repository's refs name, but those of its remotes and of its stash.
fn logged(git: &Path) -> Result<BTreeSet<String>, String> {
    let mut commits = BTreeSet::new();
    let mut left = vec![git.join("logs")];
    while let Some(path) = left.pop() {
        if ["logs/refs/remotes", "logs/refs/stash"]
            .map(|but| git.join(but))
            .contains(&path)
        {
            continue;
        }
        if is_folder(&path) {
            let cannot = |error: std::io::Error| format!("cannot read {}: {error}", path.display());
            for entry in std::fs::read_dir(&path).map_err(cannot)? {
                left.push(entry.map_err(cannot)?.path());
            }
            continue;
        }
        for line in text(&path)?.unwrap_or_default().lines() {
            // Where the ref was, then where it went.
            let mut words = line.split(' ');
            for _ in 0..2 {
                let commit = hash(words.next().unwrap_or_default())?;
                if commit.bytes().any(|digit| digit != b'0') {
                    commits.insert(commit);
                }
            }
        }
    }
    Ok(commits)
}

/// `text` when it is a whole hash, and nothing git would take for something else.
fn hash(text: &str) -> Result<String, String> {
    let whole = matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit());
    whole
        .then(|| text.to_owned())
        .ok_or_else(|| "a hash cannot be read".to_owned())
}

/// The file `path` of a repository, never a link, a pipe nor one of more than `most`; none where
/// there is none.
fn open(path: &Path, most: u64) -> Result<Option<std::fs::File>, String> {
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
        .and_then(|file| file.metadata().map(|meta| (file, meta)));
    match opened {
        Ok((file, meta)) if meta.is_file() && meta.len() <= most => Ok(Some(file)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("cannot read {}: {error}", path.display())),
        Ok(_) => Err(format!("{} is not read", path.display())),
    }
}

/// The text of [`open`]'s file, whole.
fn text(path: &Path) -> Result<Option<String>, String> {
    let Some(file) = open(path, MOST)? else {
        return Ok(None);
    };
    let mut text = String::new();
    file.take(MOST)
        .read_to_string(&mut text)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    Ok(Some(text))
}

//! Which repository a folder agents write in belongs to: a workspace's copy, or the place of a
//! pull request's review. Its `.git` is a file like any other there, so the daemon's own git never
//! takes it at its word (`docs/vault.md`, "The daemon's own git is walled like a run's").

use std::collections::HashSet;
use std::ffi::OsString;
use std::io::Read as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

/// A folder agents write in, as Flottille made it, never as what it holds says.
#[derive(Debug, PartialEq)]
pub struct Held {
    /// The copy the folder is in; none in a workspace's folder outside its repositories.
    pub copy: Option<PathBuf>,
    /// The checkouts the copy may be of, each with its project's folder: where the project is now,
    /// then where it was when the copy was made; for a review's place, those of every project.
    pub of: Vec<(PathBuf, PathBuf)>,
    /// It is the place of a review, not a workspace's copy.
    pub review: bool,
}

/// Says what holds a folder; none for one that is no workspace's nor a review's.
type Holder = Box<dyn Fn(&Path) -> Result<Option<Held>, String> + Send + Sync>;

static HOLDER: OnceLock<Holder> = OnceLock::new();

/// Set once, as the daemon starts to serve.
pub fn find(holder: Holder) {
    let _ = HOLDER.set(holder);
}

/// The folders whose read has not come back: a mount that no longer answers. Git is refused there
/// at once, so that one holds a thread for the calls of its first moments and no more. Each is what
/// was asked, a copy or a project's folder, so that a project moved off a dead disk is asked afresh.
static SILENT: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

/// The environment that keeps git to a repository.
type Pins = Vec<(&'static str, OsString)>;

/// How long a folder is waited for.
fn limit() -> Duration {
    crate::test_time::tuned("FLOTTILLE_TEST_PINS_MS", super::Class::Read.limit())
}

/// The environment that keeps git to the repository `dir` was made of; none for a folder that is
/// not held. An error when its `.git` leads elsewhere, or does not answer: nothing runs there then.
pub(super) async fn pins(dir: &Path) -> Result<Pins, String> {
    let Some(holder) = HOLDER.get() else {
        return Ok(Vec::new());
    };
    let of = dir.to_owned();
    let read = answered(dir, limit(), move || {
        let held = holder(&of)?;
        let said = held
            .as_ref()
            .and_then(|held| held.copy.as_deref().map(said));
        Ok::<_, String>((held, said))
    });
    match read.await?? {
        (Some(held), Some(said)) => pin(&held, &said).await,
        // No repository there: git is not left to look for one.
        (Some(_), None) => Ok(vec![(
            "GIT_DIR",
            "/nonexistent/flottille-no-repository".into(),
        )]),
        (None, _) => Ok(Vec::new()),
    }
}

/// `read`, which asks the folder `dir`, on a thread of its own, given `limit`.
async fn answered<T: Send + 'static>(
    dir: &Path,
    limit: Duration,
    read: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let silent = || SILENT.lock().unwrap_or_else(PoisonError::into_inner);
    let unanswered = || {
        format!(
            "{} does not answer, so nothing was done there: is it on a disk or a network folder \
             that is gone?",
            dir.display()
        )
    };
    if silent().as_ref().is_some_and(|silent| silent.contains(dir)) {
        return Err(unanswered());
    }
    let mut reading = crate::timings::spawn_blocking(read);
    if let Ok(read) = tokio::time::timeout(limit, &mut reading).await {
        return read.map_err(|error| error.to_string());
    }
    silent().get_or_insert_default().insert(dir.to_owned());
    let why = unanswered();
    let dir = dir.to_owned();
    tokio::spawn(async move {
        let _ = reading.await;
        let mut silent = SILENT.lock().unwrap_or_else(PoisonError::into_inner);
        silent.get_or_insert_default().remove(&dir);
    });
    Err(why)
}

/// `read`, which asks the folder `dir` of the user's or of a workspace, off the runtime's thread.
/// One that walks `dir` ([`Class::Work`](super::Class)) is given as long as git's own walk, once
/// `dir` was seen to answer.
pub async fn read_in<T: Send + 'static>(
    dir: &Path,
    class: super::Class,
    read: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let limit = match class {
        super::Class::Read => limit(),
        super::Class::Work => {
            answers(dir).await?;
            crate::test_time::tuned("FLOTTILLE_TEST_WALK_MS", class.limit())
        }
    };
    let of = dir.to_owned();
    answered(dir, limit, move || {
        crate::test_time::may_hang(&of);
        read()
    })
    .await
}

/// Whether `dir` answers, there or not: an error when it does not.
pub async fn answers(dir: &Path) -> Result<(), String> {
    let of = dir.to_owned();
    answered(dir, limit(), move || {
        crate::test_time::may_hang(&of);
        let _ = std::fs::read_dir(of).map(|mut entries| entries.next().is_some());
    })
    .await
}

/// Whether the `.git` of `dir`, a folder that is held, leads to its project.
pub async fn leads_home(dir: &Path) -> bool {
    pins(dir).await.is_ok_and(|pins| !pins.is_empty())
}

async fn pin(held: &Held, said: &Said) -> Result<Pins, String> {
    let folders: Vec<&Path> = held.of.iter().map(|(folder, _)| folder.as_path()).collect();
    let mut why = None;
    for (folder, checkout) in &held.of {
        match seen(said, folder, checkout, &folders).await {
            Ok(Seen {
                common: Some(common),
                own: Some(own),
                ..
            }) => {
                return Ok(vec![
                    ("GIT_DIR", own.into()),
                    ("GIT_COMMON_DIR", common.into()),
                    ("GIT_WORK_TREE", said.copy.clone().into()),
                ]);
            }
            // The folder of now is the one said, unless the older one lists the copy.
            Ok(seen) if why.is_none() || seen.names => why = Some(lost(said, checkout, &seen)),
            Err(silent) if why.is_none() => why = Some(silent),
            _ => {}
        }
    }
    Err(why.filter(|_| !held.review).unwrap_or_else(|| {
        format!(
            "the .git of {} leads to no repository of the projects, so git was not run there",
            said.copy.display()
        )
    }))
}

/// What a copy says of itself, nothing of where it leads being read.
#[derive(Clone)]
struct Said {
    copy: PathBuf,
    /// `copy` by where its links lead.
    real: PathBuf,
    /// Where its `.git` file leads, as it is written.
    leads: Option<PathBuf>,
    /// It has no `.git`.
    gone: bool,
    /// Its `.git` is something else than a file.
    other: bool,
}

fn said(copy: &Path) -> Said {
    crate::test_time::may_hang(copy);
    let (git, real) = (copy.join(".git"), real(copy));
    let meta = std::fs::symlink_metadata(&git);
    Said {
        copy: copy.to_owned(),
        leads: small(&git).and_then(|text| Some(plain(&real.join(leads(&text)?)))),
        real,
        gone: meta.is_err(),
        other: meta.is_ok_and(|git| !git.is_file()),
    }
}

/// What a checkout says of a copy.
struct Seen {
    /// The git folder its copies share; none when no repository is there.
    common: Option<PathBuf>,
    /// The copy's own git folder, when the repository made it.
    own: Option<PathBuf>,
    /// It lists the copy, whatever is there now.
    names: bool,
}

/// What `checkout`, in the project's `folder`, says of the copy that said `said`. The copy's `.git`
/// is followed only when what is written does not settle it, and never into another of `folders`,
/// which may be on a disk that is gone. An error when `folder` does not answer.
async fn seen(
    said: &Said,
    folder: &Path,
    checkout: &Path,
    folders: &[&Path],
) -> Result<Seen, String> {
    let (of, at) = (said.clone(), checkout.to_owned());
    let mut seen = answered(folder, limit(), move || written(&of, &at)).await?;
    let elsewhere = said.leads.as_ref().is_none_or(|leads| {
        !leads.starts_with(folder) && folders.iter().any(|other| leads.starts_with(other))
    });
    if let (None, Some(common), false) = (&seen.own, &seen.common, elsewhere) {
        let (copy, common) = (said.copy.clone(), common.clone());
        let follow = move || registered(&copy, &common);
        let followed = answered(&said.copy.join(".git"), limit(), follow).await;
        seen.own = followed.ok().flatten();
    }
    Ok(seen)
}

/// `seen`, from the paths as git wrote them: nothing out of the repository is read.
fn written(said: &Said, checkout: &Path) -> Seen {
    let common = shared(checkout);
    let copies = common.as_ref().map(|common| common.join("worktrees"));
    let copies = copies.filter(|copies| is_folder(copies));
    let lists = |own: &Path| {
        let git = own.join("gitdir");
        std::fs::symlink_metadata(&git).is_ok_and(|git| git.is_file())
            && small(&git)
                .is_some_and(|to| plain(&own.join(line(&to))).parent() == Some(said.real.as_path()))
    };
    let own = said.leads.clone().filter(|own| {
        copies.is_some() && own.parent() == copies.as_deref() && is_folder(own) && lists(own)
    });
    let names = own.is_some()
        || copies
            .and_then(|copies| std::fs::read_dir(copies).ok())
            .is_some_and(|mut all| all.any(|own| own.is_ok_and(|own| lists(&own.path()))));
    Seen { common, own, names }
}

/// Whether a folder is at `path`, not a link to one.
pub(super) fn is_folder(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// Why git is not run in a workspace's copy, and what puts it back in the repository at `of`.
fn lost(said: &Said, of: &Path, seen: &Seen) -> String {
    let (copy, there) = (said.copy.display(), of.display());
    let back = if seen.common.is_none() {
        format!(
            "there is none at {there}: give the project the folder it is in now, then run `git \
             worktree repair` there"
        )
    } else if !seen.names {
        // Git repairs the copies a repository knows, and no other.
        format!(
            "the repository at {there} does not know this copy, as one cloned again does not: put \
             the one it was made from back there, or move {copy} away to remove the workspace"
        )
    } else if said.other {
        // Git repairs a `.git` file, never a folder in its place.
        format!(
            "what is at {} is not the file git made: move it out of the workspace, then run `git \
             worktree repair` in {there}",
            said.copy.join(".git").display()
        )
    } else {
        format!("`git worktree repair`, run in {there}, puts it back")
    };
    format!(
        "the .git of {copy} no longer leads to its project's repository, so git was not run \
         there; {back}"
    )
}

/// Which checkout a workspace's copy is of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Of {
    /// The one where the project is now.
    Now,
    /// The one where it was when the workspace was made.
    Then,
    /// Neither says so, or none answers.
    Unknown,
}

/// Which checkout made the copy at `copy`, each given with its project's folder: `now`, asked
/// first, or `then`, which may be on a disk that is gone and is read only when it must be.
pub async fn made_by(copy: &Path, now: (&Path, &Path), then: (&Path, &Path)) -> Of {
    let at = copy.to_owned();
    let Ok(said) = answered(copy, limit(), move || said(&at)).await else {
        return Of::Unknown;
    };
    let folders = [now.0, then.0];
    // A copy that is gone says nothing: the repository that lists it does.
    if let Ok(seen) = seen(&said, now.0, now.1, &folders).await
        && (seen.own.is_some() || (said.gone && seen.names))
    {
        return Of::Now;
    }
    match seen(&said, then.0, then.1, &folders).await {
        Ok(seen) if seen.own.is_some() || seen.names => Of::Then,
        _ => Of::Unknown,
    }
}

/// `path` by where its links lead, as far as it exists.
fn real(path: &Path) -> PathBuf {
    let plain = plain(path);
    plain
        .ancestors()
        .find_map(|at| {
            let rest = plain.strip_prefix(at).ok()?;
            Some(at.canonicalize().ok()?.join(rest))
        })
        .unwrap_or_else(|| plain.clone())
}

/// `path` with no `..`, as it is written.
pub(super) fn plain(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                plain.pop();
            }
            part => plain.push(part),
        }
    }
    plain
}

/// Has the repository at `checkout` forget its copy `copy`, which is gone or is on a disk that is
/// away: the record whose `gitdir` names it, as it is written or by its real path, which is what git
/// writes, and no other. Never `git worktree prune`, which forgets
/// every copy git cannot see, those of a disk that is not mounted with it (#2389).
pub async fn forget_copy(checkout: &Path, copy: &Path) -> Result<(), String> {
    let (of, copy) = (checkout.to_owned(), copy.to_owned());
    read_in(checkout, super::Class::Read, move || {
        let gits = [copy.join(".git"), real(&copy).join(".git")];
        let common = shared(&of).ok_or_else(|| format!("{} is no repository", of.display()))?;
        let copies = common.join("worktrees");
        let failed = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
        let entries = match std::fs::read_dir(&copies) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            entries => entries.map_err(|error| failed(&copies, error))?,
        };
        for entry in entries {
            let own = entry.map_err(|error| failed(&copies, error))?.path();
            let names = is_folder(&own)
                && small(&own.join("gitdir"))
                    .is_some_and(|to| gits.contains(&plain(&own.join(line(&to)))));
            if names {
                std::fs::remove_dir_all(&own).map_err(|error| failed(&own, error))?;
            }
        }
        Ok(())
    })
    .await?
}

/// The git folder the copies of the repository at `checkout` share.
fn shared(checkout: &Path) -> Option<PathBuf> {
    crate::test_time::may_hang(checkout);
    let git = checkout.join(".git");
    if git.is_dir() {
        return git.canonicalize().ok();
    }
    let own = led(&git)?;
    match small(&own.join("commondir")) {
        Some(common) => own.join(line(&common)).canonicalize().ok(),
        None => Some(own),
    }
}

/// The git folder of the copy at `copy`, when it is one of those the repository whose git folder
/// is `common` made and it is `copy`'s.
fn registered(copy: &Path, common: &Path) -> Option<PathBuf> {
    let own = led(&copy.join(".git"))?;
    if own.parent()? != common.join("worktrees") {
        return None;
    }
    let back = own.join(line(&small(&own.join("gitdir"))?));
    let back = back.parent()?.canonicalize().ok()?;
    (back == copy.canonicalize().ok()?).then_some(own)
}

/// Where the `.git` file `file` leads.
fn led(file: &Path) -> Option<PathBuf> {
    let to = file.parent()?.join(leads(&small(file)?)?);
    crate::test_time::may_hang(&to);
    to.canonicalize().ok()
}

/// The path the text of a `.git` file gives.
pub(super) fn leads(text: &str) -> Option<&str> {
    Some(line(text.strip_prefix("gitdir:")?).trim_start())
}

/// The git folder of the repository at `folder`, whose `.git` is a folder or a file that names it.
pub fn git_folder(folder: &Path) -> PathBuf {
    let git = folder.join(".git");
    led(&git).unwrap_or(git)
}

fn line(text: &str) -> &str {
    text.trim_end_matches(['\n', '\r'])
}

/// A small file's text; none for anything else: a pipe put in its place is not waited for.
pub(super) fn small(path: &Path) -> Option<String> {
    const MOST: u64 = 64 * 1024;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    file.take(MOST).read_to_string(&mut text).ok()?;
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(held: &Held) -> Result<Pins, String> {
        let said = said(held.copy.as_deref().unwrap());
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(super::pin(held, &said))
    }

    fn git(dir: &Path, args: &[&str]) {
        let done = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("HOME", crate::git::tests::home())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Ada")
            .env("GIT_AUTHOR_EMAIL", "ada@example.invalid")
            .env("GIT_COMMITTER_NAME", "Ada")
            .env("GIT_COMMITTER_EMAIL", "ada@example.invalid")
            .output()
            .unwrap();
        assert!(done.status.success(), "git {args:?}: {done:?}");
    }

    /// A project's repository with one commit, and a copy of it.
    fn project(dir: &Path) -> Held {
        let (checkout, copy) = (dir.join("app"), dir.join("work/login"));
        std::fs::create_dir_all(&checkout).unwrap();
        std::fs::create_dir_all(dir.join("work")).unwrap();
        git(&checkout, &["init", "--quiet"]);
        git(
            &checkout,
            &["commit", "--quiet", "--allow-empty", "-m", "a"],
        );
        git(
            &checkout,
            &["worktree", "add", "--quiet", copy.to_str().unwrap()],
        );
        Held {
            copy: Some(copy),
            of: vec![(checkout.clone(), checkout)],
            review: false,
        }
    }

    #[test]
    fn a_copy_is_kept_to_the_repository_it_was_made_of() {
        let dir = tempfile::tempdir().unwrap();
        let held = project(dir.path());
        let common = held.of[0].1.join(".git").canonicalize().unwrap();

        let pins = pin(&held).unwrap();

        assert_eq!(pins[0].1, common.join("worktrees/login").as_os_str());
        assert_eq!(pins[1].1, common.as_os_str());
        assert_eq!(pins[2].1, held.copy.unwrap().as_os_str());
    }

    #[test]
    fn a_copy_forgotten_leaves_every_other_that_is_away_whole() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let held = project(&dir);
        let (checkout, copy) = (&held.of[0].1, held.copy.clone().unwrap());
        let other = dir.join("work/other");
        let add = ["worktree", "add", "--quiet", other.to_str().unwrap()];
        git(checkout, &add);
        // As git writes it with `worktree.useRelativePaths`.
        let own = checkout.join(".git/worktrees/login");
        std::fs::write(own.join("gitdir"), "../../../../work/login/.git\n").unwrap();
        std::fs::rename(dir.join("work"), dir.join("away")).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();

        runtime.block_on(forget_copy(checkout, &copy)).unwrap();

        assert!(!own.exists());
        // Its branch is free again.
        git(checkout, &["branch", "-D", "login"]);
        // One git does not know is none.
        runtime.block_on(forget_copy(checkout, &copy)).unwrap();
        std::fs::rename(dir.join("away"), dir.join("work")).unwrap();
        git(&other, &["status"]);
    }

    #[test]
    fn a_copy_reached_through_a_link_is_forgotten_by_its_real_path() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let held = project(&dir);
        let checkout = &held.of[0].1;
        let link = dir.join("link");
        std::os::unix::fs::symlink(dir.join("work"), &link).unwrap();
        // Deleted by hand: git's record says `work/login`, Flottille's `link/login`.
        std::fs::remove_dir_all(dir.join("work/login")).unwrap();
        let copy = link.join("login");
        let runtime = tokio::runtime::Runtime::new().unwrap();

        runtime.block_on(forget_copy(checkout, &copy)).unwrap();

        let add = [
            "worktree",
            "add",
            "--quiet",
            copy.to_str().unwrap(),
            "login",
        ];
        git(checkout, &add);
    }

    #[test]
    fn a_project_that_is_itself_a_worktree_keeps_its_copies() {
        let dir = tempfile::tempdir().unwrap();
        let first = project(dir.path());
        let (checkout, copy) = (first.copy.unwrap(), dir.path().join("second"));
        git(
            &checkout,
            &["worktree", "add", "--quiet", copy.to_str().unwrap()],
        );

        let pins = pin(&Held {
            copy: Some(copy),
            of: vec![(checkout.clone(), checkout)],
            review: false,
        });

        assert!(pins.is_ok(), "{pins:?}");
    }

    #[test]
    fn a_copy_whose_git_leads_there_through_a_link_is_kept_to_its_repository() {
        let dir = tempfile::tempdir().unwrap();
        let held = project(dir.path());
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&held.of[0].1, &link).unwrap();
        let own = link.join(".git/worktrees/login");
        let git = held.copy.clone().unwrap().join(".git");
        std::fs::write(git, format!("gitdir: {}\n", own.display())).unwrap();

        assert!(pin(&held).is_ok());
    }

    #[test]
    fn a_copy_whose_git_leads_elsewhere_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let held = project(dir.path());
        let copy = held.copy.clone().unwrap();
        let other = dir.path().join("other");
        std::fs::create_dir(&other).unwrap();
        git(&other, &["init", "--quiet"]);
        let link = copy.join(".git");
        // Another repository, one that names the copy as its own, and no link at all.
        let own = other.join(".git/worktrees/login");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("gitdir"), format!("{}\n", link.display())).unwrap();
        for text in [
            format!("gitdir: {}\n", other.join(".git").display()),
            format!("gitdir: {}\n", own.display()),
            "nothing\n".to_owned(),
        ] {
            std::fs::write(&link, &text).unwrap();
            let why = pin(&held).unwrap_err();
            assert!(why.contains("no longer leads"), "{text}: {why}");
        }

        // What the refusal says to run does put it back.
        git(&held.of[0].1, &["worktree", "repair"]);
        assert!(pin(&held).is_ok());
    }

    #[test]
    fn a_repository_in_the_place_of_the_git_file_is_said_with_what_puts_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let held = project(dir.path());
        let copy = held.copy.clone().unwrap();
        std::fs::remove_file(copy.join(".git")).unwrap();
        git(&copy, &["init", "--quiet"]);

        let why = pin(&held).unwrap_err();

        assert!(why.contains("move it out of the workspace"), "{why}");
        // Followed to the letter.
        std::fs::rename(copy.join(".git"), dir.path().join("away")).unwrap();
        git(&held.of[0].1, &["worktree", "repair"]);
        assert!(pin(&held).is_ok());
    }

    #[test]
    fn a_moved_project_keeps_its_copies_once_they_are_repaired() {
        let dir = tempfile::tempdir().unwrap();
        let mut held = project(dir.path());
        let moved = dir.path().join("moved/app");
        std::fs::create_dir(dir.path().join("moved")).unwrap();
        std::fs::rename(&held.of[0].1, &moved).unwrap();

        let why = pin(&held).unwrap_err();
        assert!(why.contains("give the project the folder"), "{why}");
        held.of = vec![(moved.clone(), moved.clone())];
        let why = pin(&held).unwrap_err();
        assert!(
            why.ends_with(&format!("run in {}, puts it back", moved.display())),
            "{why}"
        );
        git(&moved, &["worktree", "repair"]);

        assert!(pin(&held).is_ok());
    }

    #[tokio::test]
    async fn a_folder_that_does_not_answer_holds_one_call_and_no_other_folder() {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let dead = Path::new("/invented/dead");
        let limit = Duration::from_millis(100);
        let first = answered(dead, limit, move || held.recv()).await;
        assert!(first.unwrap_err().contains("does not answer"));

        let started = std::time::Instant::now();
        let again = answered(dead, Duration::from_secs(60), || ()).await;
        assert!(again.is_err() && started.elapsed() < Duration::from_secs(5));
        let other = Path::new("/invented/alive");
        assert_eq!(answered(other, limit, || 1).await, Ok(1));

        // It answers again: so does git there.
        drop(release);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while answered(dead, limit, || ()).await.is_err() {
            assert!(std::time::Instant::now() < deadline, "still refused");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[test]
    fn a_pipe_in_the_place_of_the_git_file_is_not_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let held = project(dir.path());
        let link = held.copy.clone().unwrap().join(".git");
        std::fs::remove_file(&link).unwrap();
        let made = std::process::Command::new("mkfifo")
            .arg(&link)
            .status()
            .unwrap();
        assert!(made.success());

        assert!(pin(&held).is_err());
    }
}

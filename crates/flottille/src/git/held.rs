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
    /// The checkouts the copy may be of: the one where the project is now; for a review's place,
    /// those of every project.
    pub of: Vec<PathBuf>,
    /// The folder the project had when the copy was made, if it was moved since, and the checkout
    /// there: read only when the copy is of none of `of`.
    pub before: Option<(PathBuf, PathBuf)>,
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
/// at once, so that one holds a thread for the calls of its first moments and no more.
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
        let Some(held) = holder(&of)? else {
            return Ok((Ok(Vec::new()), None));
        };
        Ok::<_, String>((pin(&held), held.copy.zip(held.before)))
    });
    let (pins, before) = read.await??;
    let (Err(why), Some((copy, (folder, then)))) = (&pins, before) else {
        return pins;
    };
    // Where the project was, which may be on a disk that is gone: no answer changes nothing.
    let read = answered(&folder, limit(), move || {
        match pinned(&copy, std::slice::from_ref(&then)) {
            None if names(&copy, &then) => Some(Err(lost(&copy, &then))),
            pins => pins.map(Ok),
        }
    });
    read.await.ok().flatten().unwrap_or(Err(why.clone()))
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
            "{} does not answer, so git was not run there: is it on a disk or a network folder \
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

/// Whether the `.git` of `dir`, a folder that is held, leads to its project.
pub async fn leads_home(dir: &Path) -> bool {
    pins(dir).await.is_ok_and(|pins| !pins.is_empty())
}

fn pin(held: &Held) -> Result<Pins, String> {
    let Some(copy) = &held.copy else {
        // No repository there: git is not left to look for one.
        return Ok(vec![(
            "GIT_DIR",
            "/nonexistent/flottille-no-repository".into(),
        )]);
    };
    crate::test_time::may_hang(copy);
    pinned(copy, &held.of).ok_or_else(|| match held.of.last() {
        Some(of) if !held.review => lost(copy, of),
        _ => format!(
            "the .git of {} leads to no repository of the projects, so git was not run there",
            copy.display()
        ),
    })
}

/// What keeps git to the first of `checkouts` that made the copy at `copy`.
fn pinned(copy: &Path, checkouts: &[PathBuf]) -> Option<Pins> {
    let (own, common) = checkouts
        .iter()
        .filter_map(|checkout| shared(checkout))
        .find_map(|common| Some((registered(copy, &common)?, common)))?;
    Some(vec![
        ("GIT_DIR", own.into()),
        ("GIT_COMMON_DIR", common.into()),
        ("GIT_WORK_TREE", copy.into()),
    ])
}

/// Why git is not run in `copy`, a workspace's, and what puts it back in the repository at `of`.
fn lost(copy: &Path, of: &Path) -> String {
    let git = copy.join(".git");
    let there = of.display();
    let back = if !of.join(".git").exists() {
        format!(
            "there is none at {there}: give the project the folder it is in now, then run `git \
             worktree repair` there"
        )
    } else if !names(copy, of) {
        // Git repairs the copies a repository knows, and no other.
        format!(
            "the repository at {there} does not know this copy, as one cloned again does not: put \
             the one it was made from back there, or move {} away to remove the workspace",
            copy.display()
        )
    } else if std::fs::symlink_metadata(&git).is_ok_and(|git| !git.is_file()) {
        // Git repairs a `.git` file, never a folder in its place.
        format!(
            "what is at {} is not the file git made: move it out of the workspace, then run `git \
             worktree repair` in {there}",
            git.display()
        )
    } else {
        format!("`git worktree repair`, run in {there}, puts it back")
    };
    format!(
        "the .git of {} no longer leads to its project's repository, so git was not run there; \
         {back}",
        copy.display()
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

/// Which checkout made the copy at `copy`: `now`, asked first, or `then`, in `folder`, where the
/// project was, which may be on a disk that is gone and is read only when it must be.
pub async fn made_by(copy: &Path, now: &Path, folder: &Path, then: &Path) -> Of {
    let (at, of) = (copy.to_owned(), now.to_owned());
    let ours = answered(copy, limit(), move || {
        crate::test_time::may_hang(&at);
        // A copy that is gone says nothing: the repository that lists it does.
        let gone = std::fs::symlink_metadata(at.join(".git")).is_err();
        made(&at, &of) || (gone && names(&at, &of))
    });
    match ours.await {
        Ok(true) => return Of::Now,
        Ok(false) => {}
        Err(_) => return Of::Unknown,
    }
    let (at, of) = (copy.to_owned(), then.to_owned());
    let theirs = answered(folder, limit(), move || made(&at, &of) || names(&at, &of));
    match theirs.await {
        Ok(true) => Of::Then,
        _ => Of::Unknown,
    }
}

/// Whether the copy at `copy` leads to the repository at `checkout`, which made it.
fn made(copy: &Path, checkout: &Path) -> bool {
    shared(checkout).is_some_and(|common| registered(copy, &common).is_some())
}

/// Whether the repository at `checkout` lists a copy at `copy`, whatever is there now.
fn names(copy: &Path, checkout: &Path) -> bool {
    let copy = real(copy);
    shared(checkout)
        .and_then(|common| std::fs::read_dir(common.join("worktrees")).ok())
        .is_some_and(|copies| {
            copies.flatten().any(|own| {
                let own = own.path();
                small(&own.join("gitdir"))
                    .and_then(|git| Some(real(own.join(line(&git)).parent()?)))
                    .is_some_and(|listed| listed == copy)
            })
        })
}

/// `path` by where its links lead, as far as it exists.
fn real(path: &Path) -> PathBuf {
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
        .ancestors()
        .find_map(|at| {
            let rest = plain.strip_prefix(at).ok()?;
            Some(at.canonicalize().ok()?.join(rest))
        })
        .unwrap_or_else(|| plain.clone())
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
    let text = small(file)?;
    let to = line(text.strip_prefix("gitdir:")?).trim_start();
    file.parent()?.join(to).canonicalize().ok()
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
fn small(path: &Path) -> Option<String> {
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
            of: vec![checkout],
            before: None,
            review: false,
        }
    }

    #[test]
    fn a_copy_is_kept_to_the_repository_it_was_made_of() {
        let dir = tempfile::tempdir().unwrap();
        let held = project(dir.path());
        let common = held.of[0].join(".git").canonicalize().unwrap();

        let pins = pin(&held).unwrap();

        assert_eq!(pins[0].1, common.join("worktrees/login").as_os_str());
        assert_eq!(pins[1].1, common.as_os_str());
        assert_eq!(pins[2].1, held.copy.unwrap().as_os_str());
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
            of: vec![checkout],
            before: None,
            review: false,
        });

        assert!(pins.is_ok(), "{pins:?}");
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
        git(&held.of[0], &["worktree", "repair"]);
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
        git(&held.of[0], &["worktree", "repair"]);
        assert!(pin(&held).is_ok());
    }

    #[test]
    fn a_moved_project_keeps_its_copies_once_they_are_repaired() {
        let dir = tempfile::tempdir().unwrap();
        let mut held = project(dir.path());
        let moved = dir.path().join("moved/app");
        std::fs::create_dir(dir.path().join("moved")).unwrap();
        std::fs::rename(&held.of[0], &moved).unwrap();

        let why = pin(&held).unwrap_err();
        assert!(why.contains("give the project the folder"), "{why}");
        held.of = vec![moved.clone()];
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

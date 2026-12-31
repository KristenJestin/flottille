//! What a project starts from (`docs/projects.md`, "Adding a project"): the main branch of each
//! repository, read; the history of a folder that has none; and the folder of a project made from
//! nothing. Nothing is written before it was said and accepted, and what is left half made by a
//! failure is taken back.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use flottille_core::project::{Project, slug, valid_name};
use flottille_core::protocol::{Author, ProjectAdd, ProjectCreate, ProjectFolder, ProjectPlace};
use serde_json::{Value, json};

use crate::daemon::{Daemon, aside_as};
use crate::git::{self, Class};
use crate::projects::{self, Failure, Projects};

/// Flottille's own folder in the home: where a project made from nothing goes when there is none
/// to go beside.
const OWN_FOLDER: &str = "Flottille";

/// What git is asked for the name a commit is made with: refused rather than made up from the
/// account and the machine.
const NAMED: [&str; 2] = ["-c", "user.useConfigOnly=true"];

/// The main branch of the repository in `checkout`: the one its remote calls its own, else `main`
/// or `master` when it has one, else the branch it is on.
pub async fn main_branch(checkout: &Path, remote: &str) -> String {
    let read = async |args: &[&str]| {
        let said = git::output(checkout, args, Class::Read).await.ok()?;
        Some(said.trim().to_owned()).filter(|said| !said.is_empty())
    };
    let tracked = format!("refs/remotes/{remote}/");
    let its_own = read(&["symbolic-ref", "--quiet", &format!("{tracked}HEAD")]).await;
    if let Some(branch) = its_own.as_deref().and_then(|on| on.strip_prefix(&tracked)) {
        return branch.to_owned();
    }
    const USUAL: [&str; 2] = ["main", "master"];
    let usual = USUAL.map(|branch| [format!("refs/heads/{branch}"), format!("{tracked}{branch}")]);
    let mut args = vec!["for-each-ref", "--format=%(refname)"];
    args.extend(usual.as_flattened().iter().map(String::as_str));
    let there = read(&args).await.unwrap_or_default();
    let known = |names: &[String; 2]| there.lines().any(|line| names.iter().any(|n| n == line));
    if let Some(at) = usual.iter().position(known) {
        return USUAL[at].to_owned();
    }
    read(&["symbolic-ref", "--quiet", "--short", "HEAD"])
        .await
        .unwrap_or_else(|| USUAL[0].to_owned())
}

/// The main branch of each of `repositories` of `folder`, by path.
async fn main_branches(folder: &Path, repositories: &[String]) -> BTreeMap<String, String> {
    let mut read = BTreeMap::new();
    for path in repositories {
        let checkout = crate::workspaces::main_checkout(folder, path);
        let branch = main_branch(&checkout, flottille_core::project::REMOTE).await;
        read.insert(path.clone(), branch);
    }
    read
}

/// The name and address a commit made in `dir` would have, `Ada <ada@example.org>`; none when Git
/// was told none.
async fn author_in(dir: &Path) -> Result<Option<String>, Failure> {
    let mut author = None;
    for ident in ["GIT_COMMITTER_IDENT", "GIT_AUTHOR_IDENT"] {
        let said = git::run(dir, &[&NAMED[..], &["var", ident]].concat(), Class::Read)
            .await
            .map_err(Failure::refused)?;
        // `Ada <ada@example.org> 1700000000 +0100`
        let Some((named, _)) = said.stdout.rsplit_once('>').filter(|_| said.success) else {
            return Ok(None);
        };
        author = Some(format!("{named}>"));
    }
    Ok(author)
}

/// The one `given` for this project, checked, or nothing when Git has one of its own in `dir`.
async fn author_for(dir: &Path, given: Option<Author>) -> Result<Option<Author>, Failure> {
    let Some(given) = given else {
        return match author_in(dir).await? {
            Some(_) => Ok(None),
            None => Err(Failure::refused(
                "Git has no name nor email to sign the first commit with: give both, written for \
                 this project alone, or set them for every project with git config --global \
                 user.name and user.email",
            )),
        };
    };
    let author = Author {
        name: given.name.trim().to_owned(),
        email: given.email.trim().to_owned(),
    };
    // What git would drop, or read as an option.
    let written = |text: &str| {
        !text.is_empty()
            && !text.starts_with('-')
            && !text.contains(|c: char| c.is_control() || "<>".contains(c))
    };
    if !written(&author.name) || !written(&author.email) || !author.email.contains('@') {
        return Err(Failure::refused(
            "a commit is signed with a name and an email address: give both",
        ));
    }
    Ok(Some(author))
}

/// What was made for a project that is not registered yet, taken back unless it is kept: only ever
/// a folder made here, by a call that fails when there is one.
struct Begun {
    made: Vec<PathBuf>,
}

impl Begun {
    fn kept(mut self) {
        self.made.clear();
    }
}

impl Drop for Begun {
    fn drop(&mut self) {
        let Some((last, above)) = self.made.split_last() else {
            return;
        };
        if let Err(error) = std::fs::remove_dir_all(last) {
            eprintln!(
                "flottille daemon: {} is left half made: {error}",
                last.display()
            );
        }
        // Only while it is empty: another project may have gone there since.
        for folder in above {
            let _ = std::fs::remove_dir(folder);
        }
    }
}

/// Makes `folders`, each in the one before it.
async fn make(folders: Vec<PathBuf>) -> Result<Begun, Failure> {
    let making = crate::timings::spawn_blocking(move || -> Result<Begun, Failure> {
        let mut begun = Begun { made: Vec::new() };
        for folder in folders {
            std::fs::create_dir(&folder).map_err(|error| {
                Failure::refused(format!("{} cannot be made: {error}", folder.display()))
            })?;
            begun.made.push(folder);
        }
        Ok(begun)
    });
    making
        .await
        .map_err(|error| Failure::new("unavailable", error.to_string()))?
}

/// The repository of `folder` and its first commit, which holds what is there: no file of it is
/// changed.
async fn begin(folder: &Path, name: &str, author: Option<Author>) -> Result<(), Failure> {
    let git = async |args: &[&str], env: &[(&str, &OsStr)]| {
        git::output_with(folder, args, Class::Work, env)
            .await
            .map_err(|why| Failure::refused(format!("the history was not started: {why}")))
    };
    // Its main branch is the one the user's Git gives.
    git(&["init", "--quiet"], &[]).await?;
    let mut env: Vec<(&str, &OsStr)> = Vec::new();
    if let Some(author) = &author {
        git(&["config", "--local", "user.name", &author.name], &[]).await?;
        git(&["config", "--local", "user.email", &author.email], &[]).await?;
        for (key, value) in [
            ("GIT_AUTHOR_NAME", &author.name),
            ("GIT_COMMITTER_NAME", &author.name),
            ("GIT_AUTHOR_EMAIL", &author.email),
            ("GIT_COMMITTER_EMAIL", &author.email),
        ] {
            env.push((key, value.as_ref()));
        }
    }
    git(&["add", "--all"], &[]).await?;
    let subject = format!("Start {name}");
    let commit = [
        "commit",
        "--quiet",
        "--allow-empty",
        // Signed, it would ask for a key's passphrase, with nowhere to type it.
        "--no-gpg-sign",
        "-m",
        &subject,
    ];
    git(&[&NAMED[..], &commit].concat(), &env).await?;
    Ok(())
}

/// Why Flottille starts no history in `folder`, which has none; nothing when it can.
pub fn unstartable(folder: &Path) -> Option<String> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let home = home.map(|home| home.canonicalize().unwrap_or(home));
    if home.is_some_and(|home| home.starts_with(folder)) {
        return Some(format!(
            "{} holds your whole home folder: pick a folder in it",
            folder.display()
        ));
    }
    let around = folder
        .ancestors()
        .skip(1)
        .find(|above| above.join(".git").exists());
    if let Some(around) = around {
        return Some(format!(
            "{} is part of the repository {}: add that folder instead",
            folder.display(),
            around.display()
        ));
    }
    unwritable(folder)
}

fn unwritable(folder: &Path) -> Option<String> {
    let refused = rustix::fs::access(folder, rustix::fs::Access::WRITE_OK).err()?;
    Some(format!(
        "Flottille cannot write in {}: {refused}",
        folder.display()
    ))
}

/// `project.detect`: what a folder would register, the main branch of each repository read, and
/// for a folder with none, whose name its first commit would have.
pub async fn detect(daemon: Arc<Daemon>, params: Value) -> Result<Value, Failure> {
    let asked: ProjectFolder = serde_json::from_value(params)?;
    let mut found = planned(&daemon, "project.detect", asked).await?;
    let (folder, repositories) = folder_and_repositories(&found)?;
    found["shown"] = projects::shown(&folder).into();
    found["start"] = match repositories.is_empty() {
        true => json!({"author": author_in(&folder).await?}),
        false => Value::Null,
    };
    found["base"] = json!(main_branches(&folder, &repositories).await);
    Ok(found)
}

async fn planned(
    daemon: &Arc<Daemon>,
    method: &str,
    asked: ProjectFolder,
) -> Result<Value, Failure> {
    aside_as(daemon, method, move |daemon| {
        projects::planned(daemon, asked)
    })
    .await
}

fn folder_and_repositories(found: &Value) -> Result<(PathBuf, Vec<String>), Failure> {
    Ok((
        serde_json::from_value(found["folder"].clone())?,
        serde_json::from_value(found["repositories"].clone())?,
    ))
}

/// `project.add`: registers the folder, its history started first when it has none and the user
/// accepted it (`start`).
pub async fn add(daemon: Arc<Daemon>, params: Value) -> Result<Value, Failure> {
    let ProjectAdd {
        folder: asked,
        start,
        author,
    } = serde_json::from_value(params)?;
    let found = planned(&daemon, "project.add", asked.clone()).await?;
    let (folder, repositories) = folder_and_repositories(&found)?;
    if !repositories.is_empty() || !start {
        return registered(&daemon, asked, &folder, &repositories).await;
    }
    let author = author_for(&folder, author).await?;
    // Made here, so that what is taken back after a failure is never a repository of the user's.
    let begun = make(vec![folder.join(".git")]).await?;
    let name = found["name"].as_str().unwrap_or_default();
    begin(&folder, name, author).await?;
    let its = ProjectFolder {
        repositories: None,
        ..asked
    };
    let project = registered(&daemon, its, &folder, &[".".to_owned()]).await?;
    begun.kept();
    Ok(project)
}

async fn registered(
    daemon: &Arc<Daemon>,
    asked: ProjectFolder,
    folder: &Path,
    repositories: &[String],
) -> Result<Value, Failure> {
    let base = main_branches(folder, repositories).await;
    aside_as(daemon, "project.add", move |daemon| {
        projects::register(daemon, asked, &base)
    })
    .await
}

/// Where a project made from nothing would go.
struct Placed {
    name: String,
    folder: PathBuf,
    /// The folders to make, each in the one before it.
    made: Vec<PathBuf>,
    /// The folders offered: beside the other projects when there are some, then Flottille's own.
    places: Vec<(PathBuf, bool)>,
}

/// The folder that holds the most projects, the first of them by name; none when no project has a
/// place that can take another.
fn beside(projects: &Projects) -> Option<PathBuf> {
    let known: Vec<&Project> = projects.known().collect();
    let mut counts: BTreeMap<&Path, usize> = BTreeMap::new();
    for project in &known {
        let Some(parent) = project.folder.parent() else {
            continue;
        };
        // Not in a project, nor where Flottille keeps what another machine sent.
        let inside = known.iter().any(|other| parent.starts_with(&other.folder));
        if !inside && !parent.starts_with(projects.data()) {
            *counts.entry(parent).or_default() += 1;
        }
    }
    let mut counted: Vec<(&Path, usize)> = counts.into_iter().collect();
    counted.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    counted
        .into_iter()
        .map(|(folder, _)| folder)
        .find(|folder| folder.is_dir() && unwritable(folder).is_none())
        .map(Path::to_owned)
}

fn placed(projects: &Projects, asked: &ProjectPlace) -> Result<Placed, Failure> {
    let name = slug(&asked.name);
    if !valid_name(&name) {
        return Err(Failure::refused(format!(
            "no name can be made from {}: use letters or digits, 64 at most",
            asked.name
        )));
    }
    let own = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(OWN_FOLDER))
        .ok_or_else(|| Failure::refused("the daemon has no HOME: say in which folder"))?;
    let mut places: Vec<(PathBuf, bool)> = beside(projects)
        .filter(|folder| *folder != own)
        .map(|folder| (folder, true))
        .into_iter()
        .collect();
    places.push((own.clone(), false));

    let parent = match &asked.parent {
        None => places[0].0.clone(),
        Some(typed) => projects::home_expanded(typed).unwrap_or_else(|| PathBuf::from(typed)),
    };
    if !parent.is_absolute() {
        return Err(Failure::refused(format!(
            "the folder must be an absolute path, not {}",
            parent.display()
        )));
    }
    let folder = parent.join(&name);
    let mut made = vec![folder.clone()];
    // Flottille's own folder is made the first time; any other is there, or was mistyped.
    let writes = match parent == own && !own.exists() {
        true => {
            made.insert(0, own.clone());
            own.parent().unwrap_or(&own).to_owned()
        }
        false => parent.clone(),
    };
    if !writes.is_dir() {
        return Err(Failure::refused(format!(
            "there is no folder {}",
            writes.display()
        )));
    }
    projects::name_is_free(projects, &name)?;
    if folder.symlink_metadata().is_ok() {
        return Err(Failure::refused(format!(
            "there is already a folder {name} in {}: give another name, or add that folder",
            parent.display()
        )));
    }
    if let Some(why) = unwritable(&writes) {
        return Err(Failure::refused(why));
    }
    Ok(Placed {
        name,
        folder,
        made,
        places,
    })
}

/// A look at where a project made from nothing goes, made nowhere.
async fn look(
    daemon: &Arc<Daemon>,
    method: &str,
    asked: ProjectPlace,
) -> Result<(Value, Vec<PathBuf>), Failure> {
    let looked = aside_as(daemon, method, move |daemon| {
        let projects = projects::now(daemon)?;
        let placed = crate::turn::outside(|| placed(&projects, &asked))?;
        let places: Vec<Value> = placed
            .places
            .iter()
            .map(|(path, beside)| {
                json!({"path": path, "shown": projects::shown(path), "beside": beside})
            })
            .collect();
        Ok(json!({
            "made": placed.made,
            "place": {
                "name": placed.name,
                "folder": placed.folder,
                "shown": projects::shown(&placed.folder),
                "places": places,
            },
        }))
    });
    let mut looked = looked.await?;
    let made = serde_json::from_value(looked["made"].take())?;
    Ok((looked["place"].take(), made))
}

/// The folder the first of `made` goes in: it is there, and git reads its settings from it.
fn there(made: &[PathBuf]) -> &Path {
    made.first()
        .and_then(|first| first.parent())
        .unwrap_or(Path::new("/"))
}

/// `project.place`: where `project.create` would make the project.
pub async fn place(daemon: Arc<Daemon>, params: Value) -> Result<Value, Failure> {
    let asked = serde_json::from_value(params)?;
    let (mut place, made) = look(&daemon, "project.place", asked).await?;
    place["author"] = json!(author_in(there(&made)).await?);
    Ok(place)
}

/// `project.create`: a project from nothing, its folder, its repository and a first commit.
pub async fn create(daemon: Arc<Daemon>, params: Value) -> Result<Value, Failure> {
    let ProjectCreate { place, author } = serde_json::from_value(params)?;
    let (place, made) = look(&daemon, "project.create", place).await?;
    let author = author_for(there(&made), author).await?;
    let name = place["name"].as_str().unwrap_or_default();
    let folder: PathBuf = serde_json::from_value(place["folder"].clone())?;
    let begun = make(made).await?;
    begin(&folder, name, author).await?;
    let asked = ProjectFolder {
        folder: folder.display().to_string(),
        name: Some(name.to_owned()),
        repositories: None,
    };
    let project = registered(&daemon, asked, &folder, &[".".to_owned()]).await?;
    begun.kept();
    Ok(project)
}

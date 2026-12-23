//! The repositories standing in a workspace (`docs/workspaces.md`, "What a removal says it would
//! lose") and what the daemon's own git takes from what a workspace holds (`docs/vault.md`, "The
//! daemon's own git is walled like a run's"): over throwaway repositories, each program first seen
//! run by the user's own git.

use crate::common;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use flottille_protocol::words::NESTED;
use serde_json::{Value, json};

/// A project `app` that is one repository, ignoring `cache/`, linking the repository `linked` and
/// holding the files of a bare one (`fixtures/bare`) as its own.
struct Fixture {
    user: User,
    app: PathBuf,
}

impl Fixture {
    fn new(user: User) -> Fixture {
        let app = user.path("work/app");
        user.git_init(&app);
        repository(&user, &app.join("linked"));
        std::fs::write(app.join(".gitignore"), "cache/\n").unwrap();
        std::fs::write(app.join("notes.txt"), "notes\n").unwrap();
        for file in ["HEAD", "objects/keep", "refs/keep"] {
            let file = app.join("fixtures/bare").join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "a fixture\n").unwrap();
        }
        user.git(&app, &["add", "."]);
        user.git(&app, &["commit", "--quiet", "-m", "start"]);
        Fixture::over(user, app, &["."])
    }

    /// The project `app` at `app`, of those repositories.
    fn over(user: User, app: PathBuf, repositories: &[&str]) -> Fixture {
        let mut text = format!(
            "folder = \"{}\"\nworkspaces_root = \"{}\"\n",
            app.display(),
            user.path("work/app-work").display()
        );
        for path in repositories {
            text.push_str(&format!(
                "[[repositories]]\npath = \"{path}\"\nbase = [\"main\"]\n"
            ));
        }
        user.write_project_file("app", &text);
        Fixture { user, app }
    }

    /// The project on GitHub, as `acme/app`.
    fn on_github() -> Fixture {
        let fixture = Fixture::new(User::new().with_fake_gh());
        let url = "git@github.com:acme/app.git";
        fixture
            .user
            .git(&fixture.app, &["remote", "add", "origin", url]);
        fixture.user.git(
            &fixture.app,
            &["update-ref", "refs/remotes/origin/main", "main"],
        );
        fixture
    }

    fn create(&self, name: &str) -> PathBuf {
        let made = self
            .user
            .call(
                "workspace.create",
                json!({"project": "app", "name": name, "offline": true}),
            )
            .unwrap();
        self.until(name, "ready");
        PathBuf::from(made["folder"].as_str().unwrap())
    }

    /// Waits for the workspace's preparation to end `state`.
    fn until(&self, name: &str, state: &str) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let shown = self.show(name);
            match shown["state"].as_str() {
                Some(now) if now == state => break,
                Some("preparing") => {}
                _ => panic!("{shown}"),
            }
            assert!(Instant::now() < deadline, "still preparing: {shown}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Adds `setup` at the end of the project's file.
    fn set_up(&self, setup: &str) {
        let file = self.user.project_file("app");
        let text = std::fs::read_to_string(&file).unwrap() + setup;
        std::fs::write(file, text).unwrap();
    }

    fn show(&self, name: &str) -> Value {
        self.user
            .call("workspace.show", json!({"project": "app", "name": name}))
            .unwrap()
    }

    fn remove(&self, name: &str) -> Result<Value, (String, String)> {
        self.user
            .call("workspace.remove", json!({"project": "app", "name": name}))
    }

    /// A program that adds `ran` and its environment to a file of its name, then does `last`: the
    /// program, and that file.
    fn program(&self, name: &str, last: &str) -> (PathBuf, PathBuf) {
        let (program, ran) = (
            self.user.path(&format!("programs/{name}")),
            self.user.path(&format!("ran/{name}")),
        );
        for file in [&program, &ran] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        }
        // Made here: the daemon's git is confined, and may add to a file it could not have made.
        std::fs::write(&ran, "").unwrap();
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\necho ran >> '{ran}'\nenv >> '{ran}'\n{last}\n",
                ran = ran.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        (program, ran)
    }
}

fn ran(file: &Path) -> bool {
    !std::fs::read_to_string(file).unwrap().is_empty()
}

/// A repository with one commit.
fn repository(user: &User, folder: &Path) {
    user.git_init(folder);
    std::fs::write(folder.join("a.txt"), "a\n").unwrap();
    user.git(folder, &["add", "."]);
    user.git(folder, &["commit", "--quiet", "-m", "start"]);
}

/// Every removal of `fixture` names the one repository its workspace holds, whatever git says of it.
fn names_each(fixture: &Fixture) {
    let user = &fixture.user;
    // Nothing nested: what the project holds itself is no loss.
    fixture.create("plain");
    fixture.remove("plain").unwrap();

    for (name, at) in [
        ("untracked", "kit"),
        ("ignored", "cache/kit"),
        ("linked", "linked"),
        ("staged", "kit"),
        ("bare", "cache/kit.git"),
    ] {
        let folder = fixture.create(name);
        let nested = folder.join(at);
        match name {
            // On the commit the project links: git says nothing of it. Its remote taken away,
            // nothing says its commits are elsewhere.
            "linked" => {
                user.git(
                    &folder,
                    &[
                        "clone",
                        "--quiet",
                        fixture.app.join("linked").to_str().unwrap(),
                        "linked",
                    ],
                );
                user.git(&nested, &["remote", "remove", "origin"]);
            }
            "bare" => user.git(
                &folder,
                &[
                    "clone",
                    "--quiet",
                    "--bare",
                    fixture.app.join("linked").to_str().unwrap(),
                    at,
                ],
            ),
            _ => repository(user, &nested),
        }
        if name == "staged" {
            user.git(&folder, &["add", at]);
        }

        let (_, why) = fixture.remove(name).unwrap_err();

        assert!(why.ends_with(&format!(": {at}/ {NESTED}")), "{name}: {why}");
        assert!(nested.exists(), "{name}");
    }
}

#[test]
fn every_nested_repository_of_a_project_with_no_remote_is_named_by_the_removal() {
    names_each(&Fixture::new(User::new()));
}

#[test]
fn every_nested_repository_of_a_project_on_github_is_named_by_the_removal() {
    names_each(&Fixture::on_github());
}

/// A project `app` of two repositories, `libs/web` and `libs/api`, each ignoring `cache/`.
fn pair(user: User) -> Fixture {
    let folder = user.path("work/pair");
    for name in ["libs/web", "libs/api"] {
        let repository_folder = folder.join(name);
        repository(&user, &repository_folder);
        std::fs::write(repository_folder.join(".gitignore"), "cache/\n").unwrap();
        user.git(&repository_folder, &["add", "."]);
        user.git(&repository_folder, &["commit", "--quiet", "-m", "ignore"]);
    }
    Fixture::over(user, folder, &["libs/web", "libs/api"])
}

#[test]
fn a_repository_beside_the_copies_of_a_workspace_is_named_whole() {
    let fixture = pair(User::new());
    let workspace = fixture.create("login");
    repository(&fixture.user, &workspace.join("other"));

    let (_, why) = fixture.remove("login").unwrap_err();

    assert!(why.ends_with(&format!(": other/ {NESTED}")), "{why}");
}

/// The losses of the copies, whatever repository is made around them at `around`, which `named` is
/// the name of.
fn around_the_copies(around: &str, named: &str) {
    let fixture = pair(User::new());
    let user = &fixture.user;
    let workspace = fixture.create("login");
    std::fs::write(workspace.join("libs/web/a.txt"), "changed\n").unwrap();
    std::fs::write(workspace.join("libs/api/new.txt"), "new\n").unwrap();
    repository(user, &workspace.join("libs/api/cache/kit"));
    user.git_init(&workspace.join(around));

    let (_, why) = fixture.remove("login").unwrap_err();

    let (_, said) = why.split_once("nothing was touched: ").unwrap();
    let mut said: Vec<&str> = said.split("; ").collect();
    said.sort();
    let mut lost = [
        "libs/web/a.txt holds work that is not committed".to_owned(),
        "libs/api/new.txt holds work that is not committed".to_owned(),
        format!("libs/api/cache/kit/ {NESTED}"),
        format!("{named} {NESTED}"),
    ];
    lost.sort();
    assert_eq!(said, lost);
}

#[test]
fn a_repository_around_the_copies_hides_none_of_their_losses() {
    around_the_copies("libs", "libs/");
}

#[test]
fn a_repository_at_the_workspace_s_own_folder_is_named_and_hides_no_loss() {
    around_the_copies("", "./");
}

#[test]
fn a_workspace_of_a_project_that_was_moved_is_read_once_its_copies_are_repaired() {
    let fixture = Fixture::new(User::new());
    let folder = fixture.create("login");
    std::fs::write(folder.join("new.txt"), "new\n").unwrap();
    let moved = fixture.user.path("work/moved");
    std::fs::rename(&fixture.app, &moved).unwrap();
    let fixture = Fixture::over(fixture.user, moved.clone(), &["."]);

    let (_, why) = fixture.remove("login").unwrap_err();
    let advice = format!("`git worktree repair`, run in {}", moved.display());
    assert!(why.contains(&advice), "{why}");
    fixture.user.git(&moved, &["worktree", "repair"]);

    let shown = fixture.show("login");
    assert_eq!(shown["repositories"][0]["uncommitted"], 1, "{shown}");
}

/// The project's folder renamed to `work/moved` and its file edited, its copies not repaired yet;
/// `setup` is what its file says after its repositories.
fn moved(fixture: Fixture, setup: &str) -> Fixture {
    let moved = fixture.user.path("work/moved");
    std::fs::rename(&fixture.app, &moved).unwrap();
    let fixture = Fixture::over(fixture.user, moved, &["."]);
    fixture.set_up(setup);
    fixture
}

#[test]
fn a_workspace_of_a_moved_project_is_removed_once_its_copies_are_repaired() {
    let fixture = Fixture::new(User::new());
    // A link the setup made leads where the project was: it is no loss.
    let setup = "[[setup]]\nlink = \"shared.txt\"\n";
    fixture.set_up(setup);
    std::fs::write(fixture.app.join("shared.txt"), "shared\n").unwrap();
    let folder = fixture.create("login");
    let fixture = moved(fixture, setup);
    let (user, app) = (&fixture.user, &fixture.app);
    user.git(app, &["worktree", "repair"]);
    let shown = fixture.show("login");
    assert_eq!(shown["repositories"][0]["uncommitted"], 0, "{shown}");

    let removed = fixture.remove("login").unwrap();

    assert_eq!(removed["branches"][0]["deleted"], true, "{removed}");
    assert!(!folder.exists());
    assert_eq!(worktrees(&fixture), 1);
    let gone = user.call("workspace.show", json!({"project": "app", "name": "login"}));
    assert_eq!(gone.unwrap_err().0, "not-found");
}

#[test]
fn a_workspace_of_a_moved_project_not_repaired_is_kept_and_says_what_repairs_it() {
    let fixture = Fixture::new(User::new());
    let folder = fixture.create("login");
    let fixture = moved(fixture, "");

    let (code, why) = fixture.remove("login").unwrap_err();

    assert_eq!(code, "refused");
    let said = format!(
        "no longer leads to its project's repository, so git was not run there; `git worktree \
         repair`, run in {}, puts it back",
        fixture.app.display()
    );
    assert!(why.contains(&said), "{why}");
    assert!(folder.join("notes.txt").exists());
    assert_eq!(fixture.show("login")["name"], "login");
}

#[test]
fn a_workspace_of_a_moved_project_is_prepared_and_renamed_from_its_folder_of_now() {
    let fixture = Fixture::new(User::new());
    let setup = "[[setup]]\nlink = \"shared.txt\"\n";
    fixture.set_up(setup);
    let named = json!({"project": "app", "name": "login", "offline": true});
    let made = fixture.user.call("workspace.create", named).unwrap();
    fixture.until("login", "failed");
    let fixture = moved(fixture, setup);
    let (user, app) = (&fixture.user, &fixture.app);
    user.git(app, &["worktree", "repair"]);
    std::fs::write(app.join("shared.txt"), "shared\n").unwrap();

    let named = json!({"project": "app", "name": "login"});
    user.call("workspace.prepare", named).unwrap();
    fixture.until("login", "ready");
    let link = Path::new(made["folder"].as_str().unwrap()).join("shared.txt");
    assert_eq!(std::fs::read_link(link).unwrap(), app.join("shared.txt"));
    let renamed = json!({"project": "app", "name": "login", "branch": "fix/login"});
    let renamed = user.call("workspace.rename_branch", renamed).unwrap();
    assert_eq!(renamed["branch"], "fix/login", "{renamed}");

    // The link leads where the project is now: no loss either.
    fixture.remove("login").unwrap();
}

#[test]
fn a_workspace_of_a_project_given_another_checkout_is_removed_from_its_own() {
    let fixture = Fixture::new(User::new());
    let folder = fixture.create("login");
    let Fixture { user, app } = fixture;
    let other = user.path("work/other");
    repository(&user, &other);
    let fixture = Fixture::over(user, other, &["."]);

    fixture.remove("login").unwrap();

    assert!(!folder.exists());
    assert_eq!(worktrees(&Fixture { app, ..fixture }), 1);
}

#[test]
fn an_old_folder_on_a_disk_that_does_not_answer_holds_no_workspace_of_the_moved_project() {
    let user = User::new();
    let dead = user.path("work/app");
    let user = user
        .with_env("FLOTTILLE_TEST_HUNG_FOLDER", dead.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PINS_MS", "500");
    let fixture = Fixture::new(user);
    fixture.create("login");
    let lost = fixture.create("lost");
    let fixture = moved(fixture, "");
    fixture.user.git(&fixture.app, &["worktree", "repair"]);
    // One the folder of now does not answer for: the older one is asked.
    std::fs::write(lost.join(".git"), "nothing\n").unwrap();
    std::fs::create_dir(&dead).unwrap();
    let pipe = dead.join(".hangs");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());

    let (send, told) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let asked = scope.spawn(|| {
            let shown = fixture.show("lost");
            let refused = fixture.remove("lost");
            let project = fixture.user.call("project.show", json!({"name": "app"}));
            let removed = fixture.remove("login");
            let _ = send.send((shown, refused, project, removed));
        });
        let told = told.recv_timeout(Duration::from_secs(15));
        // It answers again, whatever was said: nothing is left waiting.
        let writer = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&pipe)
            .unwrap();
        std::fs::remove_file(&pipe).unwrap();
        drop(writer);
        let (shown, refused, project, removed) = told.expect("the old folder held the daemon");
        asked.join().unwrap();
        assert_eq!(shown["name"], "lost", "{shown}");
        let (_, why) = refused.unwrap_err();
        let advice = format!("`git worktree repair`, run in {}", fixture.app.display());
        assert!(why.contains(&advice), "{why}");
        assert_eq!(project.unwrap()["repositories"][0]["branch"], "main");
        removed.unwrap();
    });
}

#[test]
fn a_project_moved_off_a_disk_that_does_not_answer_has_its_workspaces_back() {
    let user = User::new();
    let dead = user.path("work/app");
    let user = user
        .with_env("FLOTTILLE_TEST_HUNG_FOLDER", dead.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PINS_MS", "500");
    let fixture = Fixture::new(user);
    fixture.create("login");
    let hang = |folder: &Path| {
        let pipe = folder.join(".hangs");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        pipe
    };
    hang(&dead);

    // The disk dies, and a call finds it so.
    let silent = fixture.show("login");
    let fixture = moved(fixture, "");
    std::fs::create_dir(&dead).unwrap();
    let pipes = [fixture.app.join(".hangs"), hang(&dead)];
    // Not repaired yet: what repairs it is said.
    let refused = fixture.remove("login");
    fixture.user.git(&fixture.app, &["worktree", "repair"]);
    let shown = fixture.show("login");
    // It answers again, whatever was said: nothing is left waiting.
    for pipe in pipes {
        let mut open = std::fs::OpenOptions::new();
        drop(open.read(true).write(true).open(pipe).unwrap());
    }

    let silent = &silent["repositories"][0];
    assert_eq!(silent["uncommitted"], Value::Null, "{silent}");
    let (_, why) = refused.unwrap_err();
    let advice = format!("`git worktree repair`, run in {}", fixture.app.display());
    assert!(why.contains(&advice), "{why}");
    assert_eq!(shown["repositories"][0]["uncommitted"], 0, "{shown}");
}

/// The project given another clone, which has a branch of the workspace's name, once the copy of
/// the workspace `login` was deleted by hand: the first checkout, and the project.
fn given_another_clone(fixture: Fixture) -> (PathBuf, Fixture) {
    std::fs::remove_dir_all(fixture.create("login")).unwrap();
    let Fixture { user, app } = fixture;
    let other = user.path("work/other");
    repository(&user, &other);
    user.git(&other, &["branch", "app/login"]);
    (app, Fixture::over(user, other, &["."]))
}

#[test]
fn a_branch_of_another_clone_is_kept_when_the_copy_was_deleted_by_hand() {
    let (app, fixture) = given_another_clone(Fixture::new(User::new()));

    let removed = fixture.remove("login").unwrap();

    assert_eq!(removed["branches"][0]["deleted"], true, "{removed}");
    let branches = |at: &Path| {
        fixture
            .user
            .git_output(at, &["branch", "--list", "app/login"])
    };
    assert_eq!(branches(&app), "");
    assert_ne!(branches(&fixture.app), "");
}

#[test]
fn a_branch_is_kept_when_no_checkout_says_the_copy_was_its_own() {
    let (app, fixture) = given_another_clone(Fixture::new(User::new()));
    fixture.user.git(&app, &["worktree", "prune"]);

    let removed = fixture.remove("login").unwrap();

    let fate = &removed["branches"][0];
    assert_eq!(fate["deleted"], false, "{removed}");
    let why = fate["why"].as_str().unwrap();
    assert!(why.starts_with("nothing says"), "{why}");
}

#[test]
fn a_workspace_of_a_repository_moved_and_one_cloned_again_is_removed_from_both() {
    let fixture = pair(User::new());
    let folder = fixture.create("login");
    let Fixture { user, app } = fixture;
    let moved = user.path("work/moved");
    std::fs::create_dir_all(moved.join("libs")).unwrap();
    std::fs::rename(app.join("libs/web"), moved.join("libs/web")).unwrap();
    user.git(&moved.join("libs/web"), &["worktree", "repair"]);
    repository(&user, &moved.join("libs/api"));
    let fixture = Fixture::over(user, moved.clone(), &["libs/web", "libs/api"]);

    let removed = fixture.remove("login").unwrap();

    assert!(!folder.exists());
    for branch in removed["branches"].as_array().unwrap() {
        assert_eq!(branch["deleted"], true, "{removed}");
    }
    for own in [moved.join("libs/web"), app.join("libs/api")] {
        let listed = fixture.user.git_output(&own, &["worktree", "list"]);
        assert_eq!(listed.lines().count(), 1, "{listed}");
    }
}

#[test]
fn a_repository_cloned_again_is_not_told_to_repair_what_it_does_not_know() {
    let fixture = Fixture::new(User::new());
    let folder = fixture.create("login");
    let Fixture { user, app } = fixture;
    std::fs::rename(&app, user.path("work/away")).unwrap();
    let other = user.path("work/other");
    repository(&user, &other);
    let fixture = Fixture::over(user, other, &["."]);

    let (_, why) = fixture.remove("login").unwrap_err();

    assert!(why.contains("does not know this copy"), "{why}");
    assert!(!why.contains("worktree repair"), "{why}");
    assert!(folder.exists());
    // What it says to do does let the workspace go.
    std::fs::rename(&folder, fixture.user.path("work/kept")).unwrap();
    fixture.remove("login").unwrap();
}

/// How many worktrees git lists for the project, its own checkout included.
fn worktrees(fixture: &Fixture) -> usize {
    let listed = fixture
        .user
        .git_output(&fixture.app, &["worktree", "list", "--porcelain"]);
    listed
        .lines()
        .filter(|line| line.starts_with("worktree "))
        .count()
}

#[test]
fn a_workspace_on_a_disk_that_does_not_answer_holds_no_other_git() {
    let user = User::new();
    let dead = user.path("work/app-work/dead");
    let user = user
        .with_env("FLOTTILLE_TEST_HUNG_FOLDER", dead.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PINS_MS", "500");
    let fixture = Fixture::new(user);
    fixture.create("dead");
    fixture.create("login");
    let pipe = dead.join(".hangs");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());

    let (send, told) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let asked = scope.spawn(|| {
            let login = fixture.show("login")["repositories"][0].clone();
            let project = fixture.user.call("project.show", json!({"name": "app"}));
            let dead = fixture.show("dead")["repositories"][0].clone();
            let _ = send.send((login, project.unwrap(), dead));
        });
        let told = told.recv_timeout(Duration::from_secs(15));
        // It answers again, whatever was said: nothing is left waiting.
        let writer = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&pipe)
            .unwrap();
        std::fs::remove_file(&pipe).unwrap();
        drop(writer);
        let (login, project, dead) = told.expect("one dead disk held the others");
        asked.join().unwrap();
        assert_eq!(login["uncommitted"], 0, "{login}");
        assert_eq!(project["repositories"][0]["branch"], "main", "{project}");
        assert_eq!(dead["uncommitted"], Value::Null, "{dead}");
    });
}

/// The project of [`Fixture`], its workspaces' folder made to never answer by [`goes_away`]: what
/// asks it is told after `wait` ms.
fn with_a_far_folder(wait: u64) -> Fixture {
    let user = User::new();
    let far = user.path("work/app-work");
    std::fs::create_dir_all(&far).unwrap();
    Fixture::new(
        user.with_env("FLOTTILLE_TEST_HUNG_FOLDER", far.to_str().unwrap())
            .with_env("FLOTTILLE_TEST_PINS_MS", &wait.to_string()),
    )
}

fn goes_away(user: &User) {
    let pipe = user.path("work/app-work/.hangs");
    let made = std::process::Command::new("mkfifo").arg(pipe).status();
    assert!(made.unwrap().success());
}

/// The folder answers again: what waited for it goes on.
fn comes_back(user: &User) {
    let pipe = user.path("work/app-work/.hangs");
    let mut open = std::fs::OpenOptions::new();
    let writer = open.read(true).write(true).open(&pipe).unwrap();
    std::fs::remove_file(&pipe).unwrap();
    drop(writer);
    std::thread::sleep(Duration::from_millis(500));
}

/// Sends `method`, without waiting for its answer.
fn send(user: &User, method: &str, params: Value) -> UnixStream {
    let mut stream = UnixStream::connect(user.path("runtime/flottille/daemon.sock")).unwrap();
    let request = json!({"id": "sent", "method": method, "params": params});
    stream.write_all(format!("{request}\n").as_bytes()).unwrap();
    stream
}

/// The answer that comes on `stream` within `wait`.
fn answer(stream: &UnixStream, wait: Duration) -> Option<Value> {
    stream.set_read_timeout(Some(wait)).unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

/// `method`, held by the workspaces' folder, lets the others be answered; its own answer.
fn held_by_the_far_folder(fixture: &Fixture, method: &str, params: Value) -> Value {
    let user = &fixture.user;
    goes_away(user);
    let held = send(user, method, params);
    std::thread::sleep(Duration::from_millis(300));
    for (other, params) in [
        ("daemon.status", json!({})),
        ("project.list", json!({})),
        ("workspace.list", json!({"project": "app"})),
    ] {
        let asked = send(user, other, params);
        let said = answer(&asked, Duration::from_millis(1500));
        let said = said.unwrap_or_else(|| panic!("{method} holds {other}"));
        assert!(said["error"].is_null(), "{other}: {said}");
    }
    let early = answer(&held, Duration::from_millis(10));
    assert!(early.is_none(), "{method} did not wait: {early:?}");
    let said = answer(&held, Duration::from_secs(20));
    let said = said.unwrap_or_else(|| panic!("{method} is never answered"));
    comes_back(user);
    said
}

/// The words of the refusal `said`.
fn why(said: &Value) -> &str {
    let why = said["error"]["message"].as_str();
    why.unwrap_or_else(|| panic!("{said}"))
}

#[test]
fn a_workspace_shown_from_a_folder_that_never_answers_holds_no_other_request() {
    let fixture = with_a_far_folder(6000);
    fixture.create("login");

    let login = json!({"project": "app", "name": "login"});
    let said = held_by_the_far_folder(&fixture, "workspace.show", login);

    let read = &said["result"]["repositories"][0];
    assert_eq!(read["uncommitted"], Value::Null, "{said}");
    // It answers again: it is read as before.
    let shown = fixture.show("login");
    assert_eq!(shown["repositories"][0]["uncommitted"], 0, "{shown}");
}

#[test]
fn a_removal_from_a_folder_that_never_answers_holds_no_other_request_and_touches_nothing() {
    let fixture = with_a_far_folder(6000);
    let folder = fixture.create("login");

    let login = json!({"project": "app", "name": "login"});
    let said = held_by_the_far_folder(&fixture, "workspace.remove", login);

    let why = why(&said);
    assert!(
        why.contains("nothing was touched") && why.contains("does not answer"),
        "{why}"
    );
    assert!(folder.join(".git").exists());
    fixture.remove("login").unwrap();
    assert!(!folder.exists());
}

#[test]
fn a_preparation_resumed_in_a_folder_that_never_answers_holds_no_other_request() {
    let fixture = with_a_far_folder(6000);
    fixture.create("login");

    let login = json!({"project": "app", "name": "login"});
    let said = held_by_the_far_folder(&fixture, "workspace.prepare", login.clone());

    assert!(why(&said).contains("does not answer"), "{said}");
    // Nothing holds the workspace any more.
    fixture.user.call("workspace.prepare", login).unwrap();
}

#[test]
fn a_branch_renamed_in_a_folder_that_never_answers_holds_no_other_request() {
    let fixture = with_a_far_folder(6000);
    fixture.create("login");

    let renamed = json!({"project": "app", "name": "login", "branch": "fix/login"});
    let said = held_by_the_far_folder(&fixture, "workspace.rename_branch", renamed);

    assert!(why(&said).contains("does not answer"), "{said}");
    assert_eq!(fixture.show("login")["branch"], "app/login");
}

#[test]
fn a_workspace_made_in_a_folder_that_never_answers_holds_no_other_request() {
    let fixture = with_a_far_folder(6000);
    fixture.user.status();

    let login = json!({"project": "app", "name": "login", "offline": true});
    let said = held_by_the_far_folder(&fixture, "workspace.create", login);

    assert!(why(&said).contains("does not answer"), "{said}");
    // Nothing was recorded: the name is free.
    fixture.create("login");
}

/// The creation is checked again once the folder answered, since the project may have gone.
#[test]
fn a_project_removed_while_a_creation_waits_for_its_folder_gets_no_workspace() {
    let fixture = with_a_far_folder(30_000);
    let user = &fixture.user;
    user.status();
    goes_away(user);
    let late = json!({"project": "app", "name": "late", "offline": true});
    let held = send(user, "workspace.create", late);
    std::thread::sleep(Duration::from_millis(500));

    user.call("project.remove", json!({"name": "app"})).unwrap();
    comes_back(user);

    let said = answer(&held, Duration::from_secs(20)).expect("the creation is answered");
    assert_eq!(said["error"]["code"], "not-found", "{said}");
    assert!(!user.path("work/app-work/late").exists());
}

#[test]
fn a_project_added_again_elsewhere_while_a_creation_waits_gets_no_workspace_of_the_other() {
    let fixture = with_a_far_folder(30_000);
    let user = &fixture.user;
    user.status();
    goes_away(user);
    let late = json!({"project": "app", "name": "late", "offline": true});
    let held = send(user, "workspace.create", late);
    std::thread::sleep(Duration::from_millis(500));

    user.call("project.remove", json!({"name": "app"})).unwrap();
    let other = user.path("work/other");
    repository(user, &other);
    user.call("project.add", json!({"folder": other, "name": "app"}))
        .unwrap();
    comes_back(user);

    let said = answer(&held, Duration::from_secs(20)).expect("the creation is answered");
    assert!(why(&said).contains("is another one now"), "{said}");
    let listed = user.call("workspace.list", json!({})).unwrap();
    assert_eq!(listed["workspaces"], json!([]), "{listed}");
}

#[test]
fn a_folder_that_cannot_be_read_is_named_and_an_empty_one_refuses_nothing() {
    // SAFETY: geteuid cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("skipped: root reads every folder");
        return;
    }
    let fixture = Fixture::new(User::new());
    let folder = fixture.create("login");
    let mode = |path: &Path, mode| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let closed = folder.join("cache/closed");
    std::fs::create_dir_all(&closed).unwrap();
    std::fs::write(closed.join("kept.txt"), "kept\n").unwrap();
    mode(&closed, 0o000);

    let (_, why) = fixture.remove("login").unwrap_err();

    assert!(
        why.contains(closed.to_str().unwrap()) && why.contains("change its owner or its mode"),
        "{why}"
    );
    mode(&closed, 0o700);
    std::fs::remove_file(closed.join("kept.txt")).unwrap();
    mode(&closed, 0o000);
    fixture.remove("login").unwrap();
    assert!(!folder.exists());
}

#[test]
fn the_daemon_s_git_runs_no_program_of_a_nested_repository() {
    let fixture = Fixture::new(User::new());
    let user = &fixture.user;
    let folder = fixture.create("login");
    let kit = folder.join("kit");
    repository(user, &kit);
    std::fs::write(kit.join(".gitattributes"), "*.txt filter=own\n").unwrap();
    user.git(&kit, &["add", "."]);
    user.git(&kit, &["commit", "--quiet", "-m", "attributes"]);
    user.git(&folder, &["add", "kit"]);
    let (filter, filtered) = fixture.program("filter", "cat");
    let (monitor, monitored) = fixture.program("monitor", "exit 1");
    for (key, program) in [("filter.own.clean", &filter), ("core.fsmonitor", &monitor)] {
        user.git(&kit, &["config", key, program.to_str().unwrap()]);
    }
    // Written again, the same: git has to read it.
    let rewritten = || std::fs::write(kit.join("a.txt"), "a\n").unwrap();
    rewritten();
    user.git(&folder, &["status", "--porcelain"]);
    assert!(ran(&filtered) && ran(&monitored), "git runs them both");
    for file in [&filtered, &monitored] {
        std::fs::write(file, "").unwrap();
    }
    rewritten();

    fixture.show("login");
    let (_, why) = fixture.remove("login").unwrap_err();

    assert!(!ran(&filtered), "the filter ran");
    assert!(!ran(&monitored), "the monitor ran");
    assert!(why.contains(&format!("kit/ {NESTED}")), "{why}");
}

/// The library `kit`, pushed to a remote of its own: where that is.
fn pushed_kit(user: &User) -> String {
    let (kit, remote) = (user.path("elsewhere/kit"), user.path("remotes/kit.git"));
    repository(user, &kit);
    std::fs::write(kit.join(".gitignore"), "build/\n").unwrap();
    user.git(&kit, &["add", "."]);
    user.git(&kit, &["commit", "--quiet", "-m", "ignore"]);
    let remote = remote.to_str().unwrap().to_owned();
    user.git(&kit, &["clone", "--quiet", "--bare", ".", &remote]);
    remote
}

/// A project that links `kit` at `vendor/kit`, and its workspace `login`, where it is checked out.
fn with_a_submodule() -> (Fixture, PathBuf) {
    let fixture = Fixture::new(User::new());
    let user = &fixture.user;
    let remote = pushed_kit(user);
    let allowed = ["-c", "protocol.file.allow=always", "submodule"];
    let add = [&allowed[..], &["--quiet", "add", &remote, "vendor/kit"]].concat();
    user.git(&fixture.app, &add);
    user.git(&fixture.app, &["commit", "--quiet", "-m", "link the kit"]);
    let folder = fixture.create("login");
    let update = [&allowed[..], &["--quiet", "update", "--init", "vendor/kit"]].concat();
    user.git(&folder, &update);
    assert!(folder.join("vendor/kit/a.txt").exists());
    (fixture, folder)
}

/// A workspace `login`, and the clone of `kit` it ignores.
fn with_an_ignored_clone(user: User) -> (Fixture, PathBuf, PathBuf) {
    let fixture = Fixture::new(user);
    let remote = pushed_kit(&fixture.user);
    let folder = fixture.create("login");
    let kit = folder.join("cache/kit");
    let clone = ["clone", "--quiet", &remote, "cache/kit"];
    fixture.user.git(&folder, &clone);
    (fixture, folder, kit)
}

/// What the refused removal of `login` says would be lost.
fn lost(fixture: &Fixture) -> Vec<String> {
    let (_, why) = fixture.remove("login").unwrap_err();
    let (_, said) = why.split_once("nothing was touched: ").unwrap();
    said.split("; ").map(str::to_owned).collect()
}

/// The short hash of `of` in the repository `at`.
fn short(user: &User, at: &Path, of: &str) -> String {
    let said = user.git_output(at, &["rev-parse", "--short", of]);
    said.trim().to_owned()
}

#[test]
fn a_clean_submodule_on_a_pushed_commit_is_removed_without_asking() {
    let (fixture, folder) = with_a_submodule();
    // Ignored by the kit itself: no loss, as for the project's own.
    std::fs::create_dir(folder.join("vendor/kit/build")).unwrap();
    std::fs::write(folder.join("vendor/kit/build/out"), "built\n").unwrap();

    fixture.remove("login").unwrap();

    assert!(!folder.exists());
    assert_eq!(worktrees(&fixture), 1);
}

#[test]
fn an_ignored_clone_with_nothing_of_its_own_is_removed_without_asking() {
    let (fixture, folder, kit) = with_an_ignored_clone(User::new());
    let user = &fixture.user;
    let url = format!("file://{}", user.path("remotes/kit.git").display());
    // One of its last commit alone, one in the other, and one the project does not ignore.
    let shallow = ["clone", "--quiet", "--depth", "1", &url, "cache/shallow"];
    user.git(&folder, &shallow);
    user.git(&kit, &["clone", "--quiet", &url, "build/kit"]);
    user.git(&folder, &["clone", "--quiet", &url, "kit"]);

    fixture.remove("login").unwrap();

    assert!(!folder.exists());
    assert_eq!(worktrees(&fixture), 1);
}

#[test]
fn a_commit_made_in_a_nested_repository_is_named() {
    let (fixture, folder) = with_a_submodule();
    let user = &fixture.user;
    let kit = folder.join("vendor/kit");
    user.git(&kit, &["commit", "--quiet", "--allow-empty", "-m", "mine"]);
    let mine = short(user, &kit, "HEAD");
    let linked = "vendor/kit holds work that is not committed".to_owned();

    let said = format!("vendor/kit/ has commits on no remote (1 commit): {mine} mine");
    assert_eq!(lost(&fixture), [said, linked.clone()]);

    // On a branch that is not checked out, and under a tag alone.
    user.git(&kit, &["checkout", "--quiet", "-b", "side"]);
    user.git(&kit, &["checkout", "--quiet", "--detach", "origin/main"]);
    user.git(&kit, &["commit", "--quiet", "--allow-empty", "-m", "kept"]);
    let kept = short(user, &kit, "HEAD");
    user.git(&kit, &["tag", "kept"]);
    user.git(&kit, &["checkout", "--quiet", "--detach", "origin/main"]);
    let said = lost(&fixture);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].starts_with("vendor/kit/ has commits on no remote (2 commits): ")
            && said[0].contains(&format!("{mine} mine"))
            && said[0].contains(&format!("{kept} kept")),
        "{said:?}"
    );

    // Pushed, they are safe: only what the project links is left to commit.
    user.git(
        &kit,
        &["push", "--quiet", "origin", "side", "kept:refs/heads/kept"],
    );
    user.git(&kit, &["checkout", "--quiet", "side"]);
    assert_eq!(lost(&fixture), [linked]);
    assert!(kit.exists());
}

#[test]
fn a_commit_left_in_the_log_of_a_nested_repository_is_named() {
    let (fixture, folder) = with_a_submodule();
    let user = &fixture.user;
    let kit = folder.join("vendor/kit");
    user.git(&kit, &["commit", "--quiet", "--allow-empty", "-m", "mine"]);
    let mine = short(user, &kit, "HEAD");
    let update = [
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "--quiet",
        "update",
    ];
    user.git(&folder, &[&update[..], &["vendor/kit"]].concat());
    assert_ne!(short(user, &kit, "HEAD"), mine);

    let said = format!("vendor/kit/ has commits on no remote (1 commit): {mine} mine");
    assert_eq!(lost(&fixture), [said]);

    // One a branch alone was on.
    user.git(&kit, &["reflog", "expire", "--expire=now", "HEAD"]);
    user.git(&kit, &["branch", "side", &mine]);
    user.git(&kit, &["branch", "--force", "side", "origin/main"]);
    let said = format!("vendor/kit/ has commits on no remote (1 commit): {mine} mine");
    assert_eq!(lost(&fixture), [said]);

    // Deleted by git since, it is lost already.
    let whole = user.git_output(&kit, &["rev-parse", &mine]);
    let (folder, file) = whole.trim().split_at(2);
    std::fs::remove_file(kit_objects(user, &kit).join(folder).join(file)).unwrap();
    fixture.remove("login").unwrap();
}

/// Where the objects of the repository at `at` are.
fn kit_objects(user: &User, at: &Path) -> PathBuf {
    let git = user.git_output(at, &["rev-parse", "--absolute-git-dir"]);
    Path::new(git.trim()).join("objects")
}

#[test]
fn a_nested_repository_in_the_middle_of_an_operation_still_asks() {
    let whole = [format!("cache/kit/ {NESTED}")];
    let (fixture, _, kit) = with_an_ignored_clone(User::new());
    let user = &fixture.user;
    let head = user.git_output(&kit, &["rev-parse", "HEAD"]);
    for operation in ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD"] {
        let file = kit.join(".git").join(operation);
        std::fs::write(&file, &head).unwrap();
        assert_eq!(lost(&fixture), whole, "{operation}");
        std::fs::remove_file(file).unwrap();
    }

    // Stopped at an edit, with the work it set aside.
    std::fs::write(kit.join("a.txt"), "mine\n").unwrap();
    let editor = "sequence.editor=sed -i s/^pick/edit/";
    let rebase = [
        "-c",
        editor,
        "rebase",
        "--quiet",
        "-i",
        "--autostash",
        "HEAD~1",
    ];
    user.git(&kit, &rebase);
    assert!(kit.join(".git/rebase-merge/autostash").exists());
    assert_eq!(std::fs::read_to_string(kit.join("a.txt")).unwrap(), "a\n");

    assert_eq!(lost(&fixture), whole);
}

#[test]
fn a_nested_repository_whose_remote_goes_too_still_asks() {
    let whole = [format!("cache/copy/ {NESTED}")];
    let (fixture, folder, kit) = with_an_ignored_clone(User::new());
    let user = &fixture.user;
    user.git(
        &folder,
        &["clone", "--quiet", kit.to_str().unwrap(), "cache/copy"],
    );
    let copy = folder.join("cache/copy");
    let gone = user.path("elsewhere/gone");
    let at = |address: &str| {
        user.git(&copy, &["remote", "set-url", "origin", address]);
    };

    // In the workspace, as each address says it, then nowhere.
    assert_eq!(lost(&fixture), whole);
    for address in [
        "../kit",
        &format!("file://{}", kit.display()),
        gone.to_str().unwrap(),
    ] {
        at(address);
        assert_eq!(lost(&fixture), whole, "{address}");
    }
    // Rewritten to it.
    at("away:kit");
    let rewritten = format!("url.{}/.insteadOf", folder.join("cache").display());
    user.git(&copy, &["config", &rewritten, "away:"]);
    assert_eq!(lost(&fixture), whole);
    user.git(&copy, &["config", "--unset", &rewritten]);

    // On another machine, or elsewhere on this one, it stays.
    at("git@example.invalid:acme/kit.git");
    let push = user.path("remotes/kit");
    let push = [
        "remote",
        "set-url",
        "--push",
        "origin",
        push.to_str().unwrap(),
    ];
    user.git(&copy, &push);
    fixture.remove("login").unwrap();
}

#[test]
fn a_changed_file_of_a_nested_repository_is_named() {
    let (fixture, folder, kit) = with_an_ignored_clone(User::new());
    let user = &fixture.user;
    // Hidden from git by the repository's own index.
    user.git(&kit, &["update-index", "--assume-unchanged", "a.txt"]);
    std::fs::write(kit.join("a.txt"), "b\n").unwrap();
    // Staged, and gone from the folder.
    std::fs::write(kit.join("staged.txt"), "staged\n").unwrap();
    user.git(&kit, &["add", "staged.txt"]);
    std::fs::remove_file(kit.join("staged.txt")).unwrap();
    std::fs::write(kit.join("new.txt"), "new\n").unwrap();
    std::fs::write(folder.join("notes.txt"), "changed\n").unwrap();

    let mut said = lost(&fixture);

    said.sort();
    let names = [
        "cache/kit/a.txt",
        "cache/kit/new.txt",
        "cache/kit/staged.txt",
        "notes.txt",
    ];
    let named = names.map(|name| format!("{name} holds work that is not committed"));
    assert_eq!(said, named);
}

#[test]
fn a_stash_of_a_nested_repository_is_named() {
    let (fixture, _, kit) = with_an_ignored_clone(User::new());
    let user = &fixture.user;
    for name in ["first", "second"] {
        std::fs::write(kit.join("a.txt"), name).unwrap();
        user.git(&kit, &["stash", "push", "--quiet", "-m", name]);
    }
    let (first, second) = (
        short(user, &kit, "stash@{1}"),
        short(user, &kit, "stash@{0}"),
    );

    let said = format!(
        "cache/kit/ has commits on no remote (2 commits): {second} On main: second, {first} On \
         main: first"
    );
    assert_eq!(lost(&fixture), [said]);
}

#[test]
fn what_a_repository_in_a_nested_repository_holds_is_named() {
    let (fixture, folder, kit) = with_an_ignored_clone(User::new());
    let user = &fixture.user;
    let remote = user.path("remotes/kit.git");
    let clone = ["clone", "--quiet", remote.to_str().unwrap(), "build/kit"];
    user.git(&kit, &clone);
    let inner = kit.join("build/kit");
    user.git(
        &inner,
        &["commit", "--quiet", "--allow-empty", "-m", "mine"],
    );
    let mine = short(user, &inner, "HEAD");
    repository(user, &kit.join("own"));

    assert_eq!(
        lost(&fixture),
        [
            format!("cache/kit/build/kit/ has commits on no remote (1 commit): {mine} mine"),
            format!("cache/kit/own/ {NESTED}"),
        ]
    );
    assert!(folder.exists());
}

#[test]
fn a_submodule_taken_out_of_the_files_is_named() {
    let (fixture, folder) = with_a_submodule();
    let user = &fixture.user;
    user.git(&folder, &["submodule", "--quiet", "deinit", "vendor/kit"]);

    assert_eq!(lost(&fixture), [format!("vendor/kit/ {NESTED}")]);
}

#[test]
fn a_nested_repository_s_settings_run_nothing() {
    let (fixture, _, kit) = with_an_ignored_clone(User::new());
    let user = &fixture.user;
    std::fs::write(kit.join(".gitattributes"), "*.txt filter=own diff=own\n").unwrap();
    let (filter, filtered) = fixture.program("filter", "cat");
    let (monitor, monitored) = fixture.program("monitor", "exit 1");
    let (hook, hooked) = fixture.program("hooks/post-index-change", "exit 0");
    let (borrow, borrowed) = fixture.program("borrow", "exit 0");
    let (other, others) = fixture.program("other", "cat");
    let hooks = hook.parent().unwrap().to_str().unwrap();
    for (key, value) in [
        ("filter.own.clean", filter.to_str().unwrap()),
        ("filter.own.required", "true"),
        ("diff.own.textconv", other.to_str().unwrap()),
        ("core.pager", other.to_str().unwrap()),
        ("core.fsmonitor", monitor.to_str().unwrap()),
        ("core.hooksPath", hooks),
        ("core.alternateRefsCommand", borrow.to_str().unwrap()),
    ] {
        user.git(&kit, &["config", key, value]);
    }
    let programs = [&filtered, &monitored, &hooked, &borrowed, &others];
    let rewritten = || std::fs::write(kit.join("a.txt"), "a\n").unwrap();
    rewritten();
    user.git(&kit, &["status", "--porcelain"]);
    for file in [&filtered, &monitored, &hooked] {
        assert!(ran(file), "git runs {}", file.display());
    }
    for file in programs {
        std::fs::write(file, "").unwrap();
    }
    rewritten();

    let said = lost(&fixture);
    let alternates = kit.join(".git/objects/info/alternates");
    let elsewhere = fixture.app.join(".git/objects");
    std::fs::write(alternates, format!("{}\n", elsewhere.display())).unwrap();
    let borrowing = lost(&fixture);

    for file in programs {
        assert!(!ran(file), "{} ran", file.display());
    }
    // It was read all the same.
    let attributes = "cache/kit/.gitattributes holds work that is not committed";
    assert_eq!(said, [attributes]);
    assert_eq!(borrowing, [format!("cache/kit/ {NESTED}")]);
}

#[test]
fn a_nested_repository_that_cannot_be_read_still_asks() {
    let whole = [format!("cache/kit/ {NESTED}")];
    let (fixture, _, kit) = with_an_ignored_clone(User::new());
    let user = &fixture.user;
    let git = kit.join(".git");

    // Its commit is gone.
    let head = std::fs::read_to_string(git.join("refs/heads/main")).unwrap();
    std::fs::write(git.join("refs/heads/main"), "0123456789".repeat(4) + "\n").unwrap();
    assert_eq!(lost(&fixture), whole);
    // A branch that is no commit.
    std::fs::write(git.join("refs/heads/main"), "nothing\n").unwrap();
    assert_eq!(lost(&fixture), whole);
    std::fs::write(git.join("refs/heads/main"), head).unwrap();
    // Another copy is made of it, elsewhere.
    let copy = user.path("elsewhere/copy");
    let add = ["worktree", "add", "--quiet", copy.to_str().unwrap()];
    user.git(&kit, &add);
    assert_eq!(lost(&fixture), whole);
    user.git(&kit, &["worktree", "remove", copy.to_str().unwrap()]);
    user.git(&kit, &["branch", "--quiet", "-D", "copy"]);
    // Its git folder is elsewhere.
    let away = user.path("elsewhere/kit.git");
    std::fs::rename(&git, &away).unwrap();
    std::fs::write(&git, format!("gitdir: {}\n", away.display())).unwrap();
    assert_eq!(lost(&fixture), whole);

    std::fs::remove_file(&git).unwrap();
    std::fs::rename(&away, &git).unwrap();
    fixture.remove("login").unwrap();
}

#[test]
fn a_nested_repository_too_large_to_be_read_in_time_still_asks() {
    let user = User::new().with_env("FLOTTILLE_TEST_NESTED_MS", "0");
    let (fixture, _, _) = with_an_ignored_clone(user);

    assert_eq!(lost(&fixture), [format!("cache/kit/ {NESTED}")]);
}

#[test]
fn a_workspace_whose_git_leads_elsewhere_is_said_and_no_git_runs_in_it() {
    let fixture = Fixture::new(User::new());
    let user = &fixture.user;
    let folder = fixture.create("login");
    let other = user.path("elsewhere/other");
    repository(user, &other);
    std::fs::write(other.join(".gitattributes"), "*.txt filter=own\n").unwrap();
    user.git(&other, &["add", "."]);
    user.git(&other, &["commit", "--quiet", "-m", "attributes"]);
    // A commit whose signature git would have checked.
    let raw = user.git_output(&other, &["cat-file", "commit", "HEAD"]);
    let (head, message) = raw.split_once("\n\n").unwrap();
    let signed = user.path("signed");
    std::fs::write(
        &signed,
        format!(
            "{head}\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n aaaa\n -----END PGP \
             SIGNATURE-----\n\n{message}"
        ),
    )
    .unwrap();
    let signed = user.git_output(
        &other,
        &[
            "hash-object",
            "-t",
            "commit",
            "-w",
            signed.to_str().unwrap(),
        ],
    );
    user.git(&other, &["update-ref", "HEAD", signed.trim()]);
    let (filter, filtered) = fixture.program("filter", "cat");
    let (signer, checked) = fixture.program("signer", "exit 1");
    for (key, value) in [
        ("filter.own.clean", filter.to_str().unwrap()),
        ("log.showSignature", "true"),
        ("gpg.program", signer.to_str().unwrap()),
    ] {
        user.git(&other, &["config", key, value]);
    }
    let link = folder.join(".git");
    let own = std::fs::read_to_string(&link).unwrap();
    std::fs::write(&link, format!("gitdir: {}\n", other.join(".git").display())).unwrap();
    std::fs::write(folder.join("a.txt"), "a\n").unwrap();
    std::fs::write(folder.join(".gitattributes"), "*.txt filter=own\n").unwrap();
    user.git(&folder, &["status", "--porcelain"]);
    user.git(&folder, &["log", "-1"]);
    assert!(ran(&filtered) && ran(&checked), "git runs them both");
    for file in [&filtered, &checked] {
        std::fs::write(file, "").unwrap();
    }
    std::fs::write(folder.join("a.txt"), "a\n").unwrap();

    let shown = fixture.show("login");
    let (_, why) = fixture.remove("login").unwrap_err();

    assert!(!ran(&checked), "the signing program ran");
    assert!(!ran(&filtered), "the filter ran");
    assert_eq!(shown["repositories"][0]["uncommitted"], Value::Null);
    assert!(why.contains("no longer leads to its project"), "{why}");
    assert!(folder.exists());

    // Led back, it is read again.
    std::fs::write(&link, own).unwrap();
    let shown = fixture.show("login");
    assert_eq!(shown["repositories"][0]["uncommitted"], 2, "{shown}");
}

#[test]
fn a_filter_of_the_project_still_runs_and_gets_no_secret_of_the_daemon() {
    let user = User::new()
        .with_env("GH_TOKEN", "gho_invented0token0for0tests")
        .with_env("ACME_API_KEY", "invented-key");
    let fixture = Fixture::new(user);
    let user = &fixture.user;
    std::fs::write(fixture.app.join(".gitattributes"), "*.txt filter=own\n").unwrap();
    user.git(&fixture.app, &["add", ".gitattributes"]);
    user.git(&fixture.app, &["commit", "--quiet", "-m", "attributes"]);
    let (filter, filtered) = fixture.program("filter", "cat");
    user.git(
        &fixture.app,
        &["config", "filter.own.clean", filter.to_str().unwrap()],
    );
    let folder = fixture.create("login");
    std::fs::write(folder.join("notes.txt"), "notes\n").unwrap();

    let shown = fixture.show("login");

    assert_eq!(shown["repositories"][0]["uncommitted"], 0, "{shown}");
    let given = std::fs::read_to_string(&filtered).unwrap();
    assert!(given.contains("\nHOME="), "{given}");
    for secret in ["GH_TOKEN", "ACME_API_KEY", "DBUS_SESSION_BUS_ADDRESS"] {
        assert!(!given.contains(secret), "{secret} was given");
    }
}

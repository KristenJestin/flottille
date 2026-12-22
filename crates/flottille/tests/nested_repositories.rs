//! The repositories standing in a workspace (`docs/workspaces.md`, "What a removal says it would
//! lose") and what the daemon's own git takes from what a workspace holds (`docs/vault.md`, "The
//! daemon's own git is walled like a run's"): over throwaway repositories, each program first seen
//! run by the user's own git.

use crate::common;

use std::os::unix::fs::PermissionsExt;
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
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let shown = self.show(name);
            match shown["state"].as_str() {
                Some("ready") => break,
                Some("preparing") => {}
                _ => panic!("{shown}"),
            }
            assert!(Instant::now() < deadline, "still preparing: {shown}");
            std::thread::sleep(Duration::from_millis(50));
        }
        PathBuf::from(made["folder"].as_str().unwrap())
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
            // On the commit the project links: git says nothing of it.
            "linked" => user.git(
                &folder,
                &[
                    "clone",
                    "--quiet",
                    fixture.app.join("linked").to_str().unwrap(),
                    "linked",
                ],
            ),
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

#[test]
fn a_repository_beside_the_copies_of_a_workspace_is_named_whole() {
    let user = User::new();
    let folder = user.path("work/pair");
    for name in ["web", "api"] {
        repository(&user, &folder.join(name));
    }
    let fixture = Fixture::over(user, folder, &["web", "api"]);
    let workspace = fixture.create("login");
    repository(&fixture.user, &workspace.join("other"));

    let (_, why) = fixture.remove("login").unwrap_err();

    assert!(why.ends_with(&format!(": other/ {NESTED}")), "{why}");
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

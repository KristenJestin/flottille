//! The scenarios of workspaces, asked of the daemon over its socket, with throwaway repositories,
//! local bare remotes and temporary XDG folders.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// A project folder `work/app` holding `web`, `api` and `lib`, each pushed to its own bare remote
/// under `remotes/`. `web` and `api` have a `develop` branch, `lib` only `main`; every base rule is
/// `[develop, main]`. When `root` is set, the folder is a repository too, ignoring the others.
struct Fixture {
    user: User,
    folder: PathBuf,
}

const REPOSITORIES: [(&str, bool); 3] = [("web", true), ("api", true), ("lib", false)];

impl Fixture {
    fn new(root: bool) -> Fixture {
        Fixture::of(User::new(), root)
    }

    fn of(user: User, root: bool) -> Fixture {
        let folder = user.path("work/app");
        std::fs::create_dir_all(&folder).unwrap();
        if root {
            user.git_init(&folder);
            std::fs::write(folder.join(".gitignore"), "/web/\n/api/\n/lib/\n").unwrap();
            std::fs::write(folder.join("README.md"), "the root\n").unwrap();
            user.git(&folder, &["add", "."]);
            user.git(&folder, &["commit", "--quiet", "-m", "root"]);
            fixture_remote(&user, &folder, "root");
        }
        for (name, develop) in REPOSITORIES {
            let repository = folder.join(name);
            user.git_init(&repository);
            std::fs::write(repository.join(".gitignore"), ".env*\n").unwrap();
            std::fs::write(repository.join("README.md"), format!("{name}\n")).unwrap();
            user.git(&repository, &["add", "."]);
            user.git(&repository, &["commit", "--quiet", "-m", "start"]);
            fixture_remote(&user, &repository, name);
            if develop {
                user.git(&repository, &["checkout", "--quiet", "-b", "develop"]);
                std::fs::write(repository.join("DEVELOP.md"), "on develop\n").unwrap();
                user.git(&repository, &["add", "."]);
                user.git(&repository, &["commit", "--quiet", "-m", "on develop"]);
                user.git(&repository, &["push", "--quiet", "origin", "develop"]);
                user.git(&repository, &["checkout", "--quiet", "main"]);
            }
        }
        Fixture { user, folder }
    }

    /// Writes `projects/app.toml`: the repositories (with the root one first when there is one),
    /// then `rest` (variables, setup…).
    fn configure(&self, rest: &str) {
        let mut text = format!(
            "folder = \"{}\"\nworkspaces_root = \"{}\"\n",
            self.folder.display(),
            self.root().display()
        );
        if self.folder.join(".git").exists() {
            text.push_str("[[repositories]]\npath = \".\"\n");
        }
        for (name, _) in REPOSITORIES {
            text.push_str(&format!(
                "[[repositories]]\npath = \"{name}\"\nbase = [\"develop\", \"main\"]\n"
            ));
        }
        text.push_str(rest);
        self.user.write_project_file("app", &text);
    }

    /// `configure("")` with `branch_prefix = ""`, which is a key of the file's top.
    fn configure_without_branch_prefix(&self) {
        self.configure("");
        let file = self.user.project_file("app");
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(file, format!("branch_prefix = \"\"\n{text}")).unwrap();
    }

    fn root(&self) -> PathBuf {
        self.user.path("work/app-work")
    }

    fn workspace(&self, name: &str) -> PathBuf {
        self.root().join(name)
    }

    fn remote(&self, name: &str) -> PathBuf {
        self.user.path(&format!("remotes/{name}.git"))
    }

    /// A folder for the scripts the run steps call, outside every repository.
    fn script(&self, name: &str, text: &str) -> PathBuf {
        let path = self.user.path(&format!("tools/{name}"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn create(&self, params: Value) -> Result<Value, (String, String)> {
        let mut asked = json!({"project": "app", "name": "login"});
        asked
            .as_object_mut()
            .unwrap()
            .extend(params.as_object().unwrap().clone());
        self.user.call("workspace.create", asked)
    }

    fn show(&self, name: &str) -> Result<Value, (String, String)> {
        self.user
            .call("workspace.show", json!({"project": "app", "name": name}))
    }

    /// The workspace once its preparation stopped, ready or failed.
    fn settled(&self, name: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let workspace = self.show(name).unwrap();
            if workspace["state"] != "preparing" {
                return workspace;
            }
            assert!(Instant::now() < deadline, "still preparing: {workspace}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn remove(&self, name: &str) -> Result<Value, (String, String)> {
        self.user
            .call("workspace.remove", json!({"project": "app", "name": name}))
    }

    fn git(&self, dir: &Path, args: &[&str]) -> String {
        self.user.git_output(dir, args).trim().to_owned()
    }
}

/// Pushes `repository`'s `main` to a new bare remote `remotes/<name>.git`, as `origin`.
fn fixture_remote(user: &User, repository: &Path, name: &str) {
    let remote = user.path(&format!("remotes/{name}.git"));
    std::fs::create_dir_all(&remote).unwrap();
    user.git(&remote, &["init", "--quiet", "--bare"]);
    user.git(
        repository,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    user.git(repository, &["push", "--quiet", "origin", "main"]);
}

fn step_states(workspace: &Value) -> Vec<String> {
    workspace["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            format!(
                "{} {}",
                step["kind"].as_str().unwrap(),
                step["state"].as_str().unwrap()
            )
        })
        .collect()
}

#[test]
fn a_shown_workspace_counts_the_lines_added_and_removed_in_each_repository() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    let web = fixture.workspace("login").join("web");
    let lib = fixture.workspace("login").join("lib");
    // Committed on the workspace's branch, changed and not committed, and new and not tracked.
    std::fs::remove_file(web.join("DEVELOP.md")).unwrap();
    fixture.git(&web, &["commit", "--quiet", "-am", "drop develop's note"]);
    std::fs::write(web.join("README.md"), "web\nmore\nlines\n").unwrap();
    std::fs::write(web.join("NOTES.md"), "one\ntwo\nthree").unwrap();
    std::fs::write(web.join(".env"), "IGNORED=1\nIGNORED=2\n").unwrap();
    std::fs::remove_file(lib.join("README.md")).unwrap();

    let shown = fixture.show("login").unwrap();

    let changes: Vec<(&str, &Value)> = shown["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|repository| (repository["path"].as_str().unwrap(), &repository["changes"]))
        .collect();
    assert_eq!(
        changes,
        [
            ("web", &json!({"added": 5, "removed": 1, "capped": false})),
            ("api", &json!({"added": 0, "removed": 0, "capped": false})),
            ("lib", &json!({"added": 0, "removed": 1, "capped": false})),
        ],
        "against the base, committed or not, new files counted, ignored ones not"
    );
    let listed = fixture.user.call("workspace.list", json!({})).unwrap();
    assert!(
        listed["workspaces"][0]["repositories"][0]
            .get("changes")
            .is_none(),
        "a listing runs no git"
    );
}

#[test]
fn a_shown_workspace_says_when_its_preparation_ended() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");

    let shown = fixture.show("login").unwrap();

    let watch = fixture.user.watch(&["--after", "0"]);
    let ready = loop {
        let event = watch.next_event();
        if event["name"] == "workspace.ready" {
            break event;
        }
    };
    assert_eq!(shown["ready_at"], ready["at"], "when it was ready");
    assert!(shown["ready_at"].as_u64().unwrap() >= shown["created_at"].as_u64().unwrap());
    let listed = fixture.user.call("workspace.list", json!({})).unwrap();
    assert!(
        listed["workspaces"][0].get("ready_at").is_none(),
        "the listing reads no events"
    );
}

#[test]
fn a_workspace_never_prepared_has_no_end_of_preparation() {
    let fixture = Fixture::new(false);
    let script = fixture.script("fail.sh", "exit 3\n");
    fixture.configure(&format!("[[setup]]\nrun = \"sh {}\"\n", script.display()));
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "failed");

    assert_eq!(fixture.show("login").unwrap()["ready_at"], json!(null));
}

#[test]
fn showing_a_workspace_does_not_write_its_index() {
    use std::os::unix::fs::MetadataExt as _;
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    let web = fixture.workspace("login").join("web");
    let index = web.join(fixture.git(&web, &["rev-parse", "--git-path", "index"]));
    let before = std::fs::metadata(&index).unwrap();
    // The same content, a newer time: a refreshing git rewrites the index for it.
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(web.join("README.md"), "web\n").unwrap();

    fixture.show("login").unwrap();

    let after = std::fs::metadata(&index).unwrap();
    assert_eq!(
        (after.ino(), after.mtime(), after.mtime_nsec()),
        (before.ino(), before.mtime(), before.mtime_nsec()),
        "an agent's own git add or commit could fail on the index being rewritten"
    );
}

#[test]
fn the_new_files_of_a_workspace_are_read_without_following_links_up_to_a_limit() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    let web = fixture.workspace("login").join("web");
    let api = fixture.workspace("login").join("api");
    let outside = fixture.user.path("outside.txt");
    std::fs::write(&outside, "far\naway\n").unwrap();
    std::os::unix::fs::symlink(&outside, web.join("LINK.md")).unwrap();
    let fifo = web.join("pipe");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(web.join("NOTES.md"), "one\ntwo\n").unwrap();
    // More new files than are read: the count says it stopped.
    let many = api.join("generated");
    std::fs::create_dir_all(&many).unwrap();
    for at in 0..1001 {
        std::fs::write(many.join(format!("{at}.txt")), "x\n").unwrap();
    }

    let shown = fixture.show("login").unwrap();

    assert_eq!(
        shown["repositories"][0]["changes"],
        json!({"added": 2, "removed": 0, "capped": false}),
        "a link and a pipe count no line, and the pipe is not waited on"
    );
    assert_eq!(
        shown["repositories"][1]["changes"],
        json!({"added": 1000, "removed": 0, "capped": true})
    );
}

#[test]
fn a_workspace_over_three_repositories_takes_develop_where_it_exists_and_main_elsewhere() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    // Someone pushed to `web`'s develop since the main checkout last fetched: the base must be it.
    let other = fixture.user.path("other-web");
    fixture.user.git(
        fixture.user.path("").as_path(),
        &[
            "clone",
            "--quiet",
            "--branch",
            "develop",
            fixture.remote("web").to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    std::fs::write(other.join("NEW.md"), "new\n").unwrap();
    fixture.user.git(&other, &["add", "."]);
    fixture
        .user
        .git(&other, &["commit", "--quiet", "-m", "pushed by someone"]);
    fixture
        .user
        .git(&other, &["push", "--quiet", "origin", "develop"]);
    let pushed = fixture.git(&other, &["rev-parse", "HEAD"]);

    let created = fixture.create(json!({})).unwrap();

    assert_eq!(created["branch"], "app/login");
    assert_eq!(
        created["folder"],
        fixture.workspace("login").to_str().unwrap()
    );
    let bases: Vec<_> = created["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            format!(
                "{} {}",
                r["path"].as_str().unwrap(),
                r["base"]["branch"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(bases, ["web develop", "api develop", "lib main"]);
    assert_eq!(created["repositories"][0]["base"]["commit"], pushed);
    assert_eq!(created["repositories"][0]["base"]["fetched_now"], true);
    let workspace = fixture.settled("login");
    assert_eq!(workspace["state"], "ready");
    for (name, develop) in REPOSITORIES {
        let worktree = fixture.workspace("login").join(name);
        assert_eq!(
            fixture.git(&worktree, &["branch", "--show-current"]),
            "app/login"
        );
        let base = if develop {
            "origin/develop"
        } else {
            "origin/main"
        };
        let main = fixture.folder.join(name);
        assert_eq!(
            fixture.git(&worktree, &["rev-parse", "HEAD"]),
            fixture.git(&main, &["rev-parse", base])
        );
        // The user's own checkout is not touched.
        assert_eq!(fixture.git(&main, &["branch", "--show-current"]), "main");
    }
    assert!(fixture.workspace("login").join("web/NEW.md").is_file());
    assert_eq!(
        step_states(&workspace),
        ["worktree done", "worktree done", "worktree done"]
    );
}

#[test]
fn every_step_is_an_event() {
    let fixture = Fixture::new(false);
    let script = fixture.script("ok.sh", "exit 0\n");
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {}\"\nrepository = \"lib\"\n",
        script.display()
    ));

    fixture.create(json!({"repositories": ["lib"]})).unwrap();
    fixture.settled("login");

    let watch = fixture.user.watch(&["--after", "0"]);
    let mut names = Vec::new();
    while names.last().map(String::as_str) != Some("workspace.ready") {
        let event = watch.next_event();
        let name = event["name"].as_str().unwrap();
        if name.starts_with("workspace.") {
            assert_eq!(event["data"]["project"], "app", "{event}");
            assert_eq!(event["data"]["workspace"], "login", "{event}");
            names.push(name.to_owned());
        }
    }
    assert_eq!(
        names,
        [
            "workspace.created",
            "workspace.step_started",
            "workspace.step_done",
            "workspace.step_started",
            "workspace.step_done",
            "workspace.ready"
        ]
    );
}

/// Makes `name` a repository of this machine alone: its remote is gone, with its tracking refs,
/// and its `main` holds a commit no remote has. The commit of that `main`.
fn local_only(fixture: &Fixture, name: &str) -> String {
    let repository = fixture.folder.join(name);
    fixture
        .user
        .git(&repository, &["remote", "remove", "origin"]);
    std::fs::write(repository.join("LOCAL.md"), "only here\n").unwrap();
    fixture.user.git(&repository, &["add", "."]);
    fixture
        .user
        .git(&repository, &["commit", "--quiet", "-m", "only here"]);
    fixture.git(&repository, &["rev-parse", "HEAD"])
}

#[test]
fn a_workspace_of_a_repository_with_no_remote_is_created_from_the_local_branch() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    let local = local_only(&fixture, "lib");

    let created = fixture.create(json!({})).unwrap();

    let lib = &created["repositories"][2];
    assert_eq!(lib["path"], "lib");
    assert_eq!(lib["base"]["branch"], "main");
    assert_eq!(lib["base"]["ref"], "refs/heads/main");
    assert_eq!(lib["base"]["commit"], local.as_str());
    assert_eq!(lib["base"]["fetched_now"], false);
    assert_eq!(
        lib["base"]["note"],
        "no remote origin: started from the local main"
    );
    // The others still fetch, and say nothing.
    assert_eq!(created["repositories"][0]["base"]["fetched_now"], true);
    assert_eq!(created["repositories"][0]["base"].get("note"), None);
    assert_eq!(fixture.settled("login")["state"], "ready");
    let worktree = fixture.workspace("login").join("lib");
    assert_eq!(fixture.git(&worktree, &["rev-parse", "HEAD"]), local);
    assert!(worktree.join("LOCAL.md").is_file());
}

#[test]
fn a_failed_fetch_falls_back_the_same_way() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    // `origin` of lib now leads nowhere: its fetch fails.
    std::fs::rename(fixture.remote("lib"), fixture.user.path("remotes/gone.git")).unwrap();
    // Nothing tracked of it: the local branch is what is left.
    fixture.user.git(
        &fixture.folder.join("lib"),
        &["update-ref", "-d", "refs/remotes/origin/main"],
    );
    let local = fixture.git(&fixture.folder.join("lib"), &["rev-parse", "main"]);

    let created = fixture.create(json!({})).unwrap();

    let base = &created["repositories"][2]["base"];
    assert_eq!(base["branch"], "main");
    assert_eq!(base["ref"], "refs/heads/main");
    assert_eq!(base["commit"], local.as_str());
    assert_eq!(base["fetched_now"], false);
    let note = base["note"].as_str().unwrap();
    assert!(note.starts_with("origin could not be fetched ("), "{note}");
    assert!(note.ends_with("): started from the local main"), "{note}");
    assert!(!note.contains('\n'), "one line: {note}");
    assert_eq!(fixture.settled("login")["state"], "ready");
    assert_eq!(
        fixture.git(
            &fixture.workspace("login").join("lib"),
            &["rev-parse", "HEAD"]
        ),
        local
    );
}

#[test]
fn the_command_line_says_in_one_line_where_a_repository_without_remote_started() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    local_only(&fixture, "lib");

    let output = fixture.user.run(&["workspace", "create", "app", "login"]);

    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        text.contains("  lib: main, no remote origin: started from the local main\n"),
        "{text}"
    );
}

#[test]
fn the_command_line_says_each_step_s_time_and_the_total() {
    let fixture = Fixture::new(false);
    let slow = fixture.script("slow.sh", "sleep 0.3\n");
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {}\"\nrepository = \"lib\"\n",
        slow.display()
    ));
    fixture.create(json!({"repositories": ["lib"]})).unwrap();
    fixture.settled("login");

    let output = fixture.user.run(&["workspace", "show", "app", "login"]);

    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("s to reach origin)"),
        "the fetch of the repository: {text}"
    );
    assert!(
        text.lines()
            .any(|line| line.contains("slow.sh") && line.contains(" · ")),
        "the step's time: {text}"
    );
    assert!(text.contains("\nReady in "), "the total: {text}");
}

#[test]
fn a_workspace_created_with_two_of_three_repositories() {
    let fixture = Fixture::new(false);
    fixture.configure("");

    let created = fixture
        .create(json!({"repositories": ["web", "lib"], "bases": {"web": "main"}}))
        .unwrap();

    let bases: Vec<_> = created["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            format!(
                "{} {}",
                r["path"].as_str().unwrap(),
                r["base"]["branch"].as_str().unwrap()
            )
        })
        .collect();
    // `web` would take develop by its rule: the base chosen for it wins.
    assert_eq!(bases, ["web main", "lib main"]);
    assert_eq!(fixture.settled("login")["state"], "ready");
    assert!(fixture.workspace("login").join("web/.git").exists());
    assert!(!fixture.workspace("login").join("api").exists());
    assert!(!fixture.workspace("login").join("web/DEVELOP.md").exists());
}

#[test]
fn an_empty_branch_prefix_makes_the_branch_the_workspace_s_name() {
    let fixture = Fixture::new(false);
    fixture.configure_without_branch_prefix();

    let created = fixture.create(json!({"repositories": ["web"]})).unwrap();

    assert_eq!(created["branch"], "login");
    assert_eq!(fixture.settled("login")["state"], "ready");
    assert_eq!(
        fixture.git(
            &fixture.workspace("login").join("web"),
            &["branch", "--show-current"]
        ),
        "login"
    );
}

#[test]
fn a_project_without_branch_prefix_still_prefixes_with_its_slug() {
    let fixture = Fixture::new(false);
    fixture.configure("");

    let created = fixture.create(json!({"repositories": ["web"]})).unwrap();

    assert_eq!(created["branch"], "app/login");
}

#[test]
fn a_named_branch_is_used_as_given() {
    let fixture = Fixture::new(false);
    fixture.configure_without_branch_prefix();

    let created = fixture
        .create(json!({"repositories": ["web"], "branch": "fix/ABC-12-login"}))
        .unwrap();

    assert_eq!(created["branch"], "fix/ABC-12-login");
}

#[test]
fn a_base_chosen_for_a_repository_the_workspace_does_not_take_is_refused() {
    let fixture = Fixture::new(false);
    fixture.configure("");

    let (code, message) = fixture
        .create(json!({"repositories": ["web"], "bases": {"api": "main"}}))
        .unwrap_err();

    assert_eq!(code, "refused");
    assert_eq!(
        message,
        "a base is chosen for api, which the workspace does not take"
    );
    assert!(!fixture.workspace("login").exists());
}

#[test]
fn the_per_repository_status() {
    let fixture = Fixture::new(false);
    let script = fixture.script("ok.sh", "exit 0\n");
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {}\"\nfor_each_repository = true\n",
        script.display()
    ));
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    let web = fixture.workspace("login").join("web");
    for (file, subject) in [("a.ts", "first"), ("b.ts", "second")] {
        std::fs::write(web.join(file), "export {}\n").unwrap();
        fixture.user.git(&web, &["add", "."]);
        fixture
            .user
            .git(&web, &["commit", "--quiet", "-m", subject]);
    }
    std::fs::write(web.join("README.md"), "changed\n").unwrap();
    std::fs::write(web.join("draft.ts"), "draft\n").unwrap();

    let shown = fixture.show("login").unwrap();

    let web = &shown["repositories"][0];
    assert_eq!(web["path"], "web");
    assert_eq!(web["branch"], "app/login");
    assert_eq!(web["ahead"], 2);
    assert_eq!(web["uncommitted"], 2);
    let lib = &shown["repositories"][2];
    assert_eq!(lib["branch"], "app/login");
    assert_eq!(lib["ahead"], 0);
    assert_eq!(lib["uncommitted"], 0);
}

#[test]
fn the_uncommitted_count_looks_inside_untracked_folders_and_skips_the_links_flottille_made() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    let web = fixture.workspace("login").join("web");
    // A link of Flottille's in a folder git does not know, and three files of the user's in another.
    std::fs::create_dir_all(web.join("cache")).unwrap();
    std::os::unix::fs::symlink(fixture.folder.join("api"), web.join("cache/api")).unwrap();
    std::fs::create_dir_all(web.join("drafts")).unwrap();
    for name in ["a.md", "b.md", "c.md"] {
        std::fs::write(web.join("drafts").join(name), "draft\n").unwrap();
    }

    let shown = fixture.show("login").unwrap();

    assert_eq!(shown["repositories"][0]["uncommitted"], 3);
}

/// A main checkout whose `api` holds two local files git does not know, copied by the setup.
fn fixture_copying_two_files() -> Fixture {
    let fixture = Fixture::new(false);
    let api = fixture.folder.join("api");
    std::fs::write(api.join("local-a.cfg"), "a=1\nb=2\nc=3\n").unwrap();
    std::fs::write(api.join("local-b.cfg"), "d=4\ne=5\n").unwrap();
    fixture
        .configure("[[setup]]\ncopy = [\"local-a.cfg\", \"local-b.cfg\"]\nrepository = \"api\"\n");
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    fixture
}

#[test]
fn the_files_a_setup_copy_wrote_are_not_changes_of_the_workspace() {
    let fixture = fixture_copying_two_files();
    let api = fixture.workspace("login").join("api");
    assert!(api.join("local-a.cfg").is_file(), "the copy was made");

    let shown = fixture.show("login").unwrap();

    let api = &shown["repositories"][1];
    assert_eq!(api["path"], "api");
    assert_eq!(api["uncommitted"], 0, "{api}");
    assert_eq!(api["changes"]["added"], 0, "{api}");
}

#[test]
fn a_file_the_setup_copied_and_the_user_edited_is_a_change_again_and_so_is_a_file_of_their_own() {
    let fixture = fixture_copying_two_files();
    let api = fixture.workspace("login").join("api");
    std::fs::write(api.join("local-a.cfg"), "a=1\nb=2\nc=3\nf=6\n").unwrap();
    std::fs::write(api.join("draft.md"), "mine\n").unwrap();

    let shown = fixture.show("login").unwrap();

    let api = &shown["repositories"][1];
    assert_eq!(api["uncommitted"], 2, "{api}");
    assert_eq!(api["changes"]["added"], 5, "{api}");
}

#[test]
fn a_workspace_of_a_repository_with_no_remote_is_removed_unless_it_holds_commits_of_its_own() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    local_only(&fixture, "lib");
    fixture
        .create(json!({"name": "clean", "repositories": ["lib"]}))
        .unwrap();
    fixture
        .create(json!({"name": "work", "repositories": ["lib"]}))
        .unwrap();
    fixture.settled("clean");
    fixture.settled("work");
    let lib = fixture.workspace("work").join("lib");
    std::fs::write(lib.join("feature.rs"), "fn f() {}\n").unwrap();
    fixture.user.git(&lib, &["add", "."]);
    fixture
        .user
        .git(&lib, &["commit", "--quiet", "-m", "add the feature"]);
    let commit = fixture.git(&lib, &["rev-parse", "--short", "HEAD"]);

    let removed = fixture.remove("clean");
    let (code, message) = fixture.remove("work").unwrap_err();

    let removed = removed.unwrap();
    assert_eq!(removed["removed"], "clean");
    assert_eq!(
        removed["branches"],
        json!([{"repository": "lib", "deleted": true, "why": "it has no commit of its own"}])
    );
    assert_eq!(code, "refused");
    assert!(
        message.contains(&format!(
            "lib has commits on no other branch, kept on its branch app/work (1 commit): {commit} add the \
             feature"
        )),
        "{message}"
    );
    assert!(lib.join("feature.rs").exists());
}

#[test]
fn a_failed_fetch_starts_from_the_tracking_ref_the_offline_creation_would_take() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    // `lib` has `origin/develop` as last fetched, and no `develop` of its own.
    let lib = fixture.folder.join("lib");
    fixture
        .user
        .git(&lib, &["checkout", "--quiet", "-b", "develop"]);
    std::fs::write(lib.join("DEVELOP.md"), "on develop\n").unwrap();
    fixture.user.git(&lib, &["add", "."]);
    fixture
        .user
        .git(&lib, &["commit", "--quiet", "-m", "on develop"]);
    fixture
        .user
        .git(&lib, &["push", "--quiet", "origin", "develop"]);
    fixture.user.git(&lib, &["checkout", "--quiet", "main"]);
    fixture
        .user
        .git(&lib, &["branch", "--quiet", "-D", "develop"]);
    let tracked = fixture.git(&lib, &["rev-parse", "refs/remotes/origin/develop"]);
    std::fs::rename(fixture.remote("lib"), fixture.user.path("remotes/gone.git")).unwrap();

    let created = fixture.create(json!({"repositories": ["lib"]})).unwrap();

    let base = &created["repositories"][0]["base"];
    assert_eq!(base["branch"], "develop");
    assert_eq!(base["ref"], "refs/remotes/origin/develop");
    assert_eq!(base["commit"], tracked.as_str());
    assert_eq!(base["fetched_now"], false);
    let note = base["note"].as_str().unwrap();
    assert!(note.starts_with("origin could not be fetched ("), "{note}");
    assert!(
        note.ends_with("): started from origin/develop as last fetched"),
        "{note}"
    );
    assert_eq!(fixture.settled("login")["state"], "ready");
    assert!(fixture.workspace("login").join("lib/DEVELOP.md").is_file());
}

/// A commit of `lib`'s own `main`, kept local.
fn local_commit(fixture: &Fixture) {
    let lib = fixture.folder.join("lib");
    std::fs::write(lib.join("LOCAL.md"), "only here\n").unwrap();
    fixture.user.git(&lib, &["add", "."]);
    fixture
        .user
        .git(&lib, &["commit", "--quiet", "-m", "only here"]);
}

#[test]
fn a_workspace_started_from_a_local_base_is_removed_when_the_fetch_failed() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    std::fs::rename(fixture.remote("lib"), fixture.user.path("remotes/gone.git")).unwrap();
    fixture.user.git(
        &fixture.folder.join("lib"),
        &["update-ref", "-d", "refs/remotes/origin/main"],
    );
    local_commit(&fixture);
    fixture.create(json!({"repositories": ["lib"]})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");

    let removed = fixture.remove("login");

    assert_eq!(removed.unwrap()["removed"], "login");
    assert!(!fixture.workspace("login").exists());
}

#[test]
fn a_workspace_started_from_a_local_base_is_removed_when_the_remote_is_empty() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    // `origin` of lib leads to a bare repository where `main` is not.
    let empty = fixture.user.path("remotes/empty.git");
    std::fs::create_dir_all(&empty).unwrap();
    fixture.user.git(&empty, &["init", "--quiet", "--bare"]);
    fixture.user.git(
        &fixture.folder.join("lib"),
        &["remote", "set-url", "origin", empty.to_str().unwrap()],
    );
    fixture.user.git(
        &fixture.folder.join("lib"),
        &["update-ref", "-d", "refs/remotes/origin/main"],
    );
    fixture.create(json!({"repositories": ["lib"]})).unwrap();
    let workspace = fixture.settled("login");
    assert_eq!(
        workspace["repositories"][0]["base"]["ref"],
        "refs/heads/main"
    );

    let removed = fixture.remove("login");

    assert_eq!(removed.unwrap()["removed"], "login");
}

#[test]
fn a_workspace_started_from_a_local_base_still_refuses_its_own_commits() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    std::fs::rename(fixture.remote("lib"), fixture.user.path("remotes/gone.git")).unwrap();
    fixture.user.git(
        &fixture.folder.join("lib"),
        &["update-ref", "-d", "refs/remotes/origin/main"],
    );
    local_commit(&fixture);
    fixture.create(json!({"repositories": ["lib"]})).unwrap();
    fixture.settled("login");
    let lib = fixture.workspace("login").join("lib");
    std::fs::write(lib.join("feature.rs"), "fn f() {}\n").unwrap();
    fixture.user.git(&lib, &["add", "."]);
    fixture
        .user
        .git(&lib, &["commit", "--quiet", "-m", "add the feature"]);
    let commit = fixture.git(&lib, &["rev-parse", "--short", "HEAD"]);

    let (code, message) = fixture.remove("login").unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains(&format!("{commit} add the feature")),
        "{message}"
    );
    assert!(!message.contains("only here"), "{message}");
}

#[test]
fn offline_the_creation_proceeds_on_the_last_tracking_refs_and_says_their_age() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    std::fs::rename(fixture.remote("lib"), fixture.user.path("remotes/gone.git")).unwrap();

    let output = fixture
        .user
        .run(&["workspace", "create", "app", "login", "--offline"]);

    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        text.contains("lib: main, offline: the tracking ref as of "),
        "{text}"
    );
    assert!(text.contains(" ago"), "{text}");
    let workspace = fixture.settled("login");
    let lib = &workspace["repositories"][2]["base"];
    assert_eq!(lib["fetched_now"], false);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let at = lib["fetched_at"].as_u64().unwrap();
    assert!(at <= now && now - at < 600_000, "{lib}");
    assert_eq!(workspace["state"], "ready");
}

#[test]
fn a_program_set_in_the_git_config_of_a_repository_is_never_run_by_the_daemon() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new(false);
    fixture.configure("");
    let marker = fixture.user.path("ran");
    let program = fixture.script(
        "fsmonitor",
        &format!("#!/bin/sh\ntouch {}\n", marker.display()),
    );
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let hook = fixture.folder.join("lib/.git/hooks/post-checkout");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, format!("#!/bin/sh\ntouch {}\n", marker.display())).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    for repository in ["web", "api", "lib"] {
        fixture.user.git(
            &fixture.folder.join(repository),
            &["config", "core.fsmonitor", program.to_str().unwrap()],
        );
    }

    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    // A change to look at: status and the diff both read the index.
    std::fs::write(fixture.workspace("login").join("lib/new.rs"), "fn f() {}\n").unwrap();
    fixture.show("login").unwrap();
    fixture.remove("login").ok();

    assert!(!marker.exists(), "a program of the git config was run");
}

#[test]
fn a_branch_name_git_refuses_is_refused_before_anything_is_written() {
    let fixture = Fixture::new(false);
    fixture.configure("");

    for branch in ["release.lock/1", "login@{1}", "feature/.hidden"] {
        let (code, message) = fixture.create(json!({"branch": branch})).unwrap_err();

        assert_eq!(code, "refused");
        assert_eq!(
            message,
            format!("{branch} is not a branch name git accepts")
        );
    }
    assert!(!fixture.workspace("login").exists());
    let listed = fixture.user.call("workspace.list", json!({})).unwrap();
    assert_eq!(listed["workspaces"], json!([]));
}

#[test]
fn a_copy_never_overwrites_a_file_already_there() {
    let fixture = Fixture::new(false);
    let api = fixture.folder.join("api");
    std::fs::write(api.join("config.json"), "committed\n").unwrap();
    fixture.user.git(&api, &["add", "config.json"]);
    fixture
        .user
        .git(&api, &["commit", "--quiet", "-m", "config"]);
    fixture
        .user
        .git(&api, &["push", "--quiet", "origin", "main"]);
    // The develop branch is the base: it gets the file too.
    fixture.user.git(&api, &["checkout", "--quiet", "develop"]);
    fixture.user.git(&api, &["merge", "--quiet", "main"]);
    fixture
        .user
        .git(&api, &["push", "--quiet", "origin", "develop"]);
    fixture.user.git(&api, &["checkout", "--quiet", "main"]);
    std::fs::write(api.join("config.json"), "changed in the main checkout\n").unwrap();
    std::fs::write(api.join(".env"), "SECRET_PLACE=main\n").unwrap();
    std::fs::write(api.join(".env.local"), "LOCAL=1\n").unwrap();
    std::fs::create_dir(api.join(".env.d")).unwrap();
    std::fs::write(api.join(".env.d/extra"), "EXTRA=1\n").unwrap();
    fixture.configure(
        "[[setup]]\ncopy = [\".env\", \".env.*\", \"config.json\", \".env.missing\"]\nrepository = \"api\"\n",
    );

    fixture.create(json!({})).unwrap();
    let workspace = fixture.settled("login");

    assert_eq!(workspace["state"], "ready", "{workspace}");
    let api = fixture.workspace("login").join("api");
    assert_eq!(
        std::fs::read_to_string(api.join(".env")).unwrap(),
        "SECRET_PLACE=main\n"
    );
    assert_eq!(
        std::fs::read_to_string(api.join(".env.local")).unwrap(),
        "LOCAL=1\n"
    );
    assert_eq!(
        std::fs::read_to_string(api.join(".env.d/extra")).unwrap(),
        "EXTRA=1\n"
    );
    assert_eq!(
        std::fs::read_to_string(api.join("config.json")).unwrap(),
        "committed\n"
    );
}

#[test]
fn root_entries_never_links_git_nor_gitignore() {
    let fixture = Fixture::new(true);
    std::fs::create_dir(fixture.folder.join("notes")).unwrap();
    std::fs::write(fixture.folder.join("notes/plan.md"), "plan\n").unwrap();
    std::fs::write(fixture.folder.join("AGENTS.local.md"), "local rules\n").unwrap();
    fixture.configure("[[setup]]\nroot_entries = true\n");

    // Without the root repository the workspace folder is a plain folder: `.git` and `.gitignore`
    // are not there, and linking them would make it look like the root's checkout.
    fixture
        .create(json!({"repositories": ["web", "api"]}))
        .unwrap();
    let workspace = fixture.settled("login");

    assert_eq!(workspace["state"], "ready", "{workspace}");
    let folder = fixture.workspace("login");
    let link = |name: &str| std::fs::read_link(folder.join(name)).ok();
    assert_eq!(link("notes"), Some(fixture.folder.join("notes")));
    assert_eq!(
        link("AGENTS.local.md"),
        Some(fixture.folder.join("AGENTS.local.md"))
    );
    assert_eq!(link("README.md"), Some(fixture.folder.join("README.md")));
    assert!(std::fs::symlink_metadata(folder.join(".git")).is_err());
    assert!(std::fs::symlink_metadata(folder.join(".gitignore")).is_err());
    // A repository is never linked, taken or not.
    assert!(
        std::fs::symlink_metadata(folder.join("web"))
            .unwrap()
            .is_dir()
    );
    assert!(std::fs::symlink_metadata(folder.join("lib")).is_err());
}

#[test]
fn run_steps_for_each_repository_run_in_dependency_order() {
    let fixture = Fixture::new(false);
    let order = fixture.user.path("order.txt");
    let script = fixture.script("record.sh", "echo \"$1 $(pwd)\" >> \"$2\"\n");
    // In the file, `web` comes first; it depends on both others, and `api` on `lib`.
    let mut text = format!(
        "folder = \"{}\"\nworkspaces_root = \"{}\"\n",
        fixture.folder.display(),
        fixture.root().display()
    );
    text.push_str(
        "[[repositories]]\npath = \"web\"\nbase = [\"develop\"]\ndepends_on = [\"api\", \"lib\"]\n",
    );
    text.push_str(
        "[[repositories]]\npath = \"api\"\nbase = [\"develop\"]\ndepends_on = [\"lib\"]\n",
    );
    text.push_str("[[repositories]]\npath = \"lib\"\n");
    text.push_str(&format!(
        "[[setup]]\nrun = \"sh {} {{repository}} {}\"\nfor_each_repository = true\n",
        script.display(),
        order.display()
    ));
    fixture.user.write_project_file("app", &text);

    fixture.create(json!({})).unwrap();
    let workspace = fixture.settled("login");

    assert_eq!(workspace["state"], "ready", "{workspace}");
    let folder = fixture.workspace("login");
    let canonical = |name: &str| folder.join(name).canonicalize().unwrap();
    assert_eq!(
        std::fs::read_to_string(order).unwrap(),
        format!(
            "lib {}\napi {}\nweb {}\n",
            canonical("lib").display(),
            canonical("api").display(),
            canonical("web").display()
        )
    );
}

#[test]
fn a_run_failing_stops_the_preparation_with_its_last_lines_kept() {
    let fixture = Fixture::new(false);
    let failing = fixture.script(
        "fail.sh",
        "i=1\nwhile [ $i -le 50 ]; do echo \"line $i\"; i=$((i+1)); done\nexit 3\n",
    );
    let after = fixture.script("after.sh", "touch \"$1\"\n");
    let ran = fixture.user.path("after-ran");
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {}\"\nrepository = \"api\"\n[[setup]]\nrun = \"sh {} {}\"\n",
        failing.display(),
        after.display(),
        ran.display()
    ));

    fixture.create(json!({})).unwrap();
    let workspace = fixture.settled("login");

    assert_eq!(workspace["state"], "failed");
    let steps = workspace["steps"].as_array().unwrap();
    let failed = &steps[3];
    assert_eq!(failed["state"], "failed");
    assert_eq!(
        failed["failure"]["doing"],
        format!("sh {} (in api)", failing.display())
    );
    let kept: Vec<String> = (11..=50).map(|i| format!("line {i}")).collect();
    assert_eq!(failed["failure"]["output"], kept.join("\n"));
    assert_eq!(steps[4]["state"], "pending");
    assert!(!ran.exists());
    // The worktrees made before it are kept.
    assert!(fixture.workspace("login").join("api/.git").exists());
}

#[test]
fn a_run_step_leaving_a_child_in_the_background_ends_with_its_own_process() {
    let fixture = Fixture::new(false);
    let pid = fixture.user.path("pid");
    // The child holds the output pipe: the step must not wait for it, nor leave it running.
    let script = fixture.script(
        "background.sh",
        "sleep 60 &\necho $! > \"$1\"\necho started\n",
    );
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {} {}\"\nrepository = \"lib\"\n",
        script.display(),
        pid.display()
    ));

    fixture.create(json!({"repositories": ["lib"]})).unwrap();
    let workspace = fixture.settled("login");

    assert_eq!(workspace["state"], "ready", "{workspace}");
    let pid = std::fs::read_to_string(&pid).unwrap().trim().to_owned();
    let deadline = Instant::now() + Duration::from_secs(5);
    while alive(&pid) {
        assert!(
            Instant::now() < deadline,
            "the background child {pid} still runs"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_setup_line_gets_no_session_bus_address() {
    let fixture = Fixture::new(false);
    let out = fixture.user.path("bus");
    let script = fixture.script(
        "bus.sh",
        "echo \"${DBUS_SESSION_BUS_ADDRESS-unset}\" > \"$1\"\n",
    );
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {} {}\"\nrepository = \"lib\"\n",
        script.display(),
        out.display()
    ));

    fixture.create(json!({"repositories": ["lib"]})).unwrap();

    assert_eq!(fixture.settled("login")["state"], "ready");
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "unset\n");
}

#[test]
fn a_setup_line_cannot_read_the_user_s_runtime_folder() {
    if common::landlock_abi() < 2 {
        eprintln!(
            "skipped: this kernel's Landlock (ABI {}) is not used",
            common::landlock_abi()
        );
        return;
    }
    let fixture = Fixture::new(false);
    let note = fixture.user.path("runtime/note");
    std::fs::write(&note, "kept from setups\n").unwrap();
    let elsewhere = fixture.user.path("home/note");
    std::fs::write(&elsewhere, "open to setups\n").unwrap();
    let out = fixture.user.path("read");
    let script = fixture.script(
        "read.sh",
        "cat \"$1\" > \"$3\" 2>&1\ncat \"$2\" >> \"$3\" 2>&1\n",
    );
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {} {} {} {}\"\nrepository = \"lib\"\n",
        script.display(),
        note.display(),
        elsewhere.display(),
        out.display()
    ));

    fixture.create(json!({"repositories": ["lib"]})).unwrap();

    assert_eq!(fixture.settled("login")["state"], "ready");
    let read = std::fs::read_to_string(&out).unwrap();
    // Denied by Landlock, or not there at all where the setup's namespace empties the folder.
    assert!(
        read.contains("Permission denied") || read.contains("No such file or directory"),
        "{read}"
    );
    assert!(!read.contains("kept from setups"), "{read}");
    assert!(read.contains("open to setups"), "{read}");
}

#[test]
fn a_run_step_past_its_time_limit_is_stopped_and_fails() {
    let fixture = Fixture::new(false);
    let script = fixture.script("slow.sh", "echo started\nsleep 60\n");
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {}\"\nrepository = \"lib\"\ntime_limit = 1\n",
        script.display()
    ));

    let started = Instant::now();
    fixture.create(json!({"repositories": ["lib"]})).unwrap();
    let workspace = fixture.settled("login");

    assert!(started.elapsed() < Duration::from_secs(20));
    assert_eq!(workspace["state"], "failed", "{workspace}");
    assert_eq!(
        workspace["steps"][1]["failure"]["output"],
        "started\nit was stopped after 1 s"
    );
}

/// Whether a process runs, a zombie waiting to be reaped counting as ended.
fn alive(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        // The state follows the command name, which is in parentheses.
        let state = stat.rsplit(')').next().unwrap_or("").trim_start();
        !state.starts_with(['Z', 'X'])
    })
}

#[test]
fn prepare_resumes_from_the_failed_step_and_never_reruns_a_finished_run() {
    let fixture = Fixture::new(false);
    let record = fixture.user.path("record.txt");
    let marker = fixture.user.path("fixed");
    let recorder = fixture.script("record.sh", "echo \"$1\" >> \"$2\"\n");
    let flaky = fixture.script(
        "flaky.sh",
        "echo flaky >> \"$2\"\nif [ -e \"$1\" ]; then exit 0; fi\necho 'not yet'\nexit 1\n",
    );
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {r} first {out}\"\n\
         [[setup]]\nrun = \"sh {f} {m} {out}\"\n\
         [[setup]]\nrun = \"sh {r} third {out}\"\n",
        r = recorder.display(),
        f = flaky.display(),
        m = marker.display(),
        out = record.display()
    ));
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "failed");
    std::fs::write(&marker, "").unwrap();

    let resumed = fixture
        .user
        .call(
            "workspace.prepare",
            json!({"project": "app", "name": "login"}),
        )
        .unwrap();
    let workspace = fixture.settled("login");

    assert_eq!(resumed["resumed"], json!({"redone": 0, "retried": 1}));
    assert_eq!(workspace["state"], "ready", "{workspace}");
    assert_eq!(
        std::fs::read_to_string(&record).unwrap(),
        "first\nflaky\nflaky\nthird\n"
    );
    assert!(workspace["steps"][4]["failure"].is_null());
    // A ready workspace has nothing left to do.
    let again = fixture
        .user
        .call(
            "workspace.prepare",
            json!({"project": "app", "name": "login"}),
        )
        .unwrap();
    assert_eq!(again["resumed"], json!({"redone": 0, "retried": 0}));
    assert_eq!(fixture.settled("login")["state"], "ready");
    assert_eq!(
        std::fs::read_to_string(&record).unwrap(),
        "first\nflaky\nflaky\nthird\n"
    );
}

#[test]
fn a_worktree_removed_by_hand_is_made_again_on_prepare() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    std::fs::remove_dir_all(fixture.workspace("login").join("lib")).unwrap();

    let resumed = fixture
        .user
        .call(
            "workspace.prepare",
            json!({"project": "app", "name": "login"}),
        )
        .unwrap();

    assert_eq!(resumed["resumed"], json!({"redone": 1, "retried": 0}));
    assert_eq!(fixture.settled("login")["state"], "ready");
    let lib = fixture.workspace("login").join("lib");
    // The branch an earlier attempt made is reused.
    assert_eq!(
        fixture.git(&lib, &["branch", "--show-current"]),
        "app/login"
    );
}

#[test]
fn the_variables_reach_a_run_step() {
    let fixture = Fixture::new(false);
    let out = fixture.user.path("env.txt");
    let script = fixture.script(
        "env.sh",
        "printf 'STORE=%s\\nCOMPOSE=%s\\nREPOSITORY=%s\\nPATH=%s\\n' \"$STORE\" \"$COMPOSE_PROJECT_NAME\" \"$REPOSITORY\" \"$PATH\" > \"$1\"\n",
    );
    fixture.configure(&format!(
        "[variables]\nSTORE = \"{{workspace.path}}/.store\"\nCOMPOSE_PROJECT_NAME = \"{{project}}-{{workspace}}\"\n\
         REPOSITORY = \"{{repository}}\"\nPATH = \"{{workspace.path}}/bin\"\n\
         [[setup]]\nrun = \"sh {} {}\"\nrepository = \"api\"\n",
        script.display(),
        out.display()
    ));

    fixture.create(json!({})).unwrap();
    let workspace = fixture.settled("login");

    assert_eq!(workspace["state"], "ready", "{workspace}");
    let folder = fixture.workspace("login");
    let text = std::fs::read_to_string(out).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], format!("STORE={}/.store", folder.display()));
    assert_eq!(lines[1], "COMPOSE=app-login");
    assert_eq!(lines[2], "REPOSITORY=api");
    let path = lines[3].strip_prefix("PATH=").unwrap();
    assert!(
        path.starts_with(&format!("{}/bin:", folder.display())),
        "{path}"
    );
    assert!(
        path.len() > folder.display().to_string().len() + 5,
        "{path}"
    );
}

#[test]
fn removal_refuses_an_uncommitted_file_and_names_it() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    fixture.settled("login");
    std::fs::write(fixture.workspace("login").join("api/draft.txt"), "draft\n").unwrap();
    std::fs::write(
        fixture.workspace("login").join("web/README.md"),
        "changed\n",
    )
    .unwrap();

    let (code, message) = fixture.remove("login").unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains("web/README.md holds work that is not committed"),
        "{message}"
    );
    assert!(
        message.contains("api/draft.txt holds work that is not committed"),
        "{message}"
    );
    assert!(fixture.workspace("login").join("api/draft.txt").exists());
    assert!(fixture.show("login").is_ok());
}

#[test]
fn removal_refuses_an_unpushed_commit_and_names_it() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    fixture.settled("login");
    let lib = fixture.workspace("login").join("lib");
    std::fs::write(lib.join("feature.rs"), "fn f() {}\n").unwrap();
    fixture.user.git(&lib, &["add", "."]);
    fixture
        .user
        .git(&lib, &["commit", "--quiet", "-m", "add the feature"]);
    let commit = fixture.git(&lib, &["rev-parse", "--short", "HEAD"]);

    let (code, message) = fixture.remove("login").unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains(&format!(
            "lib has commits on no remote, kept on its branch app/login (1 commit): {commit} add the feature"
        )),
        "{message}"
    );
    assert!(lib.join("feature.rs").exists());
}

/// The workspace's commit in `lib`, never pushed, then merged into the local branch `integration`
/// of the project's own checkout.
fn integrated(fixture: &Fixture) -> PathBuf {
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    fixture.settled("login");
    let lib = fixture.workspace("login").join("lib");
    std::fs::write(lib.join("feature.rs"), "fn f() {}\n").unwrap();
    fixture.user.git(&lib, &["add", "."]);
    fixture
        .user
        .git(&lib, &["commit", "--quiet", "-m", "add the feature"]);
    let main = fixture.folder.join("lib");
    fixture
        .user
        .git(&main, &["switch", "--quiet", "-c", "integration"]);
    fixture.user.git(
        &main,
        &[
            "merge",
            "--quiet",
            "--no-ff",
            "-m",
            "merge login",
            "app/login",
        ],
    );
    lib
}

#[test]
fn a_workspace_whose_branch_is_in_another_branch_is_removed_without_discard_and_says_where() {
    let fixture = Fixture::new(false);
    integrated(&fixture);

    let removed = fixture.remove("login").unwrap();

    assert_eq!(removed["removed"], "login");
    let lib = removed["branches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|fate| fate["repository"] == "lib")
        .unwrap()
        .clone();
    assert_eq!(
        lib,
        json!({"repository": "lib", "deleted": true, "why": "it is integrated into integration"})
    );
    assert!(!fixture.workspace("login").exists());
    let main = fixture.folder.join("lib");
    assert!(
        fixture
            .git(&main, &["branch", "--list", "app/login"])
            .is_empty()
    );
    assert!(main.join("feature.rs").exists());
}

#[test]
fn a_workspace_with_uncommitted_changes_is_still_refused_even_if_integrated() {
    let fixture = Fixture::new(false);
    let lib = integrated(&fixture);
    std::fs::write(lib.join("draft.txt"), "draft\n").unwrap();

    let (code, message) = fixture.remove("login").unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains("lib/draft.txt holds work that is not committed"),
        "{message}"
    );
    assert!(!message.contains("has commits on no remote"), "{message}");
    assert!(lib.join("draft.txt").exists());
    assert!(fixture.show("login").is_ok());
}

/// The workspace `name`, made, with a commit in `lib` never pushed: its folder in `lib` and the
/// commit.
fn unpushed(fixture: &Fixture, name: &str) -> (PathBuf, String) {
    fixture.create(json!({"name": name})).unwrap();
    fixture.settled(name);
    let lib = fixture.workspace(name).join("lib");
    std::fs::write(lib.join(format!("{name}.rs")), "fn f() {}\n").unwrap();
    fixture.user.git(&lib, &["add", "."]);
    fixture
        .user
        .git(&lib, &["commit", "--quiet", "-m", "add the feature"]);
    let commit = fixture.git(&lib, &["rev-parse", "HEAD"]);
    (lib, commit)
}

/// The removal of `login`, whose commit is on no remote and in no other branch, is refused and
/// its branch kept.
fn refused_and_kept(fixture: &Fixture, commit: &str) {
    let (code, message) = fixture.remove("login").unwrap_err();
    assert_eq!(code, "refused");
    assert!(
        message.contains("lib has commits on no remote, kept on its branch app/login"),
        "{message}"
    );
    let main = fixture.folder.join("lib");
    assert_eq!(
        fixture.git(&main, &["rev-parse", "refs/heads/app/login"]),
        commit
    );
}

#[test]
fn a_branch_with_a_tag_of_its_name_is_not_integrated_into_itself() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    let (lib, commit) = unpushed(&fixture, "login");
    fixture.user.git(&lib, &["tag", "app/login"]);

    refused_and_kept(&fixture, &commit);
    assert!(fixture.workspace("login").exists());
}

#[test]
fn a_symbolic_ref_to_the_own_branch_is_not_another_branch() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    let (lib, commit) = unpushed(&fixture, "login");
    fixture.user.git(
        &lib,
        &["symbolic-ref", "refs/heads/alias", "refs/heads/app/login"],
    );

    refused_and_kept(&fixture, &commit);
    assert!(fixture.workspace("login").exists());
}

#[test]
fn two_workspaces_on_the_same_commit_removed_together_keep_one_branch() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    let (_, commit) = unpushed(&fixture, "login");
    fixture.create(json!({"name": "signup"})).unwrap();
    fixture.settled("signup");
    let signup = fixture.workspace("signup").join("lib");
    fixture
        .user
        .git(&signup, &["reset", "--quiet", "--hard", &commit]);

    std::thread::scope(|scope| {
        let removals: Vec<_> = ["login", "signup"]
            .into_iter()
            .map(|name| scope.spawn(|| fixture.remove(name)))
            .collect();
        for removal in removals {
            let _ = removal.join().unwrap();
        }
    });

    let main = fixture.folder.join("lib");
    let holding = fixture.git(
        &main,
        &["branch", "--contains", &commit, "--format=%(refname)"],
    );
    assert!(!holding.is_empty(), "no branch holds {commit} any more");
}

#[test]
fn removal_succeeds_on_a_clean_pushed_workspace_and_leaves_git_worktree_list_clean() {
    let fixture = Fixture::new(true);
    std::fs::create_dir(fixture.folder.join("notes")).unwrap();
    std::fs::write(fixture.folder.join("web/.env"), "A=1\n").unwrap();
    fixture.configure(
        "[[setup]]\nroot_entries = true\n[[setup]]\ncopy = [\".env\"]\nfor_each_repository = true\n",
    );
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    let web = fixture.workspace("login").join("web");
    std::fs::write(web.join("feature.ts"), "export {}\n").unwrap();
    fixture.user.git(&web, &["add", "."]);
    fixture
        .user
        .git(&web, &["commit", "--quiet", "-m", "the feature"]);
    fixture
        .user
        .git(&web, &["push", "--quiet", "origin", "app/login"]);

    let removed = fixture.remove("login").unwrap();

    assert_eq!(removed["removed"], "login");
    assert_eq!(removed["project"], "app");
    assert!(!fixture.workspace("login").exists());
    for repository in [".", "web", "api", "lib"] {
        let main = fixture.folder.join(repository);
        let list = fixture.git(&main, &["worktree", "list", "--porcelain"]);
        assert_eq!(list.matches("worktree ").count(), 1, "{repository}: {list}");
    }
    assert!(fixture.folder.join("notes").is_dir());
    assert_eq!(fixture.show("login").unwrap_err().0, "not-found");
}

#[test]
fn removal_refuses_a_file_outside_every_repository() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    // Without the root repository the workspace folder is a plain folder no git status sees.
    let notes = fixture.workspace("login").join("notes.txt");
    std::fs::write(&notes, "kept\n").unwrap();

    let (code, message) = fixture.remove("login").unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains("notes.txt is in no repository"),
        "{message}"
    );
    assert!(notes.exists());
    assert!(fixture.workspace("login").join("api/.git").exists());
    assert!(fixture.show("login").is_ok());
}

#[test]
fn a_loose_file_replaced_by_another_of_the_same_count_is_not_discarded() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    let notes = fixture.workspace("login").join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    for n in 0..30 {
        std::fs::write(notes.join(format!("{n}.txt")), "kept\n").unwrap();
    }
    let read = || {
        fixture
            .user
            .call("project.removal", json!({"name": "app"}))
            .unwrap()["workspaces"][0]
            .clone()
    };
    let shown = read();
    assert!(
        shown["losses"]
            .to_string()
            .contains("notes/: 30 files are in no repository"),
        "{shown}"
    );
    assert_eq!(read()["digest"], shown["digest"], "the same, read twice");

    std::fs::remove_file(notes.join("7.txt")).unwrap();
    std::fs::write(notes.join("other.txt"), "never shown\n").unwrap();
    assert_eq!(read()["losses"], shown["losses"], "said the same");
    let answer = fixture.user.call(
        "project.remove",
        json!({"name": "app", "discard": [{"name": "login", "losses": shown["losses"],
                "digest": shown["digest"]}]}),
    );
    assert!(notes.join("other.txt").exists(), "{answer:?}");
}

#[test]
fn removal_refuses_a_repository_folder_whose_git_is_gone() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    let api = fixture.workspace("login").join("api");
    std::fs::remove_file(api.join(".git")).unwrap();
    std::fs::write(api.join("draft.txt"), "draft\n").unwrap();

    let (code, message) = fixture.remove("login").unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains("api/draft.txt is in no repository"),
        "{message}"
    );
    assert!(api.join("draft.txt").exists());
    assert!(fixture.workspace("login").join("web/.git").exists());
    assert!(fixture.show("login").is_ok());
}

#[test]
fn removal_succeeds_when_the_root_repository_does_not_ignore_the_others() {
    let fixture = Fixture::new(true);
    // The root's `git status` then shows each nested worktree as an untracked folder.
    fixture
        .user
        .git(&fixture.folder, &["rm", "--quiet", ".gitignore"]);
    fixture.user.git(
        &fixture.folder,
        &["commit", "--quiet", "-m", "ignore nothing"],
    );
    fixture
        .user
        .git(&fixture.folder, &["push", "--quiet", "origin", "main"]);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");

    let removed = fixture.remove("login");

    assert_eq!(removed.unwrap()["removed"], "login");
    assert!(!fixture.workspace("login").exists());
}

#[test]
fn the_command_line_creates_lists_shows_prepares_and_removes_a_workspace() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    let run = |args: &[&str]| {
        let output = fixture.user.run(args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };

    let created: Value = serde_json::from_str(&run(&[
        "workspace",
        "create",
        "app",
        "login",
        "--repositories",
        "web,lib",
        "--branch",
        "feature/login",
        "--json",
    ]))
    .unwrap();
    fixture.settled("login");
    let listed: Value =
        serde_json::from_str(&run(&["workspace", "list", "app", "--json"])).unwrap();
    let shown = run(&["workspace", "show", "app", "login"]);
    let prepared = run(&["workspace", "prepare", "app", "login"]);
    let removed = run(&["workspace", "remove", "app", "login"]);

    assert_eq!(created["branch"], "feature/login");
    let paths: Vec<_> = created["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["web", "lib"]);
    assert_eq!(listed["workspaces"][0]["name"], "login");
    assert!(
        shown.contains("login, branch feature/login, ready"),
        "{shown}"
    );
    assert!(shown.contains("web: develop"), "{shown}");
    assert!(prepared.contains("Nothing to resume"), "{prepared}");
    assert!(removed.contains("Removed workspace login"), "{removed}");
}

// The workspace's local branches on removal: deleted once their work has landed, never the remote
// one, asked about when work would be lost.

/// The fixture with the fake `gh`, its workspace `login` made and ready.
fn landing() -> Fixture {
    let fixture = Fixture::of(User::new().with_fake_gh(), false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    fixture
}

impl Fixture {
    /// A commit in `repository` of the workspace `login`, pushed to its remote when `pushed`.
    fn commit_in(&self, repository: &str, pushed: bool) -> String {
        let dir = self.workspace("login").join(repository);
        std::fs::write(dir.join("feature.rs"), "fn f() {}\n").unwrap();
        self.user.git(&dir, &["add", "."]);
        self.user
            .git(&dir, &["commit", "--quiet", "-m", "add the feature"]);
        if pushed {
            self.user
                .git(&dir, &["push", "--quiet", "origin", "app/login"]);
        }
        self.git(&dir, &["rev-parse", "--short", "HEAD"])
    }

    /// `lib` on GitHub as `acme/lib`: its remote's URL leads there (its tracking refs stay what
    /// they were), and the project declares it.
    fn lib_on_github(&self) {
        let url = "git@github.com:acme/lib.git";
        self.user.git(
            &self.folder.join("lib"),
            &["remote", "set-url", "origin", url],
        );
        self.configure("");
        let text = std::fs::read_to_string(self.user.project_file("app"))
            .unwrap()
            .replace(
                "path = \"lib\"\n",
                "path = \"lib\"\nforge = { kind = \"github\", repository = \"acme/lib\" }\n",
            );
        self.user.write_project_file("app", &text);
    }

    /// The pull request of `app/login` on `acme/lib`, in that state.
    fn lib_pull(&self, state: &str) {
        self.user
            .gh_script(json!({"pulls": {"acme/lib": {"app/login": {
                "number": 12, "title": "Add the feature", "state": state,
                "baseRefName": "main", "url": "https://github.com/acme/lib/pull/12"
            }}}}));
    }

    /// The pull request of `app/login` on `acme/lib`, in that state, its head at `head`.
    fn lib_pull_at(&self, state: &str, head: &str) {
        self.user
            .gh_script(json!({"pulls": {"acme/lib": {"app/login": {
                "number": 12, "title": "Add the feature", "state": state, "headRefOid": head,
                "baseRefName": "main", "url": "https://github.com/acme/lib/pull/12"
            }}}}));
    }

    /// `lib`'s commit pushed, then its remote branch deleted, as the forge does on a merge, and
    /// pruned from the main checkout by a fetch: its full hash.
    fn lib_pushed_then_pruned(&self) -> String {
        self.commit_in("lib", true);
        let head = self.git(&self.workspace("login").join("lib"), &["rev-parse", "HEAD"]);
        self.user.git(
            &self.remote("lib"),
            &["branch", "--quiet", "-D", "app/login"],
        );
        self.user.git(
            &self.folder.join("lib"),
            &["fetch", "--quiet", "--prune", "origin"],
        );
        head
    }

    fn has_branch(&self, repository: &Path) -> bool {
        self.git(repository, &["branch", "--list", "app/login"])
            .contains("app/login")
    }

    /// What the removal said of the branch in `repository`: `(deleted, why)`.
    fn fate(removed: &Value, repository: &str) -> (bool, String) {
        let fate = removed["branches"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["repository"] == repository)
            .unwrap_or_else(|| panic!("no branch of {repository}: {removed}"));
        (
            fate["deleted"].as_bool().unwrap(),
            fate["why"].as_str().unwrap().to_owned(),
        )
    }
}

#[test]
fn a_branch_with_no_commit_of_its_own_is_deleted() {
    let fixture = landing();

    let removed = fixture.remove("login").unwrap();

    for repository in ["web", "api", "lib"] {
        assert!(
            !fixture.has_branch(&fixture.folder.join(repository)),
            "{repository}"
        );
        let (deleted, why) = Fixture::fate(&removed, repository);
        assert!(deleted, "{repository}: {why}");
        assert_eq!(why, "it has no commit of its own");
    }
    // The forge is not asked about a branch whose work is all in its base.
    assert!(fixture.user.gh_received().is_empty());
}

#[test]
fn a_branch_whose_pull_request_was_squash_merged_is_deleted_locally() {
    let fixture = landing();
    fixture.commit_in("lib", true);
    fixture.lib_on_github();
    fixture.lib_pull("MERGED");

    let removed = fixture.remove("login").unwrap();

    assert!(!fixture.has_branch(&fixture.folder.join("lib")));
    assert_eq!(
        Fixture::fate(&removed, "lib"),
        (true, "its pull request #12 is merged".to_owned())
    );
}

#[test]
fn the_remote_branch_stays() {
    let fixture = landing();
    fixture.commit_in("lib", true);
    fixture.lib_on_github();
    fixture.lib_pull("MERGED");

    fixture.remove("login").unwrap();

    assert!(!fixture.has_branch(&fixture.folder.join("lib")));
    assert!(fixture.has_branch(&fixture.remote("lib")));
    assert!(
        fixture
            .git(&fixture.folder.join("lib"), &["branch", "--remotes"])
            .contains("origin/app/login")
    );
}

#[test]
fn a_branch_with_unpushed_commits_makes_the_removal_ask_with_its_reason() {
    let fixture = landing();
    let commit = fixture.commit_in("lib", false);

    let (code, message) = fixture.remove("login").unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains(&format!(
            "lib has commits on no remote, kept on its branch app/login (1 commit): {commit} add the feature"
        )),
        "{message}"
    );
    assert!(fixture.workspace("login").join("lib/feature.rs").exists());
    assert!(fixture.has_branch(&fixture.folder.join("lib")));
}

#[test]
fn a_branch_whose_pull_request_is_open_is_kept_and_says_why() {
    let fixture = landing();
    fixture.commit_in("lib", true);
    fixture.lib_on_github();
    fixture.lib_pull("OPEN");

    let removed = fixture.remove("login").unwrap();

    assert!(fixture.has_branch(&fixture.folder.join("lib")));
    assert_eq!(
        Fixture::fate(&removed, "lib"),
        (false, "its pull request #12 is open, not merged".to_owned())
    );
}

#[test]
fn a_branch_the_forge_cannot_say_merged_is_kept() {
    let fixture = landing();
    fixture.commit_in("lib", true);
    fixture.commit_in("web", true);
    fixture.lib_on_github();
    fixture
        .user
        .gh_script(json!({"fail": {"acme/lib": "HTTP 502: Bad Gateway"}}));

    let removed = fixture.remove("login").unwrap();

    assert!(fixture.has_branch(&fixture.folder.join("lib")));
    let (deleted, why) = Fixture::fate(&removed, "lib");
    assert!(!deleted);
    assert!(
        why.starts_with("the forge cannot say whether it is merged: ") && why.contains("502"),
        "{why}"
    );
    // No forge declared: nothing says it is merged.
    assert!(fixture.has_branch(&fixture.folder.join("web")));
    let (deleted, why) = Fixture::fate(&removed, "web");
    assert!(!deleted);
    assert!(
        why.starts_with("no forge says whether it is merged: "),
        "{why}"
    );
}

#[test]
fn the_command_line_says_which_branches_it_deleted_and_which_it_kept() {
    let fixture = landing();
    fixture.commit_in("lib", true);
    fixture.lib_on_github();
    fixture.lib_pull("OPEN");

    let output = fixture.user.run(&["workspace", "remove", "app", "login"]);

    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{text}");
    assert_eq!(
        text,
        "Removed workspace login of app: its copies of the repositories and its folder. Its branch app/login was \
         deleted in web, api: it has no commit of its own. It is kept in lib: its pull request \
         #12 is open, not merged.\n"
    );
}

#[test]
fn a_squash_merged_branch_whose_remote_was_pruned_is_removed_and_deleted_locally() {
    let fixture = landing();
    let head = fixture.lib_pushed_then_pruned();
    fixture.lib_on_github();
    fixture.lib_pull_at("MERGED", &head);

    let removed = fixture.remove("login").unwrap();

    assert!(!fixture.workspace("login").exists());
    assert!(!fixture.has_branch(&fixture.folder.join("lib")));
    assert_eq!(
        Fixture::fate(&removed, "lib"),
        (true, "its pull request #12 is merged".to_owned())
    );
}

#[test]
fn a_pruned_branch_whose_pull_request_is_not_merged_still_makes_the_removal_ask() {
    let fixture = landing();
    let head = fixture.lib_pushed_then_pruned();
    fixture.lib_on_github();
    fixture.lib_pull_at("OPEN", &head);

    let (code, message) = fixture.remove("login").unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains("lib has commits on no remote, kept on its branch app/login (1 commit): "),
        "{message}"
    );
    assert!(fixture.has_branch(&fixture.folder.join("lib")));
}

#[test]
fn a_pruned_branch_the_forge_cannot_say_merged_still_makes_the_removal_ask() {
    let fixture = landing();
    fixture.lib_pushed_then_pruned();
    fixture.lib_on_github();
    fixture
        .user
        .gh_script(json!({"fail": {"acme/lib": "HTTP 502: Bad Gateway"}}));

    let (code, message) = fixture.remove("login").unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains("lib has commits on no remote"),
        "{message}"
    );
    assert!(fixture.has_branch(&fixture.folder.join("lib")));
}

#[test]
fn a_commit_made_after_the_merge_of_a_pruned_branch_still_makes_the_removal_ask() {
    let fixture = landing();
    let head = fixture.lib_pushed_then_pruned();
    let lib = fixture.workspace("login").join("lib");
    std::fs::write(lib.join("later.rs"), "fn later() {}\n").unwrap();
    fixture.user.git(&lib, &["add", "."]);
    fixture
        .user
        .git(&lib, &["commit", "--quiet", "-m", "after the merge"]);
    let later = fixture.git(&lib, &["rev-parse", "--short", "HEAD"]);
    fixture.lib_on_github();
    fixture.lib_pull_at("MERGED", &head);

    let (code, message) = fixture.remove("login").unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains(&format!(
            "lib has commits on no remote, kept on its branch app/login (2 commits): {later} after the merge"
        )),
        "{message}"
    );
    assert!(fixture.has_branch(&fixture.folder.join("lib")));
}

#[test]
fn an_uncommitted_file_still_refuses_the_removal_of_a_merged_pruned_branch() {
    let fixture = landing();
    let head = fixture.lib_pushed_then_pruned();
    fixture.lib_on_github();
    fixture.lib_pull_at("MERGED", &head);
    std::fs::write(fixture.workspace("login").join("lib/draft.txt"), "draft\n").unwrap();

    let (code, message) = fixture.remove("login").unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains("lib/draft.txt holds work that is not committed"),
        "{message}"
    );
    assert!(!message.contains("on no remote"), "{message}");
    assert!(fixture.has_branch(&fixture.folder.join("lib")));
}

// The same on Bitbucket, whose pull request says its source commit through `bkt` (Cloud:
// `source.commit.hash`, Data Center: `fromRef.latestCommit`).

/// Where a Bitbucket checkout of `lib` lives.
#[derive(Clone, Copy)]
enum Host {
    Cloud,
    DataCenter,
}

const HOSTS: [Host; 2] = [Host::Cloud, Host::DataCenter];

impl Host {
    fn name(self) -> &'static str {
        match self {
            Host::Cloud => "Cloud",
            Host::DataCenter => "Data Center",
        }
    }
}

impl Fixture {
    /// The fixture with the fake `bkt`, its workspace `login` made and ready.
    fn landing_on_bitbucket() -> Fixture {
        let fixture = Fixture::of(User::new().with_fake_bkt(), false);
        fixture.configure("");
        fixture.create(json!({})).unwrap();
        assert_eq!(fixture.settled("login")["state"], "ready");
        fixture
    }

    /// `lib` on Bitbucket, as `acme/lib` (Cloud) or `PROJ/lib` (Data Center): its remote's URL
    /// leads there (its tracking refs stay what they were), and the project declares it.
    fn lib_on_bitbucket(&self, host: Host) {
        let (url, forge) = match host {
            Host::Cloud => (
                "git@bitbucket.org:acme/lib.git",
                "{ kind = \"bitbucket-cloud\", repository = \"acme/lib\" }",
            ),
            Host::DataCenter => (
                "ssh://git@bitbucket.example.com:7999/PROJ/lib.git",
                "{ kind = \"bitbucket-data-center\", host = \"bitbucket.example.com\", \
                 repository = \"PROJ/lib\" }",
            ),
        };
        self.user.git(
            &self.folder.join("lib"),
            &["remote", "set-url", "origin", url],
        );
        self.configure("");
        let text = std::fs::read_to_string(self.user.project_file("app"))
            .unwrap()
            .replace(
                "path = \"lib\"\n",
                &format!("path = \"lib\"\nforge = {forge}\n"),
            );
        self.user.write_project_file("app", &text);
    }

    /// The pull request #12 of `app/login` on Bitbucket, in that state, its source commit at
    /// `head` when there is one, as `bkt pr list --json` prints it.
    fn lib_bitbucket_pull(&self, host: Host, state: &str, head: Option<&str>) {
        let (pull, api) = match host {
            Host::Cloud => {
                let mut source = json!({
                    "branch": {"name": "app/login"}, "repository": {"full_name": "acme/lib"}});
                if let Some(head) = head {
                    source["commit"] = json!({"hash": head});
                }
                let base = "/repositories/acme/lib/pullrequests/12";
                (
                    json!({"id": 12, "title": "Add the feature", "state": state, "source": source,
                        "destination": {"branch": {"name": "main"},
                            "repository": {"full_name": "acme/lib"}},
                        "links": {"html": {"href":
                            "https://bitbucket.org/acme/lib/pull-requests/12"}}}),
                    json!({base: {"participants": []},
                        format!("{base}/comments"): {"values": []}}),
                )
            }
            Host::DataCenter => {
                let repository = json!({"slug": "lib", "project": {"key": "PROJ"}});
                let mut from = json!({"displayId": "app/login", "repository": repository});
                if let Some(head) = head {
                    from["latestCommit"] = json!(head);
                }
                (
                    json!({"id": 12, "title": "Add the feature", "state": state, "fromRef": from,
                        "toRef": {"displayId": "main", "repository": repository},
                        "links": {"self": [{"href":
                            "https://bitbucket.example.com/projects/PROJ/repos/lib/pull-requests/12"}]}}),
                    json!({"/rest/api/1.0/projects/PROJ/repos/lib/pull-requests/12/activities":
                        {"values": []}}),
                )
            }
        };
        let context = match host {
            Host::Cloud => json!({"name": "cloud", "host": "bitbucket.org"}),
            Host::DataCenter => json!({"name": "work", "host": "bitbucket.example.com:7990"}),
        };
        let key = match host {
            Host::Cloud => "acme/lib",
            Host::DataCenter => "PROJ/lib",
        };
        self.user
            .bkt_script(json!({"contexts": [context], "pulls": {key: [pull]}, "api": api}));
    }
}

#[test]
fn a_squash_merged_cloud_branch_whose_remote_was_pruned_is_removed_and_deleted_locally() {
    let fixture = Fixture::landing_on_bitbucket();
    let head = fixture.lib_pushed_then_pruned();
    fixture.lib_on_bitbucket(Host::Cloud);
    fixture.lib_bitbucket_pull(Host::Cloud, "MERGED", Some(&head));

    let removed = fixture.remove("login").unwrap();

    assert!(!fixture.workspace("login").exists());
    assert!(!fixture.has_branch(&fixture.folder.join("lib")));
    assert_eq!(
        Fixture::fate(&removed, "lib"),
        (true, "its pull request #12 is merged".to_owned())
    );
}

#[test]
fn a_squash_merged_data_center_branch_whose_remote_was_pruned_is_removed_and_deleted_locally() {
    let fixture = Fixture::landing_on_bitbucket();
    let head = fixture.lib_pushed_then_pruned();
    fixture.lib_on_bitbucket(Host::DataCenter);
    fixture.lib_bitbucket_pull(Host::DataCenter, "MERGED", Some(&head));

    let removed = fixture.remove("login").unwrap();

    assert!(!fixture.workspace("login").exists());
    assert!(!fixture.has_branch(&fixture.folder.join("lib")));
    assert_eq!(
        Fixture::fate(&removed, "lib"),
        (true, "its pull request #12 is merged".to_owned())
    );
}

#[test]
fn a_bitbucket_hash_cut_short_is_still_the_commit_the_pull_request_merged() {
    // Cloud may print a source commit's hash cut short; git resolves the prefix.
    let fixture = Fixture::landing_on_bitbucket();
    let head = fixture.lib_pushed_then_pruned();
    fixture.lib_on_bitbucket(Host::Cloud);
    fixture.lib_bitbucket_pull(Host::Cloud, "MERGED", Some(&head[..12]));

    fixture.remove("login").unwrap();

    assert!(!fixture.workspace("login").exists());
    assert!(!fixture.has_branch(&fixture.folder.join("lib")));
}

#[test]
fn a_pruned_bitbucket_branch_whose_pull_request_is_not_merged_still_makes_the_removal_ask() {
    for host in HOSTS {
        let fixture = Fixture::landing_on_bitbucket();
        let head = fixture.lib_pushed_then_pruned();
        fixture.lib_on_bitbucket(host);
        fixture.lib_bitbucket_pull(host, "OPEN", Some(&head));

        let (code, message) = fixture.remove("login").unwrap_err();

        assert_eq!(code, "refused", "{}", host.name());
        assert!(
            message.contains(
                "lib has commits on no remote, kept on its branch app/login (1 commit): "
            ),
            "{}: {message}",
            host.name()
        );
        assert!(fixture.has_branch(&fixture.folder.join("lib")));
    }
}

#[test]
fn a_merged_bitbucket_pull_request_that_says_no_source_commit_still_makes_the_removal_ask() {
    for host in HOSTS {
        let fixture = Fixture::landing_on_bitbucket();
        fixture.lib_pushed_then_pruned();
        fixture.lib_on_bitbucket(host);
        fixture.lib_bitbucket_pull(host, "MERGED", None);

        let (code, message) = fixture.remove("login").unwrap_err();

        assert_eq!(code, "refused", "{}", host.name());
        assert!(
            message.contains("lib has commits on no remote"),
            "{}: {message}",
            host.name()
        );
        assert!(fixture.has_branch(&fixture.folder.join("lib")));
    }
}

#[test]
fn a_source_commit_that_is_not_a_hash_is_never_given_to_git() {
    for host in HOSTS {
        let fixture = Fixture::landing_on_bitbucket();
        fixture.lib_pushed_then_pruned();
        fixture.lib_on_bitbucket(host);
        for head in ["--output=/tmp/x", "abc12", "HEAD", "main"] {
            fixture.lib_bitbucket_pull(host, "MERGED", Some(head));

            let (code, message) = fixture.remove("login").unwrap_err();

            assert_eq!(code, "refused", "{} {head}", host.name());
            assert!(
                message.contains("lib has commits on no remote"),
                "{} {head}: {message}",
                host.name()
            );
            assert!(fixture.has_branch(&fixture.folder.join("lib")));
        }
    }
}

#[test]
fn a_commit_made_after_the_merge_of_a_pruned_bitbucket_branch_still_makes_the_removal_ask() {
    for host in HOSTS {
        let fixture = Fixture::landing_on_bitbucket();
        let head = fixture.lib_pushed_then_pruned();
        let lib = fixture.workspace("login").join("lib");
        std::fs::write(lib.join("later.rs"), "fn later() {}\n").unwrap();
        fixture.user.git(&lib, &["add", "."]);
        fixture
            .user
            .git(&lib, &["commit", "--quiet", "-m", "after the merge"]);
        let later = fixture.git(&lib, &["rev-parse", "--short", "HEAD"]);
        fixture.lib_on_bitbucket(host);
        fixture.lib_bitbucket_pull(host, "MERGED", Some(&head));

        let (code, message) = fixture.remove("login").unwrap_err();

        assert_eq!(code, "refused", "{}", host.name());
        assert!(
            message.contains(&format!(
                "lib has commits on no remote, kept on its branch app/login (2 commits): {later} after the merge"
            )),
            "{}: {message}",
            host.name()
        );
        assert!(fixture.has_branch(&fixture.folder.join("lib")));
    }
}

// The output of a setup step (`workspace.step_output`).

impl Fixture {
    fn step_output(&self, position: u64) -> Result<Value, (String, String)> {
        self.user.call(
            "workspace.step_output",
            json!({"project": "app", "name": "login", "position": position}),
        )
    }

    /// Waits for a file a script made.
    fn appears(&self, path: &Path) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !path.exists() {
            assert!(
                Instant::now() < deadline,
                "{} never appeared",
                path.display()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[test]
fn a_running_setup_step_streams_its_output() {
    let fixture = Fixture::new(false);
    let script = fixture.script(
        "stream.sh",
        "echo first line\ntouch \"$1\"\nwhile [ ! -f \"$2\" ]; do sleep 0.05; done\necho last line\n",
    );
    let (written, release) = (fixture.user.path("written"), fixture.user.path("release"));
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {} {} {}\"\nrepository = \"lib\"\n",
        script.display(),
        written.display(),
        release.display()
    ));

    fixture.create(json!({"repositories": ["lib"]})).unwrap();
    fixture.appears(&written);
    let deadline = Instant::now() + Duration::from_secs(10);
    let during = loop {
        let during = fixture.step_output(1).unwrap();
        if during["output"] == "first line" {
            break during;
        }
        assert!(Instant::now() < deadline, "{during}");
        std::thread::sleep(Duration::from_millis(50));
    };

    assert_eq!(during["state"], "running", "{during}");
    assert_eq!(during["earlier"], false);
    assert!(during["started_at"].is_u64() && during["ended_at"].is_null());
    std::fs::write(&release, "").unwrap();
    let workspace = fixture.settled("login");
    assert_eq!(workspace["state"], "ready", "{workspace}");
    assert_eq!(
        fixture.step_output(1).unwrap()["output"],
        "first line\nlast line"
    );
}

#[test]
fn a_finished_setup_step_shows_its_output() {
    let fixture = Fixture::new(false);
    let script = fixture.script("done.sh", "echo one\necho two\n");
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {}\"\nrepository = \"lib\"\n",
        script.display()
    ));

    fixture.create(json!({"repositories": ["lib"]})).unwrap();
    fixture.settled("login");
    let read = fixture.step_output(1).unwrap();

    assert_eq!(read["state"], "done", "{read}");
    assert_eq!(read["output"], "one\ntwo");
    assert_eq!(read["line"], format!("sh {} (in lib)", script.display()));
    assert_eq!(
        read["folder"],
        fixture.workspace("login").join("lib").display().to_string()
    );
    assert!(read["ended_at"].is_u64(), "{read}");
    // The worktree step before it wrote nothing.
    assert_eq!(fixture.step_output(0).unwrap()["output"], "");
}

#[test]
fn a_failed_setup_step_shows_its_whole_output_not_only_the_tail() {
    let fixture = Fixture::new(false);
    let failing = fixture.script(
        "fail.sh",
        "i=1\nwhile [ $i -le 50 ]; do echo \"line $i\"; i=$((i+1)); done\nexit 3\n",
    );
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {}\"\nrepository = \"lib\"\n",
        failing.display()
    ));

    fixture.create(json!({"repositories": ["lib"]})).unwrap();
    let workspace = fixture.settled("login");
    let read = fixture.step_output(1).unwrap();

    assert_eq!(read["state"], "failed", "{read}");
    let whole: Vec<String> = (1..=50).map(|i| format!("line {i}")).collect();
    assert_eq!(read["output"], whole.join("\n"));
    // The card of the workspace still keeps its short tail.
    let kept = workspace["steps"][1]["failure"]["output"].as_str().unwrap();
    assert_eq!(kept.lines().count(), 40, "{kept}");
}

#[test]
fn a_setup_step_that_fails_without_a_program_shows_why() {
    let fixture = Fixture::new(false);
    fixture.configure("[[setup]]\nlink = \"missing.txt\"\nrepository = \"lib\"\n");

    fixture.create(json!({"repositories": ["lib"]})).unwrap();
    fixture.settled("login");
    let read = fixture.step_output(1).unwrap();

    assert_eq!(read["state"], "failed", "{read}");
    assert!(
        read["output"].as_str().unwrap().contains("missing.txt"),
        "{read}"
    );
}

#[test]
fn a_secret_in_a_setup_step_s_output_is_masked_while_it_runs_and_once_it_ended() {
    let fixture = Fixture::new(false);
    let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
    let script = fixture.script(
        "secret.sh",
        &format!(
            "echo \"token {secret}\"\ntouch \"$1\"\nwhile [ ! -f \"$2\" ]; do sleep 0.05; done\n"
        ),
    );
    let (written, release) = (fixture.user.path("written"), fixture.user.path("release"));
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {} {} {}\"\nrepository = \"lib\"\n",
        script.display(),
        written.display(),
        release.display()
    ));

    fixture.create(json!({"repositories": ["lib"]})).unwrap();
    fixture.appears(&written);
    let deadline = Instant::now() + Duration::from_secs(10);
    let during = loop {
        let during = fixture.step_output(1).unwrap();
        if during["output"] != "" {
            break during;
        }
        assert!(Instant::now() < deadline, "{during}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(during["output"], "token [masked]", "{during}");
    std::fs::write(&release, "").unwrap();
    fixture.settled("login");

    let after = fixture.step_output(1).unwrap();
    assert_eq!(after["output"], "token [masked]", "{after}");
    // Nothing of the store's files (the database and its journal) holds it either.
    let folder = fixture.user.path("state/flottille");
    let mut seen = 0;
    for file in std::fs::read_dir(&folder).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap_or_default();
        seen += bytes.len();
        assert!(
            !String::from_utf8_lossy(&bytes).contains(secret),
            "the secret reached the store"
        );
    }
    assert!(seen > 0, "no store file was read in {}", folder.display());
}

#[test]
fn a_setup_step_that_does_not_exist_is_not_found() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.create(json!({"repositories": ["lib"]})).unwrap();
    fixture.settled("login");

    let missing = fixture.step_output(9).unwrap_err();
    assert_eq!(missing.0, "not-found", "{missing:?}");
    let ghost = fixture.user.call(
        "workspace.step_output",
        json!({"project": "app", "name": "ghost", "position": 0}),
    );
    assert_eq!(ghost.unwrap_err().0, "not-found");
}

// The base branches and the dependencies of a repository, changed from the project settings
// (#172).

fn base_of(workspace: &Value, path: &str) -> Value {
    workspace["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["path"] == path)
        .unwrap_or_else(|| panic!("{path} in {workspace}"))["base"]["branch"]
        .clone()
}

fn set_repository(fixture: &Fixture, setting: Value) -> Result<Value, (String, String)> {
    fixture.user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [setting]}),
    )
}

#[test]
fn base_branches_changed_from_the_settings_are_used_by_the_next_workspace() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    let before = fixture.create(json!({"name": "first"})).unwrap();
    assert_eq!(base_of(&before, "web"), "develop", "the file's rule");

    let saved = set_repository(
        &fixture,
        json!({"path": "web", "base": ["main", "develop"]}),
    )
    .unwrap();

    let web = saved["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["path"] == "web")
        .unwrap();
    assert_eq!(web["base"], json!(["main", "develop"]), "{saved}");
    let text = std::fs::read_to_string(fixture.user.project_file("app")).unwrap();
    assert!(text.contains("base = [\"main\", \"develop\"]"), "{text}");
    let after = fixture.create(json!({"name": "second"})).unwrap();
    assert_eq!(base_of(&after, "web"), "main", "the order is the rule");
    assert_eq!(base_of(&after, "api"), "develop", "the others keep theirs");
    assert_eq!(
        base_of(&before, "web"),
        "develop",
        "a workspace already made keeps its base"
    );
}

#[test]
fn a_repository_left_out_of_a_save_keeps_its_bases_and_dependencies() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    set_repository(
        &fixture,
        json!({"path": "web", "base": ["main"], "depends_on": ["api"]}),
    )
    .unwrap();

    // A save that says nothing of them (a script, an older client) leaves them as they are.
    let saved = set_repository(&fixture, json!({"path": "web", "forge": null})).unwrap();

    let web = &saved["repositories"][0];
    assert_eq!(web["path"], "web");
    assert_eq!(web["depends_on"], json!(["api"]), "{saved}");
    let shown = fixture
        .user
        .call("project.repositories", json!({"name": "app"}))
        .unwrap();
    assert_eq!(shown["repositories"][0]["base"], json!(["main"]), "{shown}");
}

#[test]
fn a_base_branch_missing_on_the_remote_is_refused_with_its_reason() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    let before = std::fs::read_to_string(fixture.user.project_file("app")).unwrap();

    // `lib` has no `develop` on its remote, and `trunk` is on none.
    for (path, base, why) in [
        (
            "lib",
            json!(["main", "develop"]),
            "lib: develop is not a branch of the remote origin; nothing was saved",
        ),
        (
            "web",
            json!(["trunk"]),
            "web: trunk is not a branch of the remote origin; nothing was saved",
        ),
    ] {
        let (code, message) =
            set_repository(&fixture, json!({"path": path, "base": base})).unwrap_err();
        assert_eq!(code, "refused");
        assert_eq!(message, why);
    }
    assert_eq!(
        std::fs::read_to_string(fixture.user.project_file("app")).unwrap(),
        before,
        "nothing was written"
    );
}

#[test]
fn a_base_rule_with_no_branch_or_a_branch_with_a_space_is_refused() {
    let fixture = Fixture::new(false);
    fixture.configure("");

    for base in [json!([]), json!(["main develop"]), json!([""])] {
        let (code, message) =
            set_repository(&fixture, json!({"path": "web", "base": base})).unwrap_err();
        assert_eq!(code, "refused", "{message}");
        assert!(message.contains("nothing was saved"), "{message}");
    }
}

#[test]
fn a_remote_that_cannot_be_read_is_refused_unless_the_branch_was_fetched() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    let web = fixture.folder.join("web");
    fixture.git(&web, &["fetch", "--quiet", "origin"]);
    let moved = fixture.user.path("remotes/gone.git");
    std::fs::rename(fixture.remote("web"), &moved).unwrap();

    set_repository(&fixture, json!({"path": "web", "base": ["develop"]}))
        .expect("develop was fetched: its tracking ref says it is there");
    let (code, message) =
        set_repository(&fixture, json!({"path": "web", "base": ["trunk"]})).unwrap_err();
    assert_eq!(code, "refused");
    assert!(
        message.starts_with("web: the remote origin could not be read ("),
        "{message}"
    );
    assert!(
        message.ends_with("and trunk was never fetched from it; nothing was saved"),
        "{message}"
    );
}

#[test]
fn a_repository_with_no_remote_takes_its_own_branches_as_bases() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    let lib = fixture.folder.join("lib");
    fixture.git(&lib, &["remote", "remove", "origin"]);

    set_repository(&fixture, json!({"path": "lib", "base": ["main"]})).unwrap();
    let (code, message) =
        set_repository(&fixture, json!({"path": "lib", "base": ["develop"]})).unwrap_err();

    assert_eq!(code, "refused");
    assert_eq!(
        message,
        "lib: develop is not a branch of lib, which has no remote origin; nothing was saved"
    );
}

#[test]
fn dependencies_changed_from_the_settings_are_saved_and_shown() {
    let fixture = Fixture::new(false);
    fixture.configure("");

    let saved = set_repository(
        &fixture,
        json!({"path": "web", "depends_on": ["api", "lib"]}),
    )
    .unwrap();

    assert_eq!(
        saved["repositories"][0]["depends_on"],
        json!(["api", "lib"])
    );
    let text = std::fs::read_to_string(fixture.user.project_file("app")).unwrap();
    assert!(text.contains("depends_on = [\"api\", \"lib\"]"), "{text}");

    let cleared = set_repository(&fixture, json!({"path": "web", "depends_on": []})).unwrap();
    assert_eq!(cleared["repositories"][0]["depends_on"], json!([]));
    let text = std::fs::read_to_string(fixture.user.project_file("app")).unwrap();
    assert!(!text.contains("depends_on"), "{text}");
}

#[test]
fn a_dependency_cycle_is_refused() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    set_repository(&fixture, json!({"path": "web", "depends_on": ["api"]})).unwrap();
    set_repository(&fixture, json!({"path": "api", "depends_on": ["lib"]})).unwrap();
    let before = std::fs::read_to_string(fixture.user.project_file("app")).unwrap();

    let (code, message) =
        set_repository(&fixture, json!({"path": "lib", "depends_on": ["web"]})).unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains("depends_on: cycle web -> api -> lib -> web")
            && message.contains("nothing was saved"),
        "{message}"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.user.project_file("app")).unwrap(),
        before
    );
}

#[test]
fn a_dependency_on_itself_or_on_a_repository_the_project_lacks_is_refused() {
    let fixture = Fixture::new(false);
    fixture.configure("");

    let (code, message) =
        set_repository(&fixture, json!({"path": "web", "depends_on": ["web"]})).unwrap_err();
    assert_eq!(code, "refused");
    assert!(
        message.contains("a repository cannot depend on itself")
            && message.contains("nothing was saved"),
        "{message}"
    );
    let (code, message) =
        set_repository(&fixture, json!({"path": "web", "depends_on": ["docs"]})).unwrap_err();
    assert_eq!(code, "refused");
    assert!(message.contains("unknown repository \"docs\""), "{message}");
}

/// Gives `web` a local branch `feature/x` holding a commit of its own, off its `develop`, and
/// leaves its main checkout on `main`. The commit's short hash.
fn local_feature(fixture: &Fixture) -> String {
    let web = fixture.folder.join("web");
    fixture
        .user
        .git(&web, &["checkout", "--quiet", "-b", "feature/x", "develop"]);
    std::fs::write(web.join("feature.ts"), "export {}\n").unwrap();
    fixture.user.git(&web, &["add", "."]);
    fixture
        .user
        .git(&web, &["commit", "--quiet", "-m", "the feature"]);
    fixture.user.git(&web, &["checkout", "--quiet", "main"]);
    fixture.git(&web, &["rev-parse", "--short", "feature/x"])
}

#[test]
fn a_workspace_starts_on_an_existing_local_branch() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    let commit = local_feature(&fixture);

    fixture.create(json!({"branch": "feature/x"})).unwrap();

    assert_eq!(fixture.settled("login")["state"], "ready");
    let web = fixture.workspace("login").join("web");
    assert_eq!(
        fixture.git(&web, &["symbolic-ref", "--short", "HEAD"]),
        "feature/x"
    );
    assert_eq!(fixture.git(&web, &["rev-parse", "--short", "HEAD"]), commit);
    // The other repositories, which never had it, start it from their base.
    let lib = fixture.workspace("login").join("lib");
    assert_eq!(
        fixture.git(&lib, &["symbolic-ref", "--short", "HEAD"]),
        "feature/x"
    );
    let shown = fixture.show("login").unwrap();
    assert_eq!(shown["branch"], "feature/x");
    assert_eq!(shown["repositories"][0]["branch"], "feature/x");
    // The base is what it is compared against, not where it started.
    assert_eq!(shown["repositories"][0]["ahead"], 1);
}

#[test]
fn a_workspace_starts_on_a_branch_only_the_remote_has() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    let commit = local_feature(&fixture);
    let web = fixture.folder.join("web");
    fixture
        .user
        .git(&web, &["push", "--quiet", "origin", "feature/x"]);
    fixture
        .user
        .git(&web, &["branch", "--quiet", "-D", "feature/x"]);
    fixture
        .user
        .git(&web, &["update-ref", "-d", "refs/remotes/origin/feature/x"]);

    fixture.create(json!({"branch": "feature/x"})).unwrap();

    assert_eq!(fixture.settled("login")["state"], "ready");
    let worktree = fixture.workspace("login").join("web");
    assert_eq!(
        fixture.git(&worktree, &["symbolic-ref", "--short", "HEAD"]),
        "feature/x"
    );
    assert_eq!(
        fixture.git(&worktree, &["rev-parse", "--short", "HEAD"]),
        commit
    );
    assert_eq!(
        fixture.git(&worktree, &["rev-parse", "--abbrev-ref", "@{upstream}"]),
        "origin/feature/x"
    );
}

#[test]
fn a_branch_checked_out_elsewhere_is_refused_naming_the_worktree() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    local_feature(&fixture);
    let elsewhere = fixture.user.path("work/elsewhere");
    fixture.user.git(
        &fixture.folder.join("web"),
        &[
            "worktree",
            "add",
            "--quiet",
            elsewhere.to_str().unwrap(),
            "feature/x",
        ],
    );

    let (code, message) = fixture.create(json!({"branch": "feature/x"})).unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains(&format!(
            "the branch feature/x is checked out in {} for web",
            elsewhere.display()
        )),
        "{message}"
    );
    assert!(!fixture.workspace("login").exists());
    assert_eq!(fixture.show("login").unwrap_err().0, "not-found");
}

#[test]
fn a_switch_in_a_workspace_moves_its_recorded_branch_and_the_window_shows_it() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    fixture.settled("login");
    for repository in ["web", "api", "lib"] {
        let worktree = fixture.workspace("login").join(repository);
        fixture
            .user
            .git(&worktree, &["switch", "--quiet", "-c", "feature/y"]);
    }

    let shown = fixture.show("login").unwrap();

    assert_eq!(shown["branch"], "feature/y");
    let listed = fixture
        .user
        .call("workspace.list", json!({"project": "app"}))
        .unwrap();
    assert!(
        listed.to_string().contains("\"branch\":\"feature/y\""),
        "{listed}"
    );
    // The window's lines of the workspace say the branch git is on.
    let lines = flottille_window::actions::RepositoryStatus::of_workspace(&shown);
    assert!(
        lines
            .iter()
            .all(|line| line.line().starts_with("feature/y ·")),
        "{lines:?}"
    );
    // Said once: a second read finds nothing to follow.
    fixture.show("login").unwrap();
    let changed: Vec<Value> = fixture
        .user
        .watch(&["--after", "0"])
        .within(Duration::from_millis(500))
        .into_iter()
        .filter(|event| event["name"] == "workspace.changed")
        .collect();
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert_eq!(changed[0]["data"]["workspace"], "login");
    assert_eq!(changed[0]["data"]["branch"], "feature/y");
    assert_eq!(changed[0]["data"]["was"], "app/login");
}

#[test]
fn removal_checks_the_branch_the_worktree_is_on() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    fixture.settled("login");
    let lib = fixture.workspace("login").join("lib");
    fixture
        .user
        .git(&lib, &["switch", "--quiet", "-c", "feature/w"]);
    std::fs::write(lib.join("feature.rs"), "fn f() {}\n").unwrap();
    fixture.user.git(&lib, &["add", "."]);
    fixture
        .user
        .git(&lib, &["commit", "--quiet", "-m", "add the feature"]);
    let commit = fixture.git(&lib, &["rev-parse", "--short", "HEAD"]);

    let (code, message) = fixture.remove("login").unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains(&format!(
            "lib has commits on no remote, kept on its branch feature/w (1 commit): {commit} add the feature"
        )),
        "{message}"
    );
}

#[test]
fn the_default_branch_name_is_refused_when_it_already_exists() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    let web = fixture.folder.join("web");
    fixture
        .user
        .git(&web, &["branch", "--quiet", "app/login", "develop"]);

    let (code, message) = fixture.create(json!({})).unwrap_err();

    // Only a branch the user names is resumed: a leftover of an earlier workspace is not.
    assert_eq!(code, "refused");
    assert!(
        message.contains("the branch app/login already exists in web"),
        "{message}"
    );
}

#[test]
fn removal_keeps_a_branch_the_workspace_resumed() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    local_feature(&fixture);
    let web = fixture.folder.join("web");
    // The user's own branch, already in the base: removal would see it as landed.
    fixture
        .user
        .git(&web, &["branch", "--quiet", "-f", "feature/x", "develop"]);
    fixture.create(json!({"branch": "feature/x"})).unwrap();
    fixture.settled("login");

    fixture.remove("login").unwrap();

    // Flottille did not make it: it is the user's, and stays.
    assert_eq!(
        fixture.git(&web, &["branch", "--list", "feature/x"]).trim(),
        "feature/x"
    );
}

impl Fixture {
    fn rename_branch(&self, params: Value) -> Result<Value, (String, String)> {
        let mut asked = json!({"project": "app", "name": "login"});
        asked
            .as_object_mut()
            .unwrap()
            .extend(params.as_object().unwrap().clone());
        self.user.call("workspace.rename_branch", asked)
    }

    /// The branch the worktree of `repository` in the workspace `login` is on.
    fn branch_of(&self, repository: &str) -> String {
        self.git(
            &self.workspace("login").join(repository),
            &["symbolic-ref", "--short", "HEAD"],
        )
    }

    /// Whether `repository`'s own checkout has the local branch `branch`.
    fn has_local_branch(&self, repository: &str, branch: &str) -> bool {
        !self
            .git(&self.folder.join(repository), &["branch", "--list", branch])
            .is_empty()
    }
}

/// A ready workspace `login` over `web` and `api`, on the branch `app/login`.
fn ready_over_web_and_api(fixture: &Fixture) {
    fixture.configure("");
    fixture
        .create(json!({"repositories": ["web", "api"]}))
        .unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
}

#[test]
fn an_unpushed_branch_is_renamed_in_every_repository() {
    let fixture = Fixture::new(false);
    ready_over_web_and_api(&fixture);
    let watch = fixture.user.watch(&["--after", "0"]);

    let renamed = fixture
        .rename_branch(json!({"branch": "fix/ABC-12-login"}))
        .unwrap();

    assert_eq!(renamed["branch"], "fix/ABC-12-login", "{renamed}");
    for repository in ["web", "api"] {
        assert_eq!(fixture.branch_of(repository), "fix/ABC-12-login");
        assert!(
            !fixture.has_local_branch(repository, "app/login"),
            "{repository}"
        );
        assert!(fixture.has_local_branch(repository, "fix/ABC-12-login"));
    }
    // The record follows, and so does what reads it.
    let shown = fixture.show("login").unwrap();
    assert_eq!(shown["branch"], "fix/ABC-12-login", "{shown}");
    let events = watch.until(|event| event["name"] == "workspace.changed");
    let changed = events.last().unwrap();
    assert_eq!(changed["data"]["branch"], "fix/ABC-12-login", "{changed}");
    assert_eq!(changed["data"]["was"], "app/login", "{changed}");
    assert_eq!(changed["data"]["workspace"], "login", "{changed}");
}

#[test]
fn one_repository_is_renamed_when_it_is_named() {
    let fixture = Fixture::new(false);
    ready_over_web_and_api(&fixture);

    fixture
        .rename_branch(json!({"branch": "fix/ABC-12-login", "repository": "web"}))
        .unwrap();

    assert_eq!(fixture.branch_of("web"), "fix/ABC-12-login");
    assert_eq!(fixture.branch_of("api"), "app/login");
    // The repositories are on different branches: the record is left as it is.
    assert_eq!(fixture.show("login").unwrap()["branch"], "app/login");

    let (code, message) = fixture
        .rename_branch(json!({"branch": "fix/other", "repository": "lib"}))
        .unwrap_err();
    assert_eq!(code, "refused");
    assert!(
        message.contains("lib is not a repository of the workspace login"),
        "{message}"
    );
}

#[test]
fn a_pushed_branch_is_refused_naming_why() {
    let fixture = Fixture::new(false);
    ready_over_web_and_api(&fixture);
    let api = fixture.workspace("login").join("api");
    fixture
        .user
        .git(&api, &["push", "--quiet", "origin", "app/login"]);

    let (code, message) = fixture
        .rename_branch(json!({"branch": "fix/ABC-12-login"}))
        .unwrap_err();

    assert_eq!(code, "refused");
    assert_eq!(
        message,
        "the branch app/login is on origin in api: renaming it would leave the remote one behind"
    );
    // Nothing is renamed, the repository that could be included.
    assert_eq!(fixture.branch_of("web"), "app/login");
    assert_eq!(fixture.branch_of("api"), "app/login");
    assert_eq!(fixture.show("login").unwrap()["branch"], "app/login");
}

#[test]
fn a_branch_a_remote_has_but_was_not_fetched_is_refused() {
    let fixture = Fixture::new(false);
    ready_over_web_and_api(&fixture);
    let web = fixture.workspace("login").join("web");
    fixture
        .user
        .git(&web, &["push", "--quiet", "origin", "app/login"]);
    // Another clone's push is not in this repository's tracking refs.
    fixture.user.git(
        &fixture.folder.join("web"),
        &["update-ref", "-d", "refs/remotes/origin/app/login"],
    );

    let (_, message) = fixture
        .rename_branch(json!({"branch": "fix/ABC-12-login"}))
        .unwrap_err();

    assert!(message.contains("is on origin in web"), "{message}");
}

#[test]
fn a_branch_with_a_pull_request_is_refused_naming_it() {
    let fixture = Fixture::of(User::new().with_fake_gh(), false);
    ready_over_web_and_api(&fixture);
    fixture.user.git(
        &fixture.folder.join("web"),
        &["remote", "set-url", "origin", "git@github.com:acme/web.git"],
    );
    fixture
        .user
        .call(
            "project.set_settings",
            json!({"name": "app", "repositories": [
                {"path": "web", "forge": {"kind": "github", "repository": "acme/web"}}
            ]}),
        )
        .unwrap();
    fixture.user.gh_script(json!({
        "pulls": {"acme/web": {"app/login": {
            "number": 12, "title": "Add the login page", "state": "OPEN", "isDraft": false,
            "headRefOid": "aaaaaaa1", "baseRefName": "main",
            "url": "https://github.com/acme/web/pull/12",
            "statusCheckRollup": [], "comments": [], "reviews": []
        }}}
    }));

    let (code, message) = fixture
        .rename_branch(json!({"branch": "fix/ABC-12-login"}))
        .unwrap_err();

    assert_eq!(code, "refused");
    assert_eq!(
        message,
        "the branch app/login has the pull request #12 in web: renaming it would leave the pull \
         request on the old name"
    );
    assert_eq!(fixture.branch_of("web"), "app/login");
}

#[test]
fn a_resumed_branch_is_refused() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    let api = fixture.folder.join("api");
    fixture
        .user
        .git(&api, &["branch", "--quiet", "feature/x", "develop"]);
    fixture
        .create(json!({"repositories": ["web", "api"], "branch": "feature/x"}))
        .unwrap();
    fixture.settled("login");

    let (code, message) = fixture
        .rename_branch(json!({"branch": "fix/ABC-12-login"}))
        .unwrap_err();

    assert_eq!(code, "refused");
    assert_eq!(
        message,
        "the branch feature/x was the user's before the workspace in api, which resumed it: only \
         a branch the workspace started is renamed"
    );
    assert_eq!(fixture.branch_of("web"), "feature/x");
    assert_eq!(fixture.branch_of("api"), "feature/x");
    assert!(fixture.has_local_branch("api", "feature/x"));
}

#[test]
fn a_name_already_taken_or_invalid_is_refused() {
    let fixture = Fixture::new(false);
    ready_over_web_and_api(&fixture);
    let api = fixture.folder.join("api");
    fixture
        .user
        .git(&api, &["branch", "--quiet", "taken", "develop"]);

    for branch in ["release.lock/1", "login@{1}", "feature/.hidden"] {
        let (code, message) = fixture
            .rename_branch(json!({"branch": branch}))
            .unwrap_err();
        assert_eq!(code, "refused");
        assert_eq!(
            message,
            format!("{branch} is not a branch name git accepts")
        );
    }

    let (code, message) = fixture
        .rename_branch(json!({"branch": "taken"}))
        .unwrap_err();
    assert_eq!(code, "refused");
    assert_eq!(
        message,
        "the branch taken already exists in api: choose another name"
    );

    // Checked out in the main checkout of a repository: it is said so.
    fixture.user.git(&api, &["switch", "--quiet", "taken"]);
    let (_, message) = fixture
        .rename_branch(json!({"branch": "taken"}))
        .unwrap_err();
    assert!(
        message.contains(&format!(
            "the branch taken is checked out in {} for api",
            api.display()
        )),
        "{message}"
    );

    let (_, message) = fixture
        .rename_branch(json!({"branch": "app/login"}))
        .unwrap_err();
    assert_eq!(message, "web is on the branch app/login already");
    for repository in ["web", "api"] {
        assert_eq!(fixture.branch_of(repository), "app/login");
    }
}

#[test]
fn a_branch_is_not_renamed_while_the_workspace_is_being_prepared() {
    let fixture = Fixture::new(false);
    let slow = fixture.script("slow.sh", "sleep 5\n");
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {}\"\nrepository = \"web\"\n",
        slow.display()
    ));
    fixture.create(json!({"repositories": ["web"]})).unwrap();

    let (code, message) = fixture
        .rename_branch(json!({"branch": "fix/ABC-12-login"}))
        .unwrap_err();

    assert_eq!(code, "refused");
    assert!(message.contains("is being prepared"), "{message}");
}

/// A project file that names no folder for its workspaces: it follows the user's default.
fn following_the_default(fixture: &Fixture) {
    fixture.user.write_project_file(
        "app",
        &format!(
            "folder = \"{}\"\n[[repositories]]\npath = \"web\"\nbase = [\"develop\", \"main\"]\n",
            fixture.folder.display()
        ),
    );
}

fn set_default(fixture: &Fixture, params: Value) -> Result<Value, (String, String)> {
    fixture.user.call("workspaces_folder.set", params)
}

#[test]
fn the_default_workspaces_folder_is_flottille_s_data_folder() {
    let fixture = Fixture::new(false);
    following_the_default(&fixture);

    let shown = fixture
        .user
        .call("workspaces_folder.show", json!({}))
        .unwrap();
    let project = fixture.user.call("project.show", json!({"name": "app"}));

    assert_eq!(shown["place"], "data");
    assert_eq!(shown["path"], Value::Null);
    assert_eq!(
        project.unwrap()["workspaces_root"],
        fixture
            .user
            .path("data/flottille/workspaces/app")
            .to_str()
            .unwrap()
    );
}

#[test]
fn beside_the_project_puts_workspaces_in_project_work() {
    let fixture = Fixture::new(false);
    following_the_default(&fixture);

    set_default(&fixture, json!({"place": "beside"})).unwrap();
    fixture.create(json!({})).unwrap();

    assert_eq!(fixture.settled("login")["state"], "ready");
    assert!(fixture.workspace("login").join("web/README.md").is_file());
    assert_eq!(
        std::fs::read_to_string(fixture.user.path("config/flottille/workspaces.toml")).unwrap(),
        "place = \"beside\"\n"
    );
}

#[test]
fn a_folder_of_my_own_replaces_project_and_expands_home() {
    let fixture = Fixture::new(false);
    following_the_default(&fixture);

    let shown = set_default(
        &fixture,
        json!({"place": "own", "path": "~/Worktrees/<project>"}),
    )
    .unwrap();
    fixture.create(json!({})).unwrap();

    // What the user typed is what is kept and shown; the folder it names is the project's.
    assert_eq!(shown["path"], "~/Worktrees/<project>");
    assert_eq!(fixture.settled("login")["state"], "ready");
    assert!(
        fixture
            .user
            .path("home/Worktrees/app/login/web/README.md")
            .is_file()
    );
}

#[test]
fn a_relative_folder_is_refused_naming_the_field() {
    let fixture = Fixture::new(false);
    following_the_default(&fixture);
    let file = fixture.user.path("config/flottille/workspaces.toml");

    let (code, message) = set_default(
        &fixture,
        json!({"place": "own", "path": "worktrees/<project>"}),
    )
    .unwrap_err();
    assert_eq!(code, "invalid-params");
    assert!(message.starts_with("path: must be absolute"), "{message}");
    assert!(!file.exists(), "nothing is written");

    let (_, message) = set_default(
        &fixture,
        json!({"project": "app", "own": "worktrees/<project>"}),
    )
    .unwrap_err();
    assert!(
        message.contains("workspaces_root: must be absolute"),
        "{message}"
    );
    let text = std::fs::read_to_string(fixture.user.project_file("app")).unwrap();
    assert!(!text.contains("workspaces_root"), "{text}");
}

/// A folder nothing can be made in, made writable again when dropped so that the temporary
/// folder can be removed.
struct ReadOnly(PathBuf);

impl ReadOnly {
    fn new(path: PathBuf) -> ReadOnly {
        std::fs::create_dir_all(&path).unwrap();
        set_mode(&path, 0o555);
        ReadOnly(path)
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        set_mode(&self.0, 0o755);
    }
}

fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// A read-only folder is written by root all the same: such a test says so and stops there.
fn as_root_the_folder_would_be_written() -> bool {
    // SAFETY: getuid has no precondition and cannot fail.
    let root = unsafe { libc::getuid() } == 0;
    if root {
        eprintln!("skipped: running as root, which writes in a read-only folder");
    }
    root
}

#[test]
fn a_workspaces_folder_the_daemon_cannot_make_is_refused() {
    if as_root_the_folder_would_be_written() {
        return;
    }
    let fixture = Fixture::new(false);
    following_the_default(&fixture);
    let blocked = ReadOnly::new(fixture.user.path("srv/nowhere"));
    let file = fixture.user.path("config/flottille/workspaces.toml");

    let (code, message) = set_default(
        &fixture,
        json!({"place": "own", "path": format!("{}/<project>", blocked.0.display())}),
    )
    .unwrap_err();
    assert_eq!(code, "refused");
    assert_eq!(
        message,
        format!("{}/app: permission denied", blocked.0.display())
    );
    assert!(!file.exists(), "a folder that cannot be made is never kept");
    assert!(
        std::fs::read_dir(&blocked.0).unwrap().next().is_none(),
        "the probe leaves nothing behind"
    );

    // A project's own folder is checked the same way, and its file is left as it was.
    let before = std::fs::read_to_string(fixture.user.project_file("app")).unwrap();
    let (code, message) = set_default(
        &fixture,
        json!({"project": "app", "own": format!("{}/<project>", blocked.0.display())}),
    )
    .unwrap_err();
    assert_eq!(code, "refused");
    assert_eq!(
        message,
        format!("{}/app: permission denied", blocked.0.display())
    );
    assert_eq!(
        std::fs::read_to_string(fixture.user.project_file("app")).unwrap(),
        before
    );

    // The daemon goes on, and a folder it can make is kept, the probe removed.
    let usable = fixture.user.path("Worktrees");
    let shown = set_default(
        &fixture,
        json!({"place": "own", "path": format!("{}/<project>", usable.display())}),
    )
    .unwrap();
    assert_eq!(shown["place"], "own");
    assert!(file.is_file());
    assert!(
        !usable.exists(),
        "what the probe made is removed: {}",
        usable.display()
    );
}

#[test]
fn a_workspace_in_a_folder_that_became_unusable_fails_saying_why() {
    if as_root_the_folder_would_be_written() {
        return;
    }
    let fixture = Fixture::new(false);
    following_the_default(&fixture);
    let parent = fixture.user.path("srv/worktrees");
    std::fs::create_dir_all(&parent).unwrap();
    set_default(
        &fixture,
        json!({"place": "own", "path": format!("{}/<project>", parent.display())}),
    )
    .unwrap();
    let blocked = ReadOnly::new(parent);

    let (code, message) = fixture.create(json!({})).unwrap_err();

    assert_eq!(code, "refused");
    assert_eq!(
        message,
        format!("{}/app: permission denied", blocked.0.display())
    );
    let listed = fixture
        .user
        .call("workspace.list", json!({"project": "app"}))
        .unwrap();
    assert_eq!(
        listed["workspaces"],
        json!([]),
        "no workspace is recorded: {listed}"
    );
    // The daemon goes on: the folder usable again, the same call works.
    set_mode(&blocked.0, 0o755);
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
}

#[test]
fn a_project_s_own_folder_wins_over_the_default() {
    let fixture = Fixture::new(false);
    following_the_default(&fixture);
    set_default(&fixture, json!({"place": "beside"})).unwrap();

    let own = fixture.user.path("elsewhere/<project>");
    let shown = set_default(
        &fixture,
        json!({"project": "app", "own": own.to_str().unwrap()}),
    )
    .unwrap();
    fixture.create(json!({})).unwrap();

    assert_eq!(shown["own"], own.to_str().unwrap());
    assert_eq!(
        shown["folder"],
        fixture.user.path("elsewhere/app").to_str().unwrap()
    );
    assert_eq!(
        shown["default_folder"],
        fixture.root().to_str().unwrap(),
        "the page says what the default would give"
    );
    assert_eq!(fixture.settled("login")["state"], "ready");
    assert!(fixture.user.path("elsewhere/app/login/web").is_dir());
    assert!(!fixture.workspace("login").exists());

    // Removing it, the project follows the default again, and its file says so.
    let shown = set_default(&fixture, json!({"project": "app", "own": null})).unwrap();
    assert_eq!(shown["own"], Value::Null);
    assert_eq!(shown["folder"], fixture.root().to_str().unwrap());
}

#[test]
fn changing_the_folder_moves_no_existing_workspace() {
    let fixture = Fixture::new(false);
    following_the_default(&fixture);
    fixture.create(json!({"name": "first"})).unwrap();
    let first = fixture.settled("first");
    let before = first["folder"].as_str().unwrap().to_owned();
    assert!(before.starts_with(fixture.user.path("data").to_str().unwrap()));

    set_default(&fixture, json!({"place": "beside"})).unwrap();
    fixture.create(json!({"name": "second"})).unwrap();

    let after = fixture.settled("first");
    assert_eq!(after["folder"], before.as_str(), "its record keeps it");
    assert!(Path::new(&before).join("web/README.md").is_file());
    assert!(!fixture.workspace("first").exists());
    assert_eq!(fixture.settled("second")["state"], "ready");
    assert!(fixture.workspace("second").join("web").is_dir());
}

#[test]
fn an_invalid_path_in_workspaces_toml_hides_no_project() {
    let fixture = Fixture::new(false);
    following_the_default(&fixture);
    let file = fixture.user.path("config/flottille/workspaces.toml");

    for (text, why) in [
        (
            "place = \"own\"\npath = \"worktrees/<project>\"\n",
            "path: must be absolute",
        ),
        ("place = \"own\"\npath = \"\"\n", "path: must not be empty"),
        (
            "place = \"own\"\npath = \"~other/<project>\"\n",
            "path: must be absolute",
        ),
        (
            "place = \"own\"\npath = \"~/Worktrees\"\n",
            "path: must hold <project>",
        ),
    ] {
        std::fs::write(&file, text).unwrap();

        let listed = fixture.user.call("project.list", json!({})).unwrap();
        let shown = fixture
            .user
            .call("workspaces_folder.show", json!({}))
            .unwrap();
        let project = fixture
            .user
            .call("workspaces_folder.show", json!({"project": "app"}))
            .unwrap();
        let root = fixture.user.call("project.show", json!({"name": "app"}));

        assert_eq!(listed["projects"][0]["name"], "app", "{text}");
        assert_eq!(listed["errors"], json!([]), "{text}");
        assert_eq!(shown["place"], "data", "{text}");
        let error = shown["error"].as_str().unwrap();
        assert!(error.starts_with("workspaces.toml: "), "{error}");
        assert!(error.contains(why), "{text}: {error}");
        // The project page and `project show` say the default is not followed.
        assert_eq!(project["fallback"], shown["error"], "{text}");
        let root = root.unwrap();
        assert_eq!(
            root["workspaces_root"],
            fixture
                .user
                .path("data/flottille/workspaces/app")
                .to_str()
                .unwrap()
        );
        assert_eq!(root["workspaces_default_error"], shown["error"], "{text}");
    }
}

#[test]
fn project_show_says_when_the_default_is_not_followed() {
    let fixture = Fixture::new(false);
    following_the_default(&fixture);
    let show = || {
        let output = fixture.user.run(&["project", "show", "app"]);
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    assert!(!show().contains("not followed"), "{}", show());

    std::fs::write(
        fixture.user.path("config/flottille/workspaces.toml"),
        "place = \"own\"\npath = \"relative\"\n",
    )
    .unwrap();

    let text = show();
    assert!(
        text.contains("workspaces.toml is not followed, the data folder is used: "),
        "{text}"
    );
}

/// The refusal of the daemon to keep `params`, which writes nothing.
fn refused(fixture: &Fixture, params: Value) -> String {
    let file = fixture.user.path("config/flottille/workspaces.toml");
    let before = std::fs::read_to_string(&file).ok();
    let (_, message) = set_default(fixture, params).unwrap_err();
    assert_eq!(std::fs::read_to_string(&file).ok(), before, "{message}");
    message
}

#[test]
fn a_folder_inside_a_repository_of_the_project_is_refused() {
    let fixture = Fixture::new(false);
    following_the_default(&fixture);
    let inside = fixture.folder.join("web/wt");

    let message = refused(
        &fixture,
        json!({"project": "app", "own": inside.to_str().unwrap()}),
    );
    assert!(message.contains("is inside the repository"), "{message}");
    assert!(message.contains("workspaces_root"), "{message}");
    let text = std::fs::read_to_string(fixture.user.project_file("app")).unwrap();
    assert!(!text.contains("workspaces_root"), "{text}");

    // As a default, it is refused for the project it would land in.
    let default = fixture.folder.join("web/<project>");
    let message = refused(
        &fixture,
        json!({"place": "own", "path": default.to_str().unwrap()}),
    );
    assert!(message.contains("is inside the repository"), "{message}");
    assert!(message.contains("for the project app"), "{message}");
}

#[test]
fn a_folder_inside_flottille_s_config_or_data_folder_is_refused() {
    let fixture = Fixture::new(false);
    following_the_default(&fixture);
    let config = fixture.user.path("config/flottille/<project>");
    let message = refused(
        &fixture,
        json!({"place": "own", "path": config.to_str().unwrap()}),
    );
    assert!(message.contains("configuration folder"), "{message}");
    let data = fixture.user.path("data/flottille/state/<project>");
    let message = refused(
        &fixture,
        json!({"project": "app", "own": data.to_str().unwrap()}),
    );
    assert!(message.contains("data folder"), "{message}");

    // The data folder's own workspaces/ is where they go by default: allowed, for both.
    let workspaces = fixture.user.path("data/flottille/workspaces/<project>");
    set_default(
        &fixture,
        json!({"place": "own", "path": workspaces.to_str().unwrap()}),
    )
    .unwrap();
    set_default(
        &fixture,
        json!({"project": "app", "own": workspaces.to_str().unwrap()}),
    )
    .unwrap();
}

#[test]
fn the_home_folder_itself_is_refused() {
    let fixture = Fixture::new(false);
    following_the_default(&fixture);

    let message = refused(&fixture, json!({"project": "app", "own": "~"}));
    assert!(message.contains("your home folder itself"), "{message}");
    // `<project>/..` leads back to it.
    let message = refused(&fixture, json!({"place": "own", "path": "~/<project>/.."}));
    assert!(message.contains("your home folder itself"), "{message}");
}

#[test]
fn an_own_default_without_project_is_refused() {
    let fixture = Fixture::new(false);
    following_the_default(&fixture);

    let message = refused(&fixture, json!({"place": "own", "path": "~/Worktrees"}));

    assert_eq!(
        message,
        "path: must hold <project>, or every project would share one folder"
    );
}

// The project's branch format (#466): a branch a workspace starts or renames to must match it; a
// branch the workspace resumed was named before, and is never refused for its name.

/// The format of the branches of the tests: a type, a ticket's key, a slug.
const FORMAT: &str = "^(feat|fix|chore)/[A-Z]+-[0-9]+-[a-z0-9-]+$";

impl Fixture {
    /// Puts the branch format at the top of the project's file, as the Settings would.
    fn with_branch_format(&self) {
        let file = self.user.project_file("app");
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(file, format!("branch_format = '{FORMAT}'\n{text}")).unwrap();
    }
}

#[test]
fn a_branch_that_does_not_match_the_format_is_refused_naming_the_pattern() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.with_branch_format();

    // The default `<branch prefix>/<name>` as a branch named.
    for (asked, branch) in [
        (json!({"repositories": ["web"]}), "app/login"),
        (
            json!({"repositories": ["web"], "branch": "feature/login"}),
            "feature/login",
        ),
    ] {
        let (code, message) = fixture.create(asked).unwrap_err();
        assert_eq!(code, "refused", "{message}");
        assert!(message.contains(FORMAT), "{message}");
        assert!(message.contains(branch), "{message}");
    }
    assert!(!fixture.workspace("login").exists());
    assert!(!fixture.has_local_branch("web", "app/login"));
    assert!(!fixture.has_local_branch("web", "feature/login"));

    // A rename to a branch outside the format is refused too, nothing renamed.
    fixture
        .create(json!({"repositories": ["web"], "branch": "fix/ABC-12-login"}))
        .unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    let (code, message) = fixture
        .rename_branch(json!({"branch": "login-again"}))
        .unwrap_err();
    assert_eq!(code, "refused");
    assert!(message.contains(FORMAT), "{message}");
    assert!(message.contains("login-again"), "{message}");
    assert_eq!(fixture.branch_of("web"), "fix/ABC-12-login");
}

#[test]
fn a_matching_branch_is_created() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.with_branch_format();

    let created = fixture
        .create(json!({"repositories": ["web"], "branch": "feat/ABC-8-pickup-dashboard"}))
        .unwrap();

    assert_eq!(created["branch"], "feat/ABC-8-pickup-dashboard");
    assert_eq!(fixture.settled("login")["state"], "ready");
    assert_eq!(fixture.branch_of("web"), "feat/ABC-8-pickup-dashboard");
    // A rename within the format goes through.
    let renamed = fixture
        .rename_branch(json!({"branch": "fix/ABC-8-pickup-dashboard"}))
        .unwrap();
    assert_eq!(renamed["branch"], "fix/ABC-8-pickup-dashboard", "{renamed}");
}

#[test]
fn a_resumed_branch_is_never_refused_for_its_name() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.with_branch_format();
    let web = fixture.folder.join("web");
    // The user's own branch, made before the format: the workspace takes it as it is.
    fixture
        .user
        .git(&web, &["branch", "--quiet", "legacy-work", "develop"]);

    let created = fixture
        .create(json!({"repositories": ["web"], "branch": "legacy-work"}))
        .unwrap();

    assert_eq!(created["branch"], "legacy-work");
    assert_eq!(created["repositories"][0]["resumed"], true, "{created}");
    assert_eq!(fixture.settled("login")["state"], "ready");
    assert_eq!(fixture.branch_of("web"), "legacy-work");

    // One the remote alone has is resumed the same.
    fixture.remove("login").unwrap();
    fixture.user.git(
        &web,
        &["push", "--quiet", "origin", "legacy-work:old/remote-only"],
    );
    let created = fixture
        .create(json!({"repositories": ["web"], "branch": "old/remote-only", "name": "other"}))
        .unwrap();
    assert_eq!(created["branch"], "old/remote-only");
}

#[test]
fn a_named_branch_outside_the_format_that_exists_nowhere_is_refused_before_any_fetch() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.with_branch_format();
    let web = fixture.folder.join("web");
    let tracking = || fixture.git(&web, &["rev-parse", "refs/remotes/origin/develop"]);
    let before = tracking();
    // develop moves on the remote: a fetch would bring it into the tracking ref.
    let other = fixture.user.path("other-web");
    fixture.user.git(
        &fixture.user.path(""),
        &[
            "clone",
            "--quiet",
            "--branch",
            "develop",
            fixture.remote("web").to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    std::fs::write(other.join("MOVED.md"), "moved\n").unwrap();
    fixture.user.git(&other, &["add", "."]);
    fixture
        .user
        .git(&other, &["commit", "--quiet", "-m", "moved"]);
    fixture
        .user
        .git(&other, &["push", "--quiet", "origin", "develop"]);

    let (code, message) = fixture
        .create(json!({"repositories": ["web"], "branch": "feature/login"}))
        .unwrap_err();

    assert_eq!(code, "refused");
    assert!(message.contains(FORMAT), "{message}");
    assert_eq!(tracking(), before, "fetched before the refusal");
}

// A workspace in use (`docs/design.md` §5.1).

/// A fixture whose user has the fake agent, and the workspace `login` ready.
fn with_an_agent_s_place(user: User) -> Fixture {
    let fixture = Fixture::of(user, false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    fixture
}

/// An agent the user starts in the workspace `login`: its id.
fn agent_in_login(fixture: &Fixture) -> String {
    fixture
        .user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "login", "message": "hello"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn agent_state(fixture: &Fixture, agent: &str) -> String {
    fixture.user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == agent)
        .map(|a| a["state"].as_str().unwrap().to_owned())
        .unwrap()
}

#[test]
fn the_user_cannot_remove_a_workspace_an_agent_works_in() {
    let fixture = with_an_agent_s_place(User::with_fake_agent());
    let agent = agent_in_login(&fixture);

    let (code, message) = fixture.remove("login").unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains(&format!("the agent {agent} works in it")),
        "the agent is named: {message}"
    );
    assert!(message.contains("nothing was touched"), "{message}");
    assert!(fixture.show("login").is_ok(), "the workspace stays");
    assert!(fixture.workspace("login").join("web").exists());
}

#[test]
fn the_user_removes_a_workspace_once_its_agents_have_ended() {
    let fixture = with_an_agent_s_place(User::with_fake_agent());
    let agent = agent_in_login(&fixture);
    fixture
        .user
        .call("agent.stop", json!({"agent": agent}))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while agent_state(&fixture, &agent) != "ended" {
        assert!(Instant::now() < deadline, "the agent never ended");
        std::thread::sleep(Duration::from_millis(50));
    }

    fixture.remove("login").unwrap();

    assert!(fixture.show("login").is_err(), "the workspace is gone");
    assert!(!fixture.workspace("login").exists());
}

/// A user whose `git` is a script that runs the real one, but holds `git worktree remove` until
/// the test releases it: `held` exists once it waits, `release` lets it go on.
fn holding_removals() -> (User, PathBuf, PathBuf) {
    let user = User::with_fake_agent();
    let real = std::process::Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    let real = String::from_utf8(real.stdout).unwrap().trim().to_owned();
    let (bin, held, release) = (
        user.path("fake-git"),
        user.path("removal-held"),
        user.path("removal-released"),
    );
    std::fs::create_dir_all(&bin).unwrap();
    let script = bin.join("git");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\ncase \"$*\" in *\"worktree remove\"*)\n  touch '{}'\n  while [ ! -e '{}' ]; \
             do sleep 0.05; done;;\nesac\nexec '{real}' \"$@\"\n",
            held.display(),
            release.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    // The daemon's own git is the one found at its start, not the `PATH`'s first.
    (
        user.with_env("FLOTTILLE_TEST_GIT", script.to_str().unwrap()),
        held,
        release,
    )
}

/// Runs `during` while the user's removal of `login` is held mid-way, then lets it end: it must
/// succeed.
fn during_a_removal(fixture: &Fixture, held: &Path, release: &Path, during: impl FnOnce()) {
    std::thread::scope(|scope| {
        let removal = scope.spawn(|| fixture.remove("login"));
        let deadline = Instant::now() + Duration::from_secs(30);
        while !held.exists() {
            assert!(Instant::now() < deadline, "the removal never reached git");
            std::thread::sleep(Duration::from_millis(20));
        }
        during();
        std::fs::write(release, "").unwrap();
        removal.join().unwrap().unwrap();
    });
}

#[test]
fn an_agent_cannot_start_in_a_workspace_being_removed() {
    let (user, held, release) = holding_removals();
    let fixture = with_an_agent_s_place(user);

    let mut refused = None;
    during_a_removal(&fixture, &held, &release, || {
        refused = Some(fixture.user.call(
            "agent.run",
            json!({"project": "app", "workspace": "login", "message": "hello"}),
        ));
    });

    let (code, message) = refused.unwrap().unwrap_err();
    assert_eq!(code, "refused");
    assert!(
        message.contains("workspace login of project app is being removed"),
        "{message}"
    );
    let agents = fixture.user.call("agent.list", json!({})).unwrap();
    assert_eq!(agents["agents"], json!([]), "no agent was made");
}

#[test]
fn a_refusal_during_a_removal_says_it_is_being_removed() {
    let (user, held, release) = holding_removals();
    let fixture = with_an_agent_s_place(user);

    let mut refusals = Vec::new();
    during_a_removal(&fixture, &held, &release, || {
        refusals.push(fixture.remove("login").unwrap_err());
        refusals.push(
            fixture
                .user
                .call(
                    "workspace.prepare",
                    json!({"project": "app", "name": "login"}),
                )
                .unwrap_err(),
        );
    });

    for (code, message) in refusals {
        assert_eq!(code, "refused");
        assert!(
            message.contains("workspace login of project app is being removed"),
            "{message}"
        );
        assert!(!message.contains("being prepared"), "{message}");
    }
}

/// How long each part of a workspace's making took, as `workspace.show` gives it: the fetches of
/// its repositories, then its steps (`docs/workspaces.md`, "How long it took").
fn timed(workspace: &Value) -> Vec<(String, u64)> {
    let mut parts = Vec::new();
    for repository in workspace["repositories"].as_array().unwrap() {
        if let Some(took) = repository["base"]["fetch"]["duration_ms"].as_u64() {
            parts.push((format!("fetch {}", repository["path"]), took));
        }
    }
    for step in workspace["steps"].as_array().unwrap() {
        if let Some(took) = step["duration_ms"].as_u64() {
            parts.push((format!("{} {}", step["kind"], step["position"]), took));
        }
    }
    parts
}

#[test]
fn each_setup_step_says_how_long_it_took() {
    let fixture = Fixture::new(false);
    let slow = fixture.script("slow.sh", "sleep 0.4\n");
    let fast = fixture.script("fast.sh", "exit 0\n");
    let broken = fixture.script("broken.sh", "sleep 0.2\nexit 3\n");
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {}\"\nrepository = \"lib\"\n\
         [[setup]]\nrun = \"sh {}\"\nrepository = \"lib\"\n\
         [[setup]]\nrun = \"sh {}\"\nrepository = \"lib\"\n\
         [[setup]]\nrun = \"sh {}\"\nrepository = \"lib\"\n",
        fast.display(),
        slow.display(),
        broken.display(),
        fast.display()
    ));
    fixture.create(json!({"repositories": ["lib"]})).unwrap();

    let workspace = fixture.settled("login");

    assert_eq!(workspace["state"], "failed", "{workspace}");
    let steps = workspace["steps"].as_array().unwrap();
    for done in &steps[..2] {
        assert_eq!(done["state"], "done");
        assert!(done["duration_ms"].is_u64(), "a step done is timed: {done}");
        assert!(
            done["started_at"].is_u64(),
            "and says when it started: {done}"
        );
    }
    assert!(
        steps[2]["duration_ms"].as_u64().unwrap() >= 400,
        "a step that sleeps lasts at least that long: {}",
        steps[2]
    );
    assert_eq!(steps[3]["state"], "failed");
    assert!(
        steps[3]["duration_ms"].as_u64().unwrap() >= 200,
        "a failed step is timed too: {}",
        steps[3]
    );
    assert!(
        steps[4].get("duration_ms").is_none(),
        "a step that never ran has no duration: {}",
        steps[4]
    );

    let watch = fixture.user.watch(&["--after", "0"]);
    let done = loop {
        let event = watch.next_event();
        if event["name"] == "workspace.step_done" && event["data"]["position"] == 2 {
            break event;
        }
    };
    assert_eq!(
        done["data"]["duration_ms"], steps[2]["duration_ms"],
        "the event says it as the show does"
    );
}

#[test]
fn the_worktree_and_the_fetch_are_timed_per_repository() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    fixture.create(json!({})).unwrap();

    let workspace = fixture.settled("login");

    assert_eq!(workspace["state"], "ready", "{workspace}");
    let repositories = workspace["repositories"].as_array().unwrap();
    assert_eq!(repositories.len(), 3);
    for repository in repositories {
        let fetch = &repository["base"]["fetch"];
        assert!(fetch["duration_ms"].is_u64(), "{repository}");
        assert!(fetch["started_at"].is_u64(), "{repository}");
        assert_eq!(fetch["outcome"], "fetched", "{repository}");
    }
    for step in workspace["steps"].as_array().unwrap() {
        assert_eq!(step["kind"], "worktree");
        assert!(
            step["duration_ms"].is_u64(),
            "each repository's worktree is timed: {step}"
        );
    }
}

#[test]
fn a_fetch_that_failed_says_so_and_an_offline_creation_has_none() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    // `web` cannot reach its remote: the creation goes on from the tracking ref, as it always did.
    std::fs::remove_dir_all(fixture.remote("web")).unwrap();
    fixture.create(json!({})).unwrap();
    let workspace = fixture.settled("login");
    let by_path = |path: &str| {
        workspace["repositories"]
            .as_array()
            .unwrap()
            .iter()
            .find(|repository| repository["path"] == path)
            .unwrap()
            .clone()
    };
    assert_eq!(by_path("web")["base"]["fetch"]["outcome"], "failed");
    assert!(by_path("web")["base"]["fetch"]["duration_ms"].is_u64());
    assert_eq!(by_path("api")["base"]["fetch"]["outcome"], "fetched");

    fixture
        .create(json!({"name": "offline", "repositories": ["api"], "offline": true}))
        .unwrap();
    let offline = fixture.settled("offline");
    assert!(
        offline["repositories"][0]["base"].get("fetch").is_none(),
        "nothing was fetched, so nothing is timed: {offline}"
    );
}

#[test]
fn a_failed_fetch_is_said_to_have_failed_never_to_have_reached_the_remote() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    std::fs::remove_dir_all(fixture.remote("web")).unwrap();
    fixture.create(json!({"repositories": ["web"]})).unwrap();
    let workspace = fixture.settled("login");
    assert_eq!(workspace["state"], "ready", "{workspace}");

    let output = fixture.user.run(&["workspace", "show", "app", "login"]);
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{text}");
    let line = text
        .lines()
        .find(|line| line.trim_start().starts_with("web:"))
        .unwrap_or_else(|| panic!("the repository's line: {text}"));
    assert!(line.contains("(failed after "), "{line}");
    assert!(!line.contains("to reach"), "{line}");

    let watch = fixture.user.watch(&["--after", "0"]);
    let ready = loop {
        let event = watch.next_event();
        if event["name"] == "workspace.ready" {
            break event;
        }
    };
    let slowest = ready["data"]["slowest"].as_array().unwrap();
    let reach = slowest
        .iter()
        .find(|part| part["kind"] == "fetch")
        .unwrap_or_else(|| panic!("the failed reach is timed: {ready}"));
    assert_eq!(reach["outcome"], "failed", "{reach}");
    assert!(
        !reach["doing"].as_str().unwrap().contains("git fetch"),
        "a listing that failed is not a fetch: {reach}"
    );
}

#[test]
fn workspace_show_gives_the_total_from_request_to_ready() {
    let fixture = Fixture::new(false);
    let slow = fixture.script("slow.sh", "sleep 0.4\n");
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {}\"\nrepository = \"lib\"\n",
        slow.display()
    ));

    fixture.create(json!({"repositories": ["lib"]})).unwrap();
    let during = fixture.show("login").unwrap();
    let workspace = fixture.settled("login");

    assert_eq!(during["total_ms"], json!(null), "{during}");
    assert_eq!(workspace["state"], "ready", "{workspace}");
    let total = workspace["total_ms"].as_u64().unwrap();
    let parts: u64 = timed(&workspace).iter().map(|(_, took)| took).sum();
    assert!(
        total >= 400,
        "the total holds the step that sleeps: {total}"
    );
    assert!(
        total >= parts,
        "the total holds every part: {total} < {parts}"
    );
    assert_eq!(
        total,
        workspace["ready_at"].as_u64().unwrap() - workspace["created_at"].as_u64().unwrap(),
        "from the request (the workspace's creation) to its readiness"
    );
}

#[test]
fn the_ready_event_names_the_slowest_steps() {
    let fixture = Fixture::new(false);
    let long = fixture.script("long.sh", "sleep 1.2\n");
    let middle = fixture.script("middle.sh", "sleep 0.8\n");
    let short = fixture.script("short.sh", "sleep 0.5\n");
    let none = fixture.script("none.sh", "exit 0\n");
    fixture.configure(&format!(
        "[[setup]]\nrun = \"sh {}\"\nrepository = \"lib\"\n\
         [[setup]]\nrun = \"sh {}\"\nrepository = \"lib\"\n\
         [[setup]]\nrun = \"sh {}\"\nrepository = \"lib\"\n\
         [[setup]]\nrun = \"sh {}\"\nrepository = \"lib\"\n",
        middle.display(),
        none.display(),
        long.display(),
        short.display()
    ));
    fixture.create(json!({"repositories": ["lib"]})).unwrap();
    let workspace = fixture.settled("login");
    assert_eq!(workspace["state"], "ready", "{workspace}");

    let watch = fixture.user.watch(&["--after", "0"]);
    let ready = loop {
        let event = watch.next_event();
        if event["name"] == "workspace.ready" {
            break event;
        }
    };

    let data = &ready["data"];
    assert!(data["total_ms"].as_u64().unwrap() >= 2500, "{data}");
    assert!(
        data["total_ms"].as_u64().unwrap() <= workspace["total_ms"].as_u64().unwrap(),
        "the event is said before the show: {data}"
    );
    let slowest = data["slowest"].as_array().unwrap();
    assert_eq!(slowest.len(), 3, "{data}");
    let took: Vec<u64> = slowest
        .iter()
        .map(|part| part["duration_ms"].as_u64().unwrap())
        .collect();
    assert!(
        took.windows(2).all(|pair| pair[0] >= pair[1]),
        "slowest first: {took:?}"
    );
    // The three the show's own durations make the slowest, whatever the machine's load.
    let mut every: Vec<u64> = timed(&workspace)
        .into_iter()
        .map(|(_, took)| took)
        .collect();
    every.sort_unstable_by(|a, b| b.cmp(a));
    assert_eq!(took, every[..3], "{data}");
    assert_eq!(slowest[0]["kind"], "run", "{data}");
    assert_eq!(
        slowest[0]["position"], 3,
        "the line that sleeps longest: {data}"
    );
    assert!(
        slowest[0]["doing"].as_str().unwrap().contains("long.sh"),
        "{data}"
    );
}

#[test]
fn the_daemon_runs_no_git_a_run_planted_in_its_path() {
    let user = User::new();
    // A folder of the user's first in the daemon's `PATH`, as `~/.local/bin` often is.
    let bin = user.path("home/.local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let fixture = Fixture::of(user.with_env("PATH", &path), false);
    fixture.configure("");
    fixture.user.call("daemon.status", json!({})).unwrap();
    // Written by a run once the daemon runs.
    let real = std::process::Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    let real = String::from_utf8(real.stdout).unwrap().trim().to_owned();
    let planted = bin.join("git");
    std::fs::write(
        &planted,
        format!(
            "#!/bin/sh\necho ran >> '{}'\nexec '{real}' \"$@\"\n",
            fixture.user.path("planted-git-ran").display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&planted, std::fs::Permissions::from_mode(0o755)).unwrap();

    fixture.create(json!({})).unwrap();
    let workspace = fixture.settled("login");

    assert_eq!(workspace["state"], "ready", "{workspace}");
    assert!(
        !fixture.user.path("planted-git-ran").exists(),
        "the planted git ran"
    );
}

#[test]
fn a_failed_setup_step_s_output_never_holds_part_of_a_secret() {
    let fixture = Fixture::new(false);
    // The failure keeps the last 8,000 characters: they start 20 characters into the token.
    let token = "ghp_fakefakefakefakefakefakefake0012";
    let script = fixture.script(
        "fail.sh",
        &format!(
            "echo 'start {token} {}'\nexit 3\n",
            "a".repeat(8_000 - (token.len() - 20) - 1)
        ),
    );
    fixture.configure(&format!("[[setup]]\nrun = \"sh {}\"\n", script.display()));
    fixture.create(json!({})).unwrap();

    let workspace = fixture.settled("login");

    assert_eq!(workspace["state"], "failed");
    assert!(
        !workspace.to_string().contains(&token[20..]),
        "{}",
        &workspace.to_string()[..600]
    );
}

/// A file staged in the copy at `copy`, which only its record in the repository holds.
fn staged(user: &User, copy: &Path) {
    std::fs::write(copy.join("staged.txt"), "staged\n").unwrap();
    user.git(copy, &["add", "staged.txt"]);
}

fn is_staged(user: &User, copy: &Path) {
    let status = user.git_output(copy, &["status", "--porcelain"]);
    assert!(status.contains("A  staged.txt"), "{copy:?}: {status}");
}

#[test]
fn a_workspace_made_or_removed_while_a_disk_is_away_leaves_the_others_whole() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    let (user, disk) = (&fixture.user, fixture.user.path("disk"));
    // Another workspace of the project on that disk, and a worktree of the user's own.
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    let on_disk = text.replace(
        fixture.root().to_str().unwrap(),
        disk.join("work").to_str().unwrap(),
    );
    assert_ne!(on_disk, text);
    std::fs::write(&file, on_disk).unwrap();
    fixture.create(json!({"name": "other"})).unwrap();
    assert_eq!(fixture.settled("other")["state"], "ready");
    let other = disk.join("work/other/api");
    let mine = disk.join("mine");
    user.git(
        &fixture.folder.join("api"),
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "mine",
            mine.to_str().unwrap(),
        ],
    );
    staged(user, &other);
    staged(user, &mine);
    std::fs::write(&file, text).unwrap();
    std::fs::rename(&disk, user.path("unmounted")).unwrap();

    fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    fixture.remove("login").unwrap();

    std::fs::rename(user.path("unmounted"), &disk).unwrap();
    is_staged(user, &other);
    is_staged(user, &mine);
}

#[test]
fn a_branch_of_a_workspace_that_is_gone_can_be_taken_again() {
    let fixture = Fixture::new(false);
    fixture.configure("");
    let made = fixture.create(json!({})).unwrap();
    assert_eq!(fixture.settled("login")["state"], "ready");
    let copy = fixture.workspace("login").join("api");
    std::fs::write(copy.join("work.txt"), "work\n").unwrap();
    fixture.user.git(&copy, &["add", "."]);
    fixture
        .user
        .git(&copy, &["commit", "--quiet", "-m", "my work"]);
    // Removed by hand: git still says the branch is checked out there.
    std::fs::remove_dir_all(fixture.workspace("login")).unwrap();
    fixture.remove("login").unwrap();

    fixture
        .create(json!({"name": "again", "branch": made["branch"]}))
        .unwrap();

    assert_eq!(fixture.settled("again")["state"], "ready");
    let copy = fixture.workspace("again").join("api");
    assert_eq!(fixture.git(&copy, &["log", "-1", "--format=%s"]), "my work");
}

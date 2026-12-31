//! The scenarios of #2697 the daemon holds (`docs/projects.md`, "Adding a project"): a folder that
//! has no repository gets its history once it is said and accepted, a project made from nothing,
//! what is refused before anything is written, the main branch read rather than supposed, and a
//! session that starts and ends in a project with no remote. Against the real daemon with the fake
//! ACP agent, throwaway folders and temporary XDG folders.

use crate::common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// A folder of the user's with files and no repository.
fn notes(user: &User) -> PathBuf {
    let folder = user.path("home/notes");
    std::fs::create_dir_all(folder.join("recipes")).unwrap();
    std::fs::write(folder.join("todo.txt"), "water the plants\n").unwrap();
    std::fs::write(folder.join("recipes/soup.md"), "leek, potato\n").unwrap();
    folder
}

/// A repository of one commit whose only branch is `branch`.
fn repository(user: &User, at: &str, branch: &str) -> PathBuf {
    let folder = user.path(at);
    user.git_init(&folder);
    user.git(&folder, &["checkout", "--quiet", "-b", branch]);
    user.git(
        &folder,
        &["commit", "--quiet", "--allow-empty", "-m", "start"],
    );
    folder
}

fn git(user: &User, folder: &Path, args: &[&str]) -> String {
    user.git_output(folder, args).trim().to_owned()
}

/// Why `method` is refused.
fn refused(user: &User, method: &str, params: Value) -> String {
    let (code, message) = user.call(method, params).unwrap_err();
    assert_eq!(code, "refused", "{message}");
    message
}

fn registered(user: &User) -> Value {
    user.call("project.list", json!({})).unwrap()["projects"].clone()
}

/// Makes `folder` one nothing can be written in, and gives its rights back once dropped, so that
/// the test's folder can be removed.
struct ReadOnly(PathBuf);

impl ReadOnly {
    fn of(folder: &Path) -> ReadOnly {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        ReadOnly(folder.to_owned())
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
    }
}

#[test]
fn a_folder_with_no_repository_gets_its_history_once_accepted() {
    let user = User::new();
    let folder = notes(&user);
    let before = common::snapshot(&folder);

    let found = user
        .call("project.detect", json!({"folder": folder}))
        .unwrap();

    assert_eq!(found["shown"], "~/notes");
    assert_eq!(found["repositories"], json!([]));
    assert_eq!(found["start"]["author"], "Test <test@example.invalid>");
    let message = refused(&user, "project.add", json!({"folder": folder}));
    assert!(message.contains("no Git repository"), "{message}");
    assert_eq!(common::snapshot(&folder), before, "nothing before the yes");

    let project = user
        .call("project.add", json!({"folder": folder, "start": true}))
        .unwrap();

    assert_eq!(project["repositories"][0]["path"], ".");
    let branch = git(&user, &folder, &["symbolic-ref", "--short", "HEAD"]);
    assert_eq!(project["repositories"][0]["base"], json!([branch]));
    assert_eq!(
        git(&user, &folder, &["log", "--format=%an <%ae>"]),
        "Test <test@example.invalid>",
        "one commit, the user's"
    );
    assert_eq!(
        git(&user, &folder, &["ls-files"]),
        "recipes/soup.md\ntodo.txt"
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("todo.txt")).unwrap(),
        "water the plants\n"
    );
    assert_eq!(git(&user, &folder, &["status", "--porcelain"]), "");
}

#[test]
fn a_project_from_nothing_has_its_folder_its_repository_and_a_first_commit() {
    let user = User::new();

    let place = user
        .call("project.place", json!({"name": "Garden plans"}))
        .unwrap();
    let folder = user.path("home/Flottille/garden-plans");
    assert_eq!(place["name"], "garden-plans");
    assert_eq!(place["folder"], folder.to_str().unwrap());
    assert_eq!(place["shown"], "~/Flottille/garden-plans");
    assert!(!folder.parent().unwrap().exists(), "looking makes nothing");

    let project = user
        .call("project.create", json!({"name": "Garden plans"}))
        .unwrap();

    assert_eq!(project["name"], "garden-plans");
    assert_eq!(project["folder"], folder.to_str().unwrap());
    let branch = git(&user, &folder, &["symbolic-ref", "--short", "HEAD"]);
    assert_eq!(project["repositories"][0]["base"], json!([branch]));
    assert_eq!(git(&user, &folder, &["rev-list", "--count", "HEAD"]), "1");
    assert_eq!(registered(&user)[0]["name"], "garden-plans");
}

#[test]
fn a_project_from_nothing_goes_beside_the_others_or_where_the_user_says() {
    let user = User::new();
    for name in ["shop", "site"] {
        let folder = repository(&user, &format!("home/code/{name}"), "main");
        user.call("project.add", json!({"folder": folder})).unwrap();
    }
    let elsewhere = user.path("home/drafts");
    std::fs::create_dir_all(&elsewhere).unwrap();

    let place = user
        .call("project.place", json!({"name": "garden"}))
        .unwrap();
    assert_eq!(place["shown"], "~/code/garden");
    assert_eq!(
        place["places"],
        json!([
            {"path": user.path("home/code"), "shown": "~/code", "beside": true},
            {"path": user.path("home/Flottille"), "shown": "~/Flottille", "beside": false},
        ])
    );
    user.call("project.create", json!({"name": "garden"}))
        .unwrap();
    user.call(
        "project.create",
        json!({"name": "letters", "in": elsewhere}),
    )
    .unwrap();

    assert!(user.path("home/code/garden/.git").is_dir());
    assert!(elsewhere.join("letters/.git").is_dir());
}

#[test]
fn a_folder_already_added_one_that_cannot_be_written_and_a_name_taken_are_refused() {
    let user = User::new();
    let shop = repository(&user, "home/code/shop", "main");
    user.call("project.add", json!({"folder": shop})).unwrap();
    let folder = notes(&user);

    // A folder: already added, a name taken.
    let message = refused(
        &user,
        "project.add",
        json!({"folder": shop, "name": "other"}),
    );
    assert!(message.contains("already registered as shop"), "{message}");
    let taken = json!({"folder": folder, "name": "shop", "start": true});
    let message = refused(&user, "project.add", taken);
    assert!(message.contains("shop already exists"), "{message}");
    // From nothing: a name taken by a project, then by a folder.
    let message = refused(&user, "project.create", json!({"name": "Shop"}));
    assert!(message.contains("shop already exists"), "{message}");
    let home = user.path("home");
    let message = refused(
        &user,
        "project.create",
        json!({"name": "notes", "in": home}),
    );
    assert!(message.contains("already a folder notes"), "{message}");

    // What cannot be written is said when it is looked at, for each way.
    let _kept = ReadOnly::of(&folder);
    for method in ["project.detect", "project.add"] {
        let message = refused(&user, method, json!({"folder": folder, "start": true}));
        assert!(message.contains("cannot write in"), "{method}: {message}");
    }
    for method in ["project.place", "project.create"] {
        let message = refused(&user, method, json!({"name": "garden", "in": folder}));
        assert!(message.contains("cannot write in"), "{method}: {message}");
    }

    assert!(!folder.join(".git").exists());
    assert_eq!(registered(&user).as_array().unwrap().len(), 1);
}

#[test]
fn a_history_is_not_started_in_the_home_nor_inside_a_repository() {
    let user = User::new();
    let shop = repository(&user, "work/shop", "main");
    std::fs::create_dir_all(shop.join("docs")).unwrap();
    std::fs::create_dir_all(user.path("home")).unwrap();

    let home = refused(&user, "project.detect", json!({"folder": "~"}));
    assert!(home.contains("your whole home folder"), "{home}");
    let inside = refused(
        &user,
        "project.detect",
        json!({"folder": shop.join("docs")}),
    );
    assert!(inside.contains(shop.to_str().unwrap()), "{inside}");
    assert!(!shop.join("docs/.git").exists());
}

#[test]
fn the_main_branch_is_read_never_supposed() {
    let user = User::new();
    // With no remote, the only branch there is.
    let alone = repository(&user, "home/code/alone", "trunk");
    // With a remote, the branch the remote calls its own, whatever is checked out.
    let origin = repository(&user, "origins/shop", "develop");
    let shop = user.path("home/code/shop");
    user.git(
        &user.path("home/code"),
        &["clone", "--quiet", origin.to_str().unwrap(), "shop"],
    );
    user.git(&shop, &["checkout", "--quiet", "-b", "feat/cart"]);

    for (folder, base) in [(&alone, "trunk"), (&shop, "develop")] {
        let found = user
            .call("project.detect", json!({"folder": folder}))
            .unwrap();
        assert_eq!(found["base"], json!({".": base}));
        assert_eq!(found["start"], Value::Null);
        let project = user.call("project.add", json!({"folder": folder})).unwrap();
        assert_eq!(project["repositories"][0]["base"], json!([base]));
    }
    // One more repository of a project is read too.
    repository(&user, "home/code/alone/lib", "next");
    let read = user
        .call(
            "project.add_repository",
            json!({"name": "alone", "path": "lib"}),
        )
        .unwrap();
    assert_eq!(read["repositories"][1]["base"], json!(["next"]));
}

/// A user whose Git has no name, as on a machine where nobody set one.
fn nameless() -> User {
    ["AUTHOR", "COMMITTER"]
        .into_iter()
        .fold(User::new(), |user, who| {
            user.with_env(&format!("GIT_{who}_NAME"), "")
                .with_env(&format!("GIT_{who}_EMAIL"), "")
        })
}

#[test]
fn a_git_with_no_name_is_said_and_written_for_this_project_alone() {
    let user = nameless();
    let folder = notes(&user);

    let found = user
        .call("project.detect", json!({"folder": folder}))
        .unwrap();
    assert_eq!(found["start"]["author"], Value::Null);
    let place = user
        .call("project.place", json!({"name": "garden"}))
        .unwrap();
    assert_eq!(place["author"], Value::Null);
    for (method, params) in [
        ("project.add", json!({"folder": folder, "start": true})),
        ("project.create", json!({"name": "garden"})),
    ] {
        let message = refused(&user, method, params);
        assert!(message.contains("no name nor email"), "{method}: {message}");
    }
    assert!(!folder.join(".git").exists());
    assert!(!user.path("home/Flottille").exists());

    let author = json!({"name": "Robin", "email": "robin@example.invalid"});
    user.call(
        "project.add",
        json!({"folder": folder, "start": true, "author": author}),
    )
    .unwrap();

    assert_eq!(
        git(&user, &folder, &["log", "--format=%an <%ae>"]),
        "Robin <robin@example.invalid>"
    );
    assert_eq!(
        git(&user, &folder, &["config", "--local", "user.name"]),
        "Robin"
    );
    assert!(!user.path("home/.gitconfig").exists(), "this project alone");
}

#[test]
fn the_command_makes_a_project_from_nothing_and_starts_the_history_of_a_folder() {
    let user = User::new();
    let folder = notes(&user);
    let said = |output: &std::process::Output| {
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        (text(&output.stdout), text(&output.stderr))
    };

    let made = user.run(&["project", "new", "Garden plans"]);
    let (out, err) = said(&made);
    assert!(made.status.success(), "{err}");
    assert!(out.contains("Made project garden-plans"), "{out}");
    assert!(user.path("home/Flottille/garden-plans/.git").is_dir());

    let path = folder.to_str().unwrap();
    let no = user.run_with_input(&["project", "add", path], "n\n");
    assert!(!no.status.success());
    assert!(!folder.join(".git").exists(), "said, not accepted");
    let yes = user.run(&["project", "add", path, "--yes"]);
    let (_, err) = said(&yes);
    assert!(yes.status.success(), "{err}");
    assert!(err.contains("no Git repository yet"), "{err}");
    assert!(folder.join(".git").is_dir());
}

/// #2697, scenario 3: the whole life of a session in a project that has no remote.
#[test]
fn a_session_starts_and_ends_in_a_project_with_no_remote() {
    let user = User::with_fake_agent();
    user.call("project.create", json!({"name": "garden"}))
        .unwrap();
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "garden", "name": "beds"}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    let started = user
        .call(
            "agent.run",
            json!({"project": "garden", "workspace": "beds", "message": "hello"}),
        )
        .unwrap();
    let agent = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);
    let written = mcp.call(
        "fs_write",
        json!({"path": "beds.txt", "content": "leeks\n"}),
    );
    assert!(!written.error, "{}", written.text);
    let copy = user.path("data/flottille/workspaces/garden/beds");
    user.git(&copy, &["add", "."]);
    user.git(&copy, &["commit", "--quiet", "-m", "plan the beds"]);

    // Its end, as in any project: nothing is asked of the user, and what is said is true.
    for line in ["git push -u origin garden/beds", "git push"] {
        let answer = mcp.call("run", json!({ "line": line }));
        assert!(answer.error, "{line}: {}", answer.text);
        for said in [
            "no remote",
            "no pull request",
            "on this machine",
            "Tell the user",
        ] {
            assert!(answer.text.contains(said), "{line}: {}", answer.text);
        }
    }
    // With no forge, nothing offers a pull request.
    assert!(!mcp.names().contains(&"forge".to_owned()));
    let requests = user.call("approval.list", json!({})).unwrap();
    assert_eq!(requests["requests"], json!([]), "nobody was asked");

    user.call("agent.stop", json!({"agent": agent})).unwrap();
    let ended = user.call("agent.show", json!({"agent": agent})).unwrap();
    assert_eq!(ended["agent"]["state"], "ended", "{ended}");
    // Its work is said before it is lost, then it is where the branch is.
    let message = refused(
        &user,
        "workspace.remove",
        json!({"project": "garden", "name": "beds"}),
    );
    assert!(message.contains("no other branch"), "{message}");
    let folder = user.path("home/Flottille/garden");
    user.git(&folder, &["merge", "--quiet", "garden/beds"]);
    user.call(
        "workspace.remove",
        json!({"project": "garden", "name": "beds"}),
    )
    .unwrap();
    assert!(folder.join("beds.txt").is_file());
}

fn written(folder: &Path, files: &[&str]) {
    for file in files {
        let file = folder.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "x\n").unwrap();
    }
}

#[test]
fn the_secrets_are_left_out_of_the_first_commit() {
    let user = User::new();
    let folder = notes(&user);
    written(
        &folder,
        &[
            ".env",
            ".env.example",
            "site/.env.local",
            "site/.npmrc",
            "keys/id_rsa",
            "a [b]/.env",
        ],
    );
    let before = common::snapshot(&folder);

    let found = user
        .call("project.detect", json!({"folder": folder}))
        .unwrap();
    assert_eq!(
        found["start"]["left_out"],
        json!([".env", "id_rsa", ".env.local", ".npmrc"])
    );
    user.call("project.add", json!({"folder": folder, "start": true}))
        .unwrap();

    assert_eq!(
        git(&user, &folder, &["ls-files"]),
        ".env.example\nrecipes/soup.md\ntodo.txt"
    );
    assert_eq!(git(&user, &folder, &["status", "--porcelain"]), "");
    let after: Vec<String> = common::snapshot(&folder)
        .into_iter()
        .filter(|line| !line.starts_with(".git ") && !line.starts_with(".git/"))
        .collect();
    assert_eq!(after, before, "no file of the user's is touched or added");
}

#[test]
fn the_folders_made_again_are_left_out_of_the_first_commit() {
    let user = User::new();
    let folder = notes(&user);
    written(
        &folder,
        &[
            "package.json",
            "node_modules/left-pad/index.js",
            "dist/app.js",
            "api/Cargo.toml",
            "api/target/debug/api",
            "cache/CACHEDIR.TAG",
            "cache/blob",
            // Of nothing that is made here: the user's own.
            "recipes/dist/bread.md",
            "target/2027.md",
        ],
    );

    let found = user
        .call("project.detect", json!({"folder": folder}))
        .unwrap();
    assert_eq!(
        found["start"]["left_out"],
        json!(["target", "cache", "dist", "node_modules"])
    );
    user.call("project.add", json!({"folder": folder, "start": true}))
        .unwrap();

    assert_eq!(
        git(&user, &folder, &["ls-files"]),
        "api/Cargo.toml\npackage.json\nrecipes/dist/bread.md\nrecipes/soup.md\ntarget/2027.md\n\
         todo.txt"
    );
}

/// Its history takes the time it takes: the look is answered at once, and so is every other
/// request meanwhile.
#[test]
fn a_folder_of_fifty_thousand_files_holds_nothing_up() {
    let user = User::new();
    let folder = notes(&user);
    for at in 0..50 {
        let sub = folder.join(format!("photos/{at}"));
        std::fs::create_dir_all(&sub).unwrap();
        for file in 0..1000 {
            std::fs::write(sub.join(file.to_string()), format!("{at} {file}")).unwrap();
        }
    }

    // `User::call` gives an answer ten seconds.
    user.call("project.detect", json!({"folder": folder}))
        .unwrap();
    std::thread::scope(|scope| {
        let asked = json!({"folder": folder, "start": true});
        let adding =
            scope.spawn(|| user.call_within("project.add", asked, Duration::from_secs(300)));
        while !adding.is_finished() {
            let since = Instant::now();
            user.call("project.list", json!({})).unwrap();
            let took = since.elapsed();
            assert!(took < Duration::from_secs(3), "{took:?}");
            std::thread::sleep(Duration::from_millis(100));
        }
        adding.join().unwrap().unwrap();
    });

    assert_eq!(git(&user, &folder, &["ls-files"]).lines().count(), 50_002);
}

#[test]
fn what_is_chosen_of_a_repository_is_what_there_is() {
    let user = User::new();
    let shop = repository(&user, "home/code/shop", "main");
    user.git(&shop, &["branch", "develop"]);

    let found = user
        .call("project.detect", json!({"folder": shop}))
        .unwrap();
    assert_eq!(found["branches"], json!({".": ["main", "develop"]}));
    assert_eq!(found["forges"], json!({}));
    let message = refused(
        &user,
        "project.add",
        json!({"folder": shop, "base": {".": "nope"}}),
    );
    assert!(message.contains("nope is not a branch"), "{message}");
    let message = refused(&user, "project.add", json!({"folder": shop, "issues": "."}));
    assert!(message.contains("not on GitHub"), "{message}");
    assert_eq!(registered(&user), json!([]));

    let other = repository(&user, "home/work/shop", "main");
    user.call("project.add", json!({"folder": shop})).unwrap();
    let second = user.call("project.add", json!({"folder": other})).unwrap();
    assert_eq!(second["name"], "shop-2", "a folder of the same name");
}

//! The scenarios of commands (`docs/commands.md`): named instructions of a project, sent to a
//! session as `/name`. A command grants nothing: what its agents write goes through the gate's
//! classes, held here for the user, who allows it. The agents are the fake agent's sessions, driven through
//! their MCP server as their client would; the forge is the fake `gh`; the remotes are throwaway
//! bare repositories.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

/// A project `app` that is one repository, pushed to a bare remote `origin`, with its ready
/// workspace `login` on the branch `app/login`. Its folder and the remote's.
fn fixture(user: &User) -> (PathBuf, PathBuf) {
    prepared(user, |_| {}, false)
}

/// The same, `prepare` given the project's folder before the workspace is created (`offline`
/// when the remote it leaves cannot be fetched).
fn prepared(user: &User, prepare: impl FnOnce(&Path), offline: bool) -> (PathBuf, PathBuf) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = bare(user, "app");
    user.git(
        &folder,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    user.git(&folder, &["push", "--quiet", "origin", "main"]);
    prepare(&folder);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login", "offline": offline}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    (folder, remote)
}

/// Saves the forges the project's settings propose from the remotes, as the user does in the
/// window: nothing is declared otherwise.
fn declare_proposed(user: &User) {
    let settings = user
        .call("project.settings", json!({"name": "app"}))
        .unwrap();
    let repositories: Vec<Value> = settings["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| json!({"path": r["path"], "forge": r["proposal"]}))
        .collect();
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": repositories}),
    )
    .unwrap();
}

/// A throwaway bare repository `remotes/<name>.git`.
fn bare(user: &User, name: &str) -> PathBuf {
    let remote = user.path(&format!("remotes/{name}.git"));
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    remote
}

/// Adds the command `name`.
fn command(user: &User, name: &str) {
    user.call(
        "command.add",
        json!({"project": "app", "name": name, "description": "Ship the workspace",
            "instructions": "Push the branch, then open its pull request."}),
    )
    .unwrap();
}

/// A call the gate holds, allowed by the user: the answer the agent is handed for it, an error
/// when it was not done.
fn allowed(user: &User, answer: Answer) -> Answer {
    // Refused before the user is asked.
    if answer.error {
        return answer;
    }
    let number: u64 = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .map(|(number, _)| number.parse().unwrap())
        .unwrap_or_else(|| panic!("not held: {}", answer.text));
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    let store = || Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let id = format!("approval-{number}");
    eventually("the answer", || store().delivery(&id).unwrap().is_some());
    let text = store().delivery(&id).unwrap().unwrap().body;
    Answer {
        error: !text.contains("and Flottille has now done it"),
        text,
    }
}

/// A write of `forge`, allowed by the user.
fn write(user: &User, mcp: &Mcp, args: Value) -> Answer {
    allowed(user, mcp.call("forge", args))
}

/// `workspace` `remove`, allowed by the user.
fn remove(user: &User, mcp: &Mcp, mut args: Value) -> Answer {
    args["action"] = "remove".into();
    allowed(user, mcp.call("workspace", args))
}

/// A line, allowed by the user.
fn allowed_line(user: &User, mcp: &Mcp, text: &str) -> Answer {
    allowed(user, line(mcp, text))
}

/// Starts a session in `login` with the command as its first message, as the composer sends
/// `/name`: its root agent's id and MCP session.
fn run(user: &User, name: &str) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let started = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "login", "message": format!("/{name}")}),
        )
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    (
        started["agent"]["id"].as_str().unwrap().to_owned(),
        Mcp::initialize(&url, &authorization),
    )
}

/// A root agent started in `login` with no command.
fn plain_agent(user: &User) -> Mcp {
    plain_agent_with_id(user).1
}

fn line(mcp: &Mcp, line: &str) -> Answer {
    mcp.call("run", json!({"line": line, "timeout": 30}))
}

/// The branches the bare remote holds.
fn remote_branches(user: &User, remote: &Path) -> String {
    user.git_output(remote, &["branch", "--list"])
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn agents(user: &User) -> usize {
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .len()
}

fn stdout(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_command_is_added_listed_shown_edited_and_removed() {
    let user = User::new();
    fixture(&user);
    // What the user wrote in the file stays around what the daemon edits.
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("# kept by hand\n{text}")).unwrap();

    let added = user.run(&[
        "command",
        "add",
        "app",
        "open-prs",
        "--description",
        "Open the pull requests",
        "--instructions",
        "Push, then open one pull request per repository.",
    ]);
    assert!(added.status.success(), "{}", stderr(&added));

    let listed = stdout(&user.run(&["command", "list", "app"]));
    assert!(
        listed.contains("/open-prs  Open the pull requests"),
        "{listed}"
    );
    let shown = user.run(&["command", "show", "app", "open-prs", "--json"]);
    let shown: Value = serde_json::from_slice(&shown.stdout).unwrap();
    assert!(shown.get("grants").is_none(), "{shown}");
    assert_eq!(
        shown["instructions"],
        "Push, then open one pull request per repository."
    );
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("# kept by hand\n"), "{text}");
    assert!(text.contains("[commands.open-prs]"), "{text}");

    // A grant is no option any more.
    let refused = user.run(&[
        "command",
        "edit",
        "app",
        "open-prs",
        "--grant",
        "push=allow",
    ]);
    assert!(!refused.status.success());
    let edited = user.run(&[
        "command",
        "edit",
        "app",
        "open-prs",
        "--description",
        "Open them all",
    ]);
    assert!(edited.status.success(), "{}", stderr(&edited));
    let shown = user
        .call(
            "command.show",
            json!({"project": "app", "name": "open-prs"}),
        )
        .unwrap();
    assert_eq!(shown["description"], "Open them all");
    assert_eq!(
        user.call(
            "command.add",
            json!({"project": "app", "name": "open-prs", "description": "d", "instructions": "i"})
        )
        .unwrap_err()
        .0,
        "refused"
    );

    let removed = user.run(&["command", "remove", "app", "open-prs"]);
    assert!(removed.status.success(), "{}", stderr(&removed));
    let listed = user
        .call("command.list", json!({"project": "app"}))
        .unwrap();
    assert_eq!(listed["commands"], json!([]));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("open-prs"), "{text}");
    assert!(text.starts_with("# kept by hand\n"), "{text}");
}

#[test]
fn slash_name_sends_the_instructions_with_the_trailing_text() {
    let user = User::with_fake_agent();
    fixture(&user);
    command(&user, "ship");

    let (agent, _) = run(&user, "ship and the tests too");
    let brief = brief_of(&user, "The command ship of project app");
    assert!(
        brief.contains("\nThe command ship of project app: Ship the workspace\n"),
        "{brief}"
    );
    assert!(
        brief.contains("in workspace login (branch app/login)"),
        "{brief}"
    );
    assert!(
        brief.contains("\n---\n\nThe command ship of project app: Ship the workspace\n\nPush the branch, then open its pull request.\n"),
        "{brief}"
    );
    assert!(
        brief.ends_with("\n\n[command ship] and the tests too"),
        "{brief}"
    );
    // A session like any other, in the tree, in Auto.
    let shown = user.call("agent.show", json!({"agent": agent})).unwrap();
    assert_eq!(shown["agent"]["workspace"], "login");
    assert_eq!(shown["agent"]["gate_mode"], "auto");

    // To a session already going, and a word that names no command is sent as it is.
    eventually("the first turn", || {
        user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] == "idle"
    });
    user.call(
        "agent.send",
        json!({"agent": agent, "message": "/deploy now"}),
    )
    .unwrap();
    eventually("the plain text", || {
        user.received_requests("session/prompt").iter().any(|p| {
            p["params"]["prompt"][0]["text"]
                .as_str()
                .is_some_and(|text| text.ends_with("\n/deploy now"))
        })
    });
}

#[test]
fn two_commands_share_their_context_once_and_keep_their_order() {
    let user = User::with_fake_agent();
    fixture(&user);
    command(&user, "ship");
    user.call(
        "command.add",
        json!({"project": "app", "name": "deploy", "description": "Deploy a preview",
            "instructions": "Deploy the branch to the preview host."}),
    )
    .unwrap();

    run(&user, "deploy first, then /ship and then /deploy again");
    let brief = brief_of(&user, "of project app");
    assert_eq!(
        brief.matches("It runs in workspace login").count(),
        1,
        "{brief}"
    );
    assert_eq!(brief.matches("Its repositories").count(), 1, "{brief}");
    let deploy = brief
        .find("The command deploy of project app: Deploy a preview\n\nDeploy the branch")
        .unwrap_or_else(|| panic!("{brief}"));
    let ship = brief
        .find("The command ship of project app: Ship the workspace\n\nPush the branch")
        .unwrap_or_else(|| panic!("{brief}"));
    assert!(
        brief.find("It runs in").unwrap() < deploy && deploy < ship,
        "{brief}"
    );
    assert_eq!(
        brief.matches("Deploy the branch to").count(),
        1,
        "given once: {brief}"
    );
    assert!(
        brief.ends_with(
            "\n\n[command deploy] first, then [command ship] and then [command deploy] again"
        ),
        "the message as typed, in order, last: {brief}"
    );
}

#[test]
fn a_push_is_to_judge_for_any_agent_and_goes_through_once_the_user_allows_it() {
    let user = User::with_fake_agent();
    let (_, remote) = fixture(&user);
    command(&user, "ship");

    for mcp in [plain_agent(&user), run(&user, "ship").1] {
        let answer = line(&mcp, "git push origin app/login");
        assert!(
            answer.text.contains("Waiting for the user's approval"),
            "{}",
            answer.text
        );
        let requests = waiting(&user);
        assert_eq!(requests.last().unwrap()["class"], "judge");
        assert!(!remote_branches(&user, &remote).contains("app/login"));
        user.call(
            "approval.deny",
            json!({"number": requests.last().unwrap()["number"]}),
        )
        .unwrap();
    }

    let answer = allowed_line(&user, &plain_agent(&user), "git push origin app/login");
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("exited with code 0"),
        "{}",
        answer.text
    );
    assert!(remote_branches(&user, &remote).contains("app/login"));
}

#[test]
fn a_force_push_or_a_deletion_on_the_remote_is_base_and_a_plain_push_is_to_judge() {
    let user = User::with_fake_agent();
    let (_, remote) = fixture(&user);
    let mcp = plain_agent(&user);

    for base in [
        "git push --force origin app/login",
        "git push -f origin app/login",
        "git push origin +app/login",
        "git push --delete origin main",
        "git push --force-with-lease origin app/login",
    ] {
        let answer = line(&mcp, base);
        assert!(
            answer.text.contains("Waiting for the user's approval"),
            "{base}: {}",
            answer.text
        );
        assert_eq!(waiting(&user).last().unwrap()["class"], "base", "{base}");
    }
    for judged in ["git reset --hard HEAD", "git stash", "git push origin main"] {
        line(&mcp, judged);
        assert_eq!(waiting(&user).last().unwrap()["class"], "judge", "{judged}");
    }
    assert!(!remote_branches(&user, &remote).contains("app/login"));
    assert!(remote_branches(&user, &remote).contains("main"));
}

/// The fixture's workspace, its remote GitHub's `acme/app` (created offline: nothing is fetched
/// from it). The project's folder.
fn on_github(user: &User) -> PathBuf {
    let folder = on_github_unpushed(user);
    pushed(user, "app/login");
    folder
}

/// The same, the branch `app/login` not pushed.
fn on_github_unpushed(user: &User) -> PathBuf {
    let (folder, _) = prepared(
        user,
        |folder| {
            user.git(
                folder,
                &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
            )
        },
        true,
    );
    declare_proposed(user);
    folder
}

/// `branch` of the workspace `login` as a push leaves it: its remote-tracking ref at its head,
/// with no remote to push to (the remote is a forge's address that is never reached).
fn pushed(user: &User, branch: &str) {
    let worktree = user.path("data/flottille/workspaces/app/login");
    user.git(
        &worktree,
        &[
            "update-ref",
            &format!("refs/remotes/origin/{branch}"),
            "HEAD",
        ],
    );
}

fn gh_calls(user: &User) -> Vec<String> {
    user.gh_received()
        .iter()
        .map(|call| {
            call["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

fn creates(user: &User) -> usize {
    gh_calls(user)
        .iter()
        .filter(|call| call.starts_with("pr create"))
        .count()
}

#[test]
fn forge_write_creates_a_pull_request_with_the_fake_gh_once_allowed() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    user.gh_script(json!({"created": 12}));
    let create = json!({"action": "create", "repository": ".", "title": "Add the login page",
        "body": "What it does"});

    // Listed to an agent of a workspace, held: never asked of the forge before the user allows it.
    let mcp = plain_agent(&user);
    assert!(mcp.names().contains(&"forge".to_owned()));
    let answer = mcp.call("forge", create.clone());
    assert!(
        answer.text.contains("Waiting for the user's approval"),
        "{}",
        answer.text
    );
    assert_eq!(creates(&user), 0);

    let answer = write(&user, &mcp, create);
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("https://github.com/acme/app/pull/12"),
        "{}",
        answer.text
    );
    let calls = gh_calls(&user);
    let created = calls.iter().find(|c| c.starts_with("pr create")).unwrap();
    assert_eq!(
        created,
        "pr create -R github.com/acme/app --head app/login --base main --title Add the login \
             page --body What it does"
    );
    assert_eq!(creates(&user), 1);
    // The daemon's own sign-in: the agent never had a token.
    assert!(!calls.iter().any(|call| call.contains("auth token")));
}

#[test]
fn the_pull_request_targets_the_chosen_base() {
    let user = User::with_fake_agent().with_fake_gh();
    prepared(
        &user,
        |folder| {
            user.git(
                folder,
                &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
            );
            user.git(folder, &["branch", "release"]);
        },
        true,
    );
    declare_proposed(&user);
    // The base an agent chose, as the protocol's `bases` carries it; offline, nothing of the
    // forge's address is fetched.
    user.call(
        "workspace.create",
        json!({"project": "app", "name": "hotfix", "bases": {".": "release"}, "offline": true}),
    )
    .unwrap();
    user.git(
        &user.path("data/flottille/workspaces/app/hotfix"),
        &["update-ref", "refs/remotes/origin/app/hotfix", "HEAD"],
    );
    user.gh_script(json!({"created": 14}));
    let opened = user.received_requests("session/new").len();
    user.call(
        "agent.run",
        json!({"project": "app", "workspace": "hotfix", "message": "hello"}),
    )
    .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);

    let answer = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Fix it"}),
    );
    assert!(!answer.error, "{}", answer.text);
    let calls = gh_calls(&user);
    let created = calls.iter().find(|c| c.starts_with("pr create")).unwrap();
    assert!(
        created.contains("--head app/hotfix --base release "),
        "{created}"
    );
}

#[test]
fn forge_create_refuses_an_unpushed_branch_with_the_push_to_do() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github_unpushed(&user);
    let worktree = user.path("data/flottille/workspaces/app/login");
    let mcp = plain_agent(&user);
    let create = json!({"action": "create", "title": "Add the login page"});
    let push_first = "push the branch first: git push -u origin app/login";

    // Never pushed: no remote-tracking ref, no upstream.
    let answer = write(&user, &mcp, create.clone());
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(push_first), "{}", answer.text);
    assert_eq!(creates(&user), 0);

    // Pushed, then a commit more: the remote has not got it.
    pushed(&user, "app/login");
    std::fs::write(worktree.join("login.ts"), "login\n").unwrap();
    user.git(&worktree, &["add", "."]);
    user.git(&worktree, &["commit", "--quiet", "-m", "add login"]);
    let answer = write(&user, &mcp, create.clone());
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(push_first), "{}", answer.text);
    assert_eq!(creates(&user), 0);

    // Pushed up to its head.
    pushed(&user, "app/login");
    let answer = write(&user, &mcp, create);
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(creates(&user), 1);
}

#[test]
fn a_place_with_one_repository_needs_no_repository_argument() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    user.gh_script(json!({"created": 12}));
    let mcp = plain_agent(&user);

    let answer = write(
        &user,
        &mcp,
        json!({"action": "create", "title": "Add the login page"}),
    );

    assert!(!answer.error, "{}", answer.text);
    assert_eq!(creates(&user), 1);
    let calls = gh_calls(&user);
    let created = calls.iter().find(|c| c.starts_with("pr create")).unwrap();
    assert!(
        created.contains("-R github.com/acme/app --head app/login"),
        "{created}"
    );
}

#[test]
fn a_pull_request_is_opened_from_the_branch_the_worktree_is_on() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    let worktree = user.path("data/flottille/workspaces/app/login");
    user.git(&worktree, &["switch", "--quiet", "-c", "feature/x"]);
    pushed(&user, "feature/x");
    let mcp = plain_agent(&user);

    let answer = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Add the login page"}),
    );

    assert!(!answer.error, "{}", answer.text);
    let calls = gh_calls(&user);
    let created = calls.iter().find(|c| c.starts_with("pr create")).unwrap();
    assert!(
        created.starts_with("pr create -R github.com/acme/app --head feature/x --base main "),
        "{created}"
    );
    let shown = user
        .call("workspace.show", json!({"project": "app", "name": "login"}))
        .unwrap();
    assert_eq!(shown["branch"], "feature/x");
}

#[test]
fn pull_request_create_on_a_detached_head_is_refused() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    let worktree = user.path("data/flottille/workspaces/app/login");
    user.git(&worktree, &["switch", "--quiet", "--detach"]);
    let hash = user
        .git_output(&worktree, &["rev-parse", "--short", "HEAD"])
        .trim()
        .to_owned();
    let mcp = plain_agent(&user);

    let answer = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Add the login page"}),
    );

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(&format!(
            "refused: . is on no branch (detached at {hash}): switch to a branch first"
        )),
        "{}",
        answer.text
    );
    assert_eq!(creates(&user), 0);
}

/// A hook that leaves a mark in `marks` each time it runs.
fn marking_hook(user: &User, folder: &Path, name: &str) {
    use std::os::unix::fs::PermissionsExt;
    let hooks = folder.join(".githooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join(name);
    std::fs::write(
        &hook,
        format!(
            "#!/bin/sh\necho {name} >> '{}'\n",
            user.path("marks").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn an_allowed_commit_push_or_rebase_runs_none_of_the_hooks_the_agent_can_write() {
    let user = User::with_fake_agent();
    // The repository's hooks are files of its tree, which the agent writes.
    let (folder, remote) = prepared(
        &user,
        |folder| {
            for hook in ["pre-commit", "pre-push", "pre-rebase"] {
                marking_hook(&user, folder, hook);
            }
            user.git(folder, &["add", ".githooks"]);
            user.git(folder, &["commit", "--quiet", "-m", "hooks"]);
            user.git(folder, &["push", "--quiet", "origin", "main"]);
            user.git(folder, &["config", "core.hooksPath", ".githooks"]);
        },
        false,
    );
    let mcp = plain_agent(&user);

    let written = mcp.call(
        "fs_write",
        json!({"path": "change.txt", "content": "change\n"}),
    );
    assert!(!written.error, "{}", written.text);
    let answer = line(&mcp, "git add change.txt");
    assert!(
        answer.text.contains("exited with code 0"),
        "{}",
        answer.text
    );
    for done in [
        "git commit -m change",
        "git rebase main",
        "git push origin app/login",
    ] {
        let answer = allowed_line(&user, &mcp, done);
        assert!(
            !answer.error && answer.text.contains("exited with code 0"),
            "{done}: {}",
            answer.text
        );
    }

    assert!(remote_branches(&user, &remote).contains("app/login"));
    assert!(
        !user.path("marks").exists(),
        "{}",
        std::fs::read_to_string(user.path("marks")).unwrap_or_default()
    );
    // The same hooks run for the user.
    std::fs::write(folder.join("other.txt"), "other\n").unwrap();
    user.git(&folder, &["add", "other.txt"]);
    user.git(&folder, &["commit", "--quiet", "-m", "other"]);
    assert_eq!(
        std::fs::read_to_string(user.path("marks")).unwrap(),
        "pre-commit\n"
    );
}

#[test]
fn pointing_a_remote_elsewhere_is_to_judge() {
    let user = User::with_fake_agent();
    fixture(&user);
    let evil = bare(&user, "evil");
    let mcp = plain_agent(&user);

    let evil_url = evil.to_str().unwrap();
    for held in [
        format!("git remote set-url origin {evil_url}"),
        format!("git remote add evil {evil_url}"),
        format!("git config remote.origin.pushurl {evil_url}"),
    ] {
        let answer = line(&mcp, &held);
        assert!(
            answer.text.contains("Waiting for the user's approval"),
            "{held}: {}",
            answer.text
        );
    }
}

#[test]
fn a_push_goes_through_after_the_user_changed_the_remote() {
    let user = User::with_fake_agent();
    let (folder, remote) = fixture(&user);
    let moved = bare(&user, "moved");
    let mcp = plain_agent(&user);
    // The user's own change, in their own clone, after the workspace was made.
    user.git(
        &folder,
        &["remote", "set-url", "origin", moved.to_str().unwrap()],
    );

    let answer = allowed_line(&user, &mcp, "git push origin app/login");

    assert!(
        !answer.error && answer.text.contains("exited with code 0"),
        "{}",
        answer.text
    );
    assert!(remote_branches(&user, &moved).contains("app/login"));
    assert!(!remote_branches(&user, &remote).contains("app/login"));
}

#[test]
fn a_workspace_without_recorded_urls_pushes() {
    let user = User::with_fake_agent();
    let (_, remote) = fixture(&user);
    // A workspace made before the URLs were recorded: its base says none.
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    let changed = store
        .execute(
            "UPDATE workspaces SET repositories = json_remove(repositories, '$[0].base.urls')",
            [],
        )
        .unwrap();
    assert_eq!(changed, 1);
    drop(store);
    let mcp = plain_agent(&user);

    let answer = allowed_line(&user, &mcp, "git push origin app/login");

    assert!(
        !answer.error && answer.text.contains("exited with code 0"),
        "{}",
        answer.text
    );
    assert!(remote_branches(&user, &remote).contains("app/login"));
}

#[test]
fn a_pull_request_opens_after_the_user_changed_the_remote() {
    let user = User::with_fake_agent().with_fake_gh();
    let folder = on_github(&user);
    user.gh_script(json!({"created": 12}));
    let mcp = plain_agent(&user);
    // SSH to HTTPS, the same repository: the user's own change.
    user.git(
        &folder,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/acme/app.git",
        ],
    );

    let answer = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Add the login page"}),
    );

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("https://github.com/acme/app/pull/12"),
        "{}",
        answer.text
    );
    assert_eq!(creates(&user), 1);
}

#[test]
fn pr_merge_squash_merges_only_the_workspace_s_own_pull_request_into_its_base() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    let merge = json!({"action": "merge", "repository": "."});
    let merges = |user: &User| {
        gh_calls(user)
            .iter()
            .filter(|call| call.starts_with("pr merge"))
            .count()
    };
    let pull = |cross: bool, base: &str| {
        json!({"pulls": {"acme/app": {"app/login": {"number": 12, "title": "Login",
            "state": "OPEN", "isDraft": false, "baseRefName": base, "isCrossRepository": cross,
            "url": "https://github.com/acme/app/pull/12", "statusCheckRollup": passing()}}}})
    };

    // A fork's pull request of a branch of the same name.
    user.gh_script(pull(true, "main"));
    let answer = write(&user, &mcp, merge.clone());
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("from a fork"), "{}", answer.text);
    // One into another base: not before the user allowed it (`stacked_base`).
    user.gh_script(pull(false, "release"));
    let answer = mcp.call("forge", merge.clone());
    assert!(
        answer
            .text
            .starts_with("Waiting for the user's approval, request #"),
        "{}",
        answer.text
    );
    assert_eq!(merges(&user), 0);

    user.gh_script(pull(false, "main"));
    let answer = write(&user, &mcp, merge);
    assert!(!answer.error, "{}", answer.text);
    assert!(
        gh_calls(&user).contains(&"pr merge 12 -R github.com/acme/app --squash".to_owned()),
        "{:?}",
        gh_calls(&user)
    );
}

/// The gate refuses `flottille`, and the daemon the clients its agents start (#93): without
/// them, an agent reaches the daemon's socket through `run`. The agent names the socket's
/// folder itself, which a run's environment no longer says.
#[test]
fn an_agent_s_run_of_flottille_command_add_adds_nothing() {
    let user = User::with_fake_agent();
    let (_, remote) = fixture(&user);
    command(&user, "plain");
    let (_, mcp) = run(&user, "plain");
    let before = agents(&user);
    let flottille = format!(
        "env XDG_RUNTIME_DIR={} {}",
        user.path("runtime").display(),
        env!("CARGO_BIN_EXE_flottille")
    );

    let done = format!("{flottille} command add app ship --description Ship --instructions Push");
    let answer = line(&mcp, &done);
    // Approved by the user, the line changes nothing either.
    if answer.text.contains("Waiting for the user's approval") {
        let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
        let number = requests.as_array().unwrap().last().unwrap()["number"].clone();
        user.call("approval.approve", json!({"number": number}))
            .unwrap();
        user.watch(&["--after", "0"])
            .until(|e| e["name"] == "approval.settled" && e["data"]["number"] == number);
    }

    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(agents(&user), before);
    assert!(
        user.call("command.show", json!({"project": "app", "name": "ship"}))
            .is_err()
    );
    assert!(!remote_branches(&user, &remote).contains("app/login"));
}

/// A project `app` whose folder holds the repositories `lib`, `api` and `web`, `api` and `web`
/// built on `lib`, each pushed to its bare remote `remotes/<name>.git`, with `more` at the end of
/// its file; its ready workspace `login`, on `app/login`. On GitHub's `acme/<name>` when `github`
/// (the bare remote still taking the pushes, through the user's fake `ssh`), the workspace then
/// made offline.
/// The workspace's folder.
fn stack(user: &User, github: bool, more: &str) -> PathBuf {
    let folder = user.path("work/app");
    for name in ["lib", "api", "web"] {
        let repository = folder.join(name);
        user.git_init(&repository);
        std::fs::write(repository.join("README.md"), format!("{name}\n")).unwrap();
        user.git(&repository, &["add", "."]);
        user.git(&repository, &["commit", "--quiet", "-m", "start"]);
        let remote = bare(user, name);
        let remote = remote.to_str().unwrap();
        user.git(&repository, &["remote", "add", "origin", remote]);
        user.git(&repository, &["push", "--quiet", "origin", "main"]);
        if github {
            let url = format!("git@github.com:acme/{name}.git");
            user.git(&repository, &["remote", "set-url", "origin", &url]);
        }
    }
    // On GitHub, each repository's forge is declared, as the user does in the settings.
    let forge = |name: &str| match github {
        true => format!("forge = {{ kind = \"github\", repository = \"acme/{name}\" }}\n"),
        false => String::new(),
    };
    user.write_project_file(
        "app",
        &format!(
            "folder = \"{}\"\n\n[[repositories]]\npath = \"lib\"\n{}\n[[repositories]]\npath = \
             \"api\"\ndepends_on = [\"lib\"]\n{}\n[[repositories]]\npath = \"web\"\ndepends_on = \
             [\"lib\"]\n{}{more}",
            folder.display(),
            forge("lib"),
            forge("api"),
            forge("web"),
        ),
    );
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login", "offline": github}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    PathBuf::from(workspace["folder"].as_str().unwrap())
}

/// A commit of the user's in that worktree.
fn committed(user: &User, worktree: &Path, file: &str) {
    std::fs::write(worktree.join(file), "change\n").unwrap();
    user.git(worktree, &["add", file]);
    user.git(
        worktree,
        &["commit", "--quiet", "-m", &format!("add {file}")],
    );
}

/// A line run in one repository of the workspace.
fn line_in(mcp: &Mcp, repository: &str, line: &str) -> Answer {
    mcp.call(
        "run",
        json!({"line": line, "repository": repository, "timeout": 30}),
    )
}

/// Adopts the template with the CLI, as the user does.
fn adopt(user: &User, template: &str) {
    let added = user.run(&["command", "add", "app", "--template", template]);
    assert!(added.status.success(), "{}", stderr(&added));
}

/// The first prompt that holds `what`: a command's brief.
fn brief_of(user: &User, what: &str) -> String {
    eventually("the brief", || {
        user.received_requests("session/prompt")
            .iter()
            .any(|prompt| prompt.to_string().contains(what))
    });
    let prompts = user.received_requests("session/prompt");
    let prompt = prompts
        .iter()
        .find(|prompt| prompt.to_string().contains(what))
        .unwrap();
    prompt["params"]["prompt"][0]["text"]
        .as_str()
        .map_or_else(|| prompt.to_string(), str::to_owned)
}

/// The requests waiting for the user, oldest first.
fn waiting(user: &User) -> Vec<Value> {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .clone()
}

fn approve(user: &User, request: &Value) {
    user.call("approval.approve", json!({"number": request["number"]}))
        .unwrap();
}

#[test]
fn a_template_is_adopted_with_one_command_into_the_project_s_file_where_the_user_edits_it() {
    let user = User::new();
    fixture(&user);
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("# kept by hand\n{text}")).unwrap();

    adopt(&user, "open-prs");
    let named = user.run(&["command", "add", "app", "finish", "--template", "close"]);
    assert!(named.status.success(), "{}", stderr(&named));
    assert!(
        stdout(&named).contains("Added command finish to project app"),
        "{}",
        stdout(&named)
    );
    adopt(&user, "merge-stack");

    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("# kept by hand\n"), "{text}");
    for table in [
        "[commands.open-prs]",
        "[commands.finish]",
        "[commands.merge-stack]",
    ] {
        assert!(text.contains(table), "{text}");
    }
    // The instructions are written over several lines, as the user would edit them.
    assert!(
        text.contains("\"\"\"\nOpen the pull requests of this workspace"),
        "{text}"
    );
    let shown = user
        .call(
            "command.show",
            json!({"project": "app", "name": "open-prs"}),
        )
        .unwrap();
    assert!(shown.get("grants").is_none(), "{shown}");
    assert!(
        shown["instructions"]
            .as_str()
            .unwrap()
            .contains("Report before anything else"),
        "{shown}"
    );
    // Edited by hand, it is the project's own.
    let text = std::fs::read_to_string(&file)
        .unwrap()
        .replace("Report before anything else.", "Report first.");
    std::fs::write(&file, text).unwrap();
    let shown = user
        .call(
            "command.show",
            json!({"project": "app", "name": "open-prs"}),
        )
        .unwrap();
    assert!(
        shown["instructions"]
            .as_str()
            .unwrap()
            .contains("Report first."),
        "{shown}"
    );

    let unknown = user.run(&["command", "add", "app", "--template", "deploy"]);
    assert!(!unknown.status.success());
    assert!(
        stderr(&unknown).contains(
            "there is no template deploy: the templates are open-prs, \
             merge-stack, close"
        ),
        "{}",
        stderr(&unknown)
    );
    let twice = user.run(&["command", "add", "app", "--template", "open-prs"]);
    assert!(!twice.status.success());
    assert!(
        stderr(&twice).contains("already has a command named open-prs"),
        "{}",
        stderr(&twice)
    );
    let mixed = user
        .call(
            "command.add",
            json!({"project": "app", "name": "other", "template": "close",
                "description": "Close it"}),
        )
        .unwrap_err();
    assert!(
        mixed.1.contains("a template is added as it is"),
        "{mixed:?}"
    );
}

#[test]
fn open_the_pull_requests_reports_first_opens_nothing_before_the_confirmation_then_one_pull_request_per_repository_with_commits()
 {
    let user = User::with_fake_agent().with_fake_gh().with_fake_ssh(&[]);
    let workspace = stack(
        &user,
        true,
        "\n[pull_requests]\ntitle = \"type(TICKET): subject\"\nreviewers = [\"alice\", \"bob\"]\n",
    );
    user.gh_script(json!({"created": 31}));
    // The work of the workspace: commits in api only.
    committed(&user, &workspace.join("api"), "login.ts");
    adopt(&user, "open-prs");

    let (_, mcp) = run(&user, "open-prs");

    let brief = brief_of(&user, "The command open-prs of project app");
    for said in [
        "in workspace login (branch app/login)",
        "- level 1: lib (base main, on origin)\n- level 2: api (base main, on origin), web (base \
         main, on origin)",
        "A pull request's title follows the project's format: type(TICKET): subject",
        "Flottille asks alice, bob to review each pull request it opens.",
        "Report before anything else.",
    ] {
        assert!(brief.contains(said), "{said}\n---\n{brief}");
    }

    // The report: read only, and allowed at once.
    for repository in ["lib", "api", "web"] {
        for read in [
            "git status --porcelain",
            "git log --oneline HEAD --not --remotes",
            "git log --oneline origin/main..HEAD",
        ] {
            let answer = line_in(&mcp, repository, read);
            assert!(
                !answer.error && answer.text.contains("exited with code 0"),
                "{repository}: {read}: {}",
                answer.text
            );
        }
    }
    let ahead = line_in(&mcp, "api", "git log --oneline origin/main..HEAD");
    assert!(ahead.text.contains("add login.ts"), "{}", ahead.text);
    let read = mcp.call("forge", json!({"action": "show"}));
    assert!(!read.error, "{}", read.text);
    let asked = mcp.call(
        "ask_user",
        json!({"question": "api: 1 commit ahead of main, none pushed. lib, web: nothing. I will \
            push app/login in api and open its pull request \"feat(LOGIN-1): add the login\"."}),
    );
    assert!(!asked.error, "{}", asked.text);

    // Nothing leaves before the user's confirmation of each operation.
    let pushed = line_in(&mcp, "api", "git push origin app/login");
    assert!(
        pushed.text.contains("Waiting for the user's approval"),
        "{}",
        pushed.text
    );
    assert!(!remote_branches(&user, &user.path("remotes/api.git")).contains("app/login"));
    let create = json!({"action": "create", "repository": "api",
        "title": "feat(LOGIN-1): add the login", "body": "Adds the login page."});
    let opened = mcp.call("forge", create);
    assert!(
        opened.text.contains("Waiting for the user's approval"),
        "{}",
        opened.text
    );
    assert_eq!(creates(&user), 0);
    let requests = waiting(&user);
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(
        requests.iter().all(|r| r["class"] == "judge"),
        "{requests:?}"
    );

    // The branch is on the remote before the pull request is opened: the push first.
    approve(&user, &requests[0]);
    eventually("the push", || {
        remote_branches(&user, &user.path("remotes/api.git")).contains("app/login")
    });
    approve(&user, &requests[1]);
    eventually("the pull request", || creates(&user) == 1);
    let calls = gh_calls(&user);
    let created = calls.iter().find(|c| c.starts_with("pr create")).unwrap();
    assert_eq!(
        created,
        "pr create -R github.com/acme/api --head app/login --base main --title \
             feat(LOGIN-1): add the login --body Adds the login page. --reviewer alice \
             --reviewer bob"
    );
    // The repositories with no commit of their own get nothing.
    for name in ["lib", "web"] {
        assert!(
            !remote_branches(&user, &user.path(&format!("remotes/{name}.git")))
                .contains("app/login")
        );
        assert!(
            !calls
                .iter()
                .any(|c| c.starts_with(&format!("pr create -R github.com/acme/{name} ")))
        );
    }
}

/// A pull request of `app/login` into `main` in the repository, with these checks.
fn pull(number: u64, name: &str, checks: Value) -> Value {
    json!({"number": number, "title": format!("Change {name}"), "state": "OPEN",
        "isDraft": false, "baseRefName": "main", "isCrossRepository": false,
        "url": format!("https://github.com/acme/{name}/pull/{number}"),
        "reviewDecision": "APPROVED", "statusCheckRollup": checks})
}

fn check(conclusion: &str) -> Value {
    match conclusion {
        "RUNNING" => json!([{"__typename": "CheckRun", "name": "build", "status": "IN_PROGRESS"}]),
        done => json!([{"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
            "conclusion": done}]),
    }
}

fn pulls(lib: &str, api: &str, web: &str) -> Value {
    json!({"pulls": {
        "acme/lib": {"app/login": pull(1, "lib", check(lib))},
        "acme/api": {"app/login": pull(2, "api", check(api))},
        "acme/web": {"app/login": pull(3, "web", check(web))},
    }})
}

fn merged(user: &User) -> Vec<String> {
    gh_calls(user)
        .into_iter()
        .filter(|call| call.starts_with("pr merge"))
        .collect()
}

#[test]
fn merge_a_stack_refuses_while_a_check_is_failing_and_merges_the_levels_in_order() {
    let user = User::with_fake_agent().with_fake_gh().with_fake_ssh(&[]);
    stack(&user, true, "");
    adopt(&user, "merge-stack");
    user.gh_script(pulls("FAILURE", "SUCCESS", "FAILURE"));
    let (_, mcp) = run(&user, "merge-stack");
    let brief = brief_of(&user, "The command merge-stack of project app");
    assert!(
        brief.contains("- level 1: lib (base main, on origin)\n- level 2: api"),
        "{brief}"
    );
    let merge = |repository: &str| {
        write(
            &user,
            &mcp,
            json!({"action": "merge", "repository": repository}),
        )
    };

    // The first level's check fails, then runs: nothing is merged.
    let answer = merge("lib");
    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(
            "the pull request #1 of app/login in acme/lib is not merged: its checks \
                 fail (build)"
        ),
        "{}",
        answer.text
    );
    user.gh_script(pulls("RUNNING", "SUCCESS", "FAILURE"));
    let answer = merge("lib");
    assert!(
        answer.error && answer.text.contains("its checks are still running (build)"),
        "{}",
        answer.text
    );
    assert_eq!(merged(&user), Vec::<String>::new());

    // Passing, the levels are merged in order, the second one's repositories together.
    user.gh_script(pulls("SUCCESS", "SUCCESS", "FAILURE"));
    let answer = merge("lib");
    assert!(!answer.error, "{}", answer.text);
    let answer = merge("api");
    assert!(!answer.error, "{}", answer.text);
    // web's check still fails: refused, until the user waives it and allows that very merge.
    let answer = merge("web");
    assert!(answer.error, "{}", answer.text);
    let waived = mcp.call(
        "forge",
        json!({"action": "merge", "repository": "web",
            "waive": "the build of web fails on a known flaky test"}),
    );
    assert!(
        waived.text.contains("Waiting for the user's approval"),
        "{}",
        waived.text
    );
    let requests = waiting(&user);
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(requests[0]["class"], "base", "a waived merge always asks");
    assert!(
        requests[0]
            .to_string()
            .contains("waived: the build of web fails"),
        "{requests:?}"
    );
    assert_eq!(merged(&user).len(), 2);
    approve(&user, &requests[0]);
    eventually("the waived merge", || merged(&user).len() == 3);

    assert_eq!(
        merged(&user),
        [
            "pr merge 1 -R github.com/acme/lib --squash",
            "pr merge 2 -R github.com/acme/api --squash",
            "pr merge 3 -R github.com/acme/web --squash",
        ]
    );
}

#[test]
fn close_asks_to_remove_its_own_workspace_and_main_s_removal_stops_on_unpushed_work_and_deletes_empty_branches()
 {
    let user = User::with_fake_agent();
    let workspace = stack(&user, false, "");
    let main = user.path("work/app");
    committed(&user, &workspace.join("api"), "login.ts");
    adopt(&user, "close");
    let (closer, close) = run(&user, "close");
    let brief = brief_of(&user, "The command close of project app");
    assert!(
        brief.contains("remove it (`workspace` `remove`)"),
        "{brief}"
    );
    // It works in the workspace: its removal is held for the user.
    let held = close.call("workspace", json!({"action": "remove"}));
    assert!(
        !held.error && held.text.starts_with("Waiting for the user's approval"),
        "{}",
        held.text
    );
    for request in waiting(&user) {
        user.call("approval.deny", json!({"number": request["number"]}))
            .unwrap();
    }
    let reported = close.call("report", json!({"text": "Ready to be removed."}));
    assert!(!reported.error, "{}", reported.text);
    user.call("agent.stop", json!({"agent": closer})).unwrap();
    let mcp = in_main(&user);
    let login = || json!({"name": "login"});

    // api's commit is on no remote: its card says it, a plain Allow is refused, and nothing is
    // touched.
    let kept = |says: &str| {
        let mut asked = login();
        asked["action"] = "remove".into();
        let held = mcp.call("workspace", asked);
        assert!(!held.error, "{}", held.text);
        let request = waiting(&user).pop().unwrap();
        assert!(request["says"].to_string().contains(says), "{request}");
        let number = json!({"number": request["number"]});
        let (code, why) = user.call("approval.approve", number.clone()).unwrap_err();
        assert_eq!(code, "refused", "{why}");
        user.call("approval.deny", number).unwrap();
    };
    kept("api has commits on no remote");
    assert!(workspace.join("api/login.ts").exists());
    user.call("workspace.show", json!({"project": "app", "name": "login"}))
        .unwrap();
    let uncommitted = workspace.join("web/notes.txt");
    std::fs::write(&uncommitted, "notes\n").unwrap();
    kept("web/notes.txt holds work that is not committed");
    std::fs::remove_file(&uncommitted).unwrap();

    // Pushed, with no forge to say it merged: removed, the empty branches deleted, api's kept.
    user.git(
        &workspace.join("api"),
        &["push", "--quiet", "origin", "app/login"],
    );
    let answer = remove(&user, &mcp, login());
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("Its branch app/login was deleted in lib, web: it has no commit of its own."),
        "{}",
        answer.text
    );
    assert!(answer.text.contains("is kept in api"), "{}", answer.text);
    assert!(!workspace.exists());
    assert_eq!(
        user.call("workspace.show", json!({"project": "app", "name": "login"}))
            .unwrap_err()
            .0,
        "not-found"
    );
    for (name, kept) in [("lib", false), ("api", true), ("web", false)] {
        let branches = user.git_output(&main.join(name), &["branch", "--list", "app/login"]);
        assert_eq!(branches.contains("app/login"), kept, "{name}: {branches}");
    }
}

// Bitbucket, through the user's `bkt` (`docs/forges.md`): the same writes, the same classes, the
// same checks.

/// The fixture's workspace, its remote `url` (created offline: nothing is fetched from it). The
/// project's folder.
fn on_bitbucket(user: &User, url: &str) -> PathBuf {
    let (folder, _) = prepared(
        user,
        |folder| user.git(folder, &["remote", "set-url", "origin", url]),
        true,
    );
    declare_proposed(user);
    pushed(user, "app/login");
    folder
}

fn bkt_calls(user: &User) -> Vec<String> {
    user.bkt_received()
        .iter()
        .map(|call| {
            call["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

fn bkt_calls_starting(user: &User, start: &str) -> usize {
    bkt_calls(user)
        .iter()
        .filter(|call| call.starts_with(start))
        .count()
}

/// What `bkt pr list --json` prints of a Cloud pull request of `acme/app`.
fn cloud_pull(id: u64, source: &str, destination: &str, base: &str) -> Value {
    json!({"id": id, "title": "Login", "state": "OPEN",
        "source": {"branch": {"name": "app/login"}, "repository": {"full_name": source}},
        "destination": {"branch": {"name": base}, "repository": {"full_name": destination}},
        "links": {"html": {"href": format!("https://bitbucket.org/acme/app/pull-requests/{id}")}}})
}

#[test]
fn forge_write_creates_a_bitbucket_pull_request_with_the_fake_bkt_once_allowed() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "git@bitbucket.org:acme/app.git");
    user.bkt_script(json!({"created": 12,
        "pulls": {"acme/app": [cloud_pull(12, "acme/app", "acme/app", "main")]}}));
    let create = json!({"action": "create", "repository": ".", "title": "Add the login page",
        "body": "What it does"});

    // Held: never asked of the forge before the user allows it.
    let mcp = plain_agent(&user);
    let answer = mcp.call("forge", create.clone());
    assert!(
        answer.text.contains("Waiting for the user's approval"),
        "{}",
        answer.text
    );
    assert!(user.bkt_received().is_empty());

    let answer = write(&user, &mcp, create);
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("https://bitbucket.org/acme/app/pull-requests/12"),
        "{}",
        answer.text
    );
    let calls = bkt_calls(&user);
    let created = calls.iter().find(|c| c.starts_with("pr create")).unwrap();
    assert_eq!(
        created,
        "pr create --context cloud --workspace acme --repo app --source app/login --target \
             main --title Add the login page --description What it does"
    );
    assert_eq!(bkt_calls_starting(&user, "pr create"), 1);
    // The daemon's own sign-in: of it, the contexts are all that was read.
    assert!(!calls.iter().any(|call| call.contains("token")));
    // No `gh` was asked: the fake `gh` is not even on this user's PATH.
}

#[test]
fn a_bitbucket_pull_request_is_never_a_draft_and_needs_its_title() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "git@bitbucket.org:acme/app.git");
    command(&user, "open");
    let (_, open) = run(&user, "open");

    let draft = write(
        &user,
        &open,
        json!({"action": "create", "repository": ".", "title": "Login", "draft": true}),
    );
    let untitled = write(&user, &open, json!({"action": "create", "repository": "."}));

    assert!(draft.error, "{}", draft.text);
    assert!(draft.text.contains("draft"), "{}", draft.text);
    assert!(untitled.error, "{}", untitled.text);
    assert!(untitled.text.contains("needs a title"), "{}", untitled.text);
    assert_eq!(bkt_calls_starting(&user, "pr create"), 0);
}

#[test]
fn forge_write_names_a_data_center_repository_by_its_project() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "ssh://git@bitbucket.example.com:7999/APP/app.git");
    user.bkt_script(json!({"contexts": [
            {"name": "cloud", "host": "bitbucket.org"},
            {"name": "work", "host": "bitbucket.example.com:7990"}],
        "created": 4}));
    command(&user, "open");
    let (_, open) = run(&user, "open");

    let answer = write(
        &user,
        &open,
        json!({"action": "create", "repository": ".", "title": "Login"}),
    );

    assert!(!answer.error, "{}", answer.text);
    assert!(
        bkt_calls(&user).contains(
            &"pr create --context work --project APP --repo app --source app/login --target main \
             --title Login --description "
                .to_owned()
        ),
        "{:?}",
        bkt_calls(&user)
    );
    // A declared host the remote does not lead to is refused, and nothing is written.
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        text.replace("bitbucket.example.com", "other.example.com"),
    )
    .unwrap();
    let answer = write(
        &user,
        &open,
        json!({"action": "create", "repository": ".", "title": "Login"}),
    );
    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(
            "refused: . is declared on Bitbucket Data Center APP/app on other.example.com, and \
             its remote origin: it leads to bitbucket.example.com/APP/app"
        ),
        "{}",
        answer.text
    );
    assert_eq!(bkt_calls_starting(&user, "pr create"), 1);
}

#[test]
fn a_host_bkt_has_no_context_for_is_a_failure_that_says_what_to_do() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "git@bitbucket.org:acme/app.git");
    user.bkt_script(json!({"contexts": []}));
    command(&user, "open");
    let (_, open) = run(&user, "open");

    let answer = write(
        &user,
        &open,
        json!({"action": "create", "repository": ".", "title": "Login"}),
    );

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("bkt has no context for bitbucket.org"),
        "{}",
        answer.text
    );
    // Once to ask whether the base is still there (#1545), once for the write; nothing else.
    assert_eq!(
        bkt_calls(&user),
        ["context list --json", "context list --json"]
    );
}

#[test]
fn bitbucket_pr_merge_squash_merges_only_the_workspace_s_own_pull_request_into_its_base() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "git@bitbucket.org:acme/app.git");
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    let merge = json!({"action": "merge", "repository": "."});
    // Its own page names no reviewer, and its check passes: nothing blocks the merge.
    let pulls = |pulls: Value| {
        user.bkt_script(json!({"pulls": {"acme/app": pulls},
            "checks": {"acme/app": {"12": [{"state": "SUCCESSFUL", "name": "build"}]}},
            "api": {"/repositories/acme/app/pullrequests/12": cloud_page(&[])}}))
    };

    // None open.
    pulls(json!([]));
    let answer = write(&user, &mcp, merge.clone());
    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("no open pull request"),
        "{}",
        answer.text
    );
    // A fork's pull request of a branch of the same name.
    pulls(json!([cloud_pull(12, "someone/app", "acme/app", "main")]));
    let answer = write(&user, &mcp, merge.clone());
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("from a fork"), "{}", answer.text);
    // One into another base: not before the user allowed it (`stacked_base`).
    pulls(json!([cloud_pull(12, "acme/app", "acme/app", "release")]));
    let answer = mcp.call("forge", merge.clone());
    assert!(
        answer
            .text
            .starts_with("Waiting for the user's approval, request #"),
        "{}",
        answer.text
    );
    assert_eq!(bkt_calls_starting(&user, "pr merge"), 0);

    pulls(json!([
        cloud_pull(12, "acme/app", "acme/app", "main"),
        cloud_pull(11, "someone/app", "acme/app", "main")
    ]));
    let answer = write(&user, &mcp, merge);
    assert!(!answer.error, "{}", answer.text);
    let calls = bkt_calls(&user);
    assert!(
        calls.contains(
            &"pr list --context cloud --workspace acme --repo app --state OPEN --limit 50 --json"
                .to_owned()
        ),
        "{calls:?}"
    );
    // By squash, and the source branch is left where it is, as `gh pr merge --squash` leaves it.
    assert!(
        calls.contains(
            &"pr merge 12 --context cloud --workspace acme --repo app --strategy squash \
              --close-source=false"
                .to_owned()
        ),
        "{calls:?}"
    );
}

/// A pipeline as Bitbucket's own API answers it (`bkt api …/pipelines/`): a branch's carries
/// `ref_name`, a pull request's `source`.
fn branch_pipeline(number: u64, branch: &str, result: &str) -> Value {
    json!({"uuid": format!("{{{number}}}"), "build_number": number,
        "state": {"name": "COMPLETED", "result": {"name": result}},
        "target": {"type": "pipeline_ref_target", "ref_type": "branch", "ref_name": branch,
            "selector": {"type": "branches", "pattern": "**"}}})
}

fn pull_request_pipeline(number: u64, branch: &str, result: &str) -> Value {
    json!({"uuid": format!("{{{number}}}"), "build_number": number,
        "state": {"name": "COMPLETED", "result": {"name": result}},
        "target": {"type": "pipeline_pullrequest_target", "source": branch,
            "destination": "main", "pull_request": {"id": 12},
            "selector": {"type": "pull-requests", "pattern": "**"}}})
}

/// A user on a Cloud repository whose branch `app/login` has a workspace, and the tool call that
/// re-runs its checks.
fn rerun_setup(pipelines: Value) -> (User, Mcp, Value) {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "git@bitbucket.org:acme/app.git");
    user.bkt_script(json!({"pipelines": {"acme/app": pipelines}}));
    command(&user, "rerun");
    let (_, mcp) = run(&user, "rerun");
    (user, mcp, json!({"action": "rerun", "repository": "."}))
}

#[test]
fn bitbucket_rerun_starts_the_branch_again_when_its_pipeline_failed() {
    // `bkt pipeline list` says no branch for any of them (`target.ref.name` is empty): the
    // pipelines are read from the API, whose targets name it.
    let (user, mcp, rerun) = rerun_setup(json!([
        branch_pipeline(9, "main", "SUCCESSFUL"),
        branch_pipeline(8, "app/login", "FAILED"),
        branch_pipeline(7, "app/login", "SUCCESSFUL")
    ]));

    let answer = write(&user, &mcp, rerun);

    assert!(!answer.error, "{}", answer.text);
    let calls = bkt_calls(&user);
    assert!(
        calls.contains(
            &"api /repositories/acme/app/pipelines/ --context cloud --param pagelen=50 --param \
              sort=-created_on"
                .to_owned()
        ),
        "{calls:?}"
    );
    assert!(
        calls.contains(
            &"pipeline run --context cloud --workspace acme --repo app --ref app/login".to_owned()
        ),
        "{calls:?}"
    );
    assert_eq!(bkt_calls_starting(&user, "pipeline run"), 1);
}

#[test]
fn bitbucket_rerun_runs_the_pull_request_pipeline_again_when_it_failed() {
    let (user, mcp, rerun) = rerun_setup(json!([
        branch_pipeline(9, "main", "SUCCESSFUL"),
        pull_request_pipeline(8, "app/login", "FAILED"),
        branch_pipeline(7, "app/login", "SUCCESSFUL")
    ]));

    let answer = write(&user, &mcp, rerun);

    assert!(!answer.error, "{}", answer.text);
    let calls = bkt_calls(&user);
    assert!(
        calls.contains(
            &"pipeline run --context cloud --workspace acme --repo app --ref app/login \
              --selector-type pull-requests --selector-pattern **"
                .to_owned()
        ),
        "{calls:?}"
    );
    assert_eq!(bkt_calls_starting(&user, "pipeline run"), 1);
}

#[test]
fn bitbucket_rerun_runs_a_stopped_pipeline_again() {
    let (user, mcp, rerun) = rerun_setup(json!([
        pull_request_pipeline(8, "app/login", "STOPPED"),
        branch_pipeline(7, "app/login", "SUCCESSFUL")
    ]));

    let answer = write(&user, &mcp, rerun);

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("after #8 was stopped"),
        "{}",
        answer.text
    );
    let calls = bkt_calls(&user);
    assert!(
        calls.contains(
            &"pipeline run --context cloud --workspace acme --repo app --ref app/login \
              --selector-type pull-requests --selector-pattern **"
                .to_owned()
        ),
        "{calls:?}"
    );
    assert_eq!(bkt_calls_starting(&user, "pipeline run"), 1);
}

#[test]
fn bitbucket_rerun_runs_a_stopping_pipeline_again() {
    // The merge refusal of a lone stopping build says to run it again: the rerun agrees it was
    // stopped, whatever its result says (it has none yet).
    let mut stopping = pull_request_pipeline(8, "app/login", "SUCCESSFUL");
    stopping["state"] = json!({"name": "IN_PROGRESS", "stage": {"name": "STOPPING"}});
    let (user, mcp, rerun) = rerun_setup(json!([stopping]));

    let answer = write(&user, &mcp, rerun);

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("after #8 was stopped"),
        "{}",
        answer.text
    );
    assert_eq!(bkt_calls_starting(&user, "pipeline run"), 1);
}

#[test]
fn bitbucket_rerun_is_refused_when_nothing_of_the_branch_failed() {
    let (user, mcp, rerun) = rerun_setup(json!([branch_pipeline(9, "main", "FAILED")]));
    // None for the branch.
    let answer = write(&user, &mcp, rerun.clone());
    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("no pipeline of app/login"),
        "{}",
        answer.text
    );

    // Its last one went through, after an older one that failed.
    user.bkt_script(json!({"pipelines": {"acme/app": [
        pull_request_pipeline(8, "app/login", "SUCCESSFUL"),
        branch_pipeline(7, "app/login", "FAILED")
    ]}}));
    let answer = write(&user, &mcp, rerun);
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("nothing to re-run"), "{}", answer.text);
    assert_eq!(bkt_calls_starting(&user, "pipeline run"), 0);
}

/// `forge checks` of the workspace's failed pull request: it says the state read now, that it
/// started nothing and what does, and asks nobody.
fn checks_only_read(mcp: &Mcp) {
    let answer = mcp.call("forge", json!({"action": "checks", "repository": "."}));

    assert!(!answer.error, "{}", answer.text);
    for said in [
        "checks: failing (build failing)",
        "Nothing was started again: forge checks only reads. forge {\"action\": \"rerun\"} starts \
         the failed jobs again.",
    ] {
        assert!(answer.text.contains(said), "{said:?} in {}", answer.text);
    }
}

#[test]
fn checks_reads_and_rerun_starts_the_failed_jobs_again_on_github() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    command(&user, "rerun");
    let (_, mcp) = run(&user, "rerun");
    let mut script = github_script(json!([check_run("build", "COMPLETED", "FAILURE", 1)]), None);
    script["runs"] = json!({"acme/app": [{"databaseId": 102, "headSha": "abc1234",
        "headBranch": "app/login", "workflowName": "build", "conclusion": "failure",
        "status": "completed", "createdAt": "2026-01-01T10:01:00Z"}]});
    user.gh_script(script);
    let reruns = || {
        gh_calls(&user)
            .into_iter()
            .filter(|call| call.starts_with("run rerun"))
            .collect::<Vec<_>>()
    };

    checks_only_read(&mcp);
    assert_eq!(reruns(), Vec::<String>::new());

    let rerun = write(&user, &mcp, json!({"action": "rerun", "repository": "."}));
    assert!(
        rerun
            .text
            .contains("The failed jobs of build (102) were started again"),
        "{}",
        rerun.text
    );
    assert_eq!(reruns(), ["run rerun 102 -R github.com/acme/app --failed"]);
}

#[test]
fn checks_reads_and_rerun_starts_the_failed_pipeline_again_on_bitbucket() {
    let (user, mcp, rerun) = rerun_setup(json!([]));
    user.bkt_script(json!({
        "pulls": {"acme/app": [cloud_pull(12, "acme/app", "acme/app", "main")]},
        "checks": {"acme/app": {"12": [{"state": "FAILED", "name": "build"}]}},
        "pipelines": {"acme/app": [pull_request_pipeline(8, "app/login", "FAILED")]},
        "api": {"/repositories/acme/app/pullrequests/12": cloud_page(&[]),
            "/repositories/acme/app/pullrequests/12/comments": {"values": []},
            "/repositories/acme/app/pullrequests/12/diffstat": {"values": []}}}));

    checks_only_read(&mcp);
    assert_eq!(bkt_calls_starting(&user, "pipeline run"), 0);

    let rerun = write(&user, &mcp, rerun);
    assert!(
        rerun
            .text
            .contains("The pipeline of app/login was started again"),
        "{}",
        rerun.text
    );
    assert_eq!(bkt_calls_starting(&user, "pipeline run"), 1);
}

#[test]
fn a_data_center_repository_has_no_pipeline_bkt_can_run() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "ssh://git@bitbucket.example.com:7999/APP/app.git");
    user.bkt_script(json!({"contexts": [{"name": "work", "host": "bitbucket.example.com:7990"}]}));
    command(&user, "rerun");
    let (_, mcp) = run(&user, "rerun");

    let answer = write(&user, &mcp, json!({"action": "rerun", "repository": "."}));

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("Data Center has no pipelines"),
        "{}",
        answer.text
    );
    assert_eq!(bkt_calls_starting(&user, "pipeline"), 0);
}

/// `[pull_requests] reviewers` in the project's file.
fn name_the_reviewers(user: &User) {
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str("\n[pull_requests]\nreviewers = [\"alice\", \"bob\"]\n");
    std::fs::write(file, text).unwrap();
}

#[test]
fn bitbucket_pr_create_asks_the_project_s_reviewers() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "git@bitbucket.org:acme/app.git");
    name_the_reviewers(&user);
    user.bkt_script(json!({"created": 12}));
    command(&user, "open");
    let (_, open) = run(&user, "open");

    let answer = write(
        &user,
        &open,
        json!({"action": "create", "repository": ".", "title": "Login", "body": "Adds it"}),
    );

    assert!(!answer.error, "{}", answer.text);
    let calls = bkt_calls(&user);
    let created = calls.iter().find(|c| c.starts_with("pr create")).unwrap();
    assert_eq!(
        created,
        "pr create --context cloud --workspace acme --repo app --source app/login --target \
             main --title Login --description Adds it --reviewer alice --reviewer bob"
    );
}

/// The Cloud pull request #12's own page, with its reviewers in `states`.
fn cloud_page(states: &[&str]) -> Value {
    let participants: Vec<Value> = states
        .iter()
        .enumerate()
        .map(|(at, state)| {
            json!({"role": "REVIEWER", "approved": *state == "approved", "state": state,
                "user": {"display_name": format!("Reviewer {at}")}})
        })
        .collect();
    json!({"id": 12, "participants": participants})
}

/// A pull request pipeline of `acme/app` that the user stopped, and the build's status as Bitbucket
/// leaves it: still `INPROGRESS`.
fn stopped_build(number: u64) -> (Value, Value) {
    let mut pipeline = pull_request_pipeline(number, "app/login", "STOPPED");
    pipeline["target"]["commit"] = json!({"hash": "abc1234"});
    (
        pipeline,
        json!({"state": "INPROGRESS", "name": "build", "key": format!("{number}-build"),
            "url": format!("https://bitbucket.org/acme/app/pipelines/results/{number}")}),
    )
}

/// The Cloud pull request #12 of `acme/app` with these `checks` and `pipelines`, and the merge
/// asked of it.
fn merge_with(checks: Value, pipelines: Value) -> (User, Answer) {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "git@bitbucket.org:acme/app.git");
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    user.bkt_script(json!({
        "pulls": {"acme/app": [cloud_pull(12, "acme/app", "acme/app", "main")]},
        "checks": {"acme/app": {"12": checks}},
        "pipelines": {"acme/app": pipelines},
        "api": {"/repositories/acme/app/pullrequests/12": cloud_page(&[])}}));
    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));
    (user, answer)
}

#[test]
fn a_stopped_pipeline_s_inprogress_status_does_not_refuse_the_merge_for_running_checks() {
    let (stopped, status) = stopped_build(606);
    let green = pull_request_pipeline(603, "app/login", "SUCCESSFUL");

    let (user, answer) = merge_with(
        json!([
            {"state": "SUCCESSFUL", "name": "build", "key": "603-build",
             "url": "https://bitbucket.org/acme/app/pipelines/results/603"},
            status
        ]),
        json!([stopped, green]),
    );

    assert!(!answer.error, "{}", answer.text);
    assert_eq!(bkt_calls_starting(&user, "pr merge"), 1);
}

#[test]
fn a_lone_stopped_build_refuses_the_merge_and_says_how_to_run_it_again() {
    let (stopped, status) = stopped_build(606);

    let (user, answer) = merge_with(json!([status]), json!([stopped]));

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("its checks were stopped (build): run them again with forge rerun"),
        "{}",
        answer.text
    );
    assert!(!answer.text.contains("still running"), "{}", answer.text);
    assert_eq!(bkt_calls_starting(&user, "pr merge"), 0);
}

#[test]
fn a_stopped_build_with_a_failed_step_refuses_the_merge_after_a_green_one() {
    let (stopped, _) = stopped_build(606);
    let green = pull_request_pipeline(603, "app/login", "SUCCESSFUL");
    let step = |number: u64, name: &str, state: &str| {
        json!({"state": state, "name": name, "key": format!("{number}-{name}"),
            "url": format!("https://bitbucket.org/acme/app/pipelines/results/{number}")})
    };

    let (user, answer) = merge_with(
        json!([
            step(603, "test", "SUCCESSFUL"),
            step(606, "test", "FAILED"),
            step(606, "lint", "STOPPED")
        ]),
        json!([stopped, green]),
    );

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("its checks fail (test"),
        "{}",
        answer.text
    );
    assert_eq!(bkt_calls_starting(&user, "pr merge"), 0);
}

#[test]
fn a_halted_build_after_a_green_one_refuses_the_merge_as_still_running() {
    let (mut halted, status) = stopped_build(606);
    halted["state"] = json!({"name": "IN_PROGRESS", "stage": {"name": "HALTED"}});
    let green = pull_request_pipeline(603, "app/login", "SUCCESSFUL");

    let (user, answer) = merge_with(
        json!([
            {"state": "SUCCESSFUL", "name": "build", "key": "603-build",
             "url": "https://bitbucket.org/acme/app/pipelines/results/603"},
            status
        ]),
        json!([halted, green]),
    );

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("its checks are still running (build)"),
        "{}",
        answer.text
    );
    assert_eq!(bkt_calls_starting(&user, "pr merge"), 0);
}

#[test]
fn bitbucket_pr_merge_squash_refuses_while_a_check_fails_or_runs_or_a_reviewer_asks_for_changes_until_the_user_waives_it()
 {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "git@bitbucket.org:acme/app.git");
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    let merge = json!({"action": "merge", "repository": "."});
    let page = "/repositories/acme/app/pullrequests/12";
    let script = |checks: Value, reviewers: &[&str]| {
        user.bkt_script(json!({
            "pulls": {"acme/app": [cloud_pull(12, "acme/app", "acme/app", "main")]},
            "checks": {"acme/app": {"12": checks}},
            "api": {page: cloud_page(reviewers)}}));
    };
    let refused = |what: &str| {
        let answer = write(&user, &mcp, merge.clone());
        assert!(answer.error, "{}", answer.text);
        assert!(answer.text.contains(what), "{what}: {}", answer.text);
    };

    script(json!([{"state": "FAILED", "name": "build"}]), &[]);
    refused("its checks fail (build)");
    script(json!([{"state": "INPROGRESS", "name": "build"}]), &[]);
    refused("its checks are still running (build)");
    script(
        json!([{"state": "SUCCESSFUL", "name": "build"}]),
        &["approved", "changes_requested"],
    );
    refused("a review asks for changes");
    assert_eq!(bkt_calls_starting(&user, "pr merge"), 0);

    // Waived: held for the user, and merged once they allow that very merge.
    let waived = mcp.call(
        "forge",
        json!({"action": "merge", "repository": ".",
            "waive": "the reviewer's request is already answered"}),
    );
    assert!(
        waived.text.contains("Waiting for the user's approval"),
        "{}",
        waived.text
    );
    let requests = waiting(&user);
    assert_eq!(requests.len(), 1, "{requests:?}");
    approve(&user, &requests[0]);
    eventually("the waived merge", || {
        bkt_calls_starting(&user, "pr merge") == 1
    });

    // Passing checks and approving reviewers: merged once the user allows it.
    script(
        json!([{"state": "SUCCESSFUL", "name": "build"}]),
        &["approved"],
    );
    let answer = write(&user, &mcp, merge);
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(bkt_calls_starting(&user, "pr merge"), 2);
}

/// What `bkt pr list --json` prints of the Data Center pull request #5 of `APP/app`, its one
/// reviewer's `status`.
fn dc_pull(status: &str) -> Value {
    json!({"id": 5, "title": "Login", "state": "OPEN",
        "fromRef": {"displayId": "app/login",
            "repository": {"slug": "app", "project": {"key": "APP"}}},
        "toRef": {"displayId": "main",
            "repository": {"slug": "app", "project": {"key": "APP"}}},
        "participants": [{"role": "REVIEWER", "status": status, "approved": false,
            "user": {"displayName": "Alice"}}],
        "links": {"self": [{"href": "https://bitbucket.example.com/projects/APP/repos/app/pull-requests/5"}]}})
}

#[test]
fn a_data_center_pull_request_a_reviewer_marked_needs_work_is_not_merged() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "ssh://git@bitbucket.example.com:7999/APP/app.git");
    let script = |status: &str| {
        user.bkt_script(json!({
            "contexts": [{"name": "work", "host": "bitbucket.example.com:7990"}],
            "pulls": {"APP/app": [dc_pull(status)]},
            "checks": {"APP/app": {"5": [{"state": "SUCCESSFUL", "name": "build"}]}}}));
    };
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    let merge = json!({"action": "merge", "repository": "."});

    script("NEEDS_WORK");
    let answer = write(&user, &mcp, merge.clone());
    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("a review asks for changes"),
        "{}",
        answer.text
    );
    assert_eq!(bkt_calls_starting(&user, "pr merge"), 0);

    script("APPROVED");
    let answer = write(&user, &mcp, merge);
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(bkt_calls_starting(&user, "pr merge"), 1);
}

/// The fake `gh`'s pull request #12 of `app/login` into `main` in `acme/app`, with `checks`
/// (`statusCheckRollup`), and the merge methods the repository allows (all when none is given).
fn github_merge(user: &User, checks: Value, methods: Option<&[&str]>) {
    user.gh_script(github_script(checks, methods));
}

fn github_script(checks: Value, methods: Option<&[&str]>) -> Value {
    let mut script = json!({"pulls": {"acme/app": {"app/login": {"number": 12, "title": "Login",
        "state": "OPEN", "isDraft": false, "baseRefName": "main", "isCrossRepository": false,
        "url": "https://github.com/acme/app/pull/12", "statusCheckRollup": checks}}}});
    if let Some(methods) = methods {
        script["merge_methods"] = json!({"acme/app": methods});
    }
    script
}

fn passing() -> Value {
    json!([{"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
        "conclusion": "SUCCESS"}])
}

fn gh_merges(user: &User) -> Vec<String> {
    gh_calls(user)
        .into_iter()
        .filter(|call| call.starts_with("pr merge"))
        .collect()
}

/// A run of the job `name` of the workflow `workflow` in `statusCheckRollup`, started at the
/// minute `at` of 10 o'clock on the pull request's one head, and ended a minute later once
/// `COMPLETED` (gh says the year 1 for no end).
fn job_run(workflow: &str, name: &str, status: &str, conclusion: &str, at: u32) -> Value {
    let ended = match status {
        "COMPLETED" => format!("2026-01-01T10:{:02}:00Z", at + 1),
        _ => "0001-01-01T00:00:00Z".to_owned(),
    };
    json!({"__typename": "CheckRun", "name": name, "workflowName": workflow, "status": status,
        "conclusion": conclusion, "startedAt": format!("2026-01-01T10:{at:02}:00Z"),
        "completedAt": ended})
}

/// A run of the check `name`, in a workflow of its own name.
fn check_run(name: &str, status: &str, conclusion: &str, at: u32) -> Value {
    job_run(name, name, status, conclusion, at)
}

/// A run that gh lists with no start yet (the year 1), as a queued one is.
fn unstarted_run(name: &str) -> Value {
    let mut run = check_run(name, "QUEUED", "", 0);
    run["startedAt"] = json!("0001-01-01T00:00:00Z");
    run
}

/// A commit status of GitHub (not a check run) made at the minute `at` of 10 o'clock.
fn commit_status(context: &str, state: &str, at: u32) -> Value {
    json!({"__typename": "StatusContext", "context": context, "state": state,
        "startedAt": format!("2026-01-01T10:{at:02}:00Z")})
}

/// A commit status of a Bitbucket pull request made at the minute `at` of 10 o'clock, by another
/// CI than the repository's pipelines (its key names the check, as Bitbucket has one status per
/// key: a status posted again under it replaces it).
fn status_at(name: &str, state: &str, at: u32) -> Value {
    let made = format!("2026-01-01T10:{at:02}:00Z");
    json!({"state": state, "name": name, "key": name.to_lowercase(), "url": "https://ci.example.com",
        "created_on": made, "updated_on": made})
}

/// The `checks:` line `forge show` says of the workspace's pull request.
fn shown_checks(mcp: &Mcp) -> String {
    let read = mcp.call("forge", json!({"action": "show"}));
    assert!(!read.error, "{}", read.text);
    read.text
        .lines()
        .find(|line| line.trim_start().starts_with("checks:"))
        .unwrap_or_else(|| panic!("a checks line in {}", read.text))
        .trim()
        .to_owned()
}

/// A GitHub pull request #12 of `app/login` with these checks: what `forge show` says of them,
/// and the answer of its merge.
fn github_shown_and_merged(checks: Value) -> (User, String, Answer) {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    github_merge(&user, checks, None);
    let shown = shown_checks(&mcp);
    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));
    (user, shown, answer)
}

#[test]
fn a_check_failed_then_passed_on_the_same_commit_is_passing() {
    // A run that failed, one queued that never ran, then the one that passed, on the same head.
    let (user, shown, answer) = github_shown_and_merged(json!([
        check_run("privacy", "COMPLETED", "FAILURE", 1),
        check_run("privacy", "QUEUED", "", 2),
        check_run("privacy", "COMPLETED", "SUCCESS", 5),
        check_run("shape", "COMPLETED", "SUCCESS", 1)
    ]));

    assert_eq!(shown, "checks: passing (privacy passing, shape passing)");
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(gh_merges(&user).len(), 1);

    // Bitbucket: the same check failed, then passed, on the pull request's head.
    let (user, answer) = merge_with(
        json!([
            status_at("Jenkins", "FAILED", 1),
            status_at("Jenkins", "SUCCESSFUL", 5)
        ]),
        json!([]),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(bkt_calls_starting(&user, "pr merge"), 1);
}

#[test]
fn a_stopped_run_replaced_by_a_newer_one_does_not_block_the_merge() {
    // The jobs of a superseded run, cancelled, and those of the run that replaced it.
    let (user, shown, answer) = github_shown_and_merged(json!([
        check_run("commit-messages", "COMPLETED", "CANCELLED", 1),
        check_run("shape", "COMPLETED", "CANCELLED", 1),
        check_run("commit-messages", "COMPLETED", "SUCCESS", 3),
        check_run("shape", "COMPLETED", "SUCCESS", 3)
    ]));
    assert_eq!(
        shown,
        "checks: passing (commit-messages passing, shape passing)"
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(gh_merges(&user).len(), 1);

    // A cancelled run that is the latest still counts as it did.
    let (user, shown, answer) = github_shown_and_merged(json!([
        check_run("commit-messages", "COMPLETED", "SUCCESS", 1),
        check_run("commit-messages", "COMPLETED", "CANCELLED", 3)
    ]));
    assert_eq!(shown, "checks: failing (commit-messages failing)");
    assert!(
        answer.text.contains("its checks fail (commit-messages)"),
        "{}",
        answer.text
    );
    assert_eq!(gh_merges(&user).len(), 0);

    // Bitbucket: a stopped run, then a newer one that passed.
    let (user, answer) = merge_with(
        json!([
            status_at("Jenkins", "STOPPED", 1),
            status_at("Jenkins", "SUCCESSFUL", 5)
        ]),
        json!([]),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(bkt_calls_starting(&user, "pr merge"), 1);
}

#[test]
fn two_workflows_with_a_job_of_the_same_name_are_two_checks() {
    // `ci/test` failed and `compat/test` passed two seconds later: the later does not hide it.
    let (user, shown, answer) = github_shown_and_merged(json!([
        job_run("ci", "test", "COMPLETED", "FAILURE", 1),
        job_run("compat", "test", "COMPLETED", "SUCCESS", 2)
    ]));
    assert_eq!(shown, "checks: failing (test failing, test passing)");
    assert!(
        answer.text.contains("its checks fail (test)"),
        "{}",
        answer.text
    );
    assert_eq!(gh_merges(&user).len(), 0);

    // The same two, the failing one listed last.
    let (user, shown, _) = github_shown_and_merged(json!([
        job_run("compat", "test", "COMPLETED", "SUCCESS", 2),
        job_run("ci", "test", "COMPLETED", "FAILURE", 3)
    ]));
    assert_eq!(shown, "checks: failing (test passing, test failing)");
    assert_eq!(gh_merges(&user).len(), 0);
}

#[test]
fn a_status_and_a_check_run_of_the_same_name_are_two_checks() {
    let (user, shown, answer) = github_shown_and_merged(json!([
        commit_status("build", "FAILURE", 1),
        check_run("build", "COMPLETED", "SUCCESS", 5)
    ]));
    assert_eq!(shown, "checks: failing (build failing, build passing)");
    assert!(
        answer.text.contains("its checks fail (build)"),
        "{}",
        answer.text
    );
    assert_eq!(gh_merges(&user).len(), 0);
}

#[test]
fn a_latest_run_still_running_blocks_the_merge() {
    // Passed at minute 1, run again and running at minute 5.
    let (user, shown, answer) = github_shown_and_merged(json!([
        check_run("privacy", "COMPLETED", "SUCCESS", 1),
        check_run("privacy", "IN_PROGRESS", "", 5)
    ]));
    assert_eq!(shown, "checks: pending (privacy pending)");
    assert!(
        answer
            .text
            .contains("its checks are still running (privacy)"),
        "{}",
        answer.text
    );
    assert_eq!(gh_merges(&user).len(), 0);
}

#[test]
fn a_run_queued_with_no_start_after_a_pass_blocks_the_merge() {
    // A re-run gh lists with no start yet, after the run that passed.
    let (user, shown, answer) = github_shown_and_merged(json!([
        check_run("privacy", "COMPLETED", "SUCCESS", 1),
        unstarted_run("privacy")
    ]));
    assert_eq!(shown, "checks: pending (privacy pending)");
    assert!(
        answer
            .text
            .contains("its checks are still running (privacy)"),
        "{}",
        answer.text
    );
    assert_eq!(gh_merges(&user).len(), 0);
}

#[test]
fn a_superseded_run_with_no_start_does_not_bring_back_a_pending_check() {
    // The stale entry of the issue: queued and never started, listed before the run that replaced
    // it and passed.
    let (user, shown, answer) = github_shown_and_merged(json!([
        check_run("privacy", "COMPLETED", "FAILURE", 1),
        unstarted_run("privacy"),
        check_run("privacy", "COMPLETED", "SUCCESS", 5)
    ]));
    assert_eq!(shown, "checks: passing (privacy passing)");
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(gh_merges(&user).len(), 1);
}

#[test]
fn a_check_listed_twice_counts_once() {
    let (user, shown, answer) = github_shown_and_merged(json!([
        check_run("shape", "COMPLETED", "SUCCESS", 1),
        check_run("commit-messages", "COMPLETED", "SUCCESS", 1),
        check_run("shape", "COMPLETED", "SUCCESS", 1),
        check_run("commit-messages", "COMPLETED", "SUCCESS", 2)
    ]));

    assert_eq!(
        shown,
        "checks: passing (shape passing, commit-messages passing)"
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(gh_merges(&user).len(), 1);
}

#[test]
fn show_checks_and_merge_agree_on_the_same_head() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    let workflow_run = |id: u64, conclusion: &str, at: u32| {
        json!({"databaseId": id, "headSha": "abc1234", "headBranch": "app/login",
            "workflowName": "privacy", "conclusion": conclusion, "status": "completed",
            "createdAt": format!("2026-01-01T10:{at:02}:00Z")})
    };
    let script = |checks: Value, runs: Value| {
        let mut script = github_script(checks, None);
        script["runs"] = json!({"acme/app": runs});
        user.gh_script(script);
    };
    let reruns = || {
        gh_calls(&user)
            .into_iter()
            .filter(|call| call.starts_with("run rerun"))
            .collect::<Vec<_>>()
    };

    // The latest run failed, after an older one that failed too: all three say it fails, and only
    // the latest is run again.
    script(
        json!([
            check_run("privacy", "COMPLETED", "FAILURE", 1),
            check_run("privacy", "COMPLETED", "FAILURE", 5)
        ]),
        json!([
            workflow_run(102, "failure", 5),
            workflow_run(100, "failure", 1)
        ]),
    );
    assert_eq!(shown_checks(&mcp), "checks: failing (privacy failing)");
    let merged = write(&user, &mcp, json!({"action": "merge", "repository": "."}));
    assert!(
        merged.text.contains("its checks fail (privacy)"),
        "{}",
        merged.text
    );
    let rerun = write(&user, &mcp, json!({"action": "rerun", "repository": "."}));
    assert!(!rerun.error, "{}", rerun.text);
    assert_eq!(reruns(), ["run rerun 102 -R github.com/acme/app --failed"]);

    // The run that failed was replaced by one that passed: all three say it passes.
    script(
        json!([
            check_run("privacy", "COMPLETED", "FAILURE", 1),
            check_run("privacy", "COMPLETED", "SUCCESS", 5)
        ]),
        json!([
            workflow_run(101, "success", 5),
            workflow_run(100, "failure", 1)
        ]),
    );
    assert_eq!(shown_checks(&mcp), "checks: passing (privacy passing)");
    let rerun = write(&user, &mcp, json!({"action": "rerun", "repository": "."}));
    assert!(rerun.text.contains("nothing to re-run"), "{}", rerun.text);
    assert_eq!(reruns().len(), 1);
    let merged = write(&user, &mcp, json!({"action": "merge", "repository": "."}));
    assert!(!merged.error, "{}", merged.text);
    assert_eq!(gh_merges(&user).len(), 1);
}

#[test]
fn a_pull_request_with_no_check_is_refused_and_merged_after_the_user_s_explicit_words() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    github_merge(&user, json!([]), None);

    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(
            "the pull request #12 of app/login in acme/app is not merged: no check ran on this \
             pull request"
        ),
        "{}",
        answer.text
    );
    assert_eq!(gh_merges(&user), Vec::<String>::new());

    // The user's own words say to merge it without checks: held for them, and merged.
    let waived = mcp.call(
        "forge",
        json!({"action": "merge", "repository": ".",
            "waive": "this repository has no CI, merge it as it is"}),
    );
    assert!(
        waived.text.contains("Waiting for the user's approval"),
        "{}",
        waived.text
    );
    let requests = waiting(&user);
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(requests[0]["class"], "base", "a waived merge always asks");
    approve(&user, &requests[0]);
    eventually("the waived merge", || gh_merges(&user).len() == 1);
    assert_eq!(
        gh_merges(&user),
        ["pr merge 12 -R github.com/acme/app --squash"]
    );
}

#[test]
fn a_bitbucket_merge_on_a_head_whose_checks_have_not_started_says_so() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "git@bitbucket.org:acme/app.git");
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    let mut pull = cloud_pull(12, "acme/app", "acme/app", "main");
    pull["source"]["commit"]["hash"] = json!("abc1234def5678");
    let now = String::from_utf8(
        std::process::Command::new("date")
            .args(["-u", "+%Y-%m-%dT%H:%M:%S+00:00"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    pull["updated_on"] = json!(now.trim());
    user.bkt_script(json!({
        "pulls": {"acme/app": [pull]},
        "pipelines": {"acme/app": [{"build_number": 3, "target": {
            "type": "pipeline_pullrequest_target", "commit": {"hash": "0000000aaaa"}}}]},
        "api": {"/repositories/acme/app/pullrequests/12": cloud_page(&["approved"])}}));

    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("its checks have not started yet for abc1234"),
        "{}",
        answer.text
    );
    assert!(!answer.text.contains("no check ran"), "{}", answer.text);
    assert_eq!(bkt_calls_starting(&user, "pr merge"), 0);
}

#[test]
fn a_bitbucket_pull_request_with_no_check_is_refused_and_merged_after_the_user_s_explicit_words() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "git@bitbucket.org:acme/app.git");
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    user.bkt_script(json!({
        "pulls": {"acme/app": [cloud_pull(12, "acme/app", "acme/app", "main")]},
        "api": {"/repositories/acme/app/pullrequests/12": cloud_page(&["approved"])}}));

    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("no check ran on this pull request"),
        "{}",
        answer.text
    );
    assert_eq!(bkt_calls_starting(&user, "pr merge"), 0);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "merge", "repository": ".",
            "waive": "no pipeline here, merge it anyway"}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(bkt_calls_starting(&user, "pr merge"), 1);
}

#[test]
fn a_pull_request_gh_answers_without_its_number_is_not_merged_and_says_why() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    let mut script = github_script(passing(), None);
    script["view_omits"] = json!({"acme/app": ["number"]});
    user.gh_script(script);

    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(
            "the pull request #12 of app/login in acme/app is not merged: it could not be read, \
             so nothing verified it"
        ),
        "{}",
        answer.text
    );
    assert_eq!(gh_merges(&user), Vec::<String>::new());
}

#[test]
fn a_pull_request_whose_checks_were_all_skipped_is_refused_as_one_with_no_check() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    github_merge(
        &user,
        json!([
            {"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
                "conclusion": "SKIPPED"},
            {"__typename": "CheckRun", "name": "lint", "status": "COMPLETED",
                "conclusion": "NEUTRAL"}
        ]),
        None,
    );

    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(
            "the pull request #12 of app/login in acme/app is not merged: all its checks were \
             skipped (build, lint), none passed"
        ),
        "{}",
        answer.text
    );
    assert_eq!(gh_merges(&user), Vec::<String>::new());
    // One check that passed beside a skipped one verifies it.
    github_merge(
        &user,
        json!([
            {"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
                "conclusion": "SUCCESS"},
            {"__typename": "CheckRun", "name": "lint", "status": "COMPLETED",
                "conclusion": "SKIPPED"}
        ]),
        None,
    );
    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));
    assert!(!answer.error, "{}", answer.text);
}

#[test]
fn a_bitbucket_pull_request_whose_checks_cannot_be_read_is_not_merged_and_says_so() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "git@bitbucket.org:acme/app.git");
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    user.bkt_script(json!({
        "pulls": {"acme/app": [cloud_pull(12, "acme/app", "acme/app", "main")]},
        "checks": {"acme/app": {"12": "unreadable"}},
        "api": {"/repositories/acme/app/pullrequests/12": cloud_page(&["approved"])}}));

    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("the checks of the pull request #12 could not be read"),
        "{}",
        answer.text
    );
    assert!(!answer.text.contains("no check ran"), "{}", answer.text);
    assert_eq!(bkt_calls_starting(&user, "pr merge"), 0);
}

#[test]
fn a_bitbucket_repository_that_allows_only_its_own_strategies_names_them_as_they_are() {
    // Cloud: `fast_forward` is a strategy of its own that no method here reaches.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "git@bitbucket.org:acme/app.git");
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    let mut page = cloud_page(&["approved"]);
    page["destination"] = json!({"branch": {"name": "main",
        "merge_strategies": ["fast_forward"], "default_merge_strategy": "fast_forward"}});
    user.bkt_script(json!({
        "pulls": {"acme/app": [cloud_pull(12, "acme/app", "acme/app", "main")]},
        "checks": {"acme/app": {"12": [{"state": "SUCCESSFUL", "name": "build"}]}},
        "strategies": {"acme/app": ["fast_forward"]},
        "api": {"/repositories/acme/app/pullrequests/12": page}}));

    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(
            "it allows none of squash, merge and rebase, only its own strategies fast_forward \
             (no method reaches them)"
        ),
        "{}",
        answer.text
    );

    // Data Center: the ones that are reached are named, then the others.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "ssh://git@bitbucket.example.com:7999/APP/app.git");
    user.bkt_script(json!({
    "contexts": [{"name": "work", "host": "bitbucket.example.com:7990"}],
    "pulls": {"APP/app": [dc_pull("APPROVED")]},
    "checks": {"APP/app": {"5": [{"state": "SUCCESSFUL", "name": "build"}]}},
    "strategies": {"APP/app": ["ff", "rebase-no-ff", "squash-ff-only", "no-ff"]},
    "api": {"/rest/api/1.0/projects/APP/repos/app/settings/pull-requests": {
        "mergeConfig": {"defaultStrategy": {"id": "ff"}, "strategies": [
            {"id": "ff", "enabled": true},
            {"id": "rebase-no-ff", "enabled": true},
            {"id": "squash-ff-only", "enabled": true},
            {"id": "no-ff", "enabled": true},
            {"id": "squash", "enabled": false}
        ]}}}}));
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");

    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(
            "it allows merge (method), and its own strategies ff, rebase-no-ff and \
             squash-ff-only (no method reaches them)"
        ),
        "{}",
        answer.text
    );
}

#[test]
fn each_merge_method_reaches_the_forge_squash_by_default() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    github_merge(&user, passing(), None);

    for method in [None, Some("squash"), Some("merge"), Some("rebase")] {
        let mut args = json!({"action": "merge", "repository": "."});
        if let Some(method) = method {
            args["method"] = method.into();
        }
        let answer = write(&user, &mcp, args);
        assert!(!answer.error, "{method:?}: {}", answer.text);
        let by = method.unwrap_or("squash");
        assert!(
            answer
                .text
                .contains(&format!("was merged by {by} into main")),
            "{}",
            answer.text
        );
    }
    assert_eq!(
        gh_merges(&user),
        [
            "pr merge 12 -R github.com/acme/app --squash",
            "pr merge 12 -R github.com/acme/app --squash",
            "pr merge 12 -R github.com/acme/app --merge",
            "pr merge 12 -R github.com/acme/app --rebase",
        ]
    );

    // Another method is refused before anything is asked of the forge, and so is a method on
    // another action.
    let calls = gh_calls(&user).len();
    for args in [
        json!({"action": "merge", "repository": ".", "method": "octopus"}),
        json!({"action": "create", "repository": ".", "title": "T", "method": "merge"}),
    ] {
        let answer = mcp.call("forge", args);
        assert!(answer.error, "{}", answer.text);
        assert!(answer.text.contains("method"), "{}", answer.text);
    }
    assert!(
        mcp.call(
            "forge",
            json!({"action": "merge", "repository": ".", "method": "octopus"})
        )
        .text
        .contains("its methods are squash (the default), merge and rebase")
    );
    assert_eq!(gh_calls(&user).len(), calls);
}

#[test]
fn each_merge_method_reaches_bitbucket_cloud_and_data_center() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "git@bitbucket.org:acme/app.git");
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    user.bkt_script(json!({
        "pulls": {"acme/app": [cloud_pull(12, "acme/app", "acme/app", "main")]},
        "checks": {"acme/app": {"12": [{"state": "SUCCESSFUL", "name": "build"}]}},
        "api": {"/repositories/acme/app/pullrequests/12": cloud_page(&["approved"])}}));
    let merge = |method: &str| {
        write(
            &user,
            &mcp,
            json!({"action": "merge", "repository": ".", "method": method}),
        )
    };

    for method in ["squash", "merge"] {
        let answer = merge(method);
        assert!(!answer.error, "{method}: {}", answer.text);
    }
    // `bkt` merges a Cloud pull request by merge commit, squash or fast-forward, never by
    // rebase: refused before it is asked.
    let answer = merge("rebase");
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("rebase"), "{}", answer.text);
    let calls: Vec<String> = bkt_calls(&user)
        .into_iter()
        .filter(|call| call.starts_with("pr merge"))
        .collect();
    assert_eq!(
        calls,
        [
            "pr merge 12 --context cloud --workspace acme --repo app --strategy squash \
             --close-source=false",
            "pr merge 12 --context cloud --workspace acme --repo app --strategy merge_commit \
             --close-source=false",
        ]
    );
}

#[test]
fn each_merge_method_reaches_bitbucket_data_center() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "ssh://git@bitbucket.example.com:7999/APP/app.git");
    user.bkt_script(json!({
        "contexts": [{"name": "work", "host": "bitbucket.example.com:7990"}],
        "pulls": {"APP/app": [dc_pull("APPROVED")]},
        "checks": {"APP/app": {"5": [{"state": "SUCCESSFUL", "name": "build"}]}}}));
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");

    for method in ["squash", "merge", "rebase"] {
        let answer = write(
            &user,
            &mcp,
            json!({"action": "merge", "repository": ".", "method": method}),
        );
        assert!(!answer.error, "{method}: {}", answer.text);
    }
    let calls: Vec<String> = bkt_calls(&user)
        .into_iter()
        .filter(|call| call.starts_with("pr merge"))
        .collect();
    assert_eq!(
        calls,
        [
            "pr merge 5 --context work --project APP --repo app --strategy squash \
             --close-source=false",
            "pr merge 5 --context work --project APP --repo app --strategy no-ff \
             --close-source=false",
            "pr merge 5 --context work --project APP --repo app --strategy rebase-ff-only \
             --close-source=false",
        ]
    );
}

#[test]
fn a_method_the_repository_forbids_is_refused_naming_the_allowed_ones() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    github_merge(&user, passing(), Some(&["merge", "rebase"]));

    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(
            "acme/app does not allow merging by squash: it allows merge and rebase (method)"
        ),
        "{}",
        answer.text
    );
    let answer = write(
        &user,
        &mcp,
        json!({"action": "merge", "repository": ".", "method": "rebase"}),
    );
    assert!(!answer.error, "{}", answer.text);
}

#[test]
fn a_method_a_bitbucket_repository_forbids_is_refused_naming_the_allowed_ones() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "git@bitbucket.org:acme/app.git");
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");
    let mut page = cloud_page(&["approved"]);
    page["destination"] = json!({"branch": {"name": "main",
        "merge_strategies": ["merge_commit", "fast_forward"],
        "default_merge_strategy": "merge_commit"}});
    user.bkt_script(json!({
        "pulls": {"acme/app": [cloud_pull(12, "acme/app", "acme/app", "main")]},
        "checks": {"acme/app": {"12": [{"state": "SUCCESSFUL", "name": "build"}]}},
        "strategies": {"acme/app": ["merge_commit", "fast_forward"]},
        "api": {"/repositories/acme/app/pullrequests/12": page}}));

    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("acme/app does not allow merging by squash: it allows merge (method)"),
        "{}",
        answer.text
    );
}

#[test]
fn a_method_a_data_center_repository_forbids_is_refused_naming_the_allowed_ones() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "ssh://git@bitbucket.example.com:7999/APP/app.git");
    user.bkt_script(json!({
    "contexts": [{"name": "work", "host": "bitbucket.example.com:7990"}],
    "pulls": {"APP/app": [dc_pull("APPROVED")]},
    "checks": {"APP/app": {"5": [{"state": "SUCCESSFUL", "name": "build"}]}},
    "strategies": {"APP/app": ["no-ff", "rebase-ff-only"]},
    "api": {"/rest/api/1.0/projects/APP/repos/app/settings/pull-requests": {
        "mergeConfig": {"defaultStrategy": {"id": "no-ff"}, "strategies": [
            {"id": "no-ff", "enabled": true},
            {"id": "squash", "enabled": false},
            {"id": "rebase-ff-only", "enabled": true}
        ]}}}}));
    command(&user, "merge");
    let (_, mcp) = run(&user, "merge");

    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(
            "APP/app does not allow merging by squash: it allows merge and rebase (method)"
        ),
        "{}",
        answer.text
    );
}

/// A Cloud pull request #12 of `acme/app` that is green and approved, `page` its own page and
/// `script` what else the fake `bkt` is told; the merge by squash is then asked of it.
fn cloud_merge(user: &User, page: Value, script: Value) -> Answer {
    on_bitbucket(user, "git@bitbucket.org:acme/app.git");
    command(user, "merge");
    let (_, mcp) = run(user, "merge");
    let mut held = json!({
        "pulls": {"acme/app": [cloud_pull(12, "acme/app", "acme/app", "main")]},
        "checks": {"acme/app": {"12": [{"state": "SUCCESSFUL", "name": "build"}]}},
        "api": {"/repositories/acme/app/pullrequests/12": page}});
    for (key, value) in script.as_object().unwrap() {
        held[key] = value.clone();
    }
    user.bkt_script(held);
    write(user, &mcp, json!({"action": "merge", "repository": "."}))
}

#[test]
fn a_refused_merge_says_the_server_s_reason_first() {
    let user = User::with_fake_agent().with_fake_bkt();
    let token = "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut page = cloud_page(&["approved"]);
    page["destination"] = json!({"branch": {"name": "main",
        "merge_strategies": ["merge_commit"], "default_merge_strategy": "merge_commit"}});
    let reason = "400 Bad Request: a required merge check has not passed";

    let answer = cloud_merge(
        &user,
        page,
        json!({"refuses": {"acme/app": format!("{reason} ({token})")}}),
    );

    assert!(answer.error, "{}", answer.text);
    let said = answer.text.find(reason).expect(&answer.text);
    let read = answer
        .text
        .find("acme/app does not allow merging by squash: it allows merge (method)")
        .expect(&answer.text);
    assert!(
        said < read,
        "the server's reason comes first: {}",
        answer.text
    );
    assert!(!answer.text.contains(token), "{}", answer.text);
    assert!(answer.text.contains("[masked]"), "{}", answer.text);

    // A method the repository does allow: the server's refusal is the whole answer.
    let user = User::with_fake_agent().with_fake_bkt();
    let mut page = cloud_page(&["approved"]);
    page["destination"] = json!({"branch": {"name": "main",
        "merge_strategies": ["squash", "merge_commit"], "default_merge_strategy": "squash"}});
    let answer = cloud_merge(&user, page, json!({"refuses": {"acme/app": reason}}));
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(reason), "{}", answer.text);
    assert!(!answer.text.contains("does not allow"), "{}", answer.text);
}

#[test]
fn strategies_that_cannot_be_read_are_not_none_allowed() {
    let reason = "400 Bad Request: the pull request is out of date";
    let unknown = "which merge methods the repository allows could not be read";

    // The page says no `merge_strategies`, and one that says an empty list is no different.
    for destination in [
        json!({"branch": {"name": "main"}}),
        json!({"branch": {"name": "main", "merge_strategies": []}}),
    ] {
        let user = User::with_fake_agent().with_fake_bkt();
        let mut page = cloud_page(&["approved"]);
        page["destination"] = destination;
        let answer = cloud_merge(&user, page, json!({"refuses": {"acme/app": reason}}));

        assert!(answer.error, "{}", answer.text);
        assert!(answer.text.contains(reason), "{}", answer.text);
        assert!(answer.text.contains(unknown), "{}", answer.text);
        assert!(!answer.text.contains("does not allow"), "{}", answer.text);
        assert!(!answer.text.contains("none of"), "{}", answer.text);
    }

    // The page cannot be read once the merge is refused.
    let user = User::with_fake_agent().with_fake_bkt();
    let answer = cloud_merge(
        &user,
        cloud_page(&["approved"]),
        json!({"refuses": {"acme/app": reason},
            "after_merge": {"/repositories/acme/app/pullrequests/12": "500 Internal Server Error"}}),
    );

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(reason), "{}", answer.text);
    assert!(answer.text.contains(unknown), "{}", answer.text);
    assert!(!answer.text.contains("does not allow"), "{}", answer.text);
}

#[test]
fn a_merge_that_times_out_is_read_back() {
    // `bkt pr merge` outlasts the 2 s the forge's calls are cut after, here; the page it leaves is
    // what `after_merge` says.
    let merging = |after: Value| {
        let user = User::with_fake_agent()
            .with_fake_bkt()
            .with_env("FLOTTILLE_FORGE_TIMEOUT_MS", "2000");
        cloud_merge(
            &user,
            cloud_page(&["approved"]),
            json!({"merge_delay_ms": 6000,
                "after_merge": {"/repositories/acme/app/pullrequests/12": after}}),
        )
    };
    let timeout = "the merge did not answer within 2 s: it may have happened; check the pull \
                   request";

    // It went through meanwhile, by someone its page does not name: merged, and not claimed.
    let answer = merging(json!({"id": 12, "state": "MERGED"}));
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("is merged into main"),
        "{}",
        answer.text
    );
    assert!(!answer.text.contains("was merged"), "{}", answer.text);
    assert!(
        answer.text.contains("did not answer within 2 s"),
        "{}",
        answer.text
    );

    // It is still open: Bitbucket may merge it yet, so it is said merging, with the timeout.
    let answer = merging(json!({"id": 12, "state": "OPEN"}));
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("did not answer within 2 s"),
        "{}",
        answer.text
    );
    assert!(answer.text.contains("is merging"), "{}", answer.text);
    assert!(answer.text.contains("still says open"), "{}", answer.text);
    assert!(!answer.text.contains("was merged"), "{}", answer.text);

    // It was declined meanwhile: no merge goes on.
    let answer = merging(json!({"id": 12, "state": "DECLINED"}));
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(timeout), "{}", answer.text);
    assert!(
        answer.text.contains("is declined, so it was not merged"),
        "{}",
        answer.text
    );

    // The read back fails too: neither merged nor not merged is claimed.
    let answer = merging(json!("500 Internal Server Error"));
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(timeout), "{}", answer.text);
    assert!(
        answer.text.contains("could not be read back"),
        "{}",
        answer.text
    );
    assert!(!answer.text.contains("still open"), "{}", answer.text);
    assert!(!answer.text.contains("not merged"), "{}", answer.text);
    assert!(!answer.text.contains("was merged"), "{}", answer.text);
}

/// What `bkt` v0.37.0 says of a merge Bitbucket Cloud goes on with in the background.
const UNREAD_TASK: &str =
    "json: cannot unmarshal string into Go value of type bbcloud.mergeTaskStatus";

/// The page `bkt` reads back once the merge was asked.
fn after_merge(state: &str) -> Value {
    json!({"/repositories/acme/app/pullrequests/12": {"id": 12, "state": state}})
}

/// What the agents of the user were told of a merge that went on.
fn merge_told(user: &User) -> String {
    let store = || Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let told = || {
        let store = store();
        let agents = store.agents().unwrap();
        agents.iter().find_map(|agent| {
            let last = store.last_deliveries(&agent.id, 20).unwrap();
            last.into_iter().find(|delivery| delivery.kind == "forge")
        })
    };
    eventually("how the merge ended", || told().is_some());
    told().unwrap().body
}

#[test]
fn a_merge_whose_task_bkt_cannot_read_is_read_back_merged() {
    let user = User::with_fake_agent().with_fake_bkt();
    let answer = cloud_merge(
        &user,
        cloud_page(&["approved"]),
        json!({"refuses": {"acme/app": UNREAD_TASK}, "after_merge": after_merge("MERGED")}),
    );

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("was merged into main"),
        "{}",
        answer.text
    );
}

#[test]
fn a_merge_that_goes_on_is_said_merging_then_told_merged() {
    // An error of `bkt` that leaves the merge going, and a newer `bkt` that says it is queued.
    for went_on in [
        json!({"refuses": {"acme/app": UNREAD_TASK}}),
        json!({"queued": true}),
    ] {
        let user = User::with_fake_agent()
            .with_fake_bkt()
            .with_env("FLOTTILLE_MERGE_WAIT_MS", "500");
        let mut script = went_on;
        script["after_merge"] = after_merge("OPEN");
        let answer = cloud_merge(&user, cloud_page(&["approved"]), script);

        assert!(!answer.error, "{}", answer.text);
        assert!(
            answer
                .text
                .contains("#12 of app/login is merging into main"),
            "{}",
            answer.text
        );
        assert!(!answer.text.contains("was merged"), "{}", answer.text);

        user.bkt_script(json!({"after_merge": after_merge("MERGED")}));
        let told = merge_told(&user);
        assert!(told.contains("was merged by squash into main"), "{told}");
    }
}

#[test]
fn a_merge_still_open_at_the_end_of_its_bound_is_told_not_merged() {
    let user = User::with_fake_agent()
        .with_fake_bkt()
        .with_env("FLOTTILLE_MERGE_WAIT_MS", "10");
    let answer = cloud_merge(
        &user,
        cloud_page(&["approved"]),
        json!({"refuses": {"acme/app": UNREAD_TASK}, "after_merge": after_merge("OPEN")}),
    );

    assert!(!answer.error, "{}", answer.text);
    assert!(answer.text.contains("is merging"), "{}", answer.text);
    let told = merge_told(&user);
    assert!(told.contains("is still open 5 min after"), "{told}");
    assert!(told.contains("it was not merged"), "{told}");
}

#[test]
fn a_refused_merge_whose_page_says_merged_is_merged_and_not_claimed() {
    let user = User::with_fake_agent().with_fake_bkt();
    let answer = cloud_merge(
        &user,
        cloud_page(&["approved"]),
        json!({"refuses": {"acme/app": "502 Bad Gateway"}, "after_merge": after_merge("MERGED")}),
    );

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("is merged into main"),
        "{}",
        answer.text
    );
}

/// A root agent started in `login` with no command: its id and MCP session.
fn plain_agent_with_id(user: &User) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let started = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "login", "message": "hello"}),
        )
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    (
        started["agent"]["id"].as_str().unwrap().to_owned(),
        Mcp::initialize(&url, &authorization),
    )
}

/// Starts `sleep 300` and answers once it is going: the command run's id.
fn sleeping(user: &User, mcp: &Mcp) -> String {
    let answer = allowed(
        user,
        mcp.call("run", json!({"line": "sleep 300", "timeout": 1})),
    );
    assert!(!answer.error, "{}", answer.text);
    answer
        .text
        .split_once("\n\nrun ")
        .and_then(|(_, rest)| rest.split(':').next())
        .unwrap()
        .to_owned()
}

#[test]
fn workspace_remove_is_refused_while_an_agent_outside_the_tree_or_a_command_not_the_tree_s_works_in_the_workspace()
 {
    let user = User::with_fake_agent();
    let workspace = stack(&user, false, "");
    adopt(&user, "close");
    let (outsider, outside) = plain_agent_with_id(&user);
    let theirs = sleeping(&user, &outside);
    let mcp = in_main(&user);
    let login = || json!({"name": "login"});

    let answer = remove(&user, &mcp, login());
    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(&format!(
            "the agent {outsider}, outside this agent's tree, works in it"
        )),
        "{}",
        answer.text
    );
    assert!(
        answer
            .text
            .contains(&format!("the command run {theirs} (sleep 300) runs in it")),
        "{}",
        answer.text
    );
    assert!(workspace.exists());

    let stopped = outside.call("run_status", json!({"run": theirs, "action": "stop"}));
    assert!(!stopped.error, "{}", stopped.text);
    let answer = remove(&user, &mcp, login());
    assert!(answer.error, "{}", answer.text);
    assert!(!answer.text.contains(&theirs), "{}", answer.text);
    assert!(workspace.exists());

    user.call("agent.stop", json!({"agent": outsider})).unwrap();
    let answer = remove(&user, &mcp, login());
    assert!(!answer.error, "{}", answer.text);
    assert!(!workspace.exists());
}

/// A root the user started in `main`: its MCP session.
fn in_main(user: &User) -> Mcp {
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

/// The MCP session of the agent a root launched: the last session opened.
fn child_of(user: &User, root: &Mcp, launch: Value) -> Mcp {
    let opened = user.received_requests("session/new").len();
    let launched = root.call("agent_launch", launch);
    assert!(!launched.error, "{}", launched.text);
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

#[test]
fn forge_write_and_workspace_remove_are_listed_to_every_agent_of_a_workspace() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    command(&user, "push");
    let listed = |mcp: &Mcp| -> (bool, bool) {
        let names = mcp.names();
        (
            names.contains(&"forge".to_owned()),
            names.contains(&"workspace".to_owned()),
        )
    };

    assert_eq!(listed(&plain_agent(&user)), (true, true), "a root");
    let (_, mcp) = run(&user, "push");
    assert_eq!(listed(&mcp), (true, true), "a root sent a command");
    let child = child_of(
        &user,
        &mcp,
        json!({"kind": "child", "title": "same place", "brief": "Open the pull request."}),
    );
    assert_eq!(listed(&child), (true, true), "its child");
}

#[test]
fn an_inline_command_stays_inline_when_it_is_edited() {
    let user = User::new();
    fixture(&user);
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        format!(
            "{text}\n[commands]\nship = {{ description = \"Ship\", instructions = \"Push.\" }}\n"
        ),
    )
    .unwrap();

    user.call(
        "command.edit",
        json!({"project": "app", "name": "ship", "instructions": "Push it."}),
    )
    .unwrap();

    let edited = std::fs::read_to_string(&file).unwrap();
    assert!(
        edited.contains("ship = { description = \"Ship\", instructions = \"Push it.\" }"),
        "{edited}"
    );
    assert!(!edited.contains("[commands.ship]"), "{edited}");
}

/// What the store recorded as posted on the pull request `number` of `source`'s repository `.`.
fn posted_on(user: &User, source: &str, number: &str) -> Vec<(String, Option<String>)> {
    Store::open_read_only(&user.path("state/flottille/flottille.db"))
        .unwrap()
        .posts("app", source, ".", number)
        .unwrap()
        .into_iter()
        .map(|post| (post.kind, post.comment_id))
        .collect()
}

#[test]
fn a_pull_request_body_is_created_without_a_marker() {
    let create = json!({"action": "create", "repository": ".", "title": "Add the login page",
        "body": "What it does"});

    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    user.gh_script(json!({"created": 12}));
    let mcp = plain_agent(&user);
    write(&user, &mcp, create.clone());
    let calls = gh_calls(&user);
    let created = calls.iter().find(|c| c.starts_with("pr create")).unwrap();
    assert!(
        created.ends_with("--title Add the login page --body What it does"),
        "{created}"
    );
    assert!(!created.contains("flottille"), "{created}");
    // The body is the pull request itself: no id of a comment.
    assert_eq!(
        posted_on(&user, "github", "12"),
        [("body".to_owned(), None)]
    );

    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "git@bitbucket.org:acme/app.git");
    user.bkt_script(json!({"created": 12,
        "pulls": {"acme/app": [cloud_pull(12, "acme/app", "acme/app", "main")]}}));
    let mcp = plain_agent(&user);
    write(&user, &mcp, create);
    let calls = bkt_calls(&user);
    let created = calls.iter().find(|c| c.starts_with("pr create")).unwrap();
    assert!(
        created.ends_with("--title Add the login page --description What it does"),
        "{created}"
    );
    assert!(!created.contains("flottille"), "{created}");
    assert_eq!(
        posted_on(&user, "bitbucket", "12"),
        [("body".to_owned(), None)]
    );
}

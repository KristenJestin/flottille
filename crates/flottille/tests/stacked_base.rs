//! A stacked workspace (#1323, #1245): started from another ticket's branch, it opens and merges
//! its pull request once that branch is merged and deleted (`docs/forges.md`, "A workspace's
//! base"), into the project's base branch when nothing says where that branch went (#1545). The
//! forge is the fake `gh` and `bkt`; the remotes are throwaway bare repositories; every write is
//! held for the user and done once they allow it.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

const STACKED: &str = "chore/2-start";

/// A project `app` of one repository on `origin` (a throwaway bare remote whose address is then
/// the forge's), with `main` and the branch `chore/2-start` on it, and its ready workspace `login`
/// started from `chore/2-start` on the branch `app/login`, pushed.
fn project(user: &User, origin: &str, forge: &str) {
    project_from(user, origin, forge, STACKED);
}

/// The same, the workspace started from the branch `stacked`.
fn project_from(user: &User, origin: &str, forge: &str, stacked: &str) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/app.git");
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    user.git(
        &folder,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    user.git(&folder, &["push", "--quiet", "origin", "main"]);
    user.git(&folder, &["switch", "--quiet", "-c", stacked]);
    std::fs::write(folder.join("parent.md"), "the parent\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "the parent"]);
    user.git(&folder, &["push", "--quiet", "origin", stacked]);
    user.git(&folder, &["switch", "--quiet", "main"]);
    user.git(&folder, &["remote", "set-url", "origin", origin]);
    user.write_project_file(
        "app",
        &format!(
            "folder = \"{}\"\n\n[[repositories]]\npath = \".\"\nbase = [\"main\"]\nforge = \
             {forge}\n",
            folder.display()
        ),
    );
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login", "offline": true,
                "bases": {".": stacked}}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    assert_eq!(base_of(user), stacked);
    let worktree = user.path("data/flottille/workspaces/app/login");
    user.git(
        &worktree,
        &["update-ref", "refs/remotes/origin/app/login", "HEAD"],
    );
}

fn on_github(user: &User) {
    project(
        user,
        "git@github.com:acme/app.git",
        "{ kind = \"github\", repository = \"acme/app\" }",
    );
}

fn on_bitbucket(user: &User) {
    project(
        user,
        "git@bitbucket.org:acme/app.git",
        "{ kind = \"bitbucket-cloud\", repository = \"acme/app\" }",
    );
}

fn on_data_center(user: &User) {
    project(
        user,
        "ssh://git@bitbucket.example.com:7999/APP/app.git",
        "{ kind = \"bitbucket-data-center\", host = \"bitbucket.example.com\", repository = \
         \"APP/app\" }",
    );
}

/// The base rule of the project's repository becomes `branches`, as TOML.
fn base_rule(user: &User, branches: &str) {
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("base = [\"main\"]"), "{text}");
    let text = text.replace("base = [\"main\"]", &format!("base = {branches}"));
    std::fs::write(file, text).unwrap();
}

/// The base branch the workspace `login` records for its repository.
fn base_of(user: &User) -> String {
    let shown = user
        .call("workspace.show", json!({"project": "app", "name": "login"}))
        .unwrap();
    shown["repositories"][0]["base"]["branch"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A root agent started in the workspace `login`: its id and its tools.
fn agent(user: &User) -> (String, Mcp) {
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

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A call the gate holds, allowed by the user: the id of its answer, which comes as a delivery
/// once it is done.
fn approved(user: &User, answer: &Answer) -> String {
    assert!(!answer.error, "{}", answer.text);
    let number: u64 = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .map(|(number, _)| number.parse().unwrap())
        .unwrap_or_else(|| panic!("not held: {}", answer.text));
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    format!("approval-{number}")
}

/// The answer the agent is handed for an approved call, once it is done: an error when it was
/// not done.
fn done(user: &User, id: &str) -> Answer {
    let store = || Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    eventually("the answer", || store().delivery(id).unwrap().is_some());
    let text = store().delivery(id).unwrap().unwrap().body;
    Answer {
        error: !text.contains("and Flottille has now done it"),
        text,
    }
}

/// A call the gate holds, allowed by the user: the answer the agent is handed for it, an error
/// when it was not done.
fn allowed(user: &User, answer: Answer) -> Answer {
    let id = approved(user, &answer);
    done(user, &id)
}

/// A write of `forge`, allowed by the user.
fn write(user: &User, mcp: &Mcp, args: Value) -> Answer {
    allowed(user, mcp.call("forge", args))
}

/// What the agent was told by Flottille, every delivery's text.
fn told(user: &User, agent: &str) -> String {
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    store
        .last_deliveries(agent, 32)
        .unwrap()
        .into_iter()
        .map(|delivery| delivery.body)
        .collect::<Vec<_>>()
        .join("\n")
}

fn calls(received: Vec<Value>) -> Vec<String> {
    received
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

fn gh_starting(user: &User, start: &str) -> Vec<String> {
    calls(user.gh_received())
        .into_iter()
        .filter(|call| call.starts_with(start))
        .collect()
}

fn bkt_starting(user: &User, start: &str) -> Vec<String> {
    calls(user.bkt_received())
        .into_iter()
        .filter(|call| call.starts_with(start))
        .collect()
}

fn passing() -> Value {
    json!([{"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
        "conclusion": "SUCCESS"}])
}

/// GitHub's script: the pull request #12 of `app/login` into `base`, open and passing; the
/// branches the repository has; and the pull requests of other branches (`others`: by branch).
fn github(base: &str, branches: &[&str], others: Value) -> Value {
    let mut pulls = json!({"app/login": {"number": 12, "title": "Login", "state": "OPEN",
        "isDraft": false, "baseRefName": base, "isCrossRepository": false,
        "url": "https://github.com/acme/app/pull/12", "statusCheckRollup": passing()}});
    for (branch, pull) in others.as_object().into_iter().flatten() {
        pulls[branch] = pull.clone();
    }
    json!({"created": 12, "branches": {"acme/app": branches}, "pulls": {"acme/app": pulls}})
}

/// The pull request of the parent branch, merged into `base` and its branch deleted.
fn merged_parent(base: &str) -> Value {
    json!({STACKED: {"number": 9, "title": "The parent", "state": "MERGED",
        "isDraft": false, "baseRefName": base, "isCrossRepository": false,
        "url": "https://github.com/acme/app/pull/9", "statusCheckRollup": passing()}})
}

fn cloud_pull(id: u64, branch: &str, state: &str, base: &str) -> Value {
    json!({"id": id, "title": "Login", "state": state,
        "source": {"branch": {"name": branch}, "repository": {"full_name": "acme/app"}},
        "destination": {"branch": {"name": base}, "repository": {"full_name": "acme/app"}},
        "links": {"html": {"href": format!("https://bitbucket.org/acme/app/pull-requests/{id}")}}})
}

/// Bitbucket Cloud's script: the pull request #12 of `app/login` into `base`, open and passing,
/// `others` (more pull requests), and the branches the repository has.
fn cloud(base: &str, others: Vec<Value>, branches: &[&str]) -> Value {
    let mut pulls = vec![cloud_pull(12, "app/login", "OPEN", base)];
    pulls.extend(others);
    let mut api = json!({"/repositories/acme/app/pullrequests/12":
        {"id": 12, "state": "OPEN", "participants": []}});
    for branch in branches {
        api[format!("/repositories/acme/app/refs/branches/{branch}")] = json!({"name": branch});
    }
    json!({"created": 12, "pulls": {"acme/app": pulls},
        "checks": {"acme/app": {"12": [{"state": "SUCCESSFUL", "name": "build"}]}}, "api": api})
}

/// Bitbucket Data Center's script: the branches the repository has, and its default one.
fn data_center(branches: &[&str], default: &str) -> Value {
    let repository = "/rest/api/1.0/projects/APP/repos/app";
    let listed: Vec<Value> = branches.iter().map(|b| json!({"displayId": b})).collect();
    let mut api = json!({});
    api[format!("{repository}/branches")] = json!({"values": listed, "isLastPage": true});
    api[format!("{repository}/default-branch")] = json!({"displayId": default});
    json!({"created": 12, "contexts": [{"name": "work", "host": "bitbucket.example.com",
        "active": true}], "pulls": {"APP/app": []}, "api": api})
}

#[derive(Clone, Copy, Debug)]
enum On {
    GitHub,
    Cloud,
    DataCenter,
}

const FORGES: [On; 3] = [On::GitHub, On::Cloud, On::DataCenter];

/// A user whose workspace `login` is on the forge `on`, which has `branches` and the default
/// branch `default`, and no merged pull request of the start branch.
fn forge_with(on: On, branches: &[&str], default: &str) -> User {
    let user = User::with_fake_agent();
    match on {
        On::GitHub => {
            let user = user.with_fake_gh();
            on_github(&user);
            let mut script = github("main", branches, json!({}));
            script["default_branch"] = json!({"acme/app": default});
            user.gh_script(script);
            user
        }
        On::Cloud => {
            let user = user.with_fake_bkt();
            on_bitbucket(&user);
            let mut script = cloud("main", vec![], branches);
            script["api"]["/repositories/acme/app"] = json!({"mainbranch": {"name": default}});
            user.bkt_script(script);
            user
        }
        On::DataCenter => {
            let user = user.with_fake_bkt();
            on_data_center(&user);
            user.bkt_script(data_center(branches, default));
            user
        }
    }
}

/// The base of each pull request the forge was asked to open.
fn opened_into(user: &User, on: On) -> Vec<String> {
    let (calls, flag) = match on {
        On::GitHub => (gh_starting(user, "pr create"), "--base "),
        On::Cloud | On::DataCenter => (bkt_starting(user, "pr create"), "--target "),
    };
    calls
        .iter()
        .map(|call| {
            let (_, after) = call.split_once(flag).unwrap();
            after.split(' ').next().unwrap().to_owned()
        })
        .collect()
}

fn open(user: &User, mcp: &Mcp) -> Answer {
    write(
        user,
        mcp,
        json!({"action": "create", "repository": ".", "title": "Add the login page"}),
    )
}

#[test]
fn forge_create_falls_back_to_the_project_s_base_when_the_start_branch_is_gone() {
    for on in FORGES {
        // The branch the project's settings name, which the forge has.
        let user = forge_with(on, &["main", "develop"], "develop");
        let (_, mcp) = agent(&user);
        let answer = open(&user, &mcp);
        assert!(!answer.error, "{on:?}: {}", answer.text);
        assert_eq!(opened_into(&user, on), ["main"], "{on:?}: {}", answer.text);
        let said = format!("moved from {STACKED} to main: {STACKED} was not found on");
        assert!(answer.text.contains(&said), "{on:?}: {}", answer.text);
        assert_eq!(base_of(&user), "main", "{on:?}");

        // The forge has none of the branches the settings name: its own default branch.
        let user = forge_with(on, &["develop"], "develop");
        let (_, mcp) = agent(&user);
        let answer = open(&user, &mcp);
        assert!(!answer.error, "{on:?}: {}", answer.text);
        assert_eq!(
            opened_into(&user, on),
            ["develop"],
            "{on:?}: {}",
            answer.text
        );
        assert!(
            answer.text.contains(STACKED) && answer.text.contains("default branch is taken"),
            "{on:?}: {}",
            answer.text
        );
        assert_eq!(base_of(&user), "develop", "{on:?}");

        // The start branch is one the settings name: gone all the same, the next one is taken.
        let user = forge_with(on, &["main"], "main");
        base_rule(&user, &format!("[\"{STACKED}\", \"main\"]"));
        let (_, mcp) = agent(&user);
        let answer = open(&user, &mcp);
        assert!(!answer.error, "{on:?}: {}", answer.text);
        assert_eq!(opened_into(&user, on), ["main"], "{on:?}: {}", answer.text);
        assert!(answer.text.contains(STACKED), "{on:?}: {}", answer.text);

        // The start branch is still on the forge: it is the base, and nothing is said.
        let user = forge_with(on, &["main", STACKED], "main");
        let (_, mcp) = agent(&user);
        let answer = open(&user, &mcp);
        assert!(!answer.error, "{on:?}: {}", answer.text);
        assert_eq!(opened_into(&user, on), [STACKED], "{on:?}: {}", answer.text);
        assert!(
            !answer.text.contains("moved from"),
            "{on:?}: {}",
            answer.text
        );
    }
}

#[test]
fn a_workspace_whose_start_branch_was_deleted_opens_its_pull_request_into_the_project_s_base() {
    // GitHub.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    user.gh_script(github("main", &["main"], json!({})));
    let (id, mcp) = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Add the login page"}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        gh_starting(&user, "pr create"),
        [
            "pr create -R github.com/acme/app --head app/login --base main --title Add the login \
          page --body "
        ]
    );
    // Said, not silent: the start branch is gone, and the workspace goes into the project's base.
    assert!(
        answer.text.contains(STACKED) && answer.text.contains("into main"),
        "{}",
        answer.text
    );
    assert_eq!(base_of(&user), "main");
    assert!(
        told(&user, &id).contains(&format!("moved from {STACKED} to main")),
        "{}",
        told(&user, &id)
    );

    // Bitbucket Cloud.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user);
    user.bkt_script(cloud("main", vec![], &["main"]));
    let (_, mcp) = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Add the login page"}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        bkt_starting(&user, "pr create"),
        [
            "pr create --context cloud --workspace acme --repo app --source app/login --target \
          main --title Add the login page --description "
        ]
    );
    assert!(answer.text.contains(STACKED), "{}", answer.text);
    assert_eq!(base_of(&user), "main");
}

#[test]
fn a_start_branch_that_is_still_there_is_the_base_of_a_pull_request_as_before() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    user.gh_script(github("main", &["main", STACKED], json!({})));
    let (_, mcp) = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Add the login page"}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(
        gh_starting(&user, "pr create")[0].contains(&format!("--base {STACKED} ")),
        "{:?}",
        gh_starting(&user, "pr create")
    );
    assert_eq!(base_of(&user), STACKED);
}

#[test]
fn forge_create_takes_a_base() {
    // GitHub.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    user.gh_script(github("main", &["main", "release", STACKED], json!({})));
    let (_, mcp) = agent(&user);
    let create = |base: &str| {
        json!({"action": "create", "repository": ".", "title": "Add the login page",
            "base": base})
    };
    let answer = write(&user, &mcp, create("release"));
    assert!(!answer.error, "{}", answer.text);
    assert!(answer.text.contains("into release"), "{}", answer.text);
    assert_eq!(
        gh_starting(&user, "pr create"),
        [
            "pr create -R github.com/acme/app --head app/login --base release --title Add the \
          login page --body "
        ]
    );
    // A base the forge has not got is refused before anything is opened.
    let unknown = write(&user, &mcp, create("nowhere"));
    assert!(
        unknown
            .text
            .contains("refused: acme/app has no branch nowhere on the forge; nothing was written"),
        "{}",
        unknown.text
    );
    assert_eq!(gh_starting(&user, "pr create").len(), 1);
    // A pull request opened into a base the user did not ask for does not move the workspace's.
    assert_eq!(base_of(&user), STACKED);

    // Bitbucket Cloud.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user);
    user.bkt_script(cloud("main", vec![], &["main", "release", STACKED]));
    let (_, mcp) = agent(&user);
    let answer = write(&user, &mcp, create("release"));
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        bkt_starting(&user, "pr create"),
        [
            "pr create --context cloud --workspace acme --repo app --source app/login --target \
          release --title Add the login page --description "
        ]
    );
    let unknown = write(&user, &mcp, create("nowhere"));
    assert!(
        unknown
            .text
            .contains("refused: acme/app has no branch nowhere on the forge; nothing was written"),
        "{}",
        unknown.text
    );
    assert_eq!(bkt_starting(&user, "pr create").len(), 1);

    // Bitbucket Data Center.
    let user = forge_with(On::DataCenter, &["main", "release", STACKED], "main");
    let (_, mcp) = agent(&user);
    let answer = write(&user, &mcp, create("release"));
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(opened_into(&user, On::DataCenter), ["release"]);
    let unknown = write(&user, &mcp, create("nowhere"));
    assert!(
        unknown
            .text
            .contains("refused: APP/app has no branch nowhere on the forge; nothing was written"),
        "{}",
        unknown.text
    );
    assert_eq!(opened_into(&user, On::DataCenter).len(), 1);
}

#[test]
fn a_pull_request_retargeted_to_the_project_s_base_is_merged_by_its_workspace() {
    // GitHub: retargeted with `forge edit`, then merged.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    user.gh_script(github(STACKED, &["main", STACKED], json!({})));
    let (_, mcp) = agent(&user);
    let merge = json!({"action": "merge", "repository": "."});
    let edit = json!({"action": "edit", "repository": ".", "number": 12, "base": "main"});
    let moved = write(&user, &mcp, edit);
    assert!(!moved.error, "{}", moved.text);
    // The forge now has it into main.
    user.gh_script(github("main", &["main", STACKED], json!({})));
    let merged = write(&user, &mcp, merge.clone());
    assert!(!merged.error, "{}", merged.text);
    assert_eq!(
        gh_starting(&user, "pr merge"),
        ["pr merge 12 -R github.com/acme/app --squash"]
    );

    // Bitbucket Cloud.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user);
    user.bkt_script(cloud(STACKED, vec![], &["main", STACKED]));
    let (_, mcp) = agent(&user);
    let edit = json!({"action": "edit", "repository": ".", "number": 12, "base": "main"});
    let moved = write(&user, &mcp, edit);
    assert!(!moved.error, "{}", moved.text);
    user.bkt_script(cloud("main", vec![], &["main", STACKED]));
    let merged = write(&user, &mcp, merge);
    assert!(!merged.error, "{}", merged.text);
    assert_eq!(
        bkt_starting(&user, "pr merge"),
        [
            "pr merge 12 --context cloud --workspace acme --repo app --strategy squash \
          --close-source=false"
        ]
    );
}

#[test]
fn a_retargeted_pull_request_moves_the_workspace_s_base_and_merges() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    user.gh_script(github(STACKED, &["main", STACKED], json!({})));
    let (id, mcp) = agent(&user);
    let seen = user.watch(&["--after", "0"]);

    let moved = write(
        &user,
        &mcp,
        json!({"action": "edit", "repository": ".", "number": 12, "base": "main"}),
    );
    assert!(!moved.error, "{}", moved.text);
    // The workspace's base follows the forge's.
    assert_eq!(base_of(&user), "main");
    // Said to the session in words, once, and to every client as an event.
    let said = told(&user, &id);
    assert!(
        said.contains(&format!("moved from {STACKED} to main")),
        "{said}"
    );
    seen.until(|e| {
        e["name"] == "workspace.base_changed"
            && e["data"]["workspace"] == "login"
            && e["data"]["base"] == "main"
            && e["data"]["was"] == STACKED
    });

    user.gh_script(github("main", &["main", STACKED], json!({})));
    let merged = write(
        &user,
        &mcp,
        json!({"action": "merge", "repository": ".", "method": "squash"}),
    );
    assert!(!merged.error, "{}", merged.text);
    assert!(merged.text.contains("into main"), "{}", merged.text);
    assert_eq!(gh_starting(&user, "pr merge").len(), 1);
}

#[test]
fn the_retarget_of_a_pull_request_that_is_not_the_workspace_s_own_leaves_its_base() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    let other = json!({"someone/else": {"number": 13, "title": "Else", "state": "OPEN",
        "isDraft": false, "baseRefName": STACKED, "isCrossRepository": false,
        "url": "https://github.com/acme/app/pull/13", "statusCheckRollup": passing()}});
    user.gh_script(github(STACKED, &["main", STACKED], other));
    let (_, mcp) = agent(&user);

    let moved = write(
        &user,
        &mcp,
        json!({"action": "edit", "repository": ".", "number": 13, "base": "main"}),
    );
    assert!(!moved.error, "{}", moved.text);
    assert_eq!(base_of(&user), STACKED);
}

#[test]
fn a_retarget_the_forge_refused_leaves_the_workspace_s_base() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    // `main` is not on the forge: nothing is written.
    user.gh_script(github(STACKED, &[STACKED], json!({})));
    let (_, mcp) = agent(&user);

    let moved = write(
        &user,
        &mcp,
        json!({"action": "edit", "repository": ".", "number": 12, "base": "main"}),
    );
    assert!(moved.text.contains("refused"), "{}", moved.text);
    assert_eq!(base_of(&user), STACKED);
}

#[test]
fn a_stacked_workspace_follows_its_parent_once_merged() {
    // GitHub retargets the pull request to where the parent went, when the parent is merged and
    // its branch deleted: the workspace's base follows, and the merge is done.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    user.gh_script(github("main", &["main"], merged_parent("main")));
    let (id, mcp) = agent(&user);
    let merged = write(
        &user,
        &mcp,
        json!({"action": "merge", "repository": ".", "method": "squash"}),
    );
    assert!(!merged.error, "{}", merged.text);
    assert_eq!(
        gh_starting(&user, "pr merge"),
        ["pr merge 12 -R github.com/acme/app --squash"]
    );
    assert_eq!(base_of(&user), "main");
    assert!(
        told(&user, &id).contains(&format!("moved from {STACKED} to main")),
        "{}",
        told(&user, &id)
    );

    // Bitbucket Cloud, the parent merged into `release`, which the workspace now follows.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user);
    user.bkt_script(cloud(
        "release",
        vec![cloud_pull(9, STACKED, "MERGED", "release")],
        &["main", "release"],
    ));
    let (_, mcp) = agent(&user);
    let merged = write(&user, &mcp, json!({"action": "merge", "repository": "."}));
    assert!(!merged.error, "{}", merged.text);
    assert_eq!(bkt_starting(&user, "pr merge").len(), 1);
    assert_eq!(base_of(&user), "release");
}

#[test]
fn a_pull_request_into_another_base_is_still_refused() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    let (_, mcp) = agent(&user);
    let merge = json!({"action": "merge", "repository": "."});
    let refused = |answer: &Answer, into: &str, not: &str| {
        assert!(answer.error, "{}", answer.text);
        assert!(
            answer
                .text
                .contains(&format!("into {into}, not {not}, the workspace's base")),
            "{}",
            answer.text
        );
    };

    // Nobody retargeted it, and the parent is still there.
    user.gh_script(github("release", &["main", "release", STACKED], json!({})));
    refused(&write(&user, &mcp, merge.clone()), "release", STACKED);
    // Into the project's base, with the parent still there: the text of a remote is no proof.
    user.gh_script(github("main", &["main", STACKED], merged_parent("main")));
    refused(&write(&user, &mcp, merge.clone()), "main", STACKED);
    // The parent is gone, merged into main, and the pull request goes somewhere else.
    user.gh_script(github(
        "release",
        &["main", "release"],
        merged_parent("main"),
    ));
    refused(&write(&user, &mcp, merge.clone()), "release", "main");
    // The parent is gone with no merged pull request: only the project's base is where it went.
    user.gh_script(github("release", &["main", "release"], json!({})));
    refused(&write(&user, &mcp, merge), "release", "main");

    assert!(gh_starting(&user, "pr merge").is_empty());
    assert_eq!(base_of(&user), STACKED);
}

#[test]
fn a_retarget_outside_the_base_rule_leaves_the_base_and_the_merge_is_refused() {
    // The rule is `main`: a pull request moved onto `release` is moved on the forge, which the
    // gate may not have judged, but the workspace's base stays and its merge is refused.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    user.gh_script(github(STACKED, &["main", "release", STACKED], json!({})));
    let (_, mcp) = agent(&user);

    let moved = write(
        &user,
        &mcp,
        json!({"action": "edit", "repository": ".", "number": 12, "base": "release"}),
    );
    assert!(!moved.error, "{}", moved.text);
    assert!(
        moved.text.contains("release") && moved.text.contains("refused"),
        "{}",
        moved.text
    );
    assert_eq!(base_of(&user), STACKED);

    user.gh_script(github("release", &["main", "release", STACKED], json!({})));
    let merged = write(&user, &mcp, json!({"action": "merge", "repository": "."}));
    assert!(merged.error, "{}", merged.text);
    assert!(
        merged.text.contains(&format!(
            "into release, not {STACKED}, the workspace's base"
        )),
        "{}",
        merged.text
    );
    assert!(gh_starting(&user, "pr merge").is_empty());
    assert_eq!(base_of(&user), STACKED);
}

#[test]
fn a_forge_that_answers_not_found_for_everything_leaves_the_base() {
    // GitHub also says 404 for a repository the token cannot see: no branch is confirmed, so
    // nothing is gone, and nothing is guessed.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    user.gh_script(github("main", &[], json!({})));
    let (_, mcp) = agent(&user);
    let merged = write(&user, &mcp, json!({"action": "merge", "repository": "."}));
    assert!(merged.error, "{}", merged.text);
    assert!(gh_starting(&user, "pr merge").is_empty());
    assert_eq!(base_of(&user), STACKED);
}

#[test]
fn a_merged_pull_request_into_a_base_the_forge_has_not_got_is_not_followed() {
    // A branch name used again: an old pull request of it went into a branch that is gone too.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    user.gh_script(github("main", &["main"], merged_parent("long-gone")));
    let (_, mcp) = agent(&user);
    let merged = write(
        &user,
        &mcp,
        json!({"action": "merge", "repository": ".", "method": "squash"}),
    );
    assert!(!merged.error, "{}", merged.text);
    assert_eq!(base_of(&user), "main");
    assert!(!merged.text.contains("long-gone"), "{}", merged.text);
}

#[test]
fn a_stacked_branch_gone_with_no_merged_pull_request_is_said_to_be_a_guess() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    user.gh_script(github("main", &["main"], json!({})));
    let (id, mcp) = agent(&user);
    let merged = write(
        &user,
        &mcp,
        json!({"action": "merge", "repository": ".", "method": "squash"}),
    );
    assert!(!merged.error, "{}", merged.text);
    assert_eq!(base_of(&user), "main");
    let said = told(&user, &id);
    assert!(said.contains("not found on"), "{said}");
    assert!(!said.contains("merged and deleted"), "{said}");
}

#[test]
fn a_base_changed_meanwhile_is_not_overwritten_by_a_retarget() {
    // A retarget onto the successor of the gone stacked base reads the base, then asks the forge
    // (slowly); a merge of the same workspace moves the base to main meanwhile. The retarget's
    // decision was made on the old base: it leaves the newer one.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    let mut slow = github("release", &["main", "release"], merged_parent("release"));
    slow["list_delay_ms"] = json!(4000);
    user.gh_script(slow);
    let (_, mcp) = agent(&user);

    let held = mcp.call(
        "forge",
        json!({"action": "edit", "repository": ".", "number": 12, "base": "release"}),
    );
    let retarget = approved(&user, &held);
    eventually("the retarget asking where the base went", || {
        !gh_starting(&user, "pr list -R github.com/acme/app --head chore/2-start").is_empty()
    });

    user.gh_script(github("main", &["main", "release"], merged_parent("main")));
    let merged = write(
        &user,
        &mcp,
        json!({"action": "merge", "repository": ".", "method": "squash"}),
    );
    assert!(!merged.error, "{}", merged.text);
    assert_eq!(base_of(&user), "main");

    let moved = done(&user, &retarget);
    assert!(!moved.error, "{}", moved.text);
    assert_eq!(base_of(&user), "main", "{}", moved.text);
}

#[test]
fn a_network_error_on_a_branch_named_with_404_is_not_a_gone_branch() {
    // gh prints the URL of a call that dropped, and the URL holds the branch's name: `1404` is
    // not a 404. Nothing is gone, so nothing moves and nothing is guessed.
    let stacked = "fix/1404-x";
    let user = User::with_fake_agent().with_fake_gh();
    project_from(
        &user,
        "git@github.com:acme/app.git",
        "{ kind = \"github\", repository = \"acme/app\" }",
        stacked,
    );
    let mut script = github("main", &["main"], json!({}));
    script["branch_fail"] = json!({"acme/app": {stacked: format!(
        "Get \"https://api.github.com/repos/acme/app/branches/{stacked}\": dial tcp: i/o timeout"
    )}});
    user.gh_script(script);
    let (_, mcp) = agent(&user);

    let merged = write(
        &user,
        &mcp,
        json!({"action": "merge", "repository": ".", "method": "squash"}),
    );
    assert_eq!(base_of(&user), stacked, "{}", merged.text);
    assert!(!merged.text.contains("moved from"), "{}", merged.text);
}

#[test]
fn a_retarget_onto_the_successor_of_a_gone_stacked_base_is_followed() {
    // Guard: the base is gone, its merged pull request went into `release`, which is outside the
    // rule (`main`): a retarget onto it is where the base went, so the workspace follows.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    user.gh_script(github(
        STACKED,
        &["main", "release"],
        merged_parent("release"),
    ));
    let (id, mcp) = agent(&user);

    let moved = write(
        &user,
        &mcp,
        json!({"action": "edit", "repository": ".", "number": 12, "base": "release"}),
    );
    assert!(!moved.error, "{}", moved.text);
    assert_eq!(base_of(&user), "release");
    assert!(
        told(&user, &id).contains(&format!("moved from {STACKED} to release")),
        "{}",
        told(&user, &id)
    );
}

#[test]
fn a_branch_with_a_percent_sign_is_found_on_the_forge() {
    // Guard: `%` is the one character of a branch name a path reads as its own: the branch is
    // asked for as `%25`, on GitHub and on Bitbucket Cloud, and found, so the base stays.
    let stacked = "fix/100%-x";
    let user = User::with_fake_agent().with_fake_gh();
    project_from(
        &user,
        "git@github.com:acme/app.git",
        "{ kind = \"github\", repository = \"acme/app\" }",
        stacked,
    );
    user.gh_script(github(stacked, &["main", stacked], json!({})));
    let (_, mcp) = agent(&user);
    let merged = write(
        &user,
        &mcp,
        json!({"action": "merge", "repository": ".", "method": "squash"}),
    );
    assert!(!merged.error, "{}", merged.text);
    assert_eq!(base_of(&user), stacked);
    assert_eq!(gh_starting(&user, "pr merge").len(), 1);
    assert!(
        gh_starting(&user, "api repos/acme/app/branches/")
            .iter()
            .any(|call| call.starts_with("api repos/acme/app/branches/fix/100%25-x ")),
        "{:?}",
        gh_starting(&user, "api")
    );

    let user = User::with_fake_agent().with_fake_bkt();
    project_from(
        &user,
        "git@bitbucket.org:acme/app.git",
        "{ kind = \"bitbucket-cloud\", repository = \"acme/app\" }",
        stacked,
    );
    let mut script = cloud(stacked, vec![], &["main"]);
    script["api"]["/repositories/acme/app/refs/branches/fix/100%25-x"] = json!({"name": stacked});
    user.bkt_script(script);
    let (_, mcp) = agent(&user);
    let merged = write(&user, &mcp, json!({"action": "merge", "repository": "."}));
    assert!(!merged.error, "{}", merged.text);
    assert_eq!(base_of(&user), stacked);
    assert_eq!(bkt_starting(&user, "pr merge").len(), 1);
}

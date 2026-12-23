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
    // Refused before the user is asked.
    if answer.error {
        return answer;
    }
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

/// A user in Auto, whose judge allows everything, and the workspace `login` on the forge `on`.
fn judged_on(on: On) -> User {
    let user = User::with_fake_agent().with_allowing_judge();
    match on {
        On::GitHub => {
            let user = user.with_fake_gh();
            on_github(&user);
            user
        }
        On::Cloud | On::DataCenter => {
            let user = user.with_fake_bkt();
            on_bitbucket(&user);
            user
        }
    }
}

/// The forge says the pull request #12 of the workspace goes into `base`, open and passing; it has
/// `main`, `release` and the workspace's stacked base.
fn goes_into(user: &User, on: On, base: &str) {
    let branches = ["main", "release", STACKED];
    match on {
        On::GitHub => user.gh_script(github(base, &branches, json!({}))),
        On::Cloud | On::DataCenter => user.bkt_script(cloud(base, vec![], &branches)),
    }
}

/// How many times the forge was asked to merge, and to move a pull request onto another base.
fn merges_and_moves(user: &User, on: On) -> (usize, usize) {
    match on {
        On::GitHub => (
            gh_starting(user, "pr merge").len(),
            gh_starting(user, "pr edit").len(),
        ),
        On::Cloud | On::DataCenter => (
            bkt_starting(user, "pr merge").len(),
            bkt_starting(user, "api /repositories/acme/app/pullrequests/12")
                .iter()
                .filter(|call| call.contains("--method PUT"))
                .count(),
        ),
    }
}

/// The only request that waits for the user, once `answer` said the call is held.
fn waiting(user: &User, answer: &Answer) -> Value {
    assert!(
        answer.text.starts_with("Waiting for the user's approval"),
        "{}",
        answer.text
    );
    let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    let [request] = requests.as_array().unwrap().as_slice() else {
        panic!("not one request: {requests}");
    };
    request.clone()
}

/// Whether the card is the user's to answer and says the base left and the one taken.
fn asks_for_both_bases(request: &Value) {
    assert_eq!(request["class"], "base", "{request}");
    let said = format!(
        "it moves the base of . in the workspace login from {STACKED} to release, which is not in \
         the repository's base rule (main)"
    );
    assert_eq!(request["reasons"][0], said.as_str(), "{request}");
}

/// What a merge says of the pull request #12 when the workspace's base moves with it.
fn moves(from: &str, to: &str) -> String {
    format!("It merges #12 into {to}, which the base of the workspace login moves to, from {from}")
}

fn judge_was_told(user: &User, said: &str) -> bool {
    user.judge_received()
        .iter()
        .any(|message| message.to_string().contains(said))
}

fn nothing_waits(user: &User) -> bool {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .iter()
        .all(|request| request["state"] != "pending")
}

#[test]
fn a_merge_says_the_branch_it_goes_into() {
    let merge = json!({"action": "merge", "repository": "."});
    for on in [On::GitHub, On::Cloud] {
        // To the judge and in the answer.
        let user = judged_on(on);
        goes_into(&user, on, STACKED);
        let (_, mcp) = agent(&user);
        let merged = mcp.call("forge", merge.clone());
        assert!(!merged.error, "{on:?}: {}", merged.text);
        let said = format!("It merges #12 into {STACKED}");
        assert!(judge_was_told(&user, &said), "{on:?}");
        assert!(!judge_was_told(&user, &format!("{said}, which")), "{on:?}");
        assert!(
            merged.text.contains(&format!("into {STACKED} in ")),
            "{on:?}: {}",
            merged.text
        );

        // On the card.
        let user = forge_with(on, &["main", "release", STACKED], "main");
        goes_into(&user, on, STACKED);
        let (_, mcp) = agent(&user);
        let request = waiting(&user, &mcp.call("forge", merge.clone()));
        assert_eq!(request["says"][0], said.as_str(), "{on:?}");
    }
}

#[test]
fn what_cannot_succeed_is_refused_before_the_user_is_asked() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    let (_, mcp) = agent(&user);
    let refused = |args: Value, why: &str| {
        let answer = mcp.call("forge", args);
        assert!(answer.error, "{}", answer.text);
        assert!(answer.text.contains(why), "{}", answer.text);
        assert!(nothing_waits(&user), "{why}");
    };
    let merge = json!({"action": "merge", "repository": "."});
    let edit =
        |base: &str| json!({"action": "edit", "repository": ".", "number": 12, "base": base});

    user.gh_script(json!({"branches": {"acme/app": ["main", STACKED]}, "pulls": {"acme/app": {}}}));
    refused(merge.clone(), "has no open pull request");
    let mut fork = github("main", &["main", STACKED], json!({}));
    fork["pulls"]["acme/app"]["app/login"]["isCrossRepository"] = true.into();
    user.gh_script(fork);
    refused(merge, "comes from a fork");
    goes_into(&user, On::GitHub, STACKED);
    refused(edit("nowhere"), "has no branch nowhere on the forge");
    let mut closed = github(STACKED, &["main", "release", STACKED], json!({}));
    closed["pulls"]["acme/app"]["app/login"]["state"] = "MERGED".into();
    user.gh_script(closed);
    refused(edit("release"), "is merged, not open");
}

/// The forge says the branch of the workspace has two open pull requests, #12 into `release` and
/// #13 into `next`.
fn two_pulls(user: &User) {
    let mut second = cloud_pull(13, "app/login", "OPEN", "next");
    second["title"] = "Login, next".into();
    let mut script = cloud(
        "release",
        vec![second],
        &["main", "release", "next", STACKED],
    );
    script["checks"]["acme/app"]["13"] = json!([{"state": "SUCCESSFUL", "name": "build"}]);
    script["api"]["/repositories/acme/app/pullrequests/13"] =
        json!({"id": 13, "state": "OPEN", "participants": []});
    user.bkt_script(script);
}

#[test]
fn the_refusal_of_two_pull_requests_never_names_the_workspace_s_base() {
    let user = judged_on(On::Cloud);
    two_pulls(&user);
    let (_, mcp) = agent(&user);
    let refused = mcp.call("forge", json!({"action": "merge", "repository": "."}));
    assert!(refused.error, "{}", refused.text);
    assert!(
        refused
            .text
            .contains("call forge edit with number 12 and base release from"),
        "{}",
        refused.text
    );
    assert!(nothing_waits(&user));

    // The one it names is the one the user is asked for, and merged.
    let answer = mcp.call(
        "forge",
        json!({"action": "merge", "repository": ".", "number": 13}),
    );
    let request = waiting(&user, &answer);
    assert!(
        request["says"][0]
            .as_str()
            .unwrap()
            .starts_with("It merges #13 into next, "),
        "{request}"
    );
    let merged = allowed(&user, answer);
    assert!(!merged.error, "{}", merged.text);
    assert!(
        bkt_starting(&user, "pr merge")[0].starts_with("pr merge 13 "),
        "{}",
        merged.text
    );
    assert_eq!(base_of(&user), "next");
}

#[test]
fn a_merge_of_a_number_that_is_not_the_branch_s_is_refused() {
    for on in [On::GitHub, On::Cloud] {
        let user = judged_on(on);
        goes_into(&user, on, STACKED);
        let (_, mcp) = agent(&user);
        let refused = mcp.call(
            "forge",
            json!({"action": "merge", "repository": ".", "number": 15}),
        );
        assert!(refused.error, "{on:?}: {}", refused.text);
        assert!(
            refused.text.contains(
                "#15 is not an open pull request of app/login in acme/app, which has #12"
            ),
            "{on:?}: {}",
            refused.text
        );
        assert_eq!(merges_and_moves(&user, on), (0, 0), "{on:?}");
    }
}

#[test]
fn an_exception_s_refusal_names_where_a_gone_base_went() {
    // Bitbucket leaves a pull request on a branch that was deleted: the way is where it went.
    for on in [On::GitHub, On::Cloud] {
        let user = judged_on(on);
        match on {
            On::GitHub => user.gh_script(github(STACKED, &["main"], merged_parent("main"))),
            On::Cloud | On::DataCenter => user.bkt_script(cloud(
                STACKED,
                vec![cloud_pull(9, STACKED, "MERGED", "main")],
                &["main"],
            )),
        }
        let (_, mcp) = agent(&user);
        let refused = mcp.call(
            "forge",
            json!({"action": "merge", "repository": ".", "exception": "the check is broken"}),
        );
        assert!(refused.error, "{on:?}: {}", refused.text);
        assert!(
            refused
                .text
                .contains("call forge edit with number 12 and base main from"),
            "{on:?}: {}",
            refused.text
        );
    }
}

#[test]
fn a_merge_with_an_exception_whose_base_went_away_says_the_bypass_again() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    // #12 with a failing check, into `base`.
    let failing = |base: &str, branches: &[&str], others: Value| {
        let mut script = github(base, branches, others);
        let pull = &mut script["pulls"]["acme/app"]["app/login"];
        pull["headRefOid"] = json!("1111111111111111111111111111111111111111");
        pull["statusCheckRollup"] = json!([{"__typename": "CheckRun", "name": "secrets",
            "status": "COMPLETED", "conclusion": "FAILURE"}]);
        script
    };
    user.gh_script(failing(STACKED, &["main", STACKED], json!({})));
    let (id, mcp) = agent(&user);
    let ask = || {
        mcp.call(
            "forge",
            json!({"action": "merge", "repository": ".", "exception": "the check is broken"}),
        )
    };
    let exceptions = || {
        user.call("exception.list", json!({"session": id})).unwrap()["exceptions"]
            .as_array()
            .unwrap()
            .len()
    };
    let asked = ask();
    let number = waiting(&user, &asked)["number"].as_u64().unwrap();

    // Its parent is merged and its branch goes: the pull request goes into main.
    user.gh_script(failing("main", &["main"], merged_parent("main")));
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    let again = user.asked_again(number);

    // The new card says the bypass whole, and the session holds nothing yet.
    let first = again["reasons"][0].as_str().unwrap();
    for said in ["merge-blocked", "into main", "secrets", "--admin"] {
        assert!(first.contains(said), "{said}: {again}");
    }
    assert!(again["says"].to_string().contains("into main"), "{again}");
    assert_eq!(again["class"], "base", "{again}");
    assert_eq!(exceptions(), 0, "granted for a merge not made");
    assert!(gh_starting(&user, "pr merge").is_empty());

    // Denied, it leaves none; allowed as it is now, it merges past the check.
    user.call("approval.deny", json!({"number": number}))
        .unwrap();
    assert_eq!(exceptions(), 0);
    let asked = ask();
    let merged = allowed(&user, asked);
    assert!(!merged.error, "{}", merged.text);
    assert_eq!(gh_starting(&user, "pr merge").len(), 1);
    assert_eq!(exceptions(), 1);
}

#[test]
fn a_bitbucket_pull_request_older_than_the_list_is_read_by_its_number() {
    let user = judged_on(On::Cloud);
    let branches = ["main", "release", STACKED];
    let old = |base: &str| {
        let newer = (100..150)
            .map(|id| cloud_pull(id, &format!("other/{id}"), "OPEN", "main"))
            .collect();
        let mut script = cloud(base, newer, &branches);
        script["pulls"]["acme/app"][0]["unlisted"] = true.into();
        script["api"]["/repositories/acme/app/pullrequests/12"] =
            cloud_pull(12, "app/login", "OPEN", base);
        script
    };
    user.bkt_script(old(STACKED));
    let (_, mcp) = agent(&user);
    let moved = write(
        &user,
        &mcp,
        json!({"action": "edit", "repository": ".", "number": 12, "base": "release"}),
    );
    assert!(!moved.error, "{}", moved.text);
    assert_eq!(base_of(&user), "release");

    user.bkt_script(old("release"));
    let unnamed = mcp.call("forge", json!({"action": "merge", "repository": "."}));
    assert!(unnamed.error, "{}", unnamed.text);
    assert!(
        unnamed.text.contains("name number for an older one"),
        "{}",
        unnamed.text
    );
    let merged = mcp.call(
        "forge",
        json!({"action": "merge", "repository": ".", "number": 12}),
    );
    assert!(!merged.error, "{}", merged.text);
    assert_eq!(merges_and_moves(&user, On::Cloud), (1, 1));
}

#[test]
fn edit_base_out_of_the_rule_asks_then_merges() {
    for on in [On::GitHub, On::Cloud] {
        let user = judged_on(on);
        goes_into(&user, on, STACKED);
        let (id, mcp) = agent(&user);
        let edit = json!({"action": "edit", "repository": ".", "number": 12, "base": "release"});

        // The judge allows everything: this one is the user's all the same.
        let answer = mcp.call("forge", edit);
        asks_for_both_bases(&waiting(&user, &answer));
        assert_eq!(merges_and_moves(&user, on), (0, 0), "{on:?}");
        assert_eq!(base_of(&user), STACKED, "{on:?}");

        let moved = allowed(&user, answer);
        assert!(!moved.error, "{on:?}: {}", moved.text);
        assert_eq!(merges_and_moves(&user, on), (0, 1), "{on:?}");
        assert_eq!(base_of(&user), "release", "{on:?}: {}", moved.text);
        assert!(
            told(&user, &id).contains(&format!("moved from {STACKED} to release")),
            "{on:?}: {}",
            told(&user, &id)
        );

        // Asked once: the merge is a merge into the workspace's base.
        goes_into(&user, on, "release");
        let merged = mcp.call("forge", json!({"action": "merge", "repository": "."}));
        assert!(!merged.error, "{on:?}: {}", merged.text);
        assert!(
            merged.text.contains("into release"),
            "{on:?}: {}",
            merged.text
        );
        assert_eq!(merges_and_moves(&user, on), (1, 1), "{on:?}");
    }
}

#[test]
fn a_base_changed_on_the_forge_is_followed() {
    let merge = json!({"action": "merge", "repository": "."});
    for on in [On::GitHub, On::Cloud] {
        // Onto a branch of the base rule: followed, the user asked nothing.
        let user = judged_on(on);
        goes_into(&user, on, "main");
        let (id, mcp) = agent(&user);
        let merged = mcp.call("forge", merge.clone());
        assert!(!merged.error, "{on:?}: {}", merged.text);
        // The judge read both bases, and so says the answer.
        let to_main = moves(STACKED, "main");
        assert!(judge_was_told(&user, &to_main), "{on:?}");
        assert!(merged.text.contains("into main in "), "{}", merged.text);
        assert!(
            merged
                .text
                .contains(&format!("moved from {STACKED} to main")),
            "{on:?}: {}",
            merged.text
        );
        assert_eq!(merges_and_moves(&user, on), (1, 0), "{on:?}");
        assert_eq!(base_of(&user), "main", "{on:?}");
        assert!(
            told(&user, &id).contains(&format!("moved from {STACKED} to main")),
            "{on:?}"
        );

        // Out of it: the user is asked, with the merge.
        let user = judged_on(on);
        goes_into(&user, on, "release");
        let (_, mcp) = agent(&user);
        let answer = mcp.call("forge", merge.clone());
        let request = waiting(&user, &answer);
        asks_for_both_bases(&request);
        assert_eq!(request["says"][0], moves(STACKED, "release").as_str());
        assert_eq!(merges_and_moves(&user, on), (0, 0), "{on:?}");
        assert_eq!(base_of(&user), STACKED, "{on:?}");
        let merged = allowed(&user, answer);
        assert!(!merged.error, "{on:?}: {}", merged.text);
        assert!(merged.text.contains("into release in "), "{}", merged.text);
        assert_eq!(merges_and_moves(&user, on), (1, 0), "{on:?}");
        assert_eq!(base_of(&user), "release", "{on:?}");
    }
}

#[test]
fn a_base_the_user_allowed_is_not_asked_again_when_the_merge_is_refused() {
    let user = judged_on(On::GitHub);
    let mut running = github("release", &["main", "release", STACKED], json!({}));
    running["pulls"]["acme/app"]["app/login"]["statusCheckRollup"] =
        json!([{"__typename": "CheckRun", "name": "build", "status": "IN_PROGRESS"}]);
    user.gh_script(running);
    let (_, mcp) = agent(&user);
    let merge = json!({"action": "merge", "repository": "."});
    let refused = write(&user, &mcp, merge.clone());
    assert!(refused.error, "{}", refused.text);
    assert!(refused.text.contains("still running"), "{}", refused.text);
    // The base moved all the same, and the answer says it.
    assert!(
        refused
            .text
            .contains(&format!("moved from {STACKED} to release")),
        "{}",
        refused.text
    );
    assert_eq!(base_of(&user), "release");

    goes_into(&user, On::GitHub, "release");
    let merged = mcp.call("forge", merge);
    assert!(!merged.error, "{}", merged.text);
    assert_eq!(merges_and_moves(&user, On::GitHub), (1, 0));
}

#[test]
fn forge_edit_takes_the_base_a_pull_request_was_moved_onto_by_hand() {
    for on in [On::GitHub, On::Cloud] {
        let user = judged_on(on);
        goes_into(&user, on, "release");
        let (_, mcp) = agent(&user);
        let followed = write(
            &user,
            &mcp,
            json!({"action": "edit", "repository": ".", "number": 12, "base": "release"}),
        );
        assert!(!followed.error, "{on:?}: {}", followed.text);
        assert!(
            followed.text.contains("goes into release already"),
            "{on:?}: {}",
            followed.text
        );
        assert_eq!(merges_and_moves(&user, on), (0, 0), "{on:?}");
        assert_eq!(base_of(&user), "release", "{on:?}");
    }

    // Data Center, where `bkt` moves no destination: a base changed by hand is taken all the same.
    let user = forge_with(On::DataCenter, &["main", "release", STACKED], "main");
    let repository = json!({"slug": "app", "project": {"key": "APP"}});
    let mut script = data_center(&["main", "release", STACKED], "main");
    script["pulls"]["APP/app"] = json!([{"id": 12, "title": "Login", "state": "OPEN",
        "fromRef": {"displayId": "app/login", "latestCommit": "abcdef1", "repository": repository},
        "toRef": {"displayId": "release", "repository": repository},
        "links": {"self": [{"href":
            "https://bitbucket.example.com/projects/APP/repos/app/pull-requests/12"}]}}]);
    user.bkt_script(script);
    let (_, mcp) = agent(&user);
    let followed = write(
        &user,
        &mcp,
        json!({"action": "edit", "repository": ".", "number": 12, "base": "release"}),
    );
    assert!(!followed.error, "{}", followed.text);
    assert_eq!(base_of(&user), "release", "{}", followed.text);
}

#[test]
fn in_full_a_base_out_of_the_rule_is_followed_and_nothing_is_asked() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    goes_into(&user, On::GitHub, "release");
    let (id, mcp) = agent(&user);
    assert!(user.run(&["agent", "mode", &id, "full"]).status.success());
    let merged = mcp.call("forge", json!({"action": "merge", "repository": "."}));
    assert!(!merged.error, "{}", merged.text);
    assert_eq!(
        merges_and_moves(&user, On::GitHub),
        (1, 0),
        "{}",
        merged.text
    );
    assert_eq!(base_of(&user), "release");
}

#[test]
fn a_pull_request_into_another_base_is_refused_without_the_user() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    let (_, mcp) = agent(&user);
    let merge = json!({"action": "merge", "repository": "."});

    // The user says no.
    goes_into(&user, On::GitHub, "release");
    let asked = mcp.call("forge", merge.clone());
    let number = waiting(&user, &asked)["number"].clone();
    user.call("approval.deny", json!({"number": number}))
        .unwrap();
    assert_eq!(base_of(&user), STACKED);

    // The parent is gone, merged into main, and the pull request goes somewhere else: asked too.
    user.gh_script(github(
        "release",
        &["main", "release"],
        merged_parent("main"),
    ));
    let asked = mcp.call("forge", merge.clone());
    asks_for_both_bases(&waiting(&user, &asked));

    // Moved again before the user answered: what they allowed is not what would be merged.
    user.gh_script(github(
        "develop",
        &["main", "release", "develop", STACKED],
        json!({}),
    ));
    let number = waiting(&user, &asked)["number"].as_u64().unwrap();
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    let again = user.asked_again(number);
    assert!(
        again["says"]
            .to_string()
            .contains("It merges #12 into develop"),
        "{again}"
    );
    // With an exception, it is refused before the user is asked, and the refusal names the way.
    let excepted = mcp.call(
        "forge",
        json!({"action": "merge", "repository": ".", "exception": "the check is broken"}),
    );
    assert!(excepted.error, "{}", excepted.text);
    assert!(
        excepted
            .text
            .contains("call forge edit with number 12 and base develop"),
        "{}",
        excepted.text
    );
    assert_eq!(merges_and_moves(&user, On::GitHub), (0, 0));
    assert_eq!(base_of(&user), STACKED);
}

#[test]
fn a_forge_that_answers_not_found_for_everything_leaves_the_base() {
    // GitHub also says 404 for a repository the token cannot see: no branch is confirmed, so
    // nothing is gone, and nothing is guessed.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user);
    user.gh_script(github(STACKED, &[], json!({})));
    let (_, mcp) = agent(&user);
    let merged = write(&user, &mcp, json!({"action": "merge", "repository": "."}));
    assert!(!merged.text.contains("moved from"), "{}", merged.text);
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
        // Once before the gate, once for the write.
        gh_starting(&user, "pr list -R github.com/acme/app --head chore/2-start").len() > 1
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
    let mut script = github(stacked, &["main"], json!({}));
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

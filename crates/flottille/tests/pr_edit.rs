//! What an agent can do to a pull request after it opened it (#360, `docs/tools.md`, "The forge"):
//! reviewers and labels on `create`, the branch deleted at `merge`, and `edit` with a draft made
//! ready, reviewers, labels and a base. The forge is the fake `gh` and `bkt`; the remotes are
//! throwaway bare repositories; every write is held for the user and done once they allow it.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

/// A project `app` of one repository on `origin` (a throwaway bare remote whose address is then
/// the forge's), its ready workspace `login` on the branch `app/login`, pushed. `forge` is the
/// repository's declaration, `repository` more keys of its table, `more` the tables after it.
fn project(user: &User, origin: &str, forge: &str, repository: &str, more: &str) -> PathBuf {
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
    user.git(&folder, &["remote", "set-url", "origin", origin]);
    user.write_project_file(
        "app",
        &format!(
            "folder = \"{}\"\n\n[[repositories]]\npath = \".\"\nforge = {forge}\n{repository}\n\
             {more}",
            folder.display()
        ),
    );
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login", "offline": true}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    let worktree = user.path("data/flottille/workspaces/app/login");
    user.git(
        &worktree,
        &["update-ref", "refs/remotes/origin/app/login", "HEAD"],
    );
    folder
}

fn on_github(user: &User, repository: &str, more: &str) {
    project(
        user,
        "git@github.com:acme/app.git",
        "{ kind = \"github\", repository = \"acme/app\" }",
        repository,
        more,
    );
}

fn on_bitbucket(user: &User, repository: &str, more: &str) {
    project(
        user,
        "git@bitbucket.org:acme/app.git",
        "{ kind = \"bitbucket-cloud\", repository = \"acme/app\" }",
        repository,
        more,
    );
}

/// A root agent started in the workspace `login`.
fn agent(user: &User) -> Mcp {
    let opened = user.received_requests("session/new").len();
    user.call(
        "agent.run",
        json!({"project": "app", "workspace": "login", "message": "hello"}),
    )
    .unwrap();
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The request number of a call the gate holds.
fn held(answer: &Answer) -> u64 {
    assert!(!answer.error, "{}", answer.text);
    answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .map(|(number, _)| number.parse().unwrap())
        .unwrap_or_else(|| panic!("not held: {}", answer.text))
}

/// A call the gate holds, allowed by the user: the answer the agent is handed for it, an error
/// when it was not done.
fn allowed(user: &User, answer: Answer) -> Answer {
    // Refused before the user is asked.
    if answer.error {
        return answer;
    }
    let number = held(&answer);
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

/// What the user reads on the card of the request `number`.
fn says(user: &User, number: u64) -> Vec<String> {
    let requests = user.call("approval.list", json!({})).unwrap();
    let request = requests["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["number"] == number)
        .unwrap_or_else(|| panic!("no pending request #{number}"));
    request["says"]
        .as_array()
        .unwrap()
        .iter()
        .map(|said| said.as_str().unwrap().to_owned())
        .collect()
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

fn gh(user: &User) -> Vec<String> {
    calls(user.gh_received())
}

fn bkt(user: &User) -> Vec<String> {
    calls(user.bkt_received())
}

fn gh_starting(user: &User, start: &str) -> Vec<String> {
    gh(user)
        .into_iter()
        .filter(|call| call.starts_with(start))
        .collect()
}

fn bkt_starting(user: &User, start: &str) -> Vec<String> {
    bkt(user)
        .into_iter()
        .filter(|call| call.starts_with(start))
        .collect()
}

fn passing() -> Value {
    json!([{"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
        "conclusion": "SUCCESS"}])
}

/// GitHub's pull request #12 of `app/login`, open and passing, and the script around it.
fn github_pulls() -> Value {
    github_pulls_in("acme/app")
}

/// The same, in the repository `slug`.
fn github_pulls_in(slug: &str) -> Value {
    json!({"created": 12, "pulls": {slug: {"app/login": {"number": 12, "title": "Login",
        "state": "OPEN", "isDraft": true, "baseRefName": "main", "headRefName": "app/login",
        "isCrossRepository": false, "url": format!("https://github.com/{slug}/pull/12"),
        "statusCheckRollup": passing()}}}})
}

/// Bitbucket Cloud's pull request #12 of `app/login`, open, its checks passing, and what
/// `bkt api` answers for its page.
fn cloud_script() -> Value {
    json!({"created": 12,
        "pulls": {"acme/app": [{"id": 12, "title": "Login", "state": "OPEN",
            "source": {"branch": {"name": "app/login"}, "repository": {"full_name": "acme/app"}},
            "destination": {"branch": {"name": "main"}, "repository": {"full_name": "acme/app"}},
            "links": {"html": {"href": "https://bitbucket.org/acme/app/pull-requests/12"}}}]},
        "checks": {"acme/app": {"12": [{"state": "SUCCESSFUL", "name": "build"}]}},
        "api": {"/repositories/acme/app/pullrequests/12":
            {"id": 12, "state": "OPEN", "participants": []},
            "/repositories/acme/app/refs/branches/release": {"name": "release"}}})
}

/// A project `app` of the repositories `api` (its table gets `setting`) and `web`, both on GitHub,
/// and its ready workspace `login`, which takes `api` only, on the branch `app/login`, pushed.
fn api_and_web(user: &User, setting: &str) {
    let folder = user.path("work/app");
    let mut tables = String::new();
    for repository in ["api", "web"] {
        let dir = folder.join(repository);
        user.git_init(&dir);
        std::fs::write(dir.join("README.md"), format!("{repository}\n")).unwrap();
        user.git(&dir, &["add", "."]);
        user.git(&dir, &["commit", "--quiet", "-m", "start"]);
        let remote = user.path(&format!("remotes/{repository}.git"));
        user.git(
            &user.path(""),
            &["init", "--quiet", "--bare", remote.to_str().unwrap()],
        );
        user.git(&dir, &["remote", "add", "origin", remote.to_str().unwrap()]);
        user.git(&dir, &["push", "--quiet", "origin", "main"]);
        user.git(
            &dir,
            &[
                "remote",
                "set-url",
                "origin",
                &format!("git@github.com:acme/{repository}.git"),
            ],
        );
        let more = if repository == "api" { setting } else { "" };
        tables += &format!(
            "\n[[repositories]]\npath = \"{repository}\"\nforge = {{ kind = \"github\", \
             repository = \"acme/{repository}\" }}\n{more}\n"
        );
    }
    user.write_project_file(
        "app",
        &format!("folder = \"{}\"\n{tables}", folder.display()),
    );
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login", "repositories": ["api"], "offline": true}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    let worktree = user.path("data/flottille/workspaces/app/login");
    for dir in [worktree.join("api"), worktree.clone()] {
        if dir.join(".git").exists() {
            user.git(
                &dir,
                &["update-ref", "refs/remotes/origin/app/login", "HEAD"],
            );
        }
    }
}

/// A project `app` on `origin` whose workspace `login` resumed the branch `app/login`, which
/// existed before it (the user's own), its repository's table holding `delete_branch_on_merge`.
fn resumed(user: &User, origin: &str, forge: &str) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.git(&folder, &["branch", "app/login"]);
    user.git(&folder, &["remote", "add", "origin", origin]);
    user.write_project_file(
        "app",
        &format!(
            "folder = \"{}\"\n\n[[repositories]]\npath = \".\"\nforge = {forge}\n\
             delete_branch_on_merge = true\n",
            folder.display()
        ),
    );
    let made = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login", "branch": "app/login", "offline": true}),
        )
        .unwrap();
    assert_eq!(made["state"], "ready", "{made}");
    user.git(
        &user.path("data/flottille/workspaces/app/login"),
        &["update-ref", "refs/remotes/origin/app/login", "HEAD"],
    );
}

/// A second workspace `other` recorded on the branch `app/login`: git lets only one worktree
/// hold a branch, so `login` lets it go for the time `other` is made, and takes it back.
fn another_workspace_on_the_branch(user: &User) {
    let login = user.path("data/flottille/workspaces/app/login");
    let other = user.path("data/flottille/workspaces/app/other");
    user.git(&login, &["switch", "--quiet", "--detach"]);
    let made = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "other", "branch": "app/login", "offline": true}),
        )
        .unwrap();
    assert_eq!(made["state"], "ready", "{made}");
    user.git(&other, &["switch", "--quiet", "--detach"]);
    user.git(&login, &["switch", "--quiet", "app/login"]);
}

const GITHUB: &str = "{ kind = \"github\", repository = \"acme/app\" }";
const BITBUCKET: &str = "{ kind = \"bitbucket-cloud\", repository = \"acme/app\" }";

// create

#[test]
fn create_adds_reviewers_and_labels() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(
        &user,
        "",
        "[pull_requests]\nreviewers = [\"alice\", \"bob\"]\n",
    );
    user.gh_script(github_pulls());
    let mcp = agent(&user);

    // The user reads what is asked: the reviewers and the labels, whole.
    let asked = mcp.call(
        "forge",
        json!({"action": "create", "repository": ".", "title": "Add the login page",
            "reviewers": ["carol", "bob"], "labels": ["bug", "good first issue"]}),
    );
    let card = says(&user, held(&asked));
    assert!(
        card.contains(&"Its reviewers, besides the project's: carol, bob".to_owned()),
        "{card:?}"
    );
    assert!(
        card.contains(&"Its labels: bug, good first issue".to_owned()),
        "{card:?}"
    );

    let answer = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Add the login page",
            "reviewers": ["carol", "bob"], "labels": ["bug", "good first issue"]}),
    );
    assert!(!answer.error, "{}", answer.text);
    // The project's reviewers first, those asked after them, none twice.
    assert_eq!(
        gh_starting(&user, "pr create"),
        [
            "pr create -R github.com/acme/app --head app/login --base main --title Add the login \
             page --body  --reviewer alice --reviewer bob --reviewer carol --label bug --label \
             good first issue"
        ]
    );
}

/// The project's pull request template (#466), a Markdown text of several lines.
const TEMPLATE: &str = "## Why\n\n## How to verify\n";

#[test]
fn forge_create_without_a_body_uses_the_template() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(
        &user,
        "",
        "[pull_requests]\ntemplate = \"\"\"\n## Why\n\n## How to verify\n\"\"\"\n",
    );
    user.gh_script(github_pulls());
    let mcp = agent(&user);
    let create = json!({"action": "create", "repository": ".", "title": "Add the login page"});

    // The user reads the body the forge will show: the template.
    let card = says(&user, held(&mcp.call("forge", create.clone())));
    assert!(
        card.contains(&format!("Its body, the project's template: {TEMPLATE}")),
        "{card:?}"
    );

    let answer = write(&user, &mcp, create);
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        gh_starting(&user, "pr create"),
        [format!(
            "pr create -R github.com/acme/app --head app/login --base main --title Add the login \
             page --body {TEMPLATE}"
        )]
    );
}

#[test]
fn a_create_whose_template_changed_is_asked_again() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "[pull_requests]\ntemplate = \"## Why\\n\"\n");
    user.gh_script(github_pulls());
    let mcp = agent(&user);
    let number = held(&mcp.call(
        "forge",
        json!({"action": "create", "repository": ".", "title": "Add the login page"}),
    ));
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("## Why", "## What")).unwrap();

    user.call("approval.approve", json!({"number": number}))
        .unwrap();

    let again = user.asked_again(number);
    assert!(again["says"].to_string().contains("## What"), "{again}");
    assert!(gh_starting(&user, "pr create").is_empty());
}

#[test]
fn forge_create_with_a_body_keeps_it() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "[pull_requests]\ntemplate = \"## Why\\n\"\n");
    user.gh_script(github_pulls());
    let mcp = agent(&user);

    let answer = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Add the login page",
            "body": "## Why\nThe login page was missing."}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        gh_starting(&user, "pr create"),
        [
            "pr create -R github.com/acme/app --head app/login --base main --title Add the login \
          page --body ## Why\nThe login page was missing."
        ]
    );
}

#[test]
fn create_refuses_a_reviewer_or_a_label_that_would_be_an_option() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    user.gh_script(github_pulls());
    let mcp = agent(&user);

    for (key, value, why) in [
        ("reviewers", "--admin", "reviewers"),
        ("labels", "-x", "labels"),
        ("labels", "a,b", "labels"),
        ("labels", " ", "labels"),
    ] {
        // Refused at once: the user is not asked for what cannot be done.
        let answer = mcp.call(
            "forge",
            json!({"action": "create", "repository": ".", "title": "T", key: [value]}),
        );
        assert!(
            answer.text.contains(&format!("refused: {why}")),
            "{key} {value:?}: {}",
            answer.text
        );
    }
    assert!(gh_starting(&user, "pr create").is_empty());
}

#[test]
fn a_create_that_names_another_branch_is_refused_and_says_which_one_it_uses() {
    for bitbucket in [false, true] {
        let user = User::with_fake_agent().with_fake_gh().with_fake_bkt();
        if bitbucket {
            on_bitbucket(&user, "", "");
            user.bkt_script(cloud_script());
        } else {
            on_github(&user, "", "");
            user.gh_script(github_pulls());
        }
        let mcp = agent(&user);

        // The pull request would be of app/login: nothing is opened for app/other.
        let answer = write(
            &user,
            &mcp,
            json!({"action": "create", "repository": ".", "title": "T", "branch": "app/other"}),
        );
        assert!(answer.error, "{}", answer.text);
        assert!(
            answer.text.contains(
                "refused: forge create opens the pull request of the workspace's branch \
                 app/login, not app/other: leave branch out, or work in a workspace on app/other"
            ),
            "{}",
            answer.text
        );
        assert!(gh_starting(&user, "pr create").is_empty());
        assert!(bkt_starting(&user, "pr create").is_empty());

        // The branch it does use is no refusal.
        let same = write(
            &user,
            &mcp,
            json!({"action": "create", "repository": ".", "title": "T", "branch": "app/login"}),
        );
        assert!(
            !same
                .text
                .contains("opens the pull request of the workspace's branch"),
            "{}",
            same.text
        );
    }
}

#[test]
fn create_refuses_delete_branch_on_merge_for_a_branch_it_would_not_delete() {
    let create = json!({"action": "create", "repository": ".", "title": "Login",
        "delete_branch_on_merge": true});
    let refused = |answer: &Answer, why: &str| {
        assert!(answer.error, "{}", answer.text);
        assert!(
            answer.text.contains(&format!(
                "refused: delete_branch_on_merge: the branch app/login is never deleted: {why}; \
                 nothing was opened"
            )),
            "{}",
            answer.text
        );
    };

    // A branch the workspace resumed, on GitHub and on Bitbucket.
    let user = User::with_fake_agent().with_fake_gh();
    resumed(&user, "git@github.com:acme/app.git", GITHUB);
    user.gh_script(github_pulls());
    let mcp = agent(&user);
    refused(
        &write(&user, &mcp, create.clone()),
        "it existed before the workspace",
    );
    assert!(gh_starting(&user, "pr create").is_empty());

    let user = User::with_fake_agent().with_fake_bkt();
    resumed(&user, "git@bitbucket.org:acme/app.git", BITBUCKET);
    user.bkt_script(cloud_script());
    let mcp = agent(&user);
    refused(
        &write(&user, &mcp, create.clone()),
        "it existed before the workspace",
    );
    assert!(bkt_starting(&user, "pr create").is_empty());

    // A branch another workspace is on, on both.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    another_workspace_on_the_branch(&user);
    user.gh_script(github_pulls());
    let mcp = agent(&user);
    refused(
        &write(&user, &mcp, create.clone()),
        "the workspace other is on it",
    );
    assert!(gh_starting(&user, "pr create").is_empty());

    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    another_workspace_on_the_branch(&user);
    user.bkt_script(cloud_script());
    let mcp = agent(&user);
    refused(&write(&user, &mcp, create), "the workspace other is on it");
    assert!(bkt_starting(&user, "pr create").is_empty());
}

#[test]
fn a_pull_request_is_opened_with_its_reviewers_on_bitbucket() {
    // Asked at creation, not by an edit afterwards: one `bkt pr create`, no `pr edit` (#1042).
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_script());
    let mcp = agent(&user);

    let answer = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Login",
            "reviewers": ["carol", "bob"]}),
    );

    assert!(!answer.error, "{}", answer.text);
    assert!(bkt_starting(&user, "pr edit").is_empty());
    assert_eq!(
        bkt_starting(&user, "pr create"),
        [
            "pr create --context cloud --workspace acme --repo app --source app/login --target \
             main --title Login --description  --reviewer carol --reviewer bob"
        ]
    );
}

#[test]
fn a_pull_request_is_opened_with_its_reviewers_on_github() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    user.gh_script(github_pulls());
    let mcp = agent(&user);

    let answer = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Login",
            "reviewers": ["carol", "bob"]}),
    );

    assert!(!answer.error, "{}", answer.text);
    assert!(gh_starting(&user, "pr edit").is_empty());
    assert_eq!(
        gh_starting(&user, "pr create"),
        [
            "pr create -R github.com/acme/app --head app/login --base main --title Login \
             --body  --reviewer carol --reviewer bob"
        ]
    );
}

#[test]
fn create_sets_bitbucket_close_source_branch() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "[pull_requests]\nreviewers = [\"alice\"]\n");
    user.bkt_script(cloud_script());
    let mcp = agent(&user);

    let asked = mcp.call(
        "forge",
        json!({"action": "create", "repository": ".", "title": "Login",
            "reviewers": ["carol"], "delete_branch_on_merge": true}),
    );
    let card = says(&user, held(&asked));
    assert!(
        card.contains(&"It deletes the branch when the pull request is merged".to_owned()),
        "{card:?}"
    );

    let answer = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Login",
            "reviewers": ["carol"], "delete_branch_on_merge": true}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        bkt_starting(&user, "pr create"),
        [
            "pr create --context cloud --workspace acme --repo app --source app/login --target \
             main --title Login --description  --reviewer alice --reviewer carol --close-source"
        ]
    );
}

#[test]
fn labels_are_refused_on_bitbucket_naming_why() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_script());
    let mcp = agent(&user);

    let create = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Login", "labels": ["bug"]}),
    );
    let edit = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "labels_add": ["bug"]}),
    );

    for refused in [&create.text, &edit.text] {
        assert!(
            refused.contains("refused: Bitbucket has no labels on pull requests"),
            "{refused}"
        );
        assert!(refused.contains("nothing was"), "{refused}");
    }
    assert!(bkt_starting(&user, "pr create").is_empty());
    assert!(bkt_starting(&user, "pr edit").is_empty());
}

#[test]
fn create_keeps_delete_branch_on_merge_for_a_github_pull_request_and_says_the_repository_s() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    let mut script = github_pulls();
    script["delete_head_branches"] = json!({"acme/app": true});
    user.gh_script(script);
    let mcp = agent(&user);

    let created = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Login",
            "delete_branch_on_merge": true}),
    );
    assert!(!created.error, "{}", created.text);
    // Said: Flottille deletes it at the merge, and the repository does by itself.
    assert!(
        created
            .text
            .contains("Flottille will delete the branch app/login when it merges #12"),
        "{}",
        created.text
    );
    assert!(
        created
            .text
            .contains("the repository's own setting deletes head branches after a merge"),
        "{}",
        created.text
    );
    // No flag of `gh pr create` for it: it is Flottille's to apply.
    assert!(!gh_starting(&user, "pr create")[0].contains("delete"));

    // At the merge, left out, it follows the pull request.
    let merged = write(&user, &mcp, json!({"action": "merge", "repository": "."}));
    assert!(!merged.error, "{}", merged.text);
    assert_eq!(
        gh_starting(&user, "pr merge"),
        ["pr merge 12 -R github.com/acme/app --squash --delete-branch"]
    );
    assert!(
        merged.text.contains("and its branch app/login was deleted"),
        "{}",
        merged.text
    );
}

// merge

#[test]
fn merge_deletes_the_branch_when_asked_or_set() {
    // Asked.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    user.gh_script(github_pulls());
    let mcp = agent(&user);
    let asked = json!({"action": "merge", "repository": ".", "delete_branch": true});
    let card = says(&user, held(&mcp.call("forge", asked.clone())));
    assert!(
        card.contains(&"It deletes the source branch on the forge after the merge".to_owned()),
        "{card:?}"
    );
    let answer = write(&user, &mcp, asked);
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        gh_starting(&user, "pr merge"),
        ["pr merge 12 -R github.com/acme/app --squash --delete-branch"]
    );
    assert!(
        answer.text.contains("and its branch app/login was deleted"),
        "{}",
        answer.text
    );

    // Set by the project, for the repository, and said on the card.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "delete_branch_on_merge = true", "");
    user.gh_script(github_pulls());
    let mcp = agent(&user);
    let card = says(
        &user,
        held(&mcp.call("forge", json!({"action": "merge", "repository": "."}))),
    );
    assert!(
        card.contains(
            &"It deletes the source branch on the forge after the merge (the project's setting \
              Delete the branch after merging)"
                .to_owned()
        ),
        "{card:?}"
    );
    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        gh_starting(&user, "pr merge"),
        ["pr merge 12 -R github.com/acme/app --squash --delete-branch"]
    );

    // Bitbucket: the strategy and the close of the source branch, both said.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_script());
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "merge", "repository": ".", "delete_branch": true}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        bkt_starting(&user, "pr merge"),
        [
            "pr merge 12 --context cloud --workspace acme --repo app --strategy squash \
          --close-source=true"
        ]
    );
}

#[test]
fn merge_keeps_the_branch_by_default() {
    // Nothing asked, nothing set.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    user.gh_script(github_pulls());
    let mcp = agent(&user);
    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        gh_starting(&user, "pr merge"),
        ["pr merge 12 -R github.com/acme/app --squash"]
    );
    assert!(
        !answer.text.contains("branch app/login was"),
        "{}",
        answer.text
    );

    // The project deletes, this merge says not to.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "delete_branch_on_merge = true", "");
    user.gh_script(github_pulls());
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "merge", "repository": ".", "delete_branch": false}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        gh_starting(&user, "pr merge"),
        ["pr merge 12 -R github.com/acme/app --squash"]
    );

    // Bitbucket keeps it as it always did.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_script());
    let mcp = agent(&user);
    let answer = write(&user, &mcp, json!({"action": "merge", "repository": "."}));
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        bkt_starting(&user, "pr merge"),
        [
            "pr merge 12 --context cloud --workspace acme --repo app --strategy squash \
          --close-source=false"
        ]
    );
}

#[test]
fn merge_never_deletes_a_branch_the_workspace_resumed_or_another_workspace_is_on() {
    let merge = json!({"action": "merge", "repository": ".", "delete_branch": true});

    // A branch that existed before the workspace was made is the user's.
    let user = User::with_fake_agent().with_fake_gh();
    resumed(&user, "git@github.com:acme/app.git", GITHUB);
    user.gh_script(github_pulls());
    let mcp = agent(&user);
    let answer = write(&user, &mcp, merge.clone());
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        gh_starting(&user, "pr merge"),
        ["pr merge 12 -R github.com/acme/app --squash"]
    );
    assert!(
        answer
            .text
            .contains("its branch app/login was left: it existed before the workspace"),
        "{}",
        answer.text
    );

    // So is one another workspace is on, whatever the project or the call says.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "delete_branch_on_merge = true", "");
    another_workspace_on_the_branch(&user);
    user.gh_script(github_pulls());
    let mcp = agent(&user);
    let answer = write(&user, &mcp, merge.clone());
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        gh_starting(&user, "pr merge"),
        ["pr merge 12 -R github.com/acme/app --squash"]
    );
    assert!(
        answer
            .text
            .contains("its branch app/login was left: the workspace other is on it"),
        "{}",
        answer.text
    );

    // Bitbucket says it to `bkt`, which closes the source branch unless told not to.
    let user = User::with_fake_agent().with_fake_bkt();
    resumed(&user, "git@bitbucket.org:acme/app.git", BITBUCKET);
    user.bkt_script(cloud_script());
    let mcp = agent(&user);
    let answer = write(&user, &mcp, merge.clone());
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        bkt_starting(&user, "pr merge"),
        [
            "pr merge 12 --context cloud --workspace acme --repo app --strategy squash \
             --close-source=false"
        ]
    );
    assert!(
        answer
            .text
            .contains("its branch app/login was left: it existed before the workspace"),
        "{}",
        answer.text
    );

    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "delete_branch_on_merge = true", "");
    another_workspace_on_the_branch(&user);
    user.bkt_script(cloud_script());
    let mcp = agent(&user);
    let answer = write(&user, &mcp, merge);
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        bkt_starting(&user, "pr merge"),
        [
            "pr merge 12 --context cloud --workspace acme --repo app --strategy squash \
             --close-source=false"
        ]
    );
    assert!(
        answer
            .text
            .contains("its branch app/login was left: the workspace other is on it"),
        "{}",
        answer.text
    );
}

#[test]
fn merge_says_a_github_repository_deletes_the_branch_flottille_left() {
    let user = User::with_fake_agent().with_fake_gh();
    resumed(&user, "git@github.com:acme/app.git", GITHUB);
    let mut script = github_pulls();
    script["delete_head_branches"] = json!({"acme/app": true});
    user.gh_script(script);
    let mcp = agent(&user);

    let answer = write(
        &user,
        &mcp,
        json!({"action": "merge", "repository": ".", "delete_branch": true}),
    );

    assert!(!answer.error, "{}", answer.text);
    // Flottille asked `gh` to leave it; it cannot stop the repository's own setting.
    assert_eq!(
        gh_starting(&user, "pr merge"),
        ["pr merge 12 -R github.com/acme/app --squash"]
    );
    assert!(
        answer.text.contains(
            "the repository's own setting deletes head branches: GitHub deletes app/login"
        ),
        "{}",
        answer.text
    );
    assert!(!answer.text.contains("was left"), "{}", answer.text);
}

#[test]
fn the_merge_card_names_the_deletion_in_the_workspace_s_only_repository() {
    // `api` deletes on merge, the workspace takes `api` only: no repository needs naming.
    let user = User::with_fake_agent().with_fake_gh();
    api_and_web(&user, "delete_branch_on_merge = true");
    user.gh_script(github_pulls_in("acme/api"));
    let mcp = agent(&user);

    let card = says(&user, held(&mcp.call("forge", json!({"action": "merge"}))));
    assert!(
        card.iter()
            .any(|said| said.contains("Delete the branch after merging")),
        "{card:?}"
    );

    let answer = write(&user, &mcp, json!({"action": "merge"}));
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        gh_starting(&user, "pr merge"),
        ["pr merge 12 -R github.com/acme/api --squash --delete-branch"]
    );
}

#[test]
fn the_merge_card_names_the_deletion_a_create_asked_for() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    user.gh_script(github_pulls());
    let mcp = agent(&user);
    let created = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Login",
            "delete_branch_on_merge": true}),
    );
    assert!(!created.error, "{}", created.text);

    let card = says(
        &user,
        held(&mcp.call("forge", json!({"action": "merge", "repository": "."}))),
    );

    assert!(
        card.contains(
            &"It deletes the source branch on the forge after the merge if the pull request \
              asked for it when it was opened"
                .to_owned()
        ),
        "{card:?}"
    );
}

#[test]
fn the_cards_do_not_say_more_than_will_happen() {
    // A merge that leaves a resumed branch does not say it deletes it.
    let user = User::with_fake_agent().with_fake_gh();
    resumed(&user, "git@github.com:acme/app.git", GITHUB);
    user.gh_script(github_pulls());
    let mcp = agent(&user);
    let card = says(
        &user,
        held(&mcp.call(
            "forge",
            json!({"action": "merge", "repository": ".", "delete_branch": true}),
        )),
    );
    assert!(
        !card
            .iter()
            .any(|said| said.starts_with("It deletes the source branch")),
        "{card:?}"
    );
    assert!(
        card.contains(
            &"It asks to delete the source branch, but the merge leaves it: it existed before \
              the workspace"
                .to_owned()
        ),
        "{card:?}"
    );

    // On GitHub only a merge by Flottille deletes the branch a create asked to delete.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    user.gh_script(github_pulls());
    let mcp = agent(&user);
    let card = says(
        &user,
        held(&mcp.call(
            "forge",
            json!({"action": "create", "repository": ".", "title": "Login",
                "delete_branch_on_merge": true}),
        )),
    );
    assert!(
        card.contains(
            &"Flottille deletes the branch when it merges the pull request (GitHub has no such \
              flag: a merge by anyone else leaves it)"
                .to_owned()
        ),
        "{card:?}"
    );
}

// edit

#[test]
fn a_draft_is_marked_ready() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    user.gh_script(github_pulls());
    let mcp = agent(&user);

    let ready = json!({"action": "edit", "number": 12, "draft": false});
    let card = says(&user, held(&mcp.call("forge", ready.clone())));
    assert!(
        card.contains(&"It marks it ready for review".to_owned()),
        "{card:?}"
    );
    let answer = write(&user, &mcp, ready);
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("Pull request #12 of acme/app was changed."),
        "{}",
        answer.text
    );
    // Only the readiness: `gh pr edit` was not asked for nothing.
    assert_eq!(
        gh_starting(&user, "pr ready"),
        ["pr ready 12 -R github.com/acme/app"]
    );
    assert!(gh_starting(&user, "pr edit").is_empty());

    // And back to a draft.
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "draft": true}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        gh_starting(&user, "pr ready")[1],
        "pr ready 12 -R github.com/acme/app --undo"
    );

    // Bitbucket publishes it.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_script());
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "draft": false}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        bkt_starting(&user, "pr publish"),
        ["pr publish 12 --context cloud --workspace acme --repo app"]
    );
}

#[test]
fn reviewers_are_added_and_removed() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    user.gh_script(github_pulls());
    let mcp = agent(&user);

    let edit = json!({"action": "edit", "number": 12, "title": "feat: login",
        "reviewers_add": ["carol", "dave"], "reviewers_remove": ["alice"]});
    let card = says(&user, held(&mcp.call("forge", edit.clone())));
    for said in [
        "It adds the reviewers: carol, dave",
        "It removes the reviewers: alice",
    ] {
        assert!(card.contains(&said.to_owned()), "{said}: {card:?}");
    }
    let answer = write(&user, &mcp, edit);
    assert!(!answer.error, "{}", answer.text);
    // One call for everything `gh pr edit` takes.
    assert_eq!(
        gh_starting(&user, "pr edit"),
        [
            "pr edit 12 -R github.com/acme/app --title feat: login --add-reviewer carol \
          --add-reviewer dave --remove-reviewer alice"
        ]
    );

    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_script());
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "reviewers_add": ["carol"],
            "reviewers_remove": ["alice"]}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        bkt_starting(&user, "pr edit"),
        [
            "pr edit 12 --context cloud --workspace acme --repo app --reviewer carol \
          --remove-reviewer alice"
        ]
    );
}

#[test]
fn labels_are_added_and_removed_on_github() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    user.gh_script(github_pulls());
    let mcp = agent(&user);

    let edit = json!({"action": "edit", "number": 12, "labels_add": ["bug", "good first issue"],
        "labels_remove": ["wip"]});
    let card = says(&user, held(&mcp.call("forge", edit.clone())));
    for said in [
        "It adds the labels: bug, good first issue",
        "It removes the labels: wip",
    ] {
        assert!(card.contains(&said.to_owned()), "{said}: {card:?}");
    }
    let answer = write(&user, &mcp, edit);
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        gh_starting(&user, "pr edit"),
        [
            "pr edit 12 -R github.com/acme/app --add-label bug --add-label good first issue \
          --remove-label wip"
        ]
    );
}

#[test]
fn the_base_is_changed_and_an_unknown_base_refused() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    let mut script = github_pulls();
    script["branches"] = json!({"acme/app": ["main", "release"]});
    user.gh_script(script);
    let mcp = agent(&user);

    let card = says(
        &user,
        held(&mcp.call(
            "forge",
            json!({"action": "edit", "number": 12, "base": "release"}),
        )),
    );
    assert!(
        card.contains(&"It moves it onto the base release".to_owned()),
        "{card:?}"
    );
    let moved = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "base": "release"}),
    );
    assert!(!moved.error, "{}", moved.text);
    assert_eq!(
        gh_starting(&user, "pr edit"),
        ["pr edit 12 -R github.com/acme/app --base release"]
    );

    // Not on the remote: refused before anything is edited.
    let unknown = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "base": "nowhere"}),
    );
    assert!(
        unknown
            .text
            .contains("refused: acme/app has no branch nowhere on the forge; nothing was written"),
        "{}",
        unknown.text
    );
    assert_eq!(gh_starting(&user, "pr edit").len(), 1);

    // Bitbucket Cloud moves the destination through its API.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_script());
    let mcp = agent(&user);
    let moved = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "base": "release"}),
    );
    assert!(!moved.error, "{}", moved.text);
    assert_eq!(
        bkt_starting(
            &user,
            "api /repositories/acme/app/pullrequests/12 --context cloud --method PUT"
        ),
        [
            "api /repositories/acme/app/pullrequests/12 --context cloud --method PUT --input \
          {\"destination\":{\"branch\":{\"name\":\"release\"}}}"
        ]
    );
    let unknown = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "base": "nowhere"}),
    );
    assert!(
        unknown
            .text
            .contains("refused: acme/app has no branch nowhere on the forge; nothing was written"),
        "{}",
        unknown.text
    );
}

#[test]
fn a_base_that_is_not_a_branch_name_is_refused_before_the_forge_is_asked() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    user.gh_script(github_pulls());
    let mcp = agent(&user);

    for base in [
        "x/../../../../user",
        "a..b",
        "a?b",
        "a#b",
        "a~1",
        "a^",
        "a:b",
        "a*",
        "a[b",
        "a\\b",
        "a@{1}",
        "a//b",
        "/a",
        "a/",
        "a.",
        "a.lock",
        "a\u{7f}b",
    ] {
        // Refused at once, the user is not asked; and the forge is not read for it.
        let answer = mcp.call(
            "forge",
            json!({"action": "edit", "number": 12, "base": base}),
        );
        assert!(
            answer.text.contains("refused: base:") && answer.text.contains("branch name"),
            "{base:?}: {}",
            answer.text
        );
    }
    assert!(gh_starting(&user, "api").is_empty());
    assert!(gh_starting(&user, "pr edit").is_empty());
}

#[test]
fn a_later_step_that_fails_says_what_the_earlier_ones_did() {
    // GitHub: the reviewer was asked, then `gh pr ready` failed.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    let mut script = github_pulls();
    script["step_fail"] = json!({"acme/app": {"ready": "HTTP 422: Validation Failed"}});
    user.gh_script(script);
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "reviewers_add": ["carol"], "draft": false}),
    );
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("HTTP 422"), "{}", answer.text);
    assert!(
        answer
            .text
            .contains("gh pr edit had already changed the pull request"),
        "{}",
        answer.text
    );

    // Bitbucket: the reviewer was asked, then `bkt pr publish` failed.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    let mut script = cloud_script();
    script["step_fail"] = json!({"acme/app": {"publish": "Error: 400 Bad Request"}});
    user.bkt_script(script);
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "reviewers_add": ["carol"], "draft": false}),
    );
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("400"), "{}", answer.text);
    assert!(
        answer
            .text
            .contains("bkt pr edit had already changed the pull request"),
        "{}",
        answer.text
    );

    // Nothing was done before a failure of the first step: nothing is said of it.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    let mut script = github_pulls();
    script["step_fail"] = json!({"acme/app": {"edit": "HTTP 422: Validation Failed"}});
    user.gh_script(script);
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "reviewers_add": ["carol"], "draft": false}),
    );
    assert!(answer.error, "{}", answer.text);
    assert!(!answer.text.contains("had already"), "{}", answer.text);
}

#[test]
fn an_edit_that_changes_nothing_is_refused_and_misplaced_arguments_before_the_gate() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    user.gh_script(github_pulls());
    let mcp = agent(&user);

    let nothing = mcp.call(
        "forge",
        json!({"action": "edit", "number": 12, "reviewers_add": []}),
    );
    assert!(
        nothing.text.contains(
            "refused: forge edit needs at least one of title, body, draft, reviewers_add, \
             reviewers_remove, labels_add, labels_remove or base"
        ),
        "{}",
        nothing.text
    );
    // An argument of another action is refused at once, nothing held.
    for (args, said) in [
        (
            json!({"action": "create", "title": "T", "reviewers_add": ["a"]}),
            "refused: forge create takes no reviewers_add: reviewers_add is for edit",
        ),
        (
            json!({"action": "edit", "number": 12, "title": "T", "reviewers": ["a"]}),
            "refused: forge edit takes no reviewers: reviewers is for create",
        ),
        (
            json!({"action": "merge", "labels": ["a"]}),
            "refused: forge merge takes no labels: labels is for create",
        ),
        (
            json!({"action": "edit", "number": 12, "title": "T", "delete_branch_on_merge": true}),
            "refused: forge edit takes no delete_branch_on_merge: delete_branch_on_merge is for \
             create",
        ),
        (
            json!({"action": "edit", "number": 12, "title": "T", "delete_branch": true}),
            "refused: forge edit takes no delete_branch: delete_branch is for close and merge",
        ),
        (
            json!({"action": "merge", "draft": true}),
            "refused: forge merge takes no draft: draft is for create and edit",
        ),
    ] {
        let answer = mcp.call("forge", args.clone());
        assert!(answer.text.contains(said), "{args}: {}", answer.text);
    }
    assert!(gh_starting(&user, "pr edit").is_empty());
}

#[test]
fn an_edit_of_a_pull_request_that_is_not_open_changes_nothing() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    let mut script = github_pulls();
    script["pulls"]["acme/app"]["app/login"]["state"] = json!("MERGED");
    user.gh_script(script);
    let mcp = agent(&user);

    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "draft": false, "labels_add": ["bug"]}),
    );

    assert!(
        answer
            .text
            .contains("is merged, not open; nothing was written"),
        "{}",
        answer.text
    );
    assert!(gh_starting(&user, "pr edit").is_empty());
    assert!(gh_starting(&user, "pr ready").is_empty());
}

// A person is named the way the agent knows them, and found (#795, `docs/tools.md`, "People").
// Every person here is invented.

const JANE_UUID: &str = "{11111111-aaaa-4aaa-8aaa-000000000001}";
const BOB_UUID: &str = "{22222222-bbbb-4bbb-8bbb-000000000002}";
const CAROL_UUID: &str = "{33333333-cccc-4ccc-8ccc-000000000003}";

/// A user of Bitbucket Cloud as its API gives one.
fn cloud_user(name: &str, nickname: &str, uuid: &str, account: &str) -> Value {
    json!({"display_name": name, "nickname": nickname, "uuid": uuid, "account_id": account,
        "type": "user"})
}

/// Bitbucket Cloud's `acme/app`, whose workspace has Jane Doe and Bob Roe as members and Carol
/// Poe as the repository's effective default reviewer; Bob Roe wrote a pull request.
fn cloud_people() -> Value {
    let mut script = cloud_script();
    let jane = cloud_user("Jane Doe", "jdoe", JANE_UUID, "557058:11111111-aaaa");
    let bob = cloud_user("Bob Roe", "broe", BOB_UUID, "557058:22222222-bbbb");
    let carol = cloud_user("Carol Poe", "cpoe", CAROL_UUID, "557058:33333333-cccc");
    script["pulls"]["acme/app"][0]["author"] = bob.clone();
    script["api"]["/workspaces/acme/members"] = json!({"values": [
        {"type": "workspace_membership", "user": jane},
        {"type": "workspace_membership", "user": bob}
    ]});
    script["api"]["/repositories/acme/app/default-reviewers"] = json!({"values": [carol.clone()]});
    script["api"]["/repositories/acme/app/effective-default-reviewers"] =
        json!({"values": [{"reviewer_type": "repository", "user": carol}]});
    script
}

/// A project `app` whose one repository is `APP/api` on a Data Center host, its workspace `login`
/// pushed, as `on_bitbucket` does for Cloud.
fn on_data_center(user: &User) {
    project(
        user,
        "ssh://git@bitbucket.example.com:7999/APP/api.git",
        "{ kind = \"bitbucket-data-center\", host = \"bitbucket.example.com\", repository = \
         \"APP/api\" }",
        "",
        "",
    );
}

/// Data Center's `APP/api`: its pull request #12, Jane Doe and Bob Roe with access to the
/// repository (read through its permissions, which an administrator may).
fn data_center_people() -> Value {
    let repository = json!({"slug": "api", "project": {"key": "APP"}});
    let who = |name: &str, login: &str, mail: &str| json!({"name": login, "slug": login, "displayName": name, "emailAddress": mail});
    json!({"created": 12,
    "contexts": [{"name": "work", "host": "bitbucket.example.com:7990", "active": true}],
    "pulls": {"APP/api": [{"id": 12, "title": "Login", "state": "OPEN",
        "author": {"user": who("Bob Roe", "broe", "bob@example.org")},
        "fromRef": {"displayId": "app/login", "latestCommit": "abc", "repository": repository},
        "toRef": {"displayId": "main", "repository": repository},
        "participants": [{"user": who("Bob Roe", "broe", "bob@example.org"),
            "role": "AUTHOR", "status": "UNAPPROVED", "approved": false}],
        "links": {"self": [{"href": "https://bitbucket.example.com/projects/APP/repos/api/pull-requests/12"}]}}]},
    "checks": {"APP/api": {"12": [{"state": "SUCCESSFUL", "name": "build"}]}},
    "api": {
        "/rest/api/1.0/projects/APP/repos/api/pull-requests/12": {"id": 12, "state": "OPEN"},
        "/rest/api/1.0/projects/APP/repos/api/permissions/users": {"values": [
            {"user": who("Jane Doe", "jdoe", "jane@example.org"), "permission": "REPO_WRITE"},
            {"user": who("Bob Roe", "broe", "bob@example.org"), "permission": "REPO_READ"}
        ], "isLastPage": true}
    }})
}

/// GitHub's `acme/app`: Jane Doe, Bob Roe and Carol Poe can be assigned, Bob Roe wrote a pull
/// request (and so `gh` says his name), and Jane Doe has not set a name.
fn github_people() -> Value {
    let mut script = github_pulls();
    script["pulls"]["acme/app"]["app/login"]["author"] =
        json!({"login": "broe", "name": "Bob Roe"});
    script["assignees"] = json!({"acme/app": [
        {"login": "jdoe"}, {"login": "broe"}, {"login": "cpoe"}
    ]});
    script["collaborators"] = json!({"acme/app": [{"login": "jdoe"}]});
    script
}

#[test]
fn a_reviewer_named_by_display_name_is_resolved_and_added() {
    // Bitbucket Cloud: the member Jane Doe is sent by her UUID, which `bkt` takes for `--reviewer`
    // and `--remove-reviewer` alike, and the answer says who was added.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_people());
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "reviewers_add": ["Jane Doe", "Carol Poe"],
            "reviewers_remove": ["Bob  ROE"]}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("added Jane Doe (jdoe), Carol Poe (cpoe); removed Bob Roe (broe)"),
        "{}",
        answer.text
    );
    assert_eq!(
        bkt_starting(&user, "pr edit"),
        [format!(
            "pr edit 12 --context cloud --workspace acme --repo app --reviewer {JANE_UUID} \
             --reviewer {CAROL_UUID} --remove-reviewer {BOB_UUID}"
        )]
    );

    // `create` takes them the same way, beside the project's own.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(
        &user,
        "",
        "[pull_requests]\nreviewers = [\"project-reviewer\"]\n",
    );
    user.bkt_script(cloud_people());
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Login", "reviewers": ["jdoe"]}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("added Jane Doe (jdoe)"),
        "{}",
        answer.text
    );
    let created = bkt_starting(&user, "pr create");
    assert!(
        created[0].ends_with(&format!(
            "--reviewer project-reviewer --reviewer {JANE_UUID}"
        )),
        "{created:?}"
    );

    // Data Center: the user's login, found by display name.
    let user = User::with_fake_agent().with_fake_bkt();
    on_data_center(&user);
    user.bkt_script(data_center_people());
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "reviewers_add": ["Jane Doe"]}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("added Jane Doe (jdoe)"),
        "{}",
        answer.text
    );
    assert_eq!(
        bkt_starting(&user, "pr edit"),
        ["pr edit 12 --context work --project APP --repo api --reviewer jdoe"]
    );

    // GitHub: Bob Roe is known by the name `gh` says on his pull request, found by it.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    user.gh_script(github_people());
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "reviewers_add": ["Bob Roe"]}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("added Bob Roe (broe)"),
        "{}",
        answer.text
    );
    assert_eq!(
        gh_starting(&user, "pr edit"),
        ["pr edit 12 -R github.com/acme/app --add-reviewer broe"]
    );
    let answer = write(
        &user,
        &mcp,
        json!({"action": "create", "repository": ".", "title": "Login", "reviewers": ["bob roe"]}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(
        gh_starting(&user, "pr create")[0].ends_with("--reviewer broe"),
        "{:?}",
        gh_starting(&user, "pr create")
    );
}

#[test]
fn a_partial_name_that_is_one_person_is_resolved_and_said() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_people());
    let mcp = agent(&user);

    // `jane` and `doe` are each a word of one display name only.
    for given in ["jane", "DOE"] {
        let answer = write(
            &user,
            &mcp,
            json!({"action": "edit", "number": 12, "reviewers_add": [given]}),
        );
        assert!(!answer.error, "{given}: {}", answer.text);
        assert!(
            answer.text.contains("added Jane Doe (jdoe)"),
            "{given}: {}",
            answer.text
        );
    }
    let edits = bkt_starting(&user, "pr edit");
    assert_eq!(edits.len(), 2, "{edits:?}");
    for edit in edits {
        assert!(edit.ends_with(&format!("--reviewer {JANE_UUID}")), "{edit}");
    }
}

#[test]
fn a_display_name_shared_by_two_people_is_refused_listing_them() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    let mut script = cloud_people();
    script["api"]["/workspaces/acme/members"]["values"]
        .as_array_mut()
        .unwrap()
        .push(json!({"user": cloud_user("Jane Roe", "jroe", "{44444444-dddd-4ddd-8ddd-000000000004}", "")}));
    user.bkt_script(script);
    let mcp = agent(&user);

    // The card says what was asked; the refusal comes once the user allowed it, and nothing is sent.
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "reviewers_add": ["jane"]}),
    );
    assert!(answer.error, "{}", answer.text);
    for said in [
        "refused: reviewers_add: \"jane\" matches 2 people",
        "Jane Doe (jdoe), Jane Roe (jroe)",
        "nothing was written",
    ] {
        assert!(answer.text.contains(said), "{said}: {}", answer.text);
    }
    assert!(bkt_starting(&user, "pr edit").is_empty());
}

#[test]
fn a_name_nobody_has_is_refused_saying_where_it_looked() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_people());
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "reviewers_add": ["Zed Nobody"]}),
    );
    assert!(answer.error, "{}", answer.text);
    for said in [
        "refused: reviewers_add: \"Zed Nobody\" matches nobody in acme/app: the members of the \
         workspace acme, its default reviewers and the people on its pull requests",
        "nothing was written",
    ] {
        assert!(answer.text.contains(said), "{said}: {}", answer.text);
    }
    assert!(bkt_starting(&user, "pr edit").is_empty());

    // A forge whose people cannot be listed takes a name of one word as it is given, and refuses a
    // display name saying why.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_script());
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "reviewers_add": ["Jane Doe"]}),
    );
    assert!(answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("\"Jane Doe\" is a name with spaces, which bkt takes for nobody"),
        "{}",
        answer.text
    );
}

#[test]
fn forge_people_lists_who_can_review_with_their_identifiers() {
    // Cloud: the people seen on the pull requests first (Bob Roe wrote one), then the members and
    // the default reviewers, each once.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_people());
    let mcp = agent(&user);
    let answer = mcp.call("forge", json!({"action": "people"}));
    assert!(!answer.error, "{}", answer.text);
    let listed: Vec<&str> = answer
        .text
        .lines()
        .filter(|l| l.starts_with("- "))
        .collect();
    assert_eq!(
        listed,
        [
            "- Bob Roe (broe)",
            "- Jane Doe (jdoe)",
            "- Carol Poe (cpoe)"
        ],
        "{}",
        answer.text
    );

    // Data Center: the users with access, by login.
    let user = User::with_fake_agent().with_fake_bkt();
    on_data_center(&user);
    user.bkt_script(data_center_people());
    let mcp = agent(&user);
    let answer = mcp.call("forge", json!({"action": "people"}));
    assert!(!answer.error, "{}", answer.text);
    let listed: Vec<&str> = answer
        .text
        .lines()
        .filter(|l| l.starts_with("- "))
        .collect();
    assert_eq!(
        listed,
        ["- Bob Roe (broe)", "- Jane Doe (jdoe)"],
        "{}",
        answer.text
    );

    // GitHub: assignable users and collaborators; the name is the one `gh` says on a pull request.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    user.gh_script(github_people());
    let mcp = agent(&user);
    let answer = mcp.call("forge", json!({"action": "people"}));
    assert!(!answer.error, "{}", answer.text);
    let listed: Vec<&str> = answer
        .text
        .lines()
        .filter(|l| l.starts_with("- "))
        .collect();
    assert_eq!(
        listed,
        ["- Bob Roe (broe)", "- jdoe", "- cpoe"],
        "{}",
        answer.text
    );

    // A forge that cannot list them says so.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    user.gh_script(github_pulls());
    let mcp = agent(&user);
    let answer = mcp.call("forge", json!({"action": "people"}));
    assert!(
        answer.text.contains("its people cannot be listed"),
        "{}",
        answer.text
    );
}

#[test]
fn forge_people_with_a_query_narrows_the_list() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_people());
    let mcp = agent(&user);
    for (query, expected) in [
        ("poe", vec!["- Carol Poe (cpoe)"]),
        ("JANE d", vec!["- Jane Doe (jdoe)"]),
        ("broe", vec!["- Bob Roe (broe)"]),
        ("nobody", vec![]),
    ] {
        let answer = mcp.call("forge", json!({"action": "people", "query": query}));
        assert!(!answer.error, "{}", answer.text);
        let listed: Vec<&str> = answer
            .text
            .lines()
            .filter(|l| l.starts_with("- "))
            .collect();
        assert_eq!(listed, expected, "{query}: {}", answer.text);
    }
    // A query is for `people` alone.
    let answer = mcp.call(
        "forge",
        json!({"action": "edit", "number": 12, "title": "T", "query": "x"}),
    );
    assert!(
        answer.text.contains("refused: forge edit takes no query"),
        "{}",
        answer.text
    );
}

// A name is only a part of one against a list that may be incomplete (#795, round 2): the lists
// are cut, and the card shows only the agent's words.

#[test]
fn a_partial_name_is_refused_against_a_list_that_is_cut() {
    // Bitbucket Cloud: the members are read up to 200, and the workspace has more. `jane` is one
    // person among the 200 read, but another Jane may be among those not read.
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    let mut script = cloud_people();
    let members = script["api"]["/workspaces/acme/members"]["values"]
        .as_array_mut()
        .unwrap();
    for n in 0..210 {
        let (uuid, name, nick) = (
            format!("{{99999999-eeee-4eee-8eee-{n:012}}}"),
            format!("Filler {n}"),
            format!("filler{n}"),
        );
        members.push(json!({"user": cloud_user(&name, &nick, &uuid, "")}));
    }
    user.bkt_script(script);
    let mcp = agent(&user);

    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "reviewers_add": ["jane"]}),
    );
    assert!(answer.error, "{}", answer.text);
    for said in [
        "refused: reviewers_add: \"jane\" is a part of a name",
        "did you mean Jane Doe (jdoe)?",
        "name them whole",
        "nothing was written",
    ] {
        assert!(answer.text.contains(said), "{said}: {}", answer.text);
    }
    assert!(bkt_starting(&user, "pr edit").is_empty());

    // The same person named whole, by display name or by nickname, is resolved.
    for given in ["Jane Doe", "jdoe"] {
        let answer = write(
            &user,
            &mcp,
            json!({"action": "edit", "number": 12, "reviewers_add": [given]}),
        );
        assert!(!answer.error, "{given}: {}", answer.text);
        assert!(
            answer.text.contains("added Jane Doe (jdoe)"),
            "{given}: {}",
            answer.text
        );
    }
}

#[test]
fn a_partial_name_is_refused_against_data_center_s_direct_grants() {
    // Data Center's `permissions/users` holds the direct grants only: the members of a group are
    // not in it.
    let user = User::with_fake_agent().with_fake_bkt();
    on_data_center(&user);
    user.bkt_script(data_center_people());
    let mcp = agent(&user);

    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "reviewers_add": ["jane"]}),
    );
    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("did you mean Jane Doe (jdoe)?"),
        "{}",
        answer.text
    );
    assert!(bkt_starting(&user, "pr edit").is_empty());

    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "reviewers_add": ["Jane Doe"]}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("added Jane Doe (jdoe)"),
        "{}",
        answer.text
    );
}

#[test]
fn data_center_people_seen_on_a_pull_request_are_its_author_reviewers_and_participants() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_data_center(&user);
    let mut script = data_center_people();
    let who = |name: &str, login: &str| json!({"name": login, "slug": login, "displayName": name});
    script["pulls"]["APP/api"][0]["author"] = json!({"user": who("Ann Author", "aauthor")});
    script["pulls"]["APP/api"][0]["reviewers"] =
        json!([{"user": who("Rex Reviewer", "rreviewer"), "approved": false}]);
    script["pulls"]["APP/api"][0]["participants"] =
        json!([{"user": who("Pat Participant", "ppart"), "role": "PARTICIPANT"}]);
    // The repository's own list cannot be read: only what the pull requests show is left.
    script["api"]
        .as_object_mut()
        .unwrap()
        .remove("/rest/api/1.0/projects/APP/repos/api/permissions/users");
    user.bkt_script(script);
    let mcp = agent(&user);
    let answer = mcp.call("forge", json!({"action": "people"}));
    for said in [
        "- Ann Author (aauthor)",
        "- Rex Reviewer (rreviewer)",
        "- Pat Participant (ppart)",
    ] {
        assert!(answer.text.contains(said), "{said}: {}", answer.text);
    }
}

#[test]
fn data_center_users_with_access_are_asked_with_the_documented_permission_filter() {
    // Not an administrator: the repository's grants cannot be read, so the users who may read it
    // are asked as Atlassian's REST reference gives the filter.
    let user = User::with_fake_agent().with_fake_bkt();
    on_data_center(&user);
    let mut script = data_center_people();
    script["api"]
        .as_object_mut()
        .unwrap()
        .remove("/rest/api/1.0/projects/APP/repos/api/permissions/users");
    script["api"]["/rest/api/1.0/users"] = json!({"values": [
        {"name": "jdoe", "slug": "jdoe", "displayName": "Jane Doe"}], "isLastPage": true});
    user.bkt_script(script);
    let mcp = agent(&user);
    let answer = mcp.call("forge", json!({"action": "people"}));
    assert!(answer.text.contains("- Jane Doe (jdoe)"), "{}", answer.text);
    let asked = bkt(&user).join("\n");
    for said in [
        "permission.1=REPO_READ",
        "permission.1.projectKey=APP",
        "permission.1.repositorySlug=api",
    ] {
        assert!(asked.contains(said), "{said}: {asked}");
    }
}

#[test]
fn a_github_user_list_is_read_past_its_first_page() {
    // 150 assignable users: the last is on the second page. Bob Roe, seen on a pull request, has
    // a display name; the lists are whole, so a part of his name is enough.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    let mut script = github_people();
    let mut users: Vec<Value> = (0..150)
        .map(|n| json!({"login": format!("user{n:03}")}))
        .collect();
    users.push(json!({"login": "jdoe"}));
    script["assignees"]["acme/app"] = Value::from(users);
    user.gh_script(script);
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "reviewers_add": ["USER149", "bob"]}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("added user149, Bob Roe (broe)"),
        "{}",
        answer.text
    );

    // A list that does not end (more pages than are read) only takes a name whole.
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    let mut script = github_people();
    script["assignees"]["acme/app"] = Value::from(
        (0..600)
            .map(|n| json!({"login": format!("user{n:03}")}))
            .chain([json!({"login": "broe"})])
            .collect::<Vec<_>>(),
    );
    user.gh_script(script);
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "reviewers_add": ["bob"]}),
    );
    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("did you mean Bob Roe (broe)?"),
        "{}",
        answer.text
    );
}

// After a change that may start checks, the answer says what the forge shows (#1045,
// `docs/tools.md`, "The forge"): the checks that started since it, or that none did. The wait
// before the read is `FLOTTILLE_CHECKS_WAIT_MS`, none in these tests.

/// A running check run of GitHub's rollup.
fn running_check(name: &str) -> Value {
    json!({"__typename": "CheckRun", "name": name, "status": "IN_PROGRESS", "conclusion": "",
        "startedAt": "2030-01-01T00:00:10Z"})
}

#[test]
fn an_edit_says_no_check_started() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    // The repository's workflows ignore a title edit: nothing new in the rollup, where a check of
    // the old head, already passing, shows.
    user.gh_script(github_pulls());
    let mcp = agent(&user);

    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "title": "feat: login"}),
    );

    assert!(!answer.error, "{}", answer.text);
    for said in [
        "Pull request #12 of acme/app was changed.",
        "No check started since the change",
        "do not wait for one",
    ] {
        assert!(answer.text.contains(said), "{said:?} in {}", answer.text);
    }
    assert!(!answer.text.contains("Checks started"), "{}", answer.text);
}

#[test]
fn an_edit_says_the_checks_that_started() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    let mut script = github_pulls();
    script["edit_starts"] = json!({"acme/app": {"12": [running_check("test")]}});
    user.gh_script(script);
    let mcp = agent(&user);

    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "base": "main", "title": "feat: login"}),
    );

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("Checks started since the change: test (running)."),
        "{}",
        answer.text
    );
    // `build` passed for the old head: it did not start since.
    assert!(!answer.text.contains("build"), "{}", answer.text);
    assert!(!answer.text.contains("No check started"), "{}", answer.text);
}

#[test]
fn an_edit_on_bitbucket_says_whether_checks_started() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_script());
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "title": "feat: login"}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("No check started since the change"),
        "{}",
        answer.text
    );

    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    let mut script = cloud_script();
    script["edit_starts"] =
        json!({"acme/app": {"12": [{"state": "INPROGRESS", "name": "deploy"}]}});
    user.bkt_script(script);
    let mcp = agent(&user);
    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "title": "feat: login"}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("Checks started since the change: deploy (running)."),
        "{}",
        answer.text
    );
}

#[test]
fn a_reopen_says_the_checks_that_started_or_that_none_did() {
    let closed = |starts: Value| {
        let user = User::with_fake_agent().with_fake_gh();
        on_github(&user, "", "");
        let mut script = github_pulls();
        script["pulls"]["acme/app"]["app/login"]["state"] = json!("CLOSED");
        script["edit_starts"] = starts;
        user.gh_script(script);
        let mcp = agent(&user);
        write(&user, &mcp, json!({"action": "reopen", "number": 12}))
    };

    let none = closed(json!({}));
    assert!(none.text.contains("was reopened"), "{}", none.text);
    assert!(
        none.text.contains("No check started since the change"),
        "{}",
        none.text
    );

    let started = closed(json!({"acme/app": {"12": [running_check("test")]}}));
    assert!(
        started
            .text
            .contains("Checks started since the change: test (running)."),
        "{}",
        started.text
    );
}

#[test]
fn a_change_whose_checks_cannot_be_read_says_so_and_is_still_done() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    let mut script = github_pulls();
    // The state is read before the change, then the checks: the second read fails.
    script["view_fail_after_write"] = json!({"acme/app": "HTTP 502: Bad Gateway"});
    user.gh_script(script);
    let mcp = agent(&user);

    let answer = write(
        &user,
        &mcp,
        json!({"action": "edit", "number": 12, "title": "feat: login"}),
    );

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("Pull request #12 of acme/app was changed."),
        "{}",
        answer.text
    );
    assert!(
        answer
            .text
            .contains("Whether checks started could not be read"),
        "{}",
        answer.text
    );
}

/// The value each call starting with `start` gave the flag `flag`, as the program received it.
fn sent(received: Vec<Value>, start: &str, flag: &str) -> Vec<String> {
    received
        .iter()
        .map(|call| {
            let args: Vec<&str> = call["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap())
                .collect();
            (args.join(" "), args)
        })
        .filter(|(joined, _)| joined.starts_with(start))
        .filter_map(|(_, args)| {
            let at = args.iter().position(|a| *a == flag)?;
            Some(args[at + 1].to_owned())
        })
        .collect()
}

/// A list right after a paragraph line, as GitHub renders it (#1908).
const GLUED: &str = "Changes:\n- a\n- b";

#[test]
fn a_description_sent_to_bitbucket_gets_a_blank_line_before_its_list() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_script());
    let mcp = agent(&user);

    let create = json!({"action": "create", "repository": ".", "title": "Login", "body": GLUED});
    let edit = json!({"action": "edit", "number": 12, "body": "Steps:\n1. build\n2. test"});
    let comment = json!({"action": "comment", "number": 12, "body": GLUED});
    for args in [create, edit, comment] {
        let answer = write(&user, &mcp, args);
        assert!(!answer.error, "{}", answer.text);
    }

    let received = || user.bkt_received();
    assert_eq!(
        sent(received(), "pr create", "--description"),
        ["Changes:\n\n- a\n- b"]
    );
    assert_eq!(
        sent(received(), "pr edit", "--description"),
        ["Steps:\n\n1. build\n2. test"]
    );
    assert_eq!(
        sent(received(), "pr comment", "--text"),
        ["Changes:\n\n- a\n- b"]
    );
}

#[test]
fn a_description_sent_to_github_is_unchanged() {
    let user = User::with_fake_agent().with_fake_gh();
    on_github(&user, "", "");
    user.gh_script(github_pulls());
    let mcp = agent(&user);

    let create = json!({"action": "create", "repository": ".", "title": "Login", "body": GLUED});
    let comment = json!({"action": "comment", "number": 12, "body": GLUED});
    for args in [create, comment] {
        let answer = write(&user, &mcp, args);
        assert!(!answer.error, "{}", answer.text);
    }

    assert_eq!(sent(user.gh_received(), "pr create", "--body"), [GLUED]);
    assert_eq!(sent(user.gh_received(), "pr comment", "--body"), [GLUED]);
}

#[test]
fn a_list_in_a_code_block_or_already_separated_is_untouched_on_bitbucket() {
    let user = User::with_fake_agent().with_fake_bkt();
    on_bitbucket(&user, "", "");
    user.bkt_script(cloud_script());
    let mcp = agent(&user);

    let untouched = "Changes:\n\n- a\n- b\n\n```\nOutput:\n- not a list\n```\nRun `cargo\n- test`.";
    let answer = write(
        &user,
        &mcp,
        json!({"action": "comment", "number": 12, "body": untouched}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        sent(user.bkt_received(), "pr comment", "--text"),
        [untouched]
    );
}

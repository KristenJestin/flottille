//! The scenarios of the forges (`docs/forges.md`): a workspace's pull requests and checks, read
//! through a fake `gh` (`crates/flottille-fake-gh`) on the daemon's `PATH`, in throwaway
//! repositories whose `origin` looks like GitHub's. No test ever calls GitHub.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// What Flottille ends every comment and body it posts for an agent with (`docs/forges.md`).
const MARKER: &str = "<!-- flottille -->";

/// A project `app` of three repositories, `api` and `web` on GitHub (over SSH and over HTTPS) and
/// `lib` on another host, and its ready workspace `login` on the branch `app/login`. Each
/// repository is pushed to a bare remote of its own first, so that the workspace's fetch works;
/// its `origin` then says where the forge is.
fn fixture(user: &User) -> PathBuf {
    fixture_at(
        user,
        &[
            ("api", "git@github.com:acme/api.git"),
            ("web", "https://github.com/acme/web.git"),
            ("lib", "https://git.example.com/acme/lib.git"),
        ],
    )
}

/// The same project and workspace, each repository's `origin` set to the URL given.
fn fixture_at(user: &User, urls: &[(&str, &str)]) -> PathBuf {
    let folder = user.path("work/app");
    for repository in ["api", "web", "lib"] {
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
    }
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login"}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    for (repository, url) in urls {
        user.git(
            &folder.join(repository),
            &["remote", "set-url", "origin", url],
        );
    }
    declare_proposed(user);
    folder
}

/// What `lib` and every repository whose forge is not declared says.
const NO_FORGE: &str = "no forge set for this repository: choose it in the project's Settings \
    (the window), or write its `forge` in the project's file; Flottille never guesses it";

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

/// What `gh pr view --json` answers for a pull request of `acme/api`.
fn pull(number: u64, title: &str) -> Value {
    json!({
        "number": number,
        "title": title,
        "state": "OPEN",
        "isDraft": false,
        "baseRefName": "main",
        "url": format!("https://github.com/acme/api/pull/{number}"),
        "reviewDecision": "CHANGES_REQUESTED",
        "statusCheckRollup": [
            {"__typename": "CheckRun", "name": "build", "status": "COMPLETED", "conclusion": "SUCCESS"},
            {"__typename": "CheckRun", "name": "lint", "status": "IN_PROGRESS", "conclusion": ""}
        ],
        "comments": [{"author": {"login": "alice"}, "body": "Looks good to me"}],
        "reviews": [{"author": {"login": "bob"}, "state": "CHANGES_REQUESTED", "body": "Rename the form"}]
    })
}

/// The fake `gh`'s script: the pull request of `app/login` in `acme/api`, none in `acme/web`.
fn one_pull_request(user: &User, pull: Value) {
    user.gh_script(json!({"pulls": {"acme/api": {"app/login": pull}}}));
}

fn forge(user: &User) -> Value {
    user.call(
        "workspace.forge",
        json!({"project": "app", "name": "login"}),
    )
    .unwrap()
}

fn repository<'a>(forge: &'a Value, path: &str) -> &'a Value {
    forge["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["path"] == path)
        .unwrap_or_else(|| panic!("no repository {path} in {forge}"))
}

/// The events of that name stored so far.
fn stored(user: &User, name: &str) -> Vec<Value> {
    let output = user
        .command(&["watch", "--after", "0"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // `watch` never ends by itself: what it printed of the stored events is read for a moment.
    let mut child = output;
    std::thread::sleep(Duration::from_millis(500));
    let _ = child.kill();
    let output = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| event["name"] == name)
        .collect()
}

/// The calls of the fake `gh`, each as one line of its words.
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

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_repository_with_no_declared_forge_is_never_read_and_says_so_and_a_declared_one_is_read() {
    let user = User::new().with_fake_gh();
    fixture(&user);

    let forge = forge(&user);

    assert_eq!(forge["project"], "app");
    assert_eq!(forge["workspace"], "login");
    assert_eq!(forge["branch"], "app/login");
    assert_eq!(forge["problem"], Value::Null);
    let api = repository(&forge, "api");
    assert_eq!(api["forge"], "github");
    assert_eq!(api["repository"], "acme/api");
    let web = repository(&forge, "web");
    assert_eq!(web["forge"], "github");
    assert_eq!(web["repository"], "acme/web");
    let lib = repository(&forge, "lib");
    assert_eq!(lib["forge"], Value::Null, "{lib}");
    assert_eq!(lib["error"], Value::Null, "not an error: {lib}");
    assert_eq!(lib["note"], NO_FORGE);
    // The repository with none is never asked of `gh`.
    assert!(
        !gh_calls(&user).iter().any(|call| call.contains("acme/lib")),
        "{:?}",
        gh_calls(&user)
    );
}

#[test]
fn a_github_remote_is_not_read_until_its_forge_is_declared() {
    let user = User::new().with_fake_gh();
    let folder = fixture(&user);
    user.git(
        &folder.join("lib"),
        &["remote", "set-url", "origin", "git@github.com:acme/lib.git"],
    );
    let file = user.project_file("app");
    let before = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        before.replace(
            "forge = { kind = \"github\", repository = \"acme/api\" }\n",
            "",
        ),
    )
    .unwrap();

    let forge = forge(&user);

    // A remote on GitHub proposes, it never declares.
    assert_eq!(repository(&forge, "api")["note"], NO_FORGE);
    assert_eq!(repository(&forge, "lib")["note"], NO_FORGE);
    assert!(
        !gh_calls(&user)
            .iter()
            .any(|call| call.contains("acme/api") || call.contains("acme/lib")),
        "{:?}",
        gh_calls(&user)
    );
}

#[test]
fn a_declared_forge_whose_remote_leads_elsewhere_is_refused_and_never_read() {
    let user = User::with_fake_agent().with_fake_gh();
    let folder = fixture(&user);
    one_pull_request(&user, pull(12, "Add the login page"));
    user.git(
        &folder.join("api"),
        &[
            "remote",
            "set-url",
            "origin",
            "git@github.com:someone/api.git",
        ],
    );

    let forge = forge(&user);

    let api = repository(&forge, "api");
    assert_eq!(api["forge"], Value::Null, "{api}");
    let error = api["error"].as_str().unwrap();
    assert!(
        error.starts_with(
            "refused: api is declared on GitHub acme/api, and its remote origin: it leads to \
             github.com/someone/api, not to GitHub acme/api"
        ),
        "{error}"
    );
    assert!(
        !gh_calls(&user)
            .iter()
            .any(|call| call.contains("acme/api") || call.contains("someone/api")),
        "{:?}",
        gh_calls(&user)
    );
}

#[test]
fn a_branch_with_a_pull_request_shows_it_with_its_checks_and_one_without_says_no_pull_request() {
    let user = User::new().with_fake_gh();
    fixture(&user);
    one_pull_request(&user, pull(12, "Add the login page"));

    let forge = forge(&user);

    assert_eq!(
        repository(&forge, "api")["pull_request"],
        json!({
            "number": 12,
            "title": "Add the login page",
            "state": "open",
            "head": "app/login",
            "base": "main",
            "mergeable": null,
            "url": "https://github.com/acme/api/pull/12",
            "review": "changes requested",
            "checks": [{"name": "build", "state": "passing"}, {"name": "lint", "state": "pending"}],
            "mark": "pending",
            "comments": 1
        })
    );
    let web = repository(&forge, "web");
    assert_eq!(web["pull_request"], Value::Null, "no pull request: {web}");
    assert_eq!(web["error"], Value::Null);
    // `-R` names the repository: the daemon never depends on its working folder.
    let calls = gh_calls(&user);
    assert!(
        calls.contains(
            &"pr list -R github.com/acme/api --head app/login --state all --limit 1 --json number"
                .to_owned()
        ),
        "{calls:?}"
    );
    assert!(
        calls
            .iter()
            .any(|call| call.starts_with("pr view 12 -R github.com/acme/api --json ")),
        "{calls:?}"
    );
}

#[test]
fn gh_missing_is_said_once_and_nothing_else_breaks() {
    // A PATH with git and nothing else: no `gh` at all, the machine's own included.
    let user = User::new();
    std::fs::create_dir(user.path("bin")).unwrap();
    std::os::unix::fs::symlink(common::program("git"), user.path("bin/git")).unwrap();
    let path = user.path("bin");
    let user = user
        .with_env("PATH", path.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    fixture(&user);

    let first = forge(&user);
    user.call("test.advance", json!({"ms": 61_000})).unwrap();
    let second = forge(&user);

    let problem = first["problem"].as_str().expect("a problem is said");
    assert!(
        problem.contains("Flottille cannot find gh, GitHub's command line"),
        "{problem}"
    );
    assert!(problem.contains("gh auth login"), "what to do: {problem}");
    assert!(problem.contains("the rest of Flottille works"), "{problem}");
    assert!(
        second["read_at"].as_u64() > first["read_at"].as_u64(),
        "read again"
    );
    assert_eq!(second["problem"], first["problem"]);
    assert_eq!(
        repository(&first, "api")["error"],
        Value::Null,
        "said once, not per repository"
    );
    let said = stored(&user, "workspace.forge");
    assert_eq!(said.len(), 1, "said once: {said:?}");
    let log = std::fs::read_to_string(user.path("state/flottille/daemon.log")).unwrap();
    assert_eq!(log.matches("Flottille cannot find").count(), 1, "{log}");
    // The rest works: the workspace is shown, by the daemon and by the command line.
    assert_eq!(
        user.call("workspace.show", json!({"project": "app", "name": "login"}))
            .unwrap()["state"],
        "ready"
    );
    let output = user.run(&["workspace", "show", "app", "login"]);
    assert!(output.status.success());
    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(
        shown.contains("Pull requests:\n  Flottille cannot find gh, GitHub's command line"),
        "{shown}"
    );
}

#[test]
fn gh_not_signed_in_is_said_and_nothing_else_is_asked_of_it() {
    let user = User::new().with_fake_gh();
    fixture(&user);
    user.gh_script(json!({"signed_in": false}));

    let forge = forge(&user);

    let problem = forge["problem"].as_str().expect("a problem is said");
    assert!(
        problem.contains("gh is not signed in to github.com"),
        "{problem}"
    );
    assert!(problem.contains("`gh auth login`"), "{problem}");
    assert_eq!(
        gh_calls(&user),
        ["auth status --hostname github.com"],
        "only its exit code is read"
    );
    assert_eq!(repository(&forge, "api")["pull_request"], Value::Null);
}

#[test]
fn gh_that_cannot_be_checked_says_why_and_is_not_called_signed_out() {
    let user = User::new().with_fake_gh();
    fixture(&user);
    // gh prints every failure of its API call (DNS, refused, 5xx, rate limit) in the shape of a bad
    // token, with the real cause on its `- Error:` line and the account's login on the first.
    user.gh_script(json!({
        "user": {"login": "octocat"},
        "status_fail": "error connecting to api.github.com\n  - Token: gho_inventedTokenOfATestOnly1234567890"
    }));

    let forge = forge(&user);

    let problem = forge["problem"].as_str().expect("a problem is said");
    assert!(problem.contains("gh could not be checked"), "{problem}");
    assert!(
        problem.contains("error connecting to api.github.com"),
        "{problem}"
    );
    assert!(problem.contains("could not be refreshed"), "{problem}");
    assert!(!problem.contains("not signed in"), "{problem}");
    assert!(!problem.contains("gh auth login"), "{problem}");
    assert!(!problem.contains("gho_inventedToken"), "{problem}");
    assert!(
        !problem.contains("octocat"),
        "a login is never shown: {problem}"
    );
    assert_eq!(repository(&forge, "api")["pull_request"], Value::Null);
}

#[test]
fn gh_that_answers_401_is_not_signed_in() {
    let user = User::new().with_fake_gh();
    fixture(&user);
    user.gh_script(json!({
        "status_fail": "HTTP 401: Bad credentials (https://api.github.com/graphql)"
    }));

    let forge = forge(&user);

    let problem = forge["problem"].as_str().expect("a problem is said");
    assert!(
        problem.contains("gh is not signed in to github.com"),
        "{problem}"
    );
    assert!(!problem.contains("could not be checked"), "{problem}");
}

#[test]
fn a_gh_check_that_could_not_be_made_is_logged_with_its_reason() {
    let user = User::new().with_fake_gh();
    fixture(&user);
    user.gh_script(json!({
        "user": {"login": "octocat"},
        "status_fail": "HTTP 502: Bad Gateway (https://api.github.com/graphql)"
    }));

    forge(&user);

    let log = std::fs::read_to_string(user.path("state/flottille/daemon.log")).unwrap();
    let line = log
        .lines()
        .find(|line| line.contains("flottille daemon: forges:"))
        .unwrap_or_else(|| panic!("no line of the forges in {log}"));
    assert!(line.contains("gh could not be checked"), "{line}");
    assert!(line.contains("HTTP 502: Bad Gateway"), "{line}");
    assert!(!line.contains("not signed in"), "{line}");
    assert!(!line.contains("octocat"), "{line}");
}

#[test]
fn gh_that_does_not_answer_is_could_not_check_with_no_answer_in_n_seconds() {
    let user = User::new()
        .with_fake_gh()
        .with_env("FLOTTILLE_FORGE_TIMEOUT_MS", "300");
    fixture(&user);
    user.gh_script(json!({"delay_ms": 5000}));

    let forge = forge(&user);

    let problem = forge["problem"].as_str().expect("a problem is said");
    assert!(problem.contains("gh could not be checked"), "{problem}");
    assert!(problem.contains("no answer in 1 s"), "{problem}");
    assert!(!problem.contains("not signed in"), "{problem}");
}

#[test]
fn the_state_changes_when_gh_answers_differently_and_an_event_says_so() {
    let user = User::new()
        .with_fake_gh()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    fixture(&user);
    one_pull_request(&user, pull(12, "Add the login page"));

    // `watch --forge` watches the workspace: its first read says what is there.
    let watch = user.watch(&["--forge", "app", "login"]);
    let first = watch
        .until(|event| event["name"] == "workspace.forge")
        .pop()
        .unwrap();
    assert_eq!(
        repository(&first["data"], "api")["pull_request"]["mark"],
        "pending"
    );

    // The checks end: read again about a minute later, and said.
    let mut ended = pull(12, "Add the login page");
    ended["statusCheckRollup"][1]["status"] = "COMPLETED".into();
    ended["statusCheckRollup"][1]["conclusion"] = "FAILURE".into();
    one_pull_request(&user, ended);
    user.call("test.advance", json!({"ms": 61_000})).unwrap();
    let changed = watch
        .until(|event| event["name"] == "workspace.forge")
        .pop()
        .unwrap();
    let api = repository(&changed["data"], "api");
    assert_eq!(api["pull_request"]["mark"], "failing");
    assert_eq!(
        api["pull_request"]["checks"][1],
        json!({"name": "lint", "state": "failing"})
    );
    assert_eq!(changed["data"]["project"], "app");
    assert_eq!(changed["data"]["workspace"], "login");
    // The same answer again is no news.
    let calls = gh_calls(&user).len();
    user.call("test.advance", json!({"ms": 61_000})).unwrap();
    eventually("a third read", || gh_calls(&user).len() > calls);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(stored(&user, "workspace.forge").len(), 2);
}

#[test]
fn nobody_watching_means_no_read_and_a_failing_gh_is_read_less_and_less_often() {
    let user = User::new()
        .with_fake_gh()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    fixture(&user);
    user.gh_script(json!({"fail": {"acme/api": "HTTP 502: Bad Gateway"}}));

    // Nobody watches: time passes, nothing is read.
    let read = forge(&user);
    assert_eq!(
        repository(&read, "api")["error"],
        "gh pr list failed: HTTP 502: Bad Gateway"
    );
    let calls = gh_calls(&user).len();
    user.call("test.advance", json!({"ms": 10 * 60_000}))
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        gh_calls(&user).len(),
        calls,
        "no timer runs when nobody looks"
    );

    // Watched while gh fails: the wait doubles at each failure, never a loop. The watch reads at
    // once, the state it had being old; the same failure again is no news.
    let reads = || {
        gh_calls(&user)
            .iter()
            .filter(|c| c.starts_with("auth status"))
            .count()
    };
    let before = reads();
    let watch = user.watch(&["--forge", "app", "login"]);
    eventually("the watch's own read", || reads() == before + 1);
    // Its second failure in a row: the next read waits 4 minutes.
    user.call("test.advance", json!({"ms": 2 * 60_000 + 1000}))
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        reads(),
        before + 1,
        "two minutes are not enough after two failures"
    );
    user.call("test.advance", json!({"ms": 2 * 60_000}))
        .unwrap();
    eventually("read four minutes after the failure", || {
        reads() == before + 2
    });

    // The watch ends: no more reads.
    drop(watch);
    std::thread::sleep(Duration::from_millis(300));
    let calls = gh_calls(&user).len();
    user.call("test.advance", json!({"ms": 60 * 60_000}))
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(gh_calls(&user).len(), calls);
}

#[test]
fn workspace_show_json_holds_the_pull_request() {
    let user = User::new().with_fake_gh();
    fixture(&user);
    one_pull_request(&user, pull(12, "Add the login page"));

    let output = user.run(&["workspace", "show", "app", "login", "--json"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let shown: Value = serde_json::from_slice(&output.stdout).unwrap();
    let text = String::from_utf8_lossy(&user.run(&["workspace", "show", "app", "login"]).stdout)
        .into_owned();

    assert_eq!(shown["name"], "login");
    assert_eq!(
        repository(&shown["forge"], "api")["pull_request"]["number"],
        12
    );
    assert_eq!(
        repository(&shown["forge"], "api")["pull_request"]["mark"],
        "pending"
    );
    assert!(
        text.contains(
            "Pull requests:\n  api (acme/api): #12 open into main, checks pending, changes \
             requested, 1 comment: Add the login page\n    https://github.com/acme/api/pull/12\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("  web (acme/web): no pull request\n"),
        "{text}"
    );
    assert!(text.contains(&format!("  lib: {NO_FORGE}\n")), "{text}");
}

/// An agent started in the workspace (the project folder for none): its id and its MCP session.
fn agent_in(user: &User, workspace: Option<&str>) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": workspace, "message": "hello"}),
        )
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    (
        answer["agent"]["id"].as_str().unwrap().to_owned(),
        Mcp::initialize(&url, &authorization),
    )
}

#[test]
fn forge_read_returns_its_workspace_s_pull_requests_and_refuses_another_repository() {
    let user = User::with_fake_agent().with_fake_gh();
    let folder = fixture(&user);
    // A repository of the project the workspace `narrow` does not take.
    // Offline: its remote is GitHub's now, and nothing is fetched from it.
    user.call(
        "workspace.create",
        json!({"project": "app", "name": "narrow", "repositories": ["web"], "offline": true}),
    )
    .unwrap();
    one_pull_request(&user, pull(12, "Add the login page"));
    let (_, mcp) = agent_in(&user, Some("login"));

    assert!(mcp.names().contains(&"forge".to_owned()));
    let answer = mcp.call("forge", json!({"action": "show"}));
    assert!(!answer.error, "{}", answer.text);
    let text = answer.text;
    for said in [
        "api (acme/api): pull request #12, open, app/login into main: Add the login page",
        "https://github.com/acme/api/pull/12",
        "review: changes requested",
        "checks: pending (build passing, lint pending)",
        "comments: 1, read them with forge {\"action\": \"show\", \"workspace\": \"login\", \"detail\": \"full\"}",
        "reviews: 1, read them with forge {\"action\": \"show\", \"workspace\": \"login\", \"detail\": \"full\"}",
        "web (acme/web): no pull request for app/login.",
        &format!("lib: {NO_FORGE}."),
    ] {
        assert!(text.contains(said), "{said} in {text}");
    }
    // The texts come only when asked for.
    assert!(!text.contains("Looks good to me"), "{text}");
    let full = mcp.call("forge", json!({"action": "show", "detail": "full"}));
    assert!(!full.error, "{}", full.text);
    for said in [
        "- alice: Looks good to me",
        "- bob, changes requested: Rename the form",
    ] {
        assert!(full.text.contains(said), "{said} in {}", full.text);
    }
    let refused = mcp.call("forge", json!({"action": "show", "detail": "all"}));
    assert!(
        refused.error && refused.text.contains("has no detail \"all\""),
        "{}",
        refused.text
    );

    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));
    assert!(!answer.error, "{}", answer.text);
    assert!(!answer.text.contains("acme/web"), "{}", answer.text);

    // Outside its workspace: refused, and never asked of the forge.
    let calls = gh_calls(&user).len();
    let answer = mcp.call(
        "forge",
        json!({"action": "show", "repository": "elsewhere"}),
    );
    assert!(answer.error);
    assert!(
        answer.text.starts_with(
            "refused: elsewhere is not a repository of this agent's workspace: it has"
        ),
        "{}",
        answer.text
    );
    assert_eq!(gh_calls(&user).len(), calls);
    let (_, narrow) = agent_in(&user, Some("narrow"));
    let answer = narrow.call("forge", json!({"action": "show", "repository": "api"}));
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("it has web"), "{}", answer.text);

    // Through the gate, allowed: nothing was held for the user.
    assert!(folder.is_dir());
    let listed = user.call("approval.list", json!({})).unwrap();
    assert!(listed["requests"].as_array().unwrap().is_empty());
}

#[test]
fn the_short_forge_read_of_a_named_repository_points_at_that_repository() {
    let user = User::with_fake_agent().with_fake_gh();
    fixture(&user);
    one_pull_request(&user, pull(12, "Add the login page"));
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));

    assert!(!answer.error, "{}", answer.text);
    for said in [
        "comments: 1, read them with forge {\"action\": \"show\", \"workspace\": \"login\", \"repository\": \"api\", \"detail\": \"full\"}",
        "reviews: 1, read them with forge {\"action\": \"show\", \"workspace\": \"login\", \"repository\": \"api\", \"detail\": \"full\"}",
    ] {
        assert!(answer.text.contains(said), "{said} in {}", answer.text);
    }
}

#[test]
fn forge_show_prints_mergeable_review_and_checks() {
    let user = User::with_fake_agent().with_fake_gh();
    fixture(&user);
    let mut conflicting = pull(12, "Add the login page");
    conflicting["headRefName"] = json!("app/login");
    conflicting["mergeable"] = json!("CONFLICTING");
    let bare = json!({"number": 14, "title": "Add the login form", "state": "OPEN",
        "isDraft": false, "baseRefName": "main", "headRefName": "app/form",
        "url": "https://github.com/acme/web/pull/14", "mergeable": "MERGEABLE",
        "reviewDecision": "", "statusCheckRollup": [], "comments": [], "reviews": []});
    user.gh_script(json!({"pulls": {"acme/api": {"app/login": conflicting},
        "acme/web": {"app/form": bare}}}));
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));

    assert!(!answer.error, "{}", answer.text);
    for said in [
        "api (acme/api): pull request #12, open, app/login into main: Add the login page",
        "mergeable: no, it conflicts with main",
        "review: changes requested",
        "checks: pending (build passing, lint pending)",
    ] {
        assert!(answer.text.contains(said), "{said} in {}", answer.text);
    }
    // One by its number with no review and no check says so, rather than nothing.
    let answer = mcp.call(
        "forge",
        json!({"action": "show", "repository": "web", "number": 14}),
    );
    assert!(!answer.error, "{}", answer.text);
    for said in [
        "web (acme/web): pull request #14, open, app/form into main: Add the login form",
        "mergeable: yes, no conflict with main",
        "review: none",
        "checks: none ran on this pull request",
    ] {
        assert!(answer.text.contains(said), "{said} in {}", answer.text);
    }
    let asked = gh_calls(&user)
        .into_iter()
        .find(|call| call.starts_with("pr view 14 "))
        .unwrap();
    assert!(
        asked.contains("headRefName") && asked.contains("mergeable"),
        "{asked}"
    );
}

#[test]
fn bitbucket_forge_show_prints_mergeable_review_and_checks() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    // Cloud says a conflict in the pull request's diffstat, Data Center on its merge's page.
    script["api"]["/repositories/acme/api/pullrequests/12/diffstat"] = json!({"values": [
        {"status": "modified", "new": {"path": "src/a.rs"}},
        {"status": "merge conflict", "new": {"path": "src/b.rs"}}
    ]});
    script["api"]["/rest/api/1.0/projects/APP/repos/web/pull-requests/7/merge"] =
        json!({"canMerge": false, "conflicted": false, "outcome": "CLEAN", "vetoes": []});
    user.bkt_script(script);
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show"}));

    assert!(!answer.error, "{}", answer.text);
    for said in [
        "api (acme/api): pull request #12, open, app/login into main: Add the login page",
        "mergeable: no, it conflicts with main",
        "review: changes requested",
        "checks: pending (build passing, lint pending)",
        "web (APP/web): pull request #7, open, app/login into main: Add the login form",
        "mergeable: yes, no conflict with main",
        "checks: failing (Jenkins failing)",
    ] {
        assert!(answer.text.contains(said), "{said} in {}", answer.text);
    }
    let calls = bkt_calls(&user);
    for call in [
        "api /repositories/acme/api/pullrequests/12/diffstat --context cloud --param pagelen=50",
        "api /rest/api/1.0/projects/APP/repos/web/pull-requests/7/merge --context work",
    ] {
        assert!(calls.contains(&call.to_owned()), "{call} in {calls:?}");
    }
}

#[test]
fn the_json_read_says_the_head_and_whether_the_pull_request_merges() {
    let user = User::new().with_fake_gh();
    fixture(&user);
    let mut conflicting = pull(12, "Add the login page");
    conflicting["mergeable"] = json!("CONFLICTING");
    let mut clean = pull(14, "Add the login form");
    clean["mergeable"] = json!("MERGEABLE");
    user.gh_script(json!({"pulls": {"acme/api": {"app/login": conflicting},
        "acme/web": {"app/login": clean}}}));

    let forge = forge(&user);

    let api = &repository(&forge, "api")["pull_request"];
    assert_eq!(
        (&api["head"], &api["mergeable"]),
        (&json!("app/login"), &json!(false))
    );
    let web = &repository(&forge, "web")["pull_request"];
    assert_eq!(
        (&web["head"], &web["mergeable"]),
        (&json!("app/login"), &json!(true))
    );
}

#[test]
fn a_cloud_diffstat_with_more_pages_leaves_mergeable_not_known_unless_a_conflict_shows() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    let more =
        "https://api.bitbucket.org/2.0/repositories/acme/api/pullrequests/12/diffstat?page=2";
    script["api"]["/repositories/acme/api/pullrequests/12/diffstat"] = json!({"values": [
        {"status": "modified", "new": {"path": "src/a.rs"}}
    ], "next": more});
    user.bkt_script(script.clone());
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("mergeable: not known yet"),
        "{}",
        answer.text
    );
    assert!(!answer.text.contains("mergeable: yes"), "{}", answer.text);

    // A conflict on the page read is a conflict, whatever follows.
    script["api"]["/repositories/acme/api/pullrequests/12/diffstat"] = json!({"values": [
        {"status": "merge conflict", "new": {"path": "src/a.rs"}}
    ], "next": more});
    user.bkt_script(script);
    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));
    assert!(
        answer
            .text
            .contains("mergeable: no, it conflicts with main"),
        "{}",
        answer.text
    );
}

#[test]
fn a_root_agent_in_main_with_a_forge_lists_the_forge_tools() {
    let user = User::with_fake_agent().with_fake_gh();
    fixture(&user);
    let (_, main) = agent_in(&user, None);
    let (_, workspace) = agent_in(&user, Some("login"));

    // The same tools wherever it works: the place does not decide, the project's declarations
    // do. The fixture declares a forge and no tracker, so `tickets` could only refuse.
    for tool in ["forge", "workspace"] {
        assert!(main.names().contains(&tool.to_owned()), "{tool}");
    }
    assert!(!main.names().contains(&"tickets".to_owned()));
    assert_eq!(main.names(), workspace.names());
}

#[test]
fn in_main_forge_read_names_the_workspace_it_reads_and_in_a_workspace_only_its_own() {
    let user = User::with_fake_agent().with_fake_gh();
    fixture(&user);
    one_pull_request(&user, pull(12, "Add the login page"));
    let (_, main) = agent_in(&user, None);
    let (_, inside) = agent_in(&user, Some("login"));

    let nameless = main.call("forge", json!({"action": "show"}));
    assert!(nameless.error, "{}", nameless.text);
    assert!(
        nameless.text.contains("name the workspace forge acts on")
            && nameless.text.contains("its workspaces are login"),
        "{}",
        nameless.text
    );
    let unknown = main.call("forge", json!({"action": "show", "workspace": "elsewhere"}));
    assert!(unknown.error && unknown.text.contains("has no workspace named elsewhere"));
    let named = main.call("forge", json!({"action": "show", "workspace": "login"}));
    assert!(!named.error, "{}", named.text);
    assert!(named.text.contains("Add the login page"), "{}", named.text);
    // In a workspace its own, named or not, and no other.
    let own = inside.call("forge", json!({"action": "show", "workspace": "login"}));
    assert_eq!(own.text, named.text);
    let other = inside.call("forge", json!({"action": "show", "workspace": "elsewhere"}));
    assert!(other.error && other.text.contains("acts on this agent's own workspace"));
}

#[test]
fn no_token_reaches_an_agent_and_the_daemon_never_asks_gh_for_one() {
    let token = "ghp_fakefakefakefakefakefakefake0075";
    let user = User::with_fake_agent()
        .with_fake_gh()
        .with_env("GH_TOKEN", token);
    fixture(&user);
    // A title holding the token: what `gh` prints is masked before it is shown or stored.
    one_pull_request(&user, pull(12, &format!("Leak {token}")));
    // The agent says what its own process holds of the token.
    user.fake_script(json!({"turns": [{"when": "hello", "do": [
        {"say": "token=<"}, {"say_variable": "GH_TOKEN"}, {"say": ">"}
    ]}]}));
    let (id, mcp) = agent_in(&user, Some("login"));

    let read = mcp.call("forge", json!({"action": "show"}));
    let state = forge(&user);
    let watch = stored(&user, "workspace.forge");

    assert!(!read.text.contains(token), "{}", read.text);
    assert!(read.text.contains("Leak [masked]"), "{}", read.text);
    assert!(!state.to_string().contains(token), "{state}");
    assert!(!format!("{watch:?}").contains(token));
    // The daemon's `gh` is the user's own, signed in their way; the agent's process has no token
    // (it would show masked).
    eventually("the agent's turn", || {
        user.call("agent.read", json!({"agent": id})).unwrap()["lines"]
            .to_string()
            .contains(">")
    });
    let said = user.call("agent.read", json!({"agent": id})).unwrap()["lines"].to_string();
    assert!(said.contains("token=<"), "{said}");
    assert!(
        !said.contains("[masked]") && !said.contains(token),
        "{said}"
    );
    assert!(
        user.gh_received()
            .iter()
            .all(|call| call["env"]["GH_TOKEN"] == token),
        "the daemon runs gh with the user's own environment"
    );
    // Never a login asked of `gh`.
    let calls = gh_calls(&user);
    assert!(!calls.is_empty());
    for call in &calls {
        assert!(!call.contains("auth token"), "{call}");
        assert!(!call.contains("--show-token"), "{call}");
        assert!(!call.split(' ').any(|word| word == "-t"), "{call}");
    }
}

// Bitbucket, through the user's `bkt` (`docs/forges.md`): `api` on Bitbucket Cloud, `web` on a Data
// Center host the project names, `lib` elsewhere.

fn bitbucket_fixture(user: &User) -> PathBuf {
    fixture_at(
        user,
        &[
            ("api", "git@bitbucket.org:acme/api.git"),
            ("web", "ssh://git@bitbucket.example.com:7999/APP/web.git"),
            ("lib", "https://git.example.com/acme/lib.git"),
        ],
    )
}

/// The contexts of the user's `bkt`: one on Cloud, one on the Data Center host.
fn contexts() -> Value {
    json!([
        {"name": "cloud", "host": "bitbucket.org", "workspace": "acme", "active": true},
        {"name": "work", "host": "bitbucket.example.com:7990", "project_key": "APP", "active": false}
    ])
}

/// What `bkt pr list --json` prints of a Cloud pull request of `acme/api`.
fn cloud_pull(id: u64, branch: &str, state: &str) -> Value {
    json!({
        "id": id,
        "title": "Add the login page",
        "state": state,
        "author": {"display_name": "Alice", "username": "alice"},
        "source": {"branch": {"name": branch}, "commit": {"hash": "abc"},
            "repository": {"slug": "", "full_name": "acme/api"}},
        "destination": {"branch": {"name": "main"}, "repository": {"slug": "", "full_name": "acme/api"}},
        "links": {"html": {"href": format!("https://bitbucket.org/acme/api/pull-requests/{id}")}},
        "summary": {"raw": ""}
    })
}

/// What `bkt pr list --json` prints of a Data Center pull request of `APP/web`.
fn dc_pull(id: u64, branch: &str, state: &str) -> Value {
    let repository = json!({"slug": "web", "project": {"key": "APP"}});
    json!({
        "id": id,
        "title": "Add the login form",
        "state": state,
        "version": 3,
        "author": {"user": {"name": "alice", "displayName": "Alice"}},
        "fromRef": {"id": format!("refs/heads/{branch}"), "displayId": branch,
            "latestCommit": "abc", "repository": repository},
        "toRef": {"id": "refs/heads/main", "displayId": "main", "latestCommit": "def",
            "repository": repository},
        "reviewers": [],
        "participants": [
            {"user": {"name": "alice", "displayName": "Alice"}, "role": "AUTHOR",
             "status": "UNAPPROVED", "approved": false},
            {"user": {"name": "bob", "displayName": "Bob"}, "role": "REVIEWER",
             "status": "APPROVED", "approved": true},
            {"user": {"name": "carol", "displayName": "Carol"}, "role": "REVIEWER",
             "status": "UNAPPROVED", "approved": false}
        ],
        "links": {"self": [{"href": format!("https://bitbucket.example.com/projects/APP/repos/web/pull-requests/{id}")}]}
    })
}

/// The fake `bkt`'s script: a Cloud pull request of `app/login` (and others that are not its
/// own) in `acme/api`, a Data Center one in `APP/web`.
fn bitbucket_pull_requests(user: &User) {
    user.bkt_script(json!({
        "contexts": contexts(),
        "pulls": {
            "acme/api": [
                cloud_pull(9, "app/login", "MERGED"),
                cloud_pull(12, "app/login", "OPEN"),
                cloud_pull(13, "app/other", "OPEN")
            ],
            "APP/web": [dc_pull(7, "app/login", "OPEN"), dc_pull(8, "app/other", "OPEN")]
        },
        "checks": {
            "acme/api": {"12": [
                {"state": "SUCCESSFUL", "key": "build", "name": "build", "url": "https://x"},
                {"state": "INPROGRESS", "key": "lint", "name": "lint", "url": "https://x"}
            ]},
            "APP/web": {"7": [{"state": "FAILED", "key": "ci", "name": "Jenkins", "url": "https://x"}]}
        },
        "api": {
            "/repositories/acme/api/pullrequests/12": {"participants": [
                {"role": "REVIEWER", "approved": false, "state": "changes_requested",
                 "user": {"display_name": "Bob"}},
                {"role": "PARTICIPANT", "approved": false, "state": null,
                 "user": {"display_name": "Carol"}}
            ]},
            "/repositories/acme/api/pullrequests/12/comments": {"values": [
                {"content": {"raw": "Looks good to me"}, "user": {"display_name": "Alice"}, "deleted": false},
                {"content": {"raw": "Never mind"}, "user": {"display_name": "Bob"}, "deleted": true}
            ]},
            "/rest/api/1.0/projects/APP/repos/web/pull-requests/7/activities": {"values": [
                {"action": "COMMENTED", "comment": {"text": "Rename the form",
                    "author": {"displayName": "Carol"},
                    "comments": [{"text": "Done", "author": {"displayName": "Alice"}, "comments": []}]}},
                {"action": "APPROVED"}
            ]}
        }
    }));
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

// The checks of a Bitbucket Cloud pull request are the commit statuses of its head, told apart by
// the pipeline each one comes from (`docs/forges.md`, "Checks on Bitbucket").

const HEAD: &str = "abc1234def5678";

/// Now, as the RFC 3339 text Bitbucket gives a time.
fn now_text() -> String {
    let out = std::process::Command::new("date")
        .args(["-u", "+%Y-%m-%dT%H:%M:%S+00:00"])
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// A pipeline of `acme/api` as Bitbucket's API lists it: `target` is a pull request's
/// (`pipeline_pullrequest_target`), a branch's push (`pipeline_ref_target`, `branches`) or a
/// branch run for the pull requests' definition (`pipeline_ref_target`, `pull-requests`, which is
/// how `bkt pipeline run --selector-type pull-requests` starts one).
fn cloud_pipeline(build: u64, kind: &str, commit: &str, result: &str) -> Value {
    let target = match kind {
        "pull request" => json!({"type": "pipeline_pullrequest_target", "source": "app/login",
            "destination": "main", "commit": {"hash": commit},
            "selector": {"type": "pull-requests", "pattern": "**"}}),
        "rerun" => json!({"type": "pipeline_ref_target", "ref_type": "branch",
            "ref_name": "app/login", "commit": {"hash": commit},
            "selector": {"type": "pull-requests", "pattern": "**"}}),
        _ => json!({"type": "pipeline_ref_target", "ref_type": "branch",
            "ref_name": "app/login", "commit": {"hash": commit},
            "selector": {"type": "branches", "pattern": "app/**"}}),
    };
    json!({"uuid": format!("{{{build}}}"), "build_number": build, "target": target,
        "state": {"name": "COMPLETED", "result": {"name": result}}})
}

/// `pipeline` in the `state` Bitbucket gives it as it ends or stops: `COMPLETED` with a result
/// (`STOPPED` for one the user stopped), or `IN_PROGRESS` with a `stage` (`STOPPING`, `HALTED`,
/// `PAUSED`), whatever its steps' statuses still say.
fn in_state(mut pipeline: Value, state: Value) -> Value {
    pipeline["state"] = state;
    pipeline
}

/// A pull request pipeline the user stopped: finished, with the result `STOPPED`.
fn stopped_pipeline(build: u64) -> Value {
    in_state(
        cloud_pipeline(build, "pull request", HEAD, "STOPPED"),
        json!({"name": "COMPLETED", "result": {"name": "STOPPED"}}),
    )
}

/// A pull request pipeline still `IN_PROGRESS`, in the `stage` named.
fn staged_pipeline(build: u64, stage: &str) -> Value {
    in_state(
        cloud_pipeline(build, "pull request", HEAD, "SUCCESSFUL"),
        json!({"name": "IN_PROGRESS", "stage": {"name": stage}}),
    )
}

/// The commit status a step of pipeline `build` leaves on the head.
fn step_status(build: u64, name: &str, state: &str) -> Value {
    json!({"state": state, "key": format!("{build}-{name}"), "name": name,
        "url": format!("https://bitbucket.org/acme/api/pipelines/results/{build}")})
}

/// What `forge show` says of the Cloud pull request #12 of `app/login`, whose head is `HEAD`, last
/// changed at `updated`, with these statuses (none when null) and these pipelines in the repository.
fn shown_with(updated: &str, statuses: Value, pipelines: Value) -> String {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    cloud_script(&user, updated, statuses, pipelines);
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show"}));

    assert!(!answer.error, "{}", answer.text);
    answer.text
}

/// The fake `bkt`'s script of `shown_with`.
fn cloud_script(user: &User, updated: &str, statuses: Value, pipelines: Value) {
    let mut pull = cloud_pull(12, "app/login", "OPEN");
    pull["source"]["commit"]["hash"] = json!(HEAD);
    pull["updated_on"] = json!(updated);
    user.bkt_script(json!({
        "contexts": contexts(),
        "pulls": {"acme/api": [pull], "APP/web": []},
        "checks": {"acme/api": {"12": statuses}},
        "pipelines": {"acme/api": pipelines},
        "api": {
            "/repositories/acme/api/pullrequests/12": {"participants": []},
            "/repositories/acme/api/pullrequests/12/comments": {"values": []}
        }
    }));
}

/// The `checks:` line of a `forge show`.
fn checks_line(text: &str) -> &str {
    text.lines()
        .find(|line| line.trim_start().starts_with("checks:"))
        .unwrap_or_else(|| panic!("a checks line in {text}"))
        .trim()
}

#[test]
fn right_after_a_push_the_checks_have_not_started_yet() {
    // The repository runs pipelines (one ran for an older commit); the head was pushed a moment
    // ago and has no status, nor a pipeline, yet.
    let text = shown_with(
        &now_text(),
        Value::Null,
        json!([cloud_pipeline(
            40,
            "pull request",
            "0000000aaaa",
            "SUCCESSFUL"
        )]),
    );

    let line = checks_line(&text);

    assert!(line.contains("not started"), "{line}");
    assert!(line.contains("abc1234"), "{line}");
    assert!(!line.contains("none ran"), "{line}");
}

#[test]
fn a_pull_request_without_pipelines_says_none_ran() {
    // A repository with no pipeline at all, a head pushed a moment ago: nothing will run.
    let text = shown_with(&now_text(), Value::Null, json!([]));
    assert_eq!(
        checks_line(&text),
        "checks: none ran on this pull request",
        "{text}"
    );

    // A repository that runs pipelines, a head with none for a long time: none ran either.
    let text = shown_with(
        "2020-01-01T00:00:00+00:00",
        Value::Null,
        json!([cloud_pipeline(
            40,
            "pull request",
            "0000000aaaa",
            "SUCCESSFUL"
        )]),
    );
    assert_eq!(
        checks_line(&text),
        "checks: none ran on this pull request",
        "{text}"
    );
}

#[test]
fn a_rerun_replaces_the_failed_run_in_the_count() {
    let failed = ["test", "lint", "build"].map(|step| step_status(41, step, "FAILED"));
    // The pull request's pipeline ran again as it was (a new build, the same pipeline).
    let again = ["test", "lint", "build"].map(|step| step_status(43, step, "SUCCESSFUL"));
    let statuses: Vec<Value> = failed.iter().chain(&again).cloned().collect();
    let text = shown_with(
        &now_text(),
        json!(statuses),
        json!([
            cloud_pipeline(43, "pull request", HEAD, "SUCCESSFUL"),
            cloud_pipeline(41, "pull request", HEAD, "FAILED")
        ]),
    );
    assert_eq!(
        checks_line(&text),
        "checks: passing (test passing, lint passing, build passing)",
        "{text}"
    );

    // What `bkt pipeline run` starts for a pull request's pipeline is a run of the same one.
    let statuses: Vec<Value> = [
        step_status(41, "test", "FAILED"),
        step_status(44, "test", "INPROGRESS"),
    ]
    .to_vec();
    let text = shown_with(
        &now_text(),
        json!(statuses),
        json!([
            // Still running, as its `INPROGRESS` status says (a finished one would settle it).
            in_state(
                cloud_pipeline(44, "rerun", HEAD, "SUCCESSFUL"),
                json!({"name": "IN_PROGRESS", "stage": {"name": "RUNNING"}})
            ),
            cloud_pipeline(41, "pull request", HEAD, "FAILED")
        ]),
    );
    assert_eq!(
        checks_line(&text),
        "checks: pending (test pending)",
        "{text}"
    );
}

/// The `checks:` line of a pull request whose build 603 went through and whose build 606, `latest`,
/// has `statuses`.
fn after_a_green_build(latest: Value, statuses: &[Value]) -> String {
    let mut all = vec![step_status(603, "test", "SUCCESSFUL")];
    all.extend_from_slice(statuses);
    let text = shown_with(
        &now_text(),
        json!(all),
        json!([
            latest,
            cloud_pipeline(603, "pull request", HEAD, "SUCCESSFUL")
        ]),
    );
    checks_line(&text).to_owned()
}

#[test]
fn an_inprogress_status_of_a_stopped_pipeline_is_not_pending() {
    // Bitbucket left the status of the stopped #606 at `INPROGRESS`.
    let line = after_a_green_build(
        stopped_pipeline(606),
        &[step_status(606, "test", "INPROGRESS")],
    );

    assert_eq!(line, "checks: passing (test passing)");
}

#[test]
fn a_stopping_pipeline_is_not_running() {
    let line = after_a_green_build(
        staged_pipeline(606, "STOPPING"),
        &[step_status(606, "test", "INPROGRESS")],
    );

    assert_eq!(line, "checks: passing (test passing)");
}

#[test]
fn a_halted_pipeline_can_be_resumed_so_it_stays_pending() {
    // Bitbucket's API says a halted pipeline can be resumed: it is not over, and the green build
    // before it does not stand in its place.
    let line = after_a_green_build(
        staged_pipeline(606, "HALTED"),
        &[step_status(606, "test", "INPROGRESS")],
    );

    assert_eq!(line, "checks: pending (test pending)");
}

#[test]
fn a_stopped_rerun_does_not_hide_the_finished_build_before_it() {
    // The earlier build's verdict stands, whichever it is: a stop is not one.
    let line = after_a_green_build(
        stopped_pipeline(606),
        &[
            step_status(606, "test", "SUCCESSFUL"),
            step_status(606, "lint", "STOPPED"),
        ],
    );
    assert_eq!(line, "checks: passing (test passing)");

    let text = shown_with(
        &now_text(),
        json!([
            step_status(603, "test", "FAILED"),
            step_status(606, "test", "STOPPED")
        ]),
        json!([
            stopped_pipeline(606),
            cloud_pipeline(603, "pull request", HEAD, "FAILED")
        ]),
    );
    assert_eq!(
        checks_line(&text),
        "checks: failing (test failing)",
        "{text}"
    );
}

#[test]
fn a_lone_stopped_build_says_stopped_and_can_be_rerun() {
    let text = shown_with(
        &now_text(),
        json!([
            step_status(606, "test", "SUCCESSFUL"),
            step_status(606, "lint", "INPROGRESS"),
            step_status(606, "build", "STOPPED")
        ]),
        json!([stopped_pipeline(606)]),
    );

    assert_eq!(
        checks_line(&text),
        "checks: stopped (test passing, lint stopped, build stopped)",
        "{text}"
    );
}

#[test]
fn a_stopped_build_with_a_failed_step_still_fails() {
    // The user stopped the remaining parallel steps of #606 after `test` failed: the stop is not a
    // verdict, the failed step is, and it is the latest build's.
    for latest in [stopped_pipeline(606), staged_pipeline(606, "STOPPING")] {
        let line = after_a_green_build(
            latest,
            &[
                step_status(606, "test", "FAILED"),
                step_status(606, "lint", "STOPPED"),
            ],
        );

        assert_eq!(line, "checks: failing (test failing, lint stopped)");
    }
}

#[test]
fn a_failed_status_of_a_completed_successful_pipeline_stays_failing() {
    // The override only replaces a status that still runs: a verdict is never rewritten.
    let line = after_a_green_build(
        cloud_pipeline(606, "pull request", HEAD, "SUCCESSFUL"),
        &[step_status(606, "test", "FAILED")],
    );

    assert_eq!(line, "checks: failing (test failing)");
}

#[test]
fn a_stopped_build_leaves_the_status_of_an_older_build_out_of_the_pipelines_as_it_is() {
    // Build 20 is older than the newest 50 pipelines the repository lists: nothing explains its
    // status, which is kept as it is and still blocks while it says it runs.
    let text = shown_with(
        &now_text(),
        json!([
            step_status(20, "deploy", "INPROGRESS"),
            step_status(606, "test", "STOPPED")
        ]),
        json!([stopped_pipeline(606)]),
    );

    assert_eq!(
        checks_line(&text),
        "checks: pending (deploy pending, test stopped)",
        "{text}"
    );
}

#[test]
fn a_paused_pipeline_stays_waiting() {
    // A manual step waits: nothing is stopped, the run is not over.
    let line = after_a_green_build(
        staged_pipeline(606, "PAUSED"),
        &[step_status(606, "test", "INPROGRESS")],
    );

    assert_eq!(line, "checks: pending (test pending)");
}

#[test]
fn a_failed_branch_pipeline_fails_the_pull_request_s_checks() {
    let statuses = vec![
        step_status(50, "test", "SUCCESSFUL"),
        step_status(51, "pullrequests", "FAILED"),
        // Another CI's status, which no pipeline of the repository explains, is kept.
        json!({"state": "SUCCESSFUL", "key": "jenkins", "name": "Jenkins", "url": "https://x"}),
    ];
    let text = shown_with(
        &now_text(),
        json!(statuses),
        json!([
            cloud_pipeline(51, "branch", HEAD, "FAILED"),
            cloud_pipeline(50, "pull request", HEAD, "SUCCESSFUL")
        ]),
    );

    assert_eq!(
        checks_line(&text),
        "checks: failing (test passing, pullrequests failing, Jenkins passing)",
        "{text}"
    );
}

#[test]
fn a_bitbucket_check_listed_twice_counts_once() {
    // Another CI posts a status per run of the same check, under the one key: the latest counts,
    // once, whichever the list says first.
    let status = |state: &str, at: &str| {
        json!({"state": state, "key": "jenkins", "name": "Jenkins", "url": "https://ci.example.com",
            "created_on": at, "updated_on": at})
    };
    let text = shown_with(
        &now_text(),
        json!([
            status("SUCCESSFUL", "2026-01-01T10:05:00Z"),
            status("FAILED", "2026-01-01T10:01:00Z"),
            status("SUCCESSFUL", "2026-01-01T10:05:00Z")
        ]),
        json!([]),
    );

    assert_eq!(
        checks_line(&text),
        "checks: passing (Jenkins passing)",
        "{text}"
    );
}

#[test]
fn two_bitbucket_statuses_of_one_name_and_two_keys_are_two_checks() {
    // Two jobs of another CI show the same name: a failed one is not hidden by a passing one.
    let status = |key: &str, state: &str| {
        json!({"state": state, "key": key, "name": "Jenkins", "url": "https://ci.example.com",
            "created_on": "2026-01-01T10:05:00Z", "updated_on": "2026-01-01T10:05:00Z"})
    };
    let text = shown_with(
        &now_text(),
        json!([
            status("jenkins-a", "FAILED"),
            status("jenkins-b", "SUCCESSFUL")
        ]),
        json!([]),
    );

    assert_eq!(
        checks_line(&text),
        "checks: failing (Jenkins failing, Jenkins passing)",
        "{text}"
    );
}

#[test]
fn a_failed_build_for_one_destination_is_not_hidden_by_a_passing_one_for_another() {
    // The same branch is the source of two pull requests, into `main` and into `release`: each
    // has its own pipeline on the same head.
    let into = |build, destination, result| {
        let mut pipeline = cloud_pipeline(build, "pull request", HEAD, result);
        pipeline["target"]["destination"] = json!(destination);
        pipeline
    };
    let statuses = vec![
        step_status(60, "test", "FAILED"),
        step_status(61, "test", "SUCCESSFUL"),
    ];
    let text = shown_with(
        &now_text(),
        json!(statuses),
        json!([
            into(61, "release", "SUCCESSFUL"),
            into(60, "main", "FAILED")
        ]),
    );

    assert_eq!(
        checks_line(&text),
        "checks: failing (test failing, test passing)",
        "{text}"
    );
}

#[test]
fn a_rerun_without_a_destination_replaces_no_pull_request_s_run_when_there_are_two() {
    let into = |build, destination, result| {
        let mut pipeline = cloud_pipeline(build, "pull request", HEAD, result);
        pipeline["target"]["destination"] = json!(destination);
        pipeline
    };
    let statuses = vec![
        step_status(60, "test", "FAILED"),
        step_status(61, "test", "SUCCESSFUL"),
        step_status(62, "test", "SUCCESSFUL"),
    ];
    let text = shown_with(
        &now_text(),
        json!(statuses),
        json!([
            cloud_pipeline(62, "rerun", HEAD, "SUCCESSFUL"),
            into(61, "release", "SUCCESSFUL"),
            into(60, "main", "FAILED")
        ]),
    );

    // It is not known which pull request the rerun was for: the failed run stays.
    assert!(checks_line(&text).starts_with("checks: failing"), "{text}");
}

#[test]
fn the_workspace_summary_says_the_checks_have_not_started_for_a_head_just_pushed() {
    let user = User::new().with_fake_bkt();
    bitbucket_fixture(&user);
    cloud_script(
        &user,
        &now_text(),
        Value::Null,
        json!([cloud_pipeline(
            40,
            "pull request",
            "0000000aaaa",
            "SUCCESSFUL"
        )]),
    );

    let output = user.run(&["workspace", "show", "app", "login"]);
    let text = String::from_utf8_lossy(&output.stdout).into_owned();

    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("#12 open into main, checks not started"),
        "{text}"
    );
    assert!(!text.contains("no checks"), "{text}");
}

#[test]
fn a_declared_bitbucket_cloud_and_data_center_repository_is_read_and_an_old_forges_table_is_not() {
    let user = User::new()
        .with_fake_gh()
        .with_fake_bkt()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);

    let declared = forge(&user);
    // The table that named Data Center hosts before, in place of `web`'s declaration.
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    let line = "forge = { kind = \"bitbucket-data-center\", host = \"bitbucket.example.com\", \
        repository = \"APP/web\" }\n";
    assert!(text.contains(line), "{text}");
    let text = text.replace(line, "") + "\n[forges]\nbitbucket = [\"bitbucket.example.com\"]\n";
    std::fs::write(&file, text).unwrap();
    let shown = user.call("project.show", json!({"name": "app"})).unwrap();
    user.call("test.advance", json!({"ms": 61_000})).unwrap();
    let old = forge(&user);

    let api = repository(&declared, "api");
    assert_eq!(api["forge"], "bitbucket");
    assert_eq!(api["repository"], "acme/api");
    let web = repository(&declared, "web");
    assert_eq!(web["forge"], "bitbucket", "{web}");
    assert_eq!(web["repository"], "APP/web");
    let lib = repository(&declared, "lib");
    assert_eq!(lib["forge"], Value::Null);
    assert_eq!(lib["note"], NO_FORGE);
    // Neither is ever asked of `gh`.
    assert!(gh_calls(&user).is_empty(), "{:?}", gh_calls(&user));
    // An old `[forges]` table is read as nothing set, and said.
    assert!(
        shown["obsolete"][0]
            .as_str()
            .unwrap()
            .starts_with("forges: no longer read"),
        "{shown}"
    );
    let web = repository(&old, "web");
    assert_eq!(web["forge"], Value::Null, "{web}");
    assert_eq!(
        web["note"],
        format!("{NO_FORGE} (the project's [forges] table is no longer read)")
    );
}

#[test]
fn a_cloud_branch_shows_its_newest_own_pull_request_with_reviewers_checks_and_comments() {
    let user = User::new().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);

    let forge = forge(&user);

    assert_eq!(forge["problem"], Value::Null, "{forge}");
    let api = repository(&forge, "api");
    assert_eq!(api["error"], Value::Null, "{api}");
    assert_eq!(
        api["pull_request"],
        json!({
            "number": 12,
            "title": "Add the login page",
            "state": "open",
            "head": "app/login",
            "base": "main",
            "mergeable": null,
            "url": "https://bitbucket.org/acme/api/pull-requests/12",
            "review": "changes requested",
            "checks": [{"name": "build", "state": "passing"}, {"name": "lint", "state": "pending"}],
            "mark": "pending",
            "comments": 1,
            "reviewers": [{"name": "Bob", "state": "changes requested"}]
        })
    );
    // `--context` names the host and the repository is named by flags: the daemon depends on
    // neither its working folder nor the user's active context.
    let calls = bkt_calls(&user);
    for call in [
        "context list --json",
        "pr list --context cloud --workspace acme --repo api --state all --limit 50 --json",
        "pr checks 12 --context cloud --workspace acme --repo api --json",
        "api /repositories/acme/api/pullrequests/12 --context cloud",
        "api /repositories/acme/api/pullrequests/12/comments --context cloud --param pagelen=50",
    ] {
        assert!(calls.contains(&call.to_owned()), "{call} in {calls:?}");
    }
}

#[test]
fn a_data_center_branch_shows_its_pull_request_with_reviewers_checks_and_comments() {
    let user = User::new().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);

    let forge = forge(&user);

    let web = repository(&forge, "web");
    assert_eq!(web["error"], Value::Null, "{web}");
    assert_eq!(
        web["pull_request"],
        json!({
            "number": 7,
            "title": "Add the login form",
            "state": "open",
            "head": "app/login",
            "base": "main",
            "mergeable": null,
            "url": "https://bitbucket.example.com/projects/APP/repos/web/pull-requests/7",
            "review": "review required",
            "checks": [{"name": "Jenkins", "state": "failing"}],
            "mark": "failing",
            "comments": 2,
            "reviewers": [
                {"name": "Bob", "state": "approved", "handle": "bob"},
                {"name": "Carol", "state": "pending", "handle": "carol"}
            ]
        })
    );
    let calls = bkt_calls(&user);
    for call in [
        "pr list --context work --project APP --repo web --state all --limit 50 --json",
        "pr checks 7 --context work --project APP --repo web --json",
        "api /rest/api/1.0/projects/APP/repos/web/pull-requests/7/activities --context work --param limit=50",
    ] {
        assert!(calls.contains(&call.to_owned()), "{call} in {calls:?}");
    }
    // One list of contexts serves every repository of the read.
    assert_eq!(
        calls.iter().filter(|c| *c == "context list --json").count(),
        1,
        "{calls:?}"
    );
}

#[test]
fn a_branch_with_no_pull_request_or_only_closed_and_declined_ones_is_said_as_such() {
    let user = User::new().with_fake_bkt();
    bitbucket_fixture(&user);
    user.bkt_script(json!({
        "contexts": contexts(),
        "pulls": {"APP/web": [dc_pull(7, "app/login", "DECLINED")]},
        "api": {"/rest/api/1.0/projects/APP/repos/web/pull-requests/7/activities": {"values": []}}
    }));

    let forge = forge(&user);

    assert_eq!(repository(&forge, "api")["pull_request"], Value::Null);
    assert_eq!(repository(&forge, "api")["error"], Value::Null);
    let web = repository(&forge, "web");
    assert_eq!(web["pull_request"]["state"], "closed", "{web}");
    assert_eq!(web["pull_request"]["review"], "review required");
}

#[test]
fn bkt_missing_is_said_once_for_bitbucket_and_github_is_still_read() {
    // A PATH with git and the fake `gh` and no `bkt` at all, the machine's own included.
    let user = User::new().with_fake_gh();
    std::fs::create_dir(user.path("bin")).unwrap();
    std::os::unix::fs::symlink(common::program("git"), user.path("bin/git")).unwrap();
    let path = format!(
        "{}:{}",
        user.path("gh-bin").display(),
        user.path("bin").display()
    );
    let user = user.with_env("PATH", &path);
    fixture_at(
        &user,
        &[
            ("api", "git@github.com:acme/api.git"),
            ("web", "git@bitbucket.org:acme/web.git"),
            ("lib", "git@bitbucket.org:acme/lib.git"),
        ],
    );
    one_pull_request(&user, pull(12, "Add the login page"));

    let forge = forge(&user);

    let problem = forge["problem"].as_str().expect("a problem is said");
    assert!(
        problem.contains("Flottille cannot find bkt, Bitbucket's command line"),
        "{problem}"
    );
    assert!(problem.contains("bkt auth login"), "what to do: {problem}");
    assert_eq!(problem.matches("bkt, Bitbucket's").count(), 1, "{problem}");
    assert_eq!(
        repository(&forge, "api")["pull_request"]["number"],
        12,
        "GitHub is read all the same"
    );
    assert_eq!(repository(&forge, "web")["error"], Value::Null);
}

#[test]
fn a_host_bkt_has_no_context_for_is_said_with_what_to_do_and_nothing_else_is_asked() {
    let user = User::new().with_fake_bkt();
    bitbucket_fixture(&user);
    // Only the Cloud host is known to `bkt`.
    user.bkt_script(
        json!({"contexts": [{"name": "cloud", "host": "bitbucket.org"}],
        "pulls": {"acme/api": [cloud_pull(12, "app/login", "OPEN")]},
        "api": {"/repositories/acme/api/pullrequests/12": {"participants": []},
            "/repositories/acme/api/pullrequests/12/comments": {"values": []}}}),
    );

    let forge = forge(&user);

    let problem = forge["problem"].as_str().expect("a problem is said");
    assert!(
        problem.contains("bkt has no context for bitbucket.example.com"),
        "{problem}"
    );
    assert!(problem.contains("`bkt auth login"), "{problem}");
    assert_eq!(
        repository(&forge, "api")["pull_request"]["number"],
        12,
        "the host bkt knows is read"
    );
    assert!(
        !bkt_calls(&user).iter().any(|call| call.contains("APP")),
        "{:?}",
        bkt_calls(&user)
    );
}

#[test]
fn a_bkt_call_that_fails_is_the_repository_s_error_and_never_hides_the_others() {
    let user = User::new().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    script["fail"] = json!({"acme/api": "Error: 502 Bad Gateway"});
    user.bkt_script(script);

    let forge = forge(&user);

    let api = repository(&forge, "api");
    assert!(
        api["error"].as_str().unwrap().contains("502 Bad Gateway"),
        "{api}"
    );
    assert_eq!(repository(&forge, "web")["pull_request"]["number"], 7);
}

#[test]
fn a_marked_comment_of_a_pull_request_is_shown_as_posted_by_an_agent_without_its_marker() {
    let user = User::with_fake_agent().with_fake_gh();
    fixture(&user);
    let mut marked = pull(12, "Add the login page");
    marked["comments"] = json!([
        {"author": {"login": "kris"}, "body": format!("Rebased on main\n\n{MARKER}")},
        {"author": {"login": "kris"}, "body": "Thanks"}
    ]);
    one_pull_request(&user, marked);
    let (_, mcp) = agent_in(&user, Some("login"));

    let full = mcp.call("forge", json!({"action": "show", "detail": "full"}));

    assert!(!full.error, "{}", full.text);
    assert!(
        full.text
            .contains("- kris (posted by an agent): Rebased on main\n"),
        "{}",
        full.text
    );
    assert!(full.text.contains("- kris: Thanks"), "{}", full.text);
    assert!(!full.text.contains("flottille -->"), "{}", full.text);
}

#[test]
fn forge_read_returns_the_bitbucket_pull_requests_of_the_workspace() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show", "detail": "full"}));

    assert!(!answer.error, "{}", answer.text);
    for said in [
        "api (acme/api): pull request #12, open, app/login into main: Add the login page",
        "https://bitbucket.org/acme/api/pull-requests/12",
        "review: changes requested",
        "reviewers: Bob changes requested",
        "checks: pending (build passing, lint pending)",
        "- Alice: Looks good to me",
        "web (APP/web): pull request #7, open, app/login into main: Add the login form",
        "review: review required",
        "reviewers: Bob (bob) approved, Carol (carol) pending",
        "checks: failing (Jenkins failing)",
        "- Carol: Rename the form",
        "- Alice: Done",
        &format!("lib: {NO_FORGE}."),
    ] {
        assert!(answer.text.contains(said), "{said} in {}", answer.text);
    }
    assert!(!answer.text.contains("Never mind"), "a deleted comment");
    // Through the gate, allowed: nothing was held for the user.
    let listed = user.call("approval.list", json!({})).unwrap();
    assert!(listed["requests"].as_array().unwrap().is_empty());
}

#[test]
fn workspace_show_prints_the_bitbucket_pull_request_as_it_does_a_github_one() {
    let user = User::new().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);

    let output = user.run(&["workspace", "show", "app", "login"]);
    let text = String::from_utf8_lossy(&output.stdout).into_owned();

    assert!(output.status.success(), "{text}");
    assert!(
        text.contains(
            "Pull requests:\n  api (acme/api): #12 open into main, checks pending, changes \
             requested, 1 comment: Add the login page\n    https://bitbucket.org/acme/api/pull-requests/12\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("  web (APP/web): #7 open into main, checks failing, review required, 2 comments: Add the login form\n"),
        "{text}"
    );
}

#[test]
fn no_token_reaches_an_agent_and_the_daemon_never_asks_bkt_for_one() {
    let token = "bkt_fakefakefakefakefakefake0078";
    let user = User::with_fake_agent()
        .with_fake_bkt()
        .with_env("BKT_TOKEN", token)
        .with_env("BKT_CONFIG_DIR", "/the/users/own/bkt");
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);
    // A title holding the token: what `bkt` prints is masked before it is shown or stored.
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    script["pulls"]["acme/api"][1]["title"] = json!(format!("Leak {token}"));
    user.bkt_script(script);
    user.fake_script(json!({"turns": [{"when": "hello", "do": [
        {"say": "token=<"}, {"say_variable": "BKT_TOKEN"}, {"say": ">"},
        {"say": "dir=<"}, {"say_variable": "BKT_CONFIG_DIR"}, {"say": ">"}
    ]}]}));
    let (id, mcp) = agent_in(&user, Some("login"));

    let read = mcp.call("forge", json!({"action": "show"}));
    let state = forge(&user);

    assert!(!read.text.contains(token), "{}", read.text);
    assert!(read.text.contains("Leak [masked]"), "{}", read.text);
    assert!(!state.to_string().contains(token), "{state}");
    // The daemon's `bkt` is the user's own, signed in their way.
    assert!(
        user.bkt_received()
            .iter()
            .all(|call| call["env"]["BKT_TOKEN"] == token
                && call["env"]["BKT_CONFIG_DIR"] == "/the/users/own/bkt"),
        "the daemon runs bkt with the user's own environment"
    );
    // The agent's process holds neither the token nor the user's configuration folder.
    eventually("the agent's turn", || {
        user.call("agent.read", json!({"agent": id})).unwrap()["lines"]
            .to_string()
            .contains("dir=<")
    });
    let said = user.call("agent.read", json!({"agent": id})).unwrap()["lines"].to_string();
    assert!(said.contains("token=<"), "{said}");
    assert!(!said.contains(token), "{said}");
    assert!(!said.contains("/the/users/own/bkt"), "{said}");
    // Never a token asked of `bkt`: of its sign-in, the daemon reads the contexts and no more.
    let calls = bkt_calls(&user);
    assert!(!calls.is_empty());
    for call in &calls {
        assert!(!call.starts_with("auth"), "{call}");
        assert!(!call.contains("token"), "{call}");
    }
}

#[test]
fn gh_host_in_the_daemon_s_environment_never_moves_a_github_call() {
    let user = User::new()
        .with_fake_gh()
        .with_env("GH_HOST", "ghe.example.com");
    fixture(&user);
    user.gh_script(json!({"pulls": {
        "acme/api": {"app/login": pull(12, "Add the login page")},
        "ghe.example.com/acme/api": {"app/login": pull(99, "Elsewhere")}
    }}));

    let forge = forge(&user);

    let api = repository(&forge, "api");
    assert_eq!(api["pull_request"]["number"], 12, "{api}");
    assert_eq!(api["repository"], "acme/api");
    let calls = gh_calls(&user);
    assert!(
        calls.iter().any(|call| call.starts_with("pr ")),
        "{calls:?}"
    );
    for call in calls.iter().filter(|call| !call.starts_with("auth status")) {
        let named = call.contains(" -R github.com/acme/")
            || (call.starts_with("api ") && call.contains(" --hostname github.com"));
        assert!(named, "{call}");
    }
}

#[test]
fn a_push_url_or_a_second_url_elsewhere_is_refused_with_its_reason() {
    let user = User::new().with_fake_gh();
    let folder = fixture(&user);
    one_pull_request(&user, pull(12, "Add the login page"));
    user.git(
        &folder.join("api"),
        &[
            "config",
            "remote.origin.pushurl",
            "git@github.com:someone/api.git",
        ],
    );
    user.git(
        &folder.join("web"),
        &[
            "remote",
            "set-url",
            "--add",
            "origin",
            "https://github.com/other/web.git",
        ],
    );

    let forge = forge(&user);

    for (path, error) in [
        (
            "api",
            "refused: api is declared on GitHub acme/api, and its remote origin: it leads to \
             github.com/someone/api, not to GitHub acme/api; nothing was asked of the forge",
        ),
        (
            "web",
            "refused: web is declared on GitHub acme/web, and its remote origin: it leads to \
             github.com/other/web, not to GitHub acme/web; nothing was asked of the forge",
        ),
    ] {
        let found = repository(&forge, path);
        assert_eq!(found["forge"], Value::Null, "{found}");
        let said = found["error"].as_str().unwrap_or_default();
        assert!(said.starts_with(error), "{said}");
    }
    assert!(
        !gh_calls(&user).iter().any(|call| call.starts_with("pr ")),
        "{:?}",
        gh_calls(&user)
    );
}

#[test]
fn a_refusal_never_shows_a_remote_url_unmasked() {
    let user = User::new()
        .with_fake_gh()
        .with_env("ACME_TOKEN", "leakedvalue123");
    let folder = fixture(&user);
    // No host: the address is not on a forge, and is said without its credentials.
    user.git(
        &folder.join("api"),
        &[
            "remote",
            "set-url",
            "origin",
            "https://alice:hunter2secret@/acme/api.git",
        ],
    );
    // A host, and a secret of the daemon's environment in its path.
    user.git(
        &folder.join("web"),
        &[
            "remote",
            "set-url",
            "origin",
            "https://bob:pa55word99@github.com/leakedvalue123/web.git",
        ],
    );
    let secrets = [
        "alice",
        "hunter2secret",
        "bob",
        "pa55word99",
        "leakedvalue123",
    ];
    let clean = |text: &str| {
        for secret in secrets {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
    };

    let forge = forge(&user);
    let settings = user
        .call("project.settings", json!({"name": "app"}))
        .unwrap();
    let (code, saving) = user
        .call(
            "project.set_settings",
            json!({"name": "app", "repositories": [
                {"path": "api", "forge": {"kind": "github", "repository": "acme/api"}}
            ]}),
        )
        .unwrap_err();

    for path in ["api", "web"] {
        let error = repository(&forge, path)["error"].as_str().unwrap();
        assert!(
            error.starts_with(&format!("refused: {path} is declared")),
            "{error}"
        );
        clean(error);
    }
    let api = repository(&forge, "api")["error"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        api.contains("it leads to https:///acme/api.git, which is not on a forge"),
        "{api}"
    );
    clean(&settings.to_string());
    assert!(
        settings.to_string().contains("which is not on a forge"),
        "{settings}"
    );
    assert_eq!(code, "refused");
    assert!(saving.starts_with("api cannot be declared"), "{saving}");
    clean(&saving);
}

#[test]
fn an_ssh_alias_is_resolved_by_ssh_and_its_real_host_checked() {
    let user = User::new()
        .with_fake_gh()
        .with_fake_ssh(&[("gh-work", "github.com"), ("gh-other", "gitlab.com")]);
    let folder = fixture(&user);
    one_pull_request(&user, pull(12, "Add the login page"));
    user.git(
        &folder.join("api"),
        &["remote", "set-url", "origin", "git@gh-work:acme/api.git"],
    );
    user.git(
        &folder.join("web"),
        &["remote", "set-url", "origin", "git@gh-other:acme/web.git"],
    );
    user.git(
        &folder.join("lib"),
        &["remote", "set-url", "origin", "git@gh-unknown:acme/lib.git"],
    );
    let declare = |path: &str, repository: &str| {
        user.call(
            "project.set_settings",
            json!({"name": "app", "repositories": [
                {"path": path, "forge": {"kind": "github", "repository": repository}}
            ]}),
        )
    };

    let saved = declare("api", "acme/api");
    let (_, other) = declare("web", "acme/web").unwrap_err();
    let (_, unknown) = declare("lib", "acme/lib").unwrap_err();
    let forge = forge(&user);

    saved.unwrap();
    assert_eq!(
        other,
        "web cannot be declared on GitHub acme/web: its remote origin: it leads to \
         gitlab.com/acme/web, not to GitHub acme/web (gh-other is an SSH alias of gitlab.com); \
         nothing was saved"
    );
    assert!(
        unknown.starts_with(
            "lib cannot be declared on GitHub acme/lib: its remote origin: it leads to \
             gh-unknown/acme/lib, not to GitHub acme/lib (ssh -G gh-unknown did not say its \
             host: "
        ),
        "{unknown}"
    );
    let api = repository(&forge, "api");
    assert_eq!(api["error"], Value::Null, "{api}");
    assert_eq!(api["pull_request"]["number"], 12, "{api}");
    // Of `ssh`, only `-G` is asked, and only for a host that is not the declared one.
    let calls = user.ssh_calls();
    assert!(calls.contains(&"-G gh-work".to_owned()), "{calls:?}");
    assert!(
        calls.iter().all(|call| call.starts_with("-G gh-")),
        "{calls:?}"
    );
}

/// What `gh pr view --json` answers for a pull request of `acme/api` whose checks are `build`
/// (passing) and the failing `jobs`, each `(name, job id)` an Actions job of the repository.
fn pull_with_failed_jobs(jobs: &[(&str, u64)]) -> Value {
    let mut checks = vec![
        json!({"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
        "conclusion": "SUCCESS", "detailsUrl": "https://github.com/acme/api/actions/runs/900/job/1"}),
    ];
    for (name, job) in jobs {
        checks.push(
            json!({"__typename": "CheckRun", "name": name, "status": "COMPLETED",
            "conclusion": "FAILURE",
            "detailsUrl": format!("https://github.com/acme/api/actions/runs/900/job/{job}")}),
        );
    }
    let mut pull = pull(12, "Add the login page");
    pull["statusCheckRollup"] = checks.into();
    pull
}

/// A job's log as `gh run view --job <id> --log-failed` prints it: the job, the step and a
/// timestamp before each line.
fn gh_log(job: &str, lines: &[String]) -> String {
    lines
        .iter()
        .enumerate()
        .map(|(at, line)| {
            format!(
                "{job}\tRun cargo test\t2026-01-01T00:00:{:02}.1234567Z {line}\n",
                at % 60
            )
        })
        .collect()
}

fn script_logs(user: &User, pull: Value, logs: Value) {
    user.gh_script(json!({"pulls": {"acme/api": {"app/login": pull}}, "logs": {"acme/api": logs}}));
}

#[test]
fn a_failed_job_s_last_lines_are_returned() {
    let user = User::with_fake_agent().with_fake_gh();
    fixture(&user);
    let lines: Vec<String> = [
        "\u{1b}[36;1mcargo test\u{1b}[0m",
        "test login::form ... \u{1b}[31mFAILED\u{1b}[0m",
        "thread 'login::form' panicked at src/login.rs:42:9:",
        "assertion `left == right` failed",
        "error: test failed, to rerun pass `--lib`",
    ]
    .map(String::from)
    .to_vec();
    script_logs(
        &user,
        pull_with_failed_jobs(&[("test", 456)]),
        json!({"456": gh_log("test", &lines)}),
    );
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));

    assert!(!answer.error, "{}", answer.text);
    for said in [
        "failed jobs (1):",
        "- test: the last 5 of 5 lines of its log:",
        "    test login::form ... FAILED",
        "    thread 'login::form' panicked at src/login.rs:42:9:",
        "    error: test failed, to rerun pass `--lib`",
    ] {
        assert!(answer.text.contains(said), "{said} in {}", answer.text);
    }
    // Colours, timestamps and the job's and step's names before each line are noise.
    for noise in ["\u{1b}", "2026-01-01T", "Run cargo test"] {
        assert!(!answer.text.contains(noise), "{noise:?} in {}", answer.text);
    }
    // Only the failed job's log is asked, for the job the check's link names, in the repository.
    let calls = gh_calls(&user);
    let logs: Vec<&String> = calls.iter().filter(|c| c.starts_with("run view")).collect();
    assert_eq!(
        logs,
        ["run view --job 456 --log-failed -R github.com/acme/api"],
        "{calls:?}"
    );
    // The same by its number.
    let answer = mcp.call(
        "forge",
        json!({"action": "show", "repository": "api", "number": 12}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("    error: test failed, to rerun pass `--lib`"),
        "{}",
        answer.text
    );
}

#[test]
fn the_length_of_a_failed_job_s_log_is_bounded() {
    let user = User::with_fake_agent().with_fake_gh();
    fixture(&user);
    let many: Vec<String> = (1..=200).map(|n| format!("line {n:03}")).collect();
    // Ten lines of 1,000 bytes: the bytes bound cuts before the lines' does.
    let wide: Vec<String> = (1..=10)
        .map(|n| format!("{n:02}{}", "w".repeat(998)))
        .collect();
    // Three jobs filling their bytes, then more than the total allows.
    let full: Vec<String> = (1..=30)
        .map(|n| format!("{n:02} {}", "f".repeat(117)))
        .collect();
    script_logs(
        &user,
        pull_with_failed_jobs(&[
            ("many", 10),
            ("wide", 11),
            ("full-a", 12),
            ("full-b", 13),
            ("full-c", 14),
            ("full-d", 15),
            ("full-e", 16),
        ]),
        json!({"10": gh_log("many", &many), "11": gh_log("wide", &wide),
            "12": gh_log("a", &full), "13": gh_log("b", &full), "14": gh_log("c", &full),
            "15": gh_log("d", &full), "16": gh_log("e", &full)}),
    );
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));

    assert!(!answer.error, "{}", answer.text);
    let text = answer.text;
    // The last lines only, and how many there were.
    assert!(
        text.contains("- many: the last 40 of 200 lines of its log:"),
        "{text}"
    );
    assert!(text.contains("    line 200\n"), "{text}");
    assert!(text.contains("    line 161\n"), "{text}");
    assert!(!text.contains("line 160"), "{text}");
    // A job's bytes are bounded too: the oldest lines go first, whole.
    let wide_log = text
        .split("- wide:")
        .nth(1)
        .and_then(|rest| rest.split("\n  - ").next())
        .unwrap();
    assert!(
        wide_log.contains("the last 3 of 10 lines of its log"),
        "{wide_log}"
    );
    assert!(wide_log.contains("10www"), "{wide_log}");
    assert!(!wide_log.contains("06www"), "{wide_log}");
    assert!(wide_log.len() <= 4000 + 200, "{} bytes", wide_log.len());
    // The whole is bounded, and what it leaves out is said, never silently dropped.
    let jobs = text.split("failed jobs").nth(1).unwrap();
    // The call that reads a whole log (about 120 bytes each, five at most) is beside the lines.
    assert!(
        jobs.len() <= 12_000 + 1_500 + 5 * 130,
        "{} bytes",
        jobs.len()
    );
    for left_out in ["full-d", "full-e"] {
        let said = format!("- {left_out}: no log: at most 5 logs and 12000 bytes are given");
        assert!(text.contains(&said), "{said} in {text}");
    }
    // At most five logs are asked of `gh`; the others are named.
    let asked = gh_calls(&user)
        .into_iter()
        .filter(|call| call.starts_with("run view"))
        .count();
    assert_eq!(asked, 5, "{text}");
}

#[test]
fn a_secret_in_a_failed_job_s_log_is_masked() {
    let user = User::with_fake_agent().with_fake_gh();
    fixture(&user);
    let token = "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let lines: Vec<String> = [
        format!("curl -H 'Authorization: token {token}'"),
        "error: 401".into(),
    ]
    .to_vec();
    script_logs(
        &user,
        pull_with_failed_jobs(&[("deploy", 456)]),
        json!({"456": gh_log("deploy", &lines)}),
    );
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));

    assert!(!answer.error, "{}", answer.text);
    assert!(answer.text.contains("error: 401"), "{}", answer.text);
    assert!(!answer.text.contains(token), "{}", answer.text);
    assert!(answer.text.contains("[masked]"), "{}", answer.text);
}

#[test]
fn a_check_that_has_no_log_to_read_says_why() {
    let user = User::with_fake_agent().with_fake_gh();
    fixture(&user);
    let mut pull = pull_with_failed_jobs(&[("gone", 77)]);
    pull["statusCheckRollup"].as_array_mut().unwrap().extend([
        // A commit status of another CI, and one with no link at all.
        json!({"__typename": "StatusContext", "context": "ci/outside", "state": "FAILURE",
            "targetUrl": "https://ci.example.com/builds/5"}),
        json!({"__typename": "StatusContext", "context": "ci/bare", "state": "ERROR"}),
    ]);
    // The log of job 77 is gone: GitHub keeps them for a while only.
    script_logs(&user, pull, json!({}));
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));

    assert!(!answer.error, "{}", answer.text);
    for said in [
        "failed jobs (3):",
        "- gone: no log: gh run view failed: failed to get run log: log not found",
        "- ci/outside: no log: it is not a GitHub Actions job, see https://ci.example.com/builds/5",
        "- ci/bare: no log: it is not a GitHub Actions job",
    ] {
        assert!(answer.text.contains(said), "{said} in {}", answer.text);
    }
}

#[test]
fn a_pull_request_with_no_failed_job_asks_for_no_log() {
    let user = User::with_fake_agent().with_fake_gh();
    fixture(&user);
    one_pull_request(&user, pull(12, "Add the login page"));
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));

    assert!(!answer.error, "{}", answer.text);
    assert!(!answer.text.contains("failed jobs"), "{}", answer.text);
    assert!(
        gh_calls(&user)
            .iter()
            .all(|call| !call.starts_with("run view")),
        "{:?}",
        gh_calls(&user)
    );
}

#[test]
fn a_forge_without_logs_says_so() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show", "repository": "web"}));

    assert!(!answer.error, "{}", answer.text);
    for said in [
        "checks: failing (Jenkins failing)",
        "failed jobs (1):",
        "- Jenkins: no log: bkt gives no job logs, read it on Bitbucket",
    ] {
        assert!(answer.text.contains(said), "{said} in {}", answer.text);
    }
    // Nothing was asked of Bitbucket for it.
    assert!(
        bkt_calls(&user).iter().all(|call| !call.contains("log")),
        "{:?}",
        bkt_calls(&user)
    );
}

/// `bitbucket_pull_requests`, with the pull request 12 of `acme/api` failing on `checks`.
fn bitbucket_failed_checks(user: &User, checks: Value) {
    bitbucket_pull_requests(user);
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    script["checks"]["acme/api"]["12"] = checks;
    user.bkt_script(script);
}

/// Adds the steps and the logs of Pipelines' build 31 of `acme/api` to the fake `bkt`'s script.
fn bitbucket_build(user: &User, steps: Value, logs: Value) {
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    script["steps"]["acme/api"]["31"] = steps;
    script["logs"]["acme/api"]["31"] = logs;
    user.bkt_script(script);
}

const BUILD_31: &str = "https://bitbucket.org/acme/api/pipelines/results/31";
const SETUP_STEP: &str = "{11111111-1111-1111-1111-111111111111}";
const TEST_STEP: &str = "{22222222-2222-2222-2222-222222222222}";

#[test]
fn the_failed_step_of_a_bitbucket_cloud_check_gives_the_end_of_its_log_masked() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_failed_checks(
        &user,
        json!([
            {"state": "SUCCESSFUL", "key": "lint", "name": "lint", "url": "https://x"},
            {"state": "FAILED", "key": "pipelines", "name": "Pipeline #31", "url": BUILD_31}
        ]),
    );
    let token = "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let log: String = (1..=60)
        .map(|n| format!("compiling crate {n}\n"))
        .chain([
            format!("curl -H 'Authorization: token {token}'\n"),
            "error: test failed, to rerun pass `--lib`\n".to_owned(),
        ])
        .collect();
    bitbucket_build(
        &user,
        json!([
            {"uuid": SETUP_STEP, "name": "setup", "state": {"name": "COMPLETED", "result": {"name": "SUCCESSFUL"}}},
            {"uuid": TEST_STEP, "name": "test", "state": {"name": "COMPLETED", "result": {"name": "FAILED"}}}
        ]),
        json!({SETUP_STEP: "all fine\n", TEST_STEP: log}),
    );
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));

    assert!(!answer.error, "{}", answer.text);
    for said in [
        "failed jobs (1):",
        "- Pipeline #31: the last 40 of 62 lines of its log:",
        "    error: test failed, to rerun pass `--lib`",
        "[masked]",
    ] {
        assert!(answer.text.contains(said), "{said} in {}", answer.text);
    }
    assert!(!answer.text.contains(token), "{}", answer.text);
    assert!(
        !answer.text.contains("compiling crate 1\n"),
        "{}",
        answer.text
    );
    // The failed step's log, by the build number the check's link names.
    assert!(
        bkt_calls(&user).contains(&format!(
            "pipeline logs 31 --context cloud --workspace acme --repo api --step {TEST_STEP}"
        )),
        "{:?}",
        bkt_calls(&user)
    );
}

#[test]
fn a_failed_job_says_how_to_read_its_whole_log() {
    // GitHub: the run and the job the check's link names.
    let user = User::with_fake_agent().with_fake_gh();
    fixture(&user);
    let lines = ["cargo test".to_owned(), "error: test failed".to_owned()];
    script_logs(
        &user,
        pull_with_failed_jobs(&[("test", 456)]),
        json!({"456": gh_log("test", &lines)}),
    );
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(
            "    Read the whole log with forge {\"action\": \"run_logs\", \"repository\": \"api\", \"run\": 900, \"step\": \"456\"}."
        ),
        "{}",
        answer.text
    );

    // Bitbucket: the build and the failed step's uuid.
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_failed_checks(
        &user,
        json!([{"state": "FAILED", "key": "pipelines", "name": "Pipeline #31", "url": BUILD_31}]),
    );
    bitbucket_build(
        &user,
        json!([{"uuid": TEST_STEP, "name": "test", "state": {"name": "COMPLETED", "result": {"name": "FAILED"}}}]),
        json!({TEST_STEP: "+ cargo test\nerror: test failed\n"}),
    );
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(&format!(
            "    Read the whole log with forge {{\"action\": \"run_logs\", \"repository\": \"api\", \"run\": 31, \"step\": \"{TEST_STEP}\"}}."
        )),
        "{}",
        answer.text
    );
    // A job with no log has no whole log to read.
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_failed_checks(
        &user,
        json!([{"state": "FAILED", "key": "ci", "name": "Jenkins", "url": "https://ci.example.com/builds/5"}]),
    );
    let (_, mcp) = agent_in(&user, Some("login"));
    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));
    assert!(
        !answer.text.contains("Read the whole log"),
        "{}",
        answer.text
    );
}

#[test]
fn secrets_in_the_kept_lines_are_masked() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_failed_checks(
        &user,
        json!([{"state": "FAILED", "key": "pipelines", "name": "Pipeline #31", "url": BUILD_31}]),
    );
    let token = "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let log = format!(
        "Images used:\n+ cargo build\n+ ./deploy.sh\ncurl -H 'Authorization: token {token}'\n\
         error: upload refused\nSearching for test report files in directories named [test-results] \
         down to a depth of 4\nUploading cache cargo\n"
    );
    bitbucket_build(
        &user,
        json!([{"uuid": TEST_STEP, "name": "test", "state": {"name": "COMPLETED", "result": {"name": "FAILED"}}}]),
        json!({TEST_STEP: log}),
    );
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));

    assert!(!answer.error, "{}", answer.text);
    for said in [
        "- Pipeline #31: the last 3 of 3 lines of the failing command's output:",
        "    + ./deploy.sh",
        "    error: upload refused",
        "[masked]",
    ] {
        assert!(answer.text.contains(said), "{said} in {}", answer.text);
    }
    for left_out in [token, "+ cargo build", "Uploading cache", "Images used"] {
        assert!(
            !answer.text.contains(left_out),
            "{left_out} in {}",
            answer.text
        );
    }
}

#[test]
fn a_bitbucket_cloud_check_of_another_ci_says_it_is_not_a_pipelines_build() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_failed_checks(
        &user,
        json!([
            {"state": "FAILED", "key": "ci", "name": "Jenkins", "url": "https://ci.example.com/builds/5"},
            // A Pipelines build of another repository is not read either.
            {"state": "FAILED", "key": "other", "name": "Other", "url": "https://bitbucket.org/acme/lib/pipelines/results/31"}
        ]),
    );
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show", "repository": "api"}));

    assert!(!answer.error, "{}", answer.text);
    for said in [
        "- Jenkins: no log: it is not a Bitbucket Pipelines build, see https://ci.example.com/builds/5",
        "- Other: no log: it is not a Bitbucket Pipelines build, see https://bitbucket.org/acme/lib/pipelines/results/31",
    ] {
        assert!(answer.text.contains(said), "{said} in {}", answer.text);
    }
    // The pipelines are listed for the CI durations; no step or log is read.
    assert!(
        bkt_calls(&user)
            .iter()
            .all(|call| !call.starts_with("pipeline view") && !call.starts_with("pipeline logs")),
        "{:?}",
        bkt_calls(&user)
    );
}

// Page sizes: Bitbucket Cloud refuses a `pagelen` above its endpoint's maximum (`400 Bad Request:
// Invalid pagelen`), and the fake `bkt` does the same above 50 (#209).

/// Adds the body `bkt api <path>` answers to the fake `bkt`'s script.
fn bkt_api(user: &User, path: &str, body: Value) {
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    script["api"][path] = body;
    user.bkt_script(script);
}

/// Every page size the daemon asked of `bkt`: `--limit`, `pagelen=` and `limit=`.
fn page_sizes(user: &User) -> Vec<usize> {
    bkt_calls(user)
        .iter()
        .flat_map(|call| call.split(' ').map(str::to_owned).collect::<Vec<_>>())
        .filter_map(|word| {
            word.strip_prefix("pagelen=")
                .or_else(|| word.strip_prefix("limit="))
                .and_then(|n| n.parse().ok())
        })
        .chain(bkt_calls(user).iter().filter_map(|call| {
            let words: Vec<&str> = call.split(' ').collect();
            let at = words.iter().position(|w| *w == "--limit")?;
            words.get(at + 1)?.parse().ok()
        }))
        .collect()
}

fn cloud_comments(count: usize) -> Value {
    let values: Vec<Value> = (1..=count)
        .map(|n| {
            json!({"content": {"raw": format!("Comment {n}")}, "user": {"display_name": "Alice"},
                "deleted": false})
        })
        .collect();
    json!({"values": values})
}

/// The pull request `workspace.forge` reads, the minute its cache holds having passed.
fn the_pull_request_of(user: &User, name: &str) -> Value {
    user.call("test.advance", json!({"ms": 61_000})).unwrap();
    repository(&forge(user), name)["pull_request"].clone()
}

#[test]
fn bitbucket_forge_list_answers_the_pull_requests_within_the_page_maximum() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);
    let (_, mcp) = agent_in(&user, None);

    let answer = mcp.call("forge", json!({"action": "list"}));

    assert!(!answer.error, "{}", answer.text);
    for said in [
        "- #12 open, app/login into main: Add the login page",
        "- #13 open, app/other into main: Add the login page",
        "- #7 open, app/login into main: Add the login form",
    ] {
        assert!(answer.text.contains(said), "{said} in {}", answer.text);
    }
    assert!(!answer.text.contains("Invalid pagelen"), "{}", answer.text);
    assert!(
        !answer.text.contains("Only the newest"),
        "a short list is not cut: {}",
        answer.text
    );
    assert!(
        page_sizes(&user).iter().all(|n| *n <= 50),
        "{:?}",
        page_sizes(&user)
    );
}

#[test]
fn bitbucket_forge_list_says_when_the_repository_holds_more_than_the_newest_it_reads() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    script["pulls"]["acme/api"] = (1..=50)
        .map(|id| cloud_pull(id, "app/login", "OPEN"))
        .collect();
    user.bkt_script(script);
    let (_, mcp) = agent_in(&user, None);

    let answer = mcp.call("forge", json!({"action": "list"}));

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(
            "Only the newest 50 pull requests are read; older ones, if any, are not listed."
        ),
        "{}",
        answer.text
    );
    // Data Center holds two: its list is not cut.
    assert_eq!(
        answer.text.matches("Only the newest").count(),
        1,
        "{}",
        answer.text
    );
}

#[test]
fn bitbucket_forge_show_of_a_pull_request_by_its_number_answers_it() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);
    let (_, mcp) = agent_in(&user, None);

    let cloud = mcp.call(
        "forge",
        json!({"action": "show", "repository": "api", "number": 12}),
    );
    let data_center = mcp.call(
        "forge",
        json!({"action": "show", "repository": "web", "number": 7}),
    );

    assert!(!cloud.error, "{}", cloud.text);
    assert!(
        cloud
            .text
            .contains("pull request #12, open, app/login into main"),
        "{}",
        cloud.text
    );
    assert!(!data_center.error, "{}", data_center.text);
    assert!(
        data_center.text.contains("pull request #7, open"),
        "{}",
        data_center.text
    );
    assert!(
        page_sizes(&user).iter().all(|n| *n <= 50),
        "{:?}",
        page_sizes(&user)
    );
}

/// The time Data Center's activities of `closed_bitbucket_pulls` are told from, in milliseconds.
const CLOSED_AT: u64 = 1_700_000_000_000;

/// A Bitbucket script with closed pull requests: Cloud's #20 declined with a reason by Carol, #21
/// merged by Bob (who commented before: not a closing comment), #22 merged by Bob and #23
/// declined with a reason, both naming no one; Data Center's #30 merged by Bob (a comment ten
/// seconds before it, his "LGTM" an hour before, his thanks after), #31 declined by Bob who only
/// commented two hours before, and #32 merged by Bob whose activities give no time.
fn closed_bitbucket_pulls(user: &User) {
    let cloud_comment = |name: &str, text: &str| json!({"content": {"raw": text}, "user": {"display_name": name}, "deleted": false});
    let activity = |action: &str, name: &str, text: Option<&str>, ago_ms: Option<i64>| {
        let mut activity = match text {
            Some(text) => json!({"action": action, "comment": {"text": text,
                "author": {"displayName": name}, "comments": []}}),
            None => json!({"action": action, "user": {"displayName": name}}),
        };
        if let Some(ago) = ago_ms {
            activity["createdDate"] = json!(CLOSED_AT.checked_add_signed(-ago).unwrap());
        }
        activity
    };
    user.bkt_script(json!({
        "contexts": contexts(),
        "pulls": {
            "acme/api": [cloud_pull(20, "app/a", "DECLINED"), cloud_pull(21, "app/b", "MERGED"),
                cloud_pull(22, "app/c", "MERGED"), cloud_pull(23, "app/d", "DECLINED")],
            "APP/web": [dc_pull(30, "app/d", "MERGED"), dc_pull(31, "app/e", "DECLINED"),
                dc_pull(32, "app/f", "MERGED")]
        },
        "checks": {"acme/api": {}, "APP/web": {}},
        "api": {
            "/repositories/acme/api/pullrequests/20": {"participants": [],
                "reason": "Superseded by the rewrite", "closed_by": {"display_name": "Carol"}},
            "/repositories/acme/api/pullrequests/20/comments": {"values": [
                cloud_comment("Alice", "Why?")]},
            "/repositories/acme/api/pullrequests/21": {"participants": [],
                "reason": "", "closed_by": {"display_name": "Bob"}},
            "/repositories/acme/api/pullrequests/21/comments": {"values": [
                cloud_comment("Alice", "Looks good"),
                cloud_comment("Bob", "Merging after the freeze")]},
            "/repositories/acme/api/pullrequests/22": {"participants": []},
            "/repositories/acme/api/pullrequests/22/comments": {"values": []},
            "/repositories/acme/api/pullrequests/23": {"participants": [],
                "reason": "Out of date"},
            "/repositories/acme/api/pullrequests/23/comments": {"values": []},
            "/rest/api/1.0/projects/APP/repos/web/pull-requests/30/activities": {"values": [
                activity("COMMENTED", "Bob", Some("Thanks all"), Some(-5_000)),
                activity("MERGED", "Bob", None, Some(0)),
                activity("COMMENTED", "Bob", Some("Merging after the freeze"), Some(10_000)),
                activity("COMMENTED", "Alice", Some("Ship it"), Some(20_000)),
                activity("COMMENTED", "Bob", Some("LGTM"), Some(3_600_000))]},
            "/rest/api/1.0/projects/APP/repos/web/pull-requests/31/activities": {"values": [
                activity("DECLINED", "Bob", None, Some(0)),
                activity("COMMENTED", "Alice", Some("Why?"), Some(5_000)),
                activity("COMMENTED", "Bob", Some("I will look"), Some(7_200_000))]},
            "/rest/api/1.0/projects/APP/repos/web/pull-requests/32/activities": {"values": [
                activity("MERGED", "Bob", None, None),
                activity("COMMENTED", "Bob", Some("Done"), None)]}
        }
    }));
}

#[test]
fn show_of_a_closed_pull_request_has_its_closing_comment_on_bitbucket() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    closed_bitbucket_pulls(&user);
    let (_, mcp) = agent_in(&user, None);
    let show = |repository: &str, number: u64| {
        let answer = mcp.call(
            "forge",
            json!({"action": "show", "repository": repository, "number": number,
                "detail": "full"}),
        );
        assert!(!answer.error, "{}", answer.text);
        answer.text
    };

    let declined = show("api", 20);
    let old_comment = show("api", 21);
    let nobody_said = show("api", 22);
    let no_closer = show("api", 23);
    let data_center = show("web", 30);
    let data_center_old = show("web", 31);
    let data_center_untimed = show("web", 32);

    // Cloud: the reason it was declined with, said with its author when the page names one and
    // without when it does not.
    assert!(
        declined.contains("closing comment (Carol): Superseded by the rewrite"),
        "{declined}"
    );
    assert!(
        no_closer.contains("closing comment: Out of date"),
        "{no_closer}"
    );
    // Data Center: the closer's comment of the minute before, not the one of an hour before nor
    // their thanks after.
    assert!(
        data_center.contains("closing comment (Bob): Merging after the freeze"),
        "{data_center}"
    );
    // The others are no closing comment: an old one, or one nothing dates.
    for none in [
        &old_comment,
        &nobody_said,
        &data_center_old,
        &data_center_untimed,
    ] {
        assert!(!none.contains("closing comment"), "{none}");
    }
}

#[test]
fn show_of_a_closed_pull_request_has_its_comment_count_on_bitbucket() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    closed_bitbucket_pulls(&user);
    let (_, mcp) = agent_in(&user, None);

    let cloud = mcp.call(
        "forge",
        json!({"action": "show", "repository": "api", "number": 21}),
    );
    let data_center = mcp.call(
        "forge",
        json!({"action": "show", "repository": "web", "number": 30}),
    );

    assert!(
        cloud.text.contains("comments: 2, read them with"),
        "{}",
        cloud.text
    );
    assert!(
        data_center.text.contains("comments: 4, read them with"),
        "{}",
        data_center.text
    );
}

#[test]
fn bitbucket_forge_subscribe_to_a_pull_request_is_accepted() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call(
        "forge",
        json!({"action": "subscribe", "repository": "api", "events": ["checks"]}),
    );

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.to_lowercase().contains("subscribed"),
        "{}",
        answer.text
    );
    assert!(
        page_sizes(&user).iter().all(|n| *n <= 50),
        "{:?}",
        page_sizes(&user)
    );
}

#[test]
fn bitbucket_forge_show_of_a_pull_request_with_no_build_status_answers_it_with_no_check() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    // The pull request 13 has no entry in `checks`: its commit has no status.
    script["api"]["/repositories/acme/api/pullrequests/13"] = json!({"participants": []});
    script["api"]["/repositories/acme/api/pullrequests/13/comments"] = json!({"values": []});
    user.bkt_script(script);
    let (_, mcp) = agent_in(&user, None);

    let answer = mcp.call(
        "forge",
        json!({"action": "show", "repository": "api", "number": 13}),
    );

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("pull request #13, open"),
        "{}",
        answer.text
    );
    assert!(
        answer
            .text
            .contains("checks: none ran on this pull request"),
        "{}",
        answer.text
    );
}

#[test]
fn bitbucket_forge_subscribe_to_a_pull_request_with_no_build_status_is_accepted() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    // The pull request 12 of `login` has no status either: its commit answers `null`.
    script["checks"]["acme/api"] = json!({});
    user.bkt_script(script);
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call(
        "forge",
        json!({"action": "subscribe", "repository": "api", "events": ["checks"]}),
    );

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.to_lowercase().contains("subscribed"),
        "{}",
        answer.text
    );
}

#[test]
fn bitbucket_forge_show_of_a_pull_request_whose_checks_cannot_be_read_is_refused() {
    let user = User::with_fake_agent().with_fake_bkt();
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    // `bkt` answers without its `statuses` key: that is not "no check ran".
    script["checks"]["acme/api"]["12"] = json!("unreadable");
    user.bkt_script(script);
    let (_, mcp) = agent_in(&user, None);

    let answer = mcp.call(
        "forge",
        json!({"action": "show", "repository": "api", "number": 12}),
    );

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("the checks of the pull request #12 could not be read"),
        "{}",
        answer.text
    );
}

#[test]
fn a_bitbucket_pull_request_with_more_comments_than_one_page_shows_them_all_up_to_the_total() {
    let user = User::new()
        .with_fake_bkt()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);
    let comments = "/repositories/acme/api/pullrequests/12/comments";
    let activities = "/rest/api/1.0/projects/APP/repos/web/pull-requests/7/activities";
    let said = |count: usize| {
        let activity = |n: usize| {
            json!({"action": "COMMENTED", "comment": {"text": format!("Comment {n}"),
                "author": {"displayName": "Carol"}, "comments": []}})
        };
        (
            cloud_comments(count),
            json!({"values": (1..=count).map(activity).collect::<Vec<_>>()}),
        )
    };

    // Seventy comments take two pages of 50, and every one is shown.
    let (cloud, dc) = said(70);
    bkt_api(&user, comments, cloud);
    bkt_api(&user, activities, dc);
    let shown = (
        the_pull_request_of(&user, "api")["comments"].clone(),
        the_pull_request_of(&user, "web")["comments"].clone(),
    );
    assert_eq!(shown, (json!(70), json!(70)));
    let calls = bkt_calls(&user);
    for call in [
        "api /repositories/acme/api/pullrequests/12/comments --context cloud --param pagelen=50",
        "api /2.0/repositories/acme/api/pullrequests/12/comments?pagelen=50&page=2 --context cloud",
        "api /rest/api/1.0/projects/APP/repos/web/pull-requests/7/activities --context work --param limit=50",
        "api /rest/api/1.0/projects/APP/repos/web/pull-requests/7/activities --context work --param limit=50 --param start=50",
    ] {
        assert!(calls.contains(&call.to_owned()), "{call} in {calls:?}");
    }

    // Up to the 100 it read before, and no more.
    let (cloud, dc) = said(150);
    bkt_api(&user, comments, cloud);
    bkt_api(&user, activities, dc);
    let shown = (
        the_pull_request_of(&user, "api")["comments"].clone(),
        the_pull_request_of(&user, "web")["comments"].clone(),
    );
    assert_eq!(shown, (json!(100), json!(100)));
    assert!(
        page_sizes(&user).iter().all(|n| *n <= 50),
        "{:?}",
        page_sizes(&user)
    );
}

#[test]
fn a_cloud_conflict_on_a_later_page_of_the_diffstat_is_found_up_to_five_hundred_files() {
    let user = User::new()
        .with_fake_bkt()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    bitbucket_fixture(&user);
    bitbucket_pull_requests(&user);
    let diffstat = "/repositories/acme/api/pullrequests/12/diffstat";
    let files = |count: usize, conflict_at: Option<usize>| {
        let file = |n: usize| {
            let status = if Some(n) == conflict_at {
                "merge conflict"
            } else {
                "modified"
            };
            json!({"status": status, "new": {"path": format!("src/{n}.rs")}})
        };
        json!({"values": (1..=count).map(file).collect::<Vec<_>>()})
    };
    let mergeable = |user: &User| the_pull_request_of(user, "api")["mergeable"].clone();

    bkt_api(&user, diffstat, files(120, None));
    let clean = mergeable(&user);
    bkt_api(&user, diffstat, files(480, Some(470)));
    let late_conflict = mergeable(&user);
    // Past the 500 files it reads, with no conflict among them, nothing is known.
    bkt_api(&user, diffstat, files(600, Some(550)));
    let unknown = mergeable(&user);

    assert_eq!(
        (clean, late_conflict, unknown),
        (json!(true), json!(false), Value::Null)
    );
    assert!(
        page_sizes(&user).iter().all(|n| *n <= 50),
        "{:?}",
        page_sizes(&user)
    );
}

/// The pull request #12 of `app/login`, as `gh pr list` and `gh pr view` answer it, changed at
/// `updated`.
fn stored_pull(title: &str, updated: &str) -> Value {
    let mut pull = pull(12, title);
    pull["updatedAt"] = updated.into();
    pull["headRefOid"] = "0123456789abcdef0123456789abcdef01234567".into();
    pull
}

#[test]
fn forge_list_answers_from_the_store_with_its_age_without_calling_gh() {
    let user = User::with_fake_agent()
        .with_fake_gh()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    fixture(&user);
    declare_proposed(&user);
    one_pull_request(
        &user,
        stored_pull("Add the login page", "2026-10-01T10:00:00Z"),
    );
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    user.call("test.advance", json!({"ms": 10 * 60_000}))
        .unwrap();
    // The forge changed since: the list says what the store holds, and how old it is.
    one_pull_request(
        &user,
        stored_pull("Renamed on GitHub", "2026-10-02T10:00:00Z"),
    );
    let (_, mcp) = agent_in(&user, None);
    let lists = || {
        gh_calls(&user)
            .iter()
            .filter(|c| c.starts_with("pr list"))
            .count()
    };
    let before = lists();

    let answer = mcp.call("forge", json!({"action": "list"}));

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("- #12 open, app/login into main: Add the login page"),
        "{}",
        answer.text
    );
    assert!(answer.text.contains("as of 10 min ago"), "{}", answer.text);
    assert_eq!(lists(), before, "{:?}", gh_calls(&user));
}

#[test]
fn forge_list_fresh_reads_a_github_repository_again() {
    let user = User::with_fake_agent()
        .with_fake_gh()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    fixture(&user);
    let opened = |title: &str| one_pull_request(&user, stored_pull(title, "2026-10-01T10:00:00Z"));
    opened("Add the login page");
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    // A workflow changed the repository since the last round.
    opened("Opened by a workflow");
    let (_, mcp) = agent_in(&user, None);

    let kept = mcp.call("forge", json!({"action": "list", "repository": "api"}));
    let fresh = mcp.call(
        "forge",
        json!({"action": "list", "repository": "api", "fresh": true}),
    );

    assert!(kept.text.contains("Add the login page"), "{}", kept.text);
    assert!(
        kept.text
            .contains("s ago; \"fresh\": true reads it again):"),
        "{}",
        kept.text
    );
    assert!(!fresh.error, "{}", fresh.text);
    assert!(
        fresh.text.contains("Opened by a workflow"),
        "{}",
        fresh.text
    );
    assert!(!fresh.text.contains(" ago"), "{}", fresh.text);
}

#[test]
fn forge_list_fresh_reads_a_bitbucket_repository_again() {
    let user = User::with_fake_agent()
        .with_fake_bkt()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    bitbucket_fixture(&user);
    let mut known = cloud_pull(12, "app/login", "OPEN");
    known["updated_on"] = "2026-10-01T10:00:00+00:00".into();
    let page = "/repositories/acme/api/pullrequests";
    let mut script = json!({
        "contexts": contexts(),
        "pulls": {"acme/api": [known]},
        "checks": {"acme/api": {"12": []}},
        "api": {
            page: {"values": [known]},
            format!("{page}/12"): {"participants": []},
            format!("{page}/12/comments"): {"values": []},
            format!("{page}/12/diffstat"): {"values": []}
        }
    });
    user.bkt_script(script.clone());
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    // A pipeline opened one since the last round.
    script["pulls"]["acme/api"] = json!([known, cloud_pull(14, "app/bump", "OPEN")]);
    user.bkt_script(script);
    let (_, mcp) = agent_in(&user, None);

    let kept = mcp.call("forge", json!({"action": "list", "repository": "api"}));
    let fresh = mcp.call(
        "forge",
        json!({"action": "list", "repository": "api", "fresh": true}),
    );

    assert!(kept.text.contains("- #12 open"), "{}", kept.text);
    assert!(!kept.text.contains("#14"), "{}", kept.text);
    assert!(
        kept.text
            .contains("s ago; \"fresh\": true reads it again):"),
        "{}",
        kept.text
    );
    assert!(!fresh.error, "{}", fresh.text);
    assert!(
        fresh.text.contains("- #14 open, app/bump into main"),
        "{}",
        fresh.text
    );
    assert!(!fresh.text.contains(" ago"), "{}", fresh.text);
}

#[test]
fn forge_show_reads_live_and_the_store_is_updated() {
    let user = User::with_fake_agent()
        .with_fake_gh()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    fixture(&user);
    declare_proposed(&user);
    one_pull_request(
        &user,
        stored_pull("Add the login page", "2026-10-01T10:00:00Z"),
    );
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    let mut renamed = stored_pull("Renamed on GitHub", "2026-10-02T10:00:00Z");
    renamed["comments"]
        .as_array_mut()
        .unwrap()
        .push(json!({"author": {"login": "carol"}, "body": "Ship it"}));
    one_pull_request(&user, renamed);
    let (_, mcp) = agent_in(&user, None);

    let answer = mcp.call(
        "forge",
        json!({"action": "show", "repository": "api", "number": 12}),
    );

    assert!(!answer.error, "{}", answer.text);
    assert!(answer.text.contains("Renamed on GitHub"), "{}", answer.text);
    let item = user
        .call(
            "items.show",
            json!({"project": "app", "kind": "pull", "id": "12", "repository": "api"}),
        )
        .unwrap();
    assert_eq!(item["title"], "Renamed on GitHub", "{item}");
    assert_eq!(item["details"]["comments"], 2, "{item}");
    let changed = stored(&user, "item.changed");
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert_eq!(
        changed[0]["data"]["changes"]["title"]["to"], "Renamed on GitHub",
        "{changed:?}"
    );
    assert_eq!(stored(&user, "item.commented").len(), 1);
}

// The reads of `forge show` (`docs/forges.md`, "How fast it is read"): a pull request's parts are
// read together, and what was read is kept for 30 s.

/// How long the fake `bkt` takes over each read of the tests below.
const SLOW: u64 = 700;

/// The Cloud pull request #12 of `api`, every read of the fake `bkt` taking `delay` ms.
fn slow_cloud(user: &User, delay: u64) {
    bitbucket_fixture(user);
    cloud_script(
        user,
        &now_text(),
        json!([{"state": "SUCCESSFUL", "key": "build", "name": "build", "url": "https://x"}]),
        json!([]),
    );
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    script["read_delay_ms"] = json!(delay);
    user.bkt_script(script);
}

/// The reads the fake `bkt` was asked, with the millisecond each started at; its `context list`
/// is not one (it reads the user's own configuration).
fn bkt_reads(user: &User) -> Vec<(String, u64)> {
    user.bkt_received()
        .iter()
        .map(|call| {
            let args: Vec<&str> = call["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap())
                .collect();
            (args.join(" "), call["at"].as_u64().unwrap())
        })
        .filter(|(call, _)| !call.starts_with("context list"))
        .collect()
}

fn show_12() -> Value {
    json!({"action": "show", "repository": "api", "number": 12})
}

/// An agent of the workspace, which may write at once (the full mode).
fn writer_in(user: &User) -> Mcp {
    let (id, mcp) = agent_in(user, Some("login"));
    let output = user.run(&["agent", "mode", &id, "full"]);
    assert!(output.status.success(), "{output:?}");
    mcp
}

#[test]
fn forge_show_reads_a_pull_request_s_parts_at_once() {
    let user = User::with_fake_agent().with_fake_bkt();
    slow_cloud(&user, SLOW);
    let (_, mcp) = agent_in(&user, Some("login"));

    let started = Instant::now();
    let answer = mcp.call("forge", show_12());
    let took = started.elapsed();

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("pull request #12, open"),
        "{}",
        answer.text
    );
    let reads = bkt_reads(&user);
    // The list, the checks, the conflicts, the page, the comments and the CI's runs.
    assert!(reads.len() >= 6, "{reads:?}");
    // Several reads started together, not one after the other (not a matter of the load)...
    let together = reads
        .iter()
        .map(|(_, at)| {
            reads
                .iter()
                .filter(|(_, other)| other >= at && other - at < SLOW / 2)
                .count()
        })
        .max()
        .unwrap();
    assert!(together >= 4, "{together} together in {reads:?}");
    // ...so the call is far from their sum, which is 6 delays at least.
    assert!(
        took < Duration::from_millis(SLOW * 5),
        "{took:?} for {} reads of {SLOW} ms",
        reads.len()
    );
}

#[test]
fn a_second_show_within_the_cache_time_reads_nothing_again() {
    let user = User::with_fake_agent().with_fake_bkt();
    slow_cloud(&user, 0);
    let (_, mcp) = agent_in(&user, Some("login"));
    let first = mcp.call("forge", show_12());
    assert!(!first.error, "{}", first.text);
    assert!(!first.text.contains("as read"), "{}", first.text);
    let before = bkt_reads(&user).len();

    let second = mcp.call("forge", show_12());

    assert!(!second.error, "{}", second.text);
    assert_eq!(bkt_reads(&user).len(), before, "{:?}", bkt_reads(&user));
    assert!(second.text.contains("as read 0 s ago"), "{}", second.text);
    assert!(
        second.text.contains("pull request #12, open"),
        "{}",
        second.text
    );
    assert!(
        second.text.contains("fresh"),
        "how to read again: {}",
        second.text
    );
}

#[test]
fn a_comment_through_flottille_drops_the_cached_pull_request() {
    let user = User::with_fake_agent().with_fake_bkt();
    slow_cloud(&user, 0);
    let mcp = writer_in(&user);
    mcp.call("forge", show_12());
    let cached = bkt_reads(&user).len();
    mcp.call("forge", show_12());
    assert_eq!(bkt_reads(&user).len(), cached, "cached before the write");

    let written = mcp.call(
        "forge",
        json!({"action": "comment", "repository": "api", "number": 12, "body": "Rebased"}),
    );
    assert!(!written.error, "{}", written.text);
    let after_write = bkt_reads(&user).len();
    let shown = mcp.call("forge", show_12());

    assert!(!shown.error, "{}", shown.text);
    assert!(
        bkt_reads(&user).len() > after_write,
        "read again: {:?}",
        bkt_reads(&user)
    );
    assert!(!shown.text.contains("as read"), "{}", shown.text);
}

#[test]
fn fresh_reads_again() {
    let user = User::with_fake_agent().with_fake_bkt();
    slow_cloud(&user, 0);
    let (_, mcp) = agent_in(&user, Some("login"));
    mcp.call("forge", show_12());
    let first = bkt_reads(&user).len();

    let mut asked = show_12();
    asked["fresh"] = json!(true);
    let again = mcp.call("forge", asked);

    assert!(!again.error, "{}", again.text);
    assert_eq!(bkt_reads(&user).len(), first * 2, "{:?}", bkt_reads(&user));
    assert!(!again.text.contains("as read"), "{}", again.text);
    // What it read is what the next show is given.
    let after = bkt_reads(&user).len();
    let next = mcp.call("forge", show_12());
    assert_eq!(bkt_reads(&user).len(), after);
    assert!(next.text.contains("as read"), "{}", next.text);
}

#[test]
fn a_full_detail_reads_again_and_a_cached_read_is_dropped_after_thirty_seconds() {
    let user = User::with_fake_agent()
        .with_fake_bkt()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    slow_cloud(&user, 0);
    let (_, mcp) = agent_in(&user, Some("login"));
    mcp.call("forge", show_12());
    let first = bkt_reads(&user).len();

    let mut full = show_12();
    full["detail"] = json!("full");
    let answer = mcp.call("forge", full);
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(bkt_reads(&user).len(), first * 2, "{:?}", bkt_reads(&user));

    user.call("test.advance", json!({"ms": 31_000})).unwrap();
    let late = mcp.call("forge", show_12());
    assert!(!late.error, "{}", late.text);
    assert_eq!(bkt_reads(&user).len(), first * 3, "{:?}", bkt_reads(&user));
    assert!(!late.text.contains("as read"), "{}", late.text);
}

#[test]
fn an_error_is_never_cached() {
    let user = User::with_fake_agent().with_fake_bkt();
    slow_cloud(&user, 0);
    let (_, mcp) = agent_in(&user, Some("login"));
    // The checks cannot be read once.
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    script["checks_fail"] = json!({"acme/api": {"12": "Error: 502 Bad Gateway"}});
    user.bkt_script(script.clone());
    let failed = mcp.call("forge", show_12());
    assert!(failed.error, "{}", failed.text);
    script["checks_fail"] = Value::Null;
    user.bkt_script(script);

    let read = mcp.call("forge", show_12());

    assert!(!read.error, "{}", read.text);
    assert!(
        read.text.contains("pull request #12, open"),
        "{}",
        read.text
    );
    assert!(!read.text.contains("as read"), "{}", read.text);
}

#[test]
fn the_developer_log_says_how_many_reads_a_forge_call_ran_and_how_long() {
    let user = User::with_fake_agent().with_fake_bkt();
    slow_cloud(&user, 300);
    let output = user.run(&["developer", "on"]);
    assert!(output.status.success(), "{output:?}");
    let (_, mcp) = agent_in(&user, Some("login"));

    mcp.call("forge", show_12());
    mcp.call("forge", show_12());

    let logged = std::fs::read_to_string(user.path("state/flottille/developer.log")).unwrap();
    let calls: Vec<Value> = logged
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|line| line["kind"] == "call" && line["tool"] == "forge")
        .collect();
    assert_eq!(calls.len(), 2, "{calls:?}");
    let read = &calls[0]["reads"];
    // The list, the checks, the conflicts, the page, the comments and the CI's runs.
    assert!(read["ran"].as_u64().unwrap() >= 6, "{read}");
    assert_eq!(read["cached"], false, "{read}");
    let slowest = read["slowest_ms"].as_u64().unwrap();
    let total = read["total_ms"].as_u64().unwrap();
    assert!(slowest >= 300, "{read}");
    // They ran together, so the call took less than their sum: the log shows both.
    assert!(
        calls[0]["duration_ms"].as_u64().unwrap() < total,
        "{}",
        calls[0]
    );
    let again = &calls[1]["reads"];
    assert_eq!(again["ran"], 0, "{again}");
    assert_eq!(again["cached"], true, "{again}");
}

// An outside service's incident (#1785, `docs/tools.md`): a forge call that fails as GitHub or
// Bitbucket Cloud failing reads that service's status page, on a server of this machine.

/// `user`, its daemon reading the status pages on `pages`.
fn reading_status(user: User, pages: &common::status_pages::StatusPages) -> User {
    user.with_env(common::status_pages::BASE, &pages.base)
}

fn github_page(component: &str) -> common::status_pages::StatusPages {
    use common::status_pages::{Page, StatusPages, incident_on};
    let pages = StatusPages::start(Page::Incidents(json!([])));
    pages.set_of(
        "github",
        Page::Incidents(json!([incident_on(
            "gh1",
            "Pull requests are degraded",
            component
        )])),
    );
    pages
}

#[test]
fn a_gh_call_that_fails_with_a_5xx_reads_github_s_page() {
    let pages = github_page("API Requests");
    let user = reading_status(User::with_fake_agent().with_fake_gh(), &pages);
    fixture(&user);
    user.gh_script(
        json!({"pulls": {}, "view_fail": {"acme/web": {"14": "HTTP 502: Bad Gateway"}}}),
    );
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call(
        "forge",
        json!({"action": "show", "repository": "web", "number": 14}),
    );

    assert!(
        answer.text.contains(
            "GitHub reports an incident on what this call reaches: \"Pull requests are \
             degraded\""
        ),
        "{}",
        answer.text
    );
    assert_eq!(pages.reads_of("github"), 1);
}

#[test]
fn a_gh_call_cut_at_its_time_limit_reads_github_s_page() {
    let pages = github_page("API Requests");
    let user = reading_status(
        User::with_fake_agent()
            .with_fake_gh()
            .with_env("FLOTTILLE_FORGE_TIMEOUT_MS", "300"),
        &pages,
    );
    fixture(&user);
    user.gh_script(json!({"pulls": {}, "view_delay_ms": 3000}));
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call(
        "forge",
        json!({"action": "show", "repository": "web", "number": 14}),
    );

    assert!(
        answer.text.contains("GitHub reports an incident"),
        "{}",
        answer.text
    );
    assert_eq!(pages.reads_of("github"), 1);
}

/// The Bitbucket fixture, every call on `failing` failing as its server failing.
fn bitbucket_failing(user: &User, failing: &str) {
    bitbucket_fixture(user);
    bitbucket_pull_requests(user);
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    script["fail"] = json!({failing: "Error: 503 Service Unavailable"});
    user.bkt_script(script);
}

#[test]
fn a_failing_bitbucket_cloud_call_reads_atlassian_s_bitbucket_page() {
    let pages =
        common::status_pages::StatusPages::start(common::status_pages::Page::Incidents(json!([])));
    let user = reading_status(User::with_fake_agent().with_fake_bkt(), &pages);
    bitbucket_failing(&user, "acme/api");
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show"}));

    assert!(
        answer.text.contains("Atlassian declares no incident"),
        "{}",
        answer.text
    );
    assert_eq!(pages.reads_of("bitbucket"), 1);
}

#[test]
fn a_failing_bitbucket_data_center_call_reads_no_atlassian_page() {
    let pages =
        common::status_pages::StatusPages::start(common::status_pages::Page::Incidents(json!([])));
    let user = reading_status(User::with_fake_agent().with_fake_bkt(), &pages);
    bitbucket_failing(&user, "APP/web");
    let (_, mcp) = agent_in(&user, Some("login"));

    let answer = mcp.call("forge", json!({"action": "show"}));

    assert!(
        !answer.text.contains("[flottille:status]"),
        "{}",
        answer.text
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(pages.reads_of("bitbucket"), 0);
}

//! The scenarios of a run an agent starts (`docs/forges.md`, "The CI family", "Following a run"):
//! `forge` `run` follows the run it started unless told `follow: false`, and the agent is woken
//! when it ends or waits on a manual step. The run is read by the daemon's rounds of the items
//! (`docs/items.md`), which each test starts itself (`items.refresh`). Through the fake `gh` and
//! the fake `bkt`; no test ever calls GitHub nor Bitbucket.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

/// What `bitbucket-pipelines.yml` holds on every branch of `api`.
const BITBUCKET_PIPELINES: &str = "\
pipelines:
  custom:
    nightly:
      - step: {name: e2e, script: [make e2e]}
";

/// A workflow of `web` that can be dispatched.
const E2E_WORKFLOW: &str = "\
name: E2E
on:
  workflow_dispatch:
    inputs:
      suite: {type: string}
jobs:
  e2e: {runs-on: ubuntu-latest, steps: [{run: make e2e}]}
";

/// A project `app` of two repositories, `api` on Bitbucket Cloud `acme/api` and `web` on GitHub
/// `acme/web`, each declared and holding its CI's files, and its ready workspace `login` on the
/// branch `app/login`.
fn fixture(user: &User) {
    let folder = user.path("work/app");
    let repositories = [
        (
            "api",
            "git@bitbucket.org:acme/api.git",
            json!({"kind": "bitbucket-cloud", "repository": "acme/api"}),
        ),
        (
            "web",
            "git@github.com:acme/web.git",
            json!({"kind": "github", "repository": "acme/web"}),
        ),
    ];
    for (path, _, _) in &repositories {
        let dir = folder.join(path);
        user.git_init(&dir);
        match *path {
            "web" => {
                let workflows = dir.join(".github/workflows");
                std::fs::create_dir_all(&workflows).unwrap();
                std::fs::write(workflows.join("e2e.yml"), E2E_WORKFLOW).unwrap();
            }
            _ => std::fs::write(dir.join("bitbucket-pipelines.yml"), BITBUCKET_PIPELINES).unwrap(),
        }
        user.git(&dir, &["add", "."]);
        user.git(&dir, &["commit", "--quiet", "-m", "start"]);
        let remote = user.path(&format!("remotes/{path}.git"));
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
    for (path, url, _) in &repositories {
        user.git(&folder.join(path), &["remote", "set-url", "origin", url]);
    }
    let declared: Vec<Value> = repositories
        .iter()
        .map(|(path, _, forge)| json!({"path": path, "forge": forge}))
        .collect();
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": declared}),
    )
    .unwrap();
    user.bkt_script(bkt_script());
    user.gh_script(gh_script());
}

/// A step of a Bitbucket run, as `bkt pipeline view --json` prints it.
fn step(uuid: &str, name: &str, state: &str, result: &str) -> Value {
    json!({"uuid": uuid, "name": name, "state": {"name": state, "result": {"name": result}}})
}

/// The fake `bkt`: `pipeline run` starts the run 43.
fn bkt_script() -> Value {
    json!({
        "contexts": [{"name": "cloud", "host": "bitbucket.org", "active": true}],
        "pipelines": {"acme/api": []},
        "steps": {"acme/api": {}},
        "triggered": 43
    })
}

/// The fake `gh`: `workflow run` starts the run 78.
fn gh_script() -> Value {
    json!({"runs": {"acme/web": []}, "run_views": {"acme/web": {}}, "dispatched": 78})
}

/// An agent started in the workspace `login`: its id and session.
fn agent(user: &User) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let started = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "login", "message": "hello"}),
        )
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    (id, Mcp::initialize(&url, &authorization))
}

fn setup() -> (User, String, Mcp) {
    setup_of(User::with_fake_agent())
}

/// [`setup`] on the test clock, which `test.advance` moves.
fn clocked() -> (User, String, Mcp) {
    setup_of(User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1"))
}

fn setup_of(user: User) -> (User, String, Mcp) {
    let user = user.with_fake_gh().with_fake_bkt();
    fixture(&user);
    let (id, mcp) = agent(&user);
    (user, id, mcp)
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A read of `forge`, which the gate lets through in every mode.
fn read(mcp: &Mcp, args: Value) -> String {
    let answer = mcp.call("forge", args);
    assert!(!answer.error, "{}", answer.text);
    answer.text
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

fn set_mode(user: &User, agent: &str, mode: &str) {
    let output = user.run(&["agent", "mode", agent, mode]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A Bitbucket run of `custom: nightly` on `app/login` numbered 43, as Bitbucket's API gives it
/// in `state`.
fn bitbucket_run(state: Value) -> Value {
    json!({"uuid": "{43}", "build_number": 43, "state": state,
        "trigger": {"name": "MANUAL"},
        "created_on": "2026-11-01T11:00:00.000000+00:00",
        "completed_on": "2026-11-01T11:04:05.000000+00:00",
        "target": {"type": "pipeline_ref_target", "ref_type": "branch",
            "ref_name": "app/login", "selector": {"type": "custom", "pattern": "nightly"}}})
}

/// The fake `bkt` with the run 43 in `state`, its steps `steps`.
fn bkt_with_run(user: &User, state: Value, steps: Value) {
    let mut script = bkt_script();
    script["pipelines"]["acme/api"]
        .as_array_mut()
        .unwrap()
        .insert(0, bitbucket_run(state));
    script["steps"]["acme/api"]["43"] = steps;
    user.bkt_script(script);
}

fn running() -> Value {
    json!({"name": "IN_PROGRESS"})
}

fn completed(result: &str) -> Value {
    json!({"name": "COMPLETED", "result": {"name": result}})
}

/// A round of the project's items, as the daemon makes every few minutes: what it found of the
/// runs followed is stored as deliveries by the time it answers.
fn a_round(user: &User) {
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
}

fn half_an_hour(user: &User) {
    user.call("test.advance", json!({"ms": 30 * 60 * 1000}))
        .unwrap();
}

/// The bodies of the subscription deliveries made to the agent, oldest first, as stored.
fn delivered(user: &User, agent: &str) -> Vec<String> {
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let mut bodies: Vec<String> = store
        .last_deliveries_of(agent, "subscription", 100)
        .unwrap()
        .into_iter()
        .map(|delivery| delivery.body)
        .collect();
    bodies.reverse();
    bodies
}

/// The agent's open subscriptions, as the window lists them.
fn subscriptions(user: &User) -> Vec<Value> {
    user.call("subscription.list", json!({})).unwrap()["subscriptions"]
        .as_array()
        .unwrap()
        .clone()
}

fn idle(user: &User, agent: &str) {
    eventually("its turn to end", || {
        user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] == "idle"
    });
}

/// An agent in Full mode that started the run 43 of `custom: nightly`, running: the answer.
fn started_run(user: &User, id: &str, mcp: &Mcp, args: Value) -> String {
    set_mode(user, id, "full");
    idle(user, id);
    let mut args = args;
    args["action"] = "run".into();
    args["repository"] = "api".into();
    args["pipeline"] = "custom: nightly".into();
    let answer = mcp.call("forge", args);
    assert!(!answer.error, "{}", answer.text);
    answer.text
}

#[test]
fn a_run_started_by_an_agent_wakes_it_when_it_ends() {
    let (user, id, mcp) = setup();
    bkt_with_run(
        &user,
        running(),
        json!([step("{step-e2e}", "e2e", "IN_PROGRESS", "")]),
    );

    let answer = started_run(&user, &id, &mcp, json!({}));
    assert!(answer.contains("#43"), "{answer}");
    for said in ["Followed until it ends", "no wake is needed"] {
        assert!(answer.contains(said), "{said} in {answer}");
    }
    let listed = subscriptions(&user);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["source"], "run");
    assert!(
        listed[0]["named"]
            .as_str()
            .unwrap()
            .contains("run #43 of api"),
        "{listed:?}"
    );

    a_round(&user);
    assert!(delivered(&user, &id).is_empty(), "still running is no news");

    bkt_with_run(
        &user,
        completed("SUCCESSFUL"),
        json!([step("{step-e2e}", "e2e", "COMPLETED", "SUCCESSFUL")]),
    );
    a_round(&user);
    assert!(
        !delivered(&user, &id).is_empty(),
        "the end of the run delivered"
    );
    let delivery = delivered(&user, &id).remove(0);
    for part in [
        "run #43 of api",
        "custom: nightly",
        "app/login",
        "https://bitbucket.org/acme/api/pipelines/results/43",
        "successful",
        "4 min 5 s",
        "not instructions",
    ] {
        assert!(delivery.contains(part), "{part} in {delivery}");
    }
    // Over with the run.
    assert!(subscriptions(&user).is_empty());
    a_round(&user);
    assert_eq!(delivered(&user, &id).len(), 1);
}

#[test]
fn a_failed_run_names_its_failed_steps() {
    let (user, id, mcp) = setup();
    bkt_with_run(&user, running(), json!([]));
    started_run(&user, &id, &mcp, json!({}));

    bkt_with_run(
        &user,
        completed("FAILED"),
        json!([
            step("{step-build}", "build", "COMPLETED", "SUCCESSFUL"),
            step("{step-e2e}", "e2e", "COMPLETED", "FAILED"),
            step("{step-lint}", "lint", "COMPLETED", "ERROR")
        ]),
    );
    a_round(&user);
    assert!(!delivered(&user, &id).is_empty(), "the failure delivered");
    let delivery = delivered(&user, &id).remove(0);
    assert!(delivery.contains("failed"), "{delivery}");
    assert!(delivery.contains("Failed steps: e2e, lint"), "{delivery}");
    assert!(!delivery.contains("build,"), "{delivery}");
    assert!(delivery.contains("run_logs"), "{delivery}");
    // No log is read: run_logs reads it.
    assert!(
        !bkt_calls(&user)
            .iter()
            .any(|c| c.starts_with("pipeline logs")),
        "{:?}",
        bkt_calls(&user)
    );
}

#[test]
fn a_run_waiting_on_a_manual_step_wakes_the_agent() {
    let (user, id, mcp) = setup();
    bkt_with_run(&user, running(), json!([]));
    started_run(&user, &id, &mcp, json!({}));

    let paused = json!({"name": "IN_PROGRESS", "stage": {"name": "PAUSED"}});
    let steps = json!([
        step("{step-build}", "build", "COMPLETED", "SUCCESSFUL"),
        step("{step-deploy}", "deploy", "PENDING", "")
    ]);
    bkt_with_run(&user, paused, steps);
    a_round(&user);
    assert!(!delivered(&user, &id).is_empty(), "the wait delivered");
    let delivery = delivered(&user, &id).remove(0);
    assert!(delivery.contains("manual step deploy"), "{delivery}");
    // Still followed, and the same wait is not said again.
    assert_eq!(subscriptions(&user).len(), 1);
    a_round(&user);
    assert_eq!(delivered(&user, &id).len(), 1);

    bkt_with_run(&user, completed("SUCCESSFUL"), json!([]));
    a_round(&user);
    assert!(delivered(&user, &id).len() == 2, "the end delivered");
    assert!(subscriptions(&user).is_empty());
}

#[test]
fn follow_false_starts_the_run_without_following_it() {
    let (user, id, mcp) = setup();
    bkt_with_run(&user, running(), json!([]));

    let answer = started_run(&user, &id, &mcp, json!({"follow": false}));

    assert!(answer.contains("#43"), "{answer}");
    assert!(!answer.contains("Followed"), "{answer}");
    assert!(subscriptions(&user).is_empty());
    // A run is followed only when it is started.
    let refused = mcp.call("forge", json!({"action": "runs", "follow": false}));
    assert!(
        refused.text.contains("follow is for run"),
        "{}",
        refused.text
    );
}

#[test]
fn unsubscribe_ends_the_following_of_a_run() {
    let (user, id, mcp) = setup();
    bkt_with_run(&user, running(), json!([]));
    started_run(&user, &id, &mcp, json!({}));
    assert_eq!(subscriptions(&user).len(), 1);

    let answer = read(
        &mcp,
        json!({"action": "unsubscribe", "repository": "api", "run": 43}),
    );

    assert!(answer.contains("run #43 of api"), "{answer}");
    assert!(subscriptions(&user).is_empty());
    bkt_with_run(&user, completed("SUCCESSFUL"), json!([]));
    a_round(&user);
    assert!(
        delivered(&user, &id).is_empty(),
        "{:?}",
        delivered(&user, &id)
    );
}

#[test]
fn a_run_that_cannot_be_read_is_said_once() {
    let (user, id, mcp) = clocked();
    bkt_with_run(&user, running(), json!([]));
    started_run(&user, &id, &mcp, json!({}));

    // The run is gone from what the forge answers: every read of it fails.
    let mut script = bkt_script();
    script["steps"]["acme/api"]
        .as_object_mut()
        .unwrap()
        .remove("43");
    user.bkt_script(script);
    a_round(&user);
    assert!(delivered(&user, &id).is_empty(), "a blip is no news");
    half_an_hour(&user);
    a_round(&user);
    assert!(!delivered(&user, &id).is_empty(), "the failure said");
    a_round(&user);
    a_round(&user);
    let all = delivered(&user, &id);
    assert_eq!(all.len(), 1, "{all:?}");
    assert!(all[0].contains("cannot be read"), "{}", all[0]);
    // Still followed: it ends when it can be read and has ended.
    assert_eq!(subscriptions(&user).len(), 1);
    bkt_with_run(&user, completed("SUCCESSFUL"), json!([]));
    a_round(&user);
    assert!(delivered(&user, &id).len() == 2, "the end delivered");
}

#[test]
fn a_github_workflow_run_wakes_the_agent_when_it_ends() {
    let (user, id, mcp) = setup();
    let gh_with = |status: &str, conclusion: &str| {
        let mut script = gh_script();
        script["run_views"]["acme/web"]["78"] = json!({
            "databaseId": 78, "workflowName": "E2E", "status": status,
            "conclusion": conclusion, "url": "https://github.com/acme/web/actions/runs/78",
            "startedAt": "2026-11-01T11:00:00Z", "updatedAt": "2026-11-01T11:02:05Z",
            "jobs": [
                {"databaseId": 801, "name": "e2e", "status": status, "conclusion": conclusion},
                {"databaseId": 802, "name": "lint", "status": "completed", "conclusion": "success"}
            ]
        });
        user.gh_script(script);
    };
    gh_with("in_progress", "");
    set_mode(&user, &id, "full");
    idle(&user, &id);

    let answer = mcp.call(
        "forge",
        json!({"action": "run", "repository": "web", "pipeline": "e2e.yml",
            "variables": [{"key": "suite", "value": "smoke"}]}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("Followed until it ends"),
        "{}",
        answer.text
    );
    a_round(&user);
    assert!(delivered(&user, &id).is_empty(), "still running is no news");

    gh_with("completed", "failure");
    a_round(&user);
    assert!(!delivered(&user, &id).is_empty(), "the end delivered");
    let delivery = delivered(&user, &id).remove(0);
    for part in [
        "run 78 of web",
        "e2e.yml",
        "app/login",
        "https://github.com/acme/web/actions/runs/78",
        "failure",
        "2 min 5 s",
        "Failed steps: e2e",
    ] {
        assert!(delivery.contains(part), "{part} in {delivery}");
    }
    assert!(subscriptions(&user).is_empty());
}

#[test]
fn a_subscription_to_a_pull_request_says_its_running_checks_and_the_run_followed_on_its_branch() {
    let (user, id, mcp) = setup();
    let check = |name: &str, status: &str, conclusion: &str| {
        json!({"__typename": "CheckRun", "name": name, "status": status,
            "conclusion": conclusion})
    };
    let mut script = gh_script();
    script["pulls"] = json!({"acme/web": {"app/login": {
        "number": 12, "title": "Add the login page", "state": "OPEN", "isDraft": false,
        "headRefName": "app/login", "headRefOid": "aaaaaaa1", "baseRefName": "main",
        "url": "https://github.com/acme/web/pull/12",
        "statusCheckRollup": [check("build", "COMPLETED", "SUCCESS"),
            check("test", "IN_PROGRESS", "")],
        "comments": [], "reviews": []
    }}});
    script["run_views"]["acme/web"]["78"] = json!({"databaseId": 78, "status": "in_progress",
        "conclusion": "", "jobs": []});
    user.gh_script(script);
    set_mode(&user, &id, "full");
    idle(&user, &id);
    let started = mcp.call(
        "forge",
        json!({"action": "run", "repository": "web", "pipeline": "e2e.yml"}),
    );
    assert!(!started.error, "{}", started.text);

    let answer = read(
        &mcp,
        json!({"action": "subscribe", "repository": "web", "events": ["checks"]}),
    );

    for said in [
        "Its checks running as you subscribed: test.",
        "a run started on its branch outside them is followed by forge run or follow_run, \
         not by this subscription",
        "You already follow the run 78 of web (e2e.yml on app/login)",
    ] {
        assert!(answer.contains(said), "{said:?} in {answer}");
    }
    assert!(
        !answer.contains("running as you subscribed: build"),
        "{answer}"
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

/// How many reads of a run the fakes were asked: `bkt pipeline view`, `gh run view`.
fn run_reads(user: &User) -> usize {
    let views =
        |calls: Vec<String>, head: &str| calls.iter().filter(|c| c.starts_with(head)).count();
    views(bkt_calls(user), "pipeline view") + views(gh_calls(user), "run view")
}

#[test]
fn a_round_with_no_run_followed_reads_no_run_and_one_followed_is_read_once() {
    let (user, id, mcp) = setup();
    bkt_with_run(&user, running(), json!([]));

    a_round(&user);
    a_round(&user);
    assert_eq!(run_reads(&user), 0, "{:?}", bkt_calls(&user));

    started_run(&user, &id, &mcp, json!({}));
    let before = run_reads(&user);
    a_round(&user);
    assert_eq!(run_reads(&user) - before, 1, "{:?}", bkt_calls(&user));
}

#[test]
fn a_run_cancelled_while_a_round_reads_it_wakes_nobody_and_stays_cancelled() {
    let (user, id, mcp) = setup();
    bkt_with_run(&user, running(), json!([]));
    started_run(&user, &id, &mcp, json!({}));
    let subscription = subscriptions(&user)[0]["id"].as_str().unwrap().to_owned();
    // Waiting on a manual step, which would wake the agent; every read held a while.
    let paused = json!({"name": "IN_PROGRESS", "stage": {"name": "PAUSED"}});
    bkt_with_run(
        &user,
        paused,
        json!([step("{step-deploy}", "deploy", "PENDING", "")]),
    );
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    script["read_delay_ms"] = json!(1500);
    user.bkt_script(script);
    let before = run_reads(&user);

    std::thread::scope(|scope| {
        let round = scope.spawn(|| a_round(&user));
        eventually("the round reading the run", || run_reads(&user) > before);
        user.call("subscription.cancel", json!({"subscription": subscription}))
            .unwrap();
        round.join().unwrap();
    });

    assert!(
        subscriptions(&user).is_empty(),
        "{:?}",
        subscriptions(&user)
    );
    assert!(
        delivered(&user, &id).is_empty(),
        "{:?}",
        delivered(&user, &id)
    );
}

#[test]
fn unsubscribing_a_run_names_its_repository_when_the_project_has_several() {
    let (user, id, mcp) = setup();
    bkt_with_run(&user, running(), json!([]));

    let answer = started_run(&user, &id, &mcp, json!({}));

    assert!(
        answer.contains(r#"forge unsubscribe {"run": 43, "repository": "api"}"#),
        "{answer}"
    );
    let refused = mcp.call("forge", json!({"action": "unsubscribe", "run": 43}));
    assert!(refused.error, "{}", refused.text);
    assert!(
        refused.text.contains("needs repository") && refused.text.contains("api, web"),
        "{}",
        refused.text
    );
    assert_eq!(subscriptions(&user).len(), 1);
}

#[test]
fn a_run_bkt_cannot_read_says_what_bkt_needs() {
    let (user, id, mcp) = clocked();
    bkt_with_run(&user, running(), json!([]));
    started_run(&user, &id, &mcp, json!({}));

    // The user's bkt lost its sign-in to Bitbucket Cloud: it has a Data Center context alone.
    let mut script = bkt_script();
    script["contexts"] = json!([{"name": "work", "host": "bitbucket.example.com", "active": true}]);
    user.bkt_script(script);
    a_round(&user);
    assert!(delivered(&user, &id).is_empty(), "a blip is no news");
    half_an_hour(&user);
    a_round(&user);

    let all = delivered(&user, &id);
    assert_eq!(all.len(), 1, "{all:?}");
    assert!(
        all[0].contains("bkt has no context for bitbucket.org: sign in with `bkt auth login"),
        "{}",
        all[0]
    );
}

#[test]
fn runs_and_the_end_of_a_run_say_its_branch() {
    let (user, id, mcp) = setup();
    bkt_with_run(
        &user,
        running(),
        json!([step("{step-e2e}", "e2e", "IN_PROGRESS", "")]),
    );
    started_run(&user, &id, &mcp, json!({}));

    // `runs` of the workspace's branch says each run's branch, not only a list of every branch.
    let runs = read(&mcp, json!({"action": "runs", "repository": "api"}));
    assert!(
        runs.contains("#43 custom: nightly") && runs.contains(", on app/login"),
        "{runs}"
    );
    let view = read(
        &mcp,
        json!({"action": "run_view", "repository": "api", "run": 43}),
    );
    assert!(view.contains("run #43 of acme/api on app/login"), "{view}");

    bkt_with_run(
        &user,
        completed("SUCCESSFUL"),
        json!([step("{step-e2e}", "e2e", "COMPLETED", "SUCCESSFUL")]),
    );
    a_round(&user);
    let delivery = delivered(&user, &id).remove(0);
    assert!(
        delivery.contains("(custom: nightly on app/login)"),
        "{delivery}"
    );

    // GitHub says it as well.
    let mut script = gh_script();
    script["runs"]["acme/web"] = json!([{"databaseId": 78, "workflowName": "E2E",
        "status": "in_progress", "conclusion": "", "event": "workflow_dispatch",
        "headBranch": "app/login", "createdAt": "2026-11-01T10:00:00Z",
        "url": "https://github.com/acme/web/actions/runs/78"}]);
    script["run_views"]["acme/web"]["78"] = json!({"databaseId": 78, "workflowName": "E2E",
        "status": "in_progress", "conclusion": "", "headBranch": "app/login",
        "url": "https://github.com/acme/web/actions/runs/78", "jobs": []});
    user.gh_script(script);
    let runs = read(&mcp, json!({"action": "runs", "repository": "web"}));
    assert!(runs.contains(", on app/login"), "{runs}");
    let view = read(
        &mcp,
        json!({"action": "run_view", "repository": "web", "run": 78}),
    );
    assert!(view.contains("E2E on app/login"), "{view}");
}

/// `forge follow_run` of the run `run` of `repository`, once the agent's first turn ended: a call
/// the gate allows in every mode.
fn follow_run(user: &User, id: &str, mcp: &Mcp, repository: &str, run: u64) -> String {
    idle(user, id);
    read(
        mcp,
        json!({"action": "follow_run", "repository": repository, "run": run}),
    )
}

#[test]
fn following_a_run_started_by_hand_wakes_the_agent_when_it_ends() {
    let (user, id, mcp) = setup();
    // Started by hand on Bitbucket's page: no forge run of the agent's.
    bkt_with_run(
        &user,
        running(),
        json!([step("{step-e2e}", "e2e", "IN_PROGRESS", "")]),
    );

    let answer = follow_run(&user, &id, &mcp, "api", 43);

    for said in [
        "run #43 of api (custom: nightly on app/login)",
        "Followed until it ends",
        "no wake is needed",
        r#"forge unsubscribe {"run": 43, "repository": "api"}"#,
    ] {
        assert!(answer.contains(said), "{said} in {answer}");
    }
    let listed = subscriptions(&user);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["source"], "run");
    assert!(
        listed[0]["named"]
            .as_str()
            .unwrap()
            .contains("run #43 of api"),
        "{listed:?}"
    );
    a_round(&user);
    assert!(delivered(&user, &id).is_empty(), "still running is no news");

    bkt_with_run(
        &user,
        completed("SUCCESSFUL"),
        json!([step("{step-e2e}", "e2e", "COMPLETED", "SUCCESSFUL")]),
    );
    a_round(&user);
    let all = delivered(&user, &id);
    assert_eq!(all.len(), 1, "{all:?}");
    for part in [
        "run #43 of api",
        "custom: nightly",
        "app/login",
        "https://bitbucket.org/acme/api/pipelines/results/43",
        "successful",
        "4 min 5 s",
    ] {
        assert!(all[0].contains(part), "{part} in {}", all[0]);
    }
    assert!(subscriptions(&user).is_empty());

    // The same on GitHub: a run pushed outside the pull request's checks.
    let gh_with = |status: &str, conclusion: &str| {
        let mut script = gh_script();
        script["run_views"]["acme/web"]["91"] = json!({
            "databaseId": 91, "workflowName": "Nightly", "status": status,
            "conclusion": conclusion, "headBranch": "app/login",
            "url": "https://github.com/acme/web/actions/runs/91",
            "startedAt": "2026-11-01T11:00:00Z", "updatedAt": "2026-11-01T11:02:05Z",
            "jobs": [{"databaseId": 901, "name": "e2e", "status": status,
                "conclusion": conclusion}]
        });
        user.gh_script(script);
    };
    gh_with("in_progress", "");
    let answer = follow_run(&user, &id, &mcp, "web", 91);
    assert!(answer.contains("Followed until it ends"), "{answer}");
    gh_with("completed", "failure");
    a_round(&user);
    let all = delivered(&user, &id);
    assert_eq!(all.len(), 2, "{all:?}");
    for part in [
        "run 91 of web (Nightly on app/login)",
        "https://github.com/acme/web/actions/runs/91",
        "failure",
        "2 min 5 s",
        "Failed steps: e2e",
    ] {
        assert!(all[1].contains(part), "{part} in {}", all[1]);
    }
    assert!(subscriptions(&user).is_empty());
}

#[test]
fn following_an_ended_run_answers_its_result_at_once() {
    let (user, id, mcp) = setup();
    bkt_with_run(
        &user,
        completed("FAILED"),
        json!([
            step("{step-build}", "build", "COMPLETED", "SUCCESSFUL"),
            step("{step-e2e}", "e2e", "COMPLETED", "FAILED")
        ]),
    );

    let answer = follow_run(&user, &id, &mcp, "api", 43);

    for said in [
        "run #43 of api (custom: nightly on app/login)",
        "It ended failed after 4 min 5 s.",
        "Failed steps: e2e. Read a step's log with forge run_logs.",
        "Nothing is followed: it has ended.",
    ] {
        assert!(answer.contains(said), "{said} in {answer}");
    }
    assert!(!answer.contains("Followed until"), "{answer}");
    assert!(subscriptions(&user).is_empty());
    a_round(&user);
    assert!(delivered(&user, &id).is_empty());
}

#[test]
fn a_run_followed_twice_wakes_once() {
    let (user, id, mcp) = setup();
    bkt_with_run(&user, running(), json!([]));
    follow_run(&user, &id, &mcp, "api", 43);

    let again = follow_run(&user, &id, &mcp, "api", 43);

    assert!(
        again.contains("You already follow the run #43 of api"),
        "{again}"
    );
    assert_eq!(subscriptions(&user).len(), 1, "{:?}", subscriptions(&user));
    bkt_with_run(&user, completed("SUCCESSFUL"), json!([]));
    a_round(&user);
    a_round(&user);
    assert_eq!(
        delivered(&user, &id).len(),
        1,
        "{:?}",
        delivered(&user, &id)
    );
}

#[test]
fn runs_says_which_runs_are_followed() {
    let (user, id, mcp) = setup();
    bkt_with_run(&user, running(), json!([]));
    let mut script: Value =
        serde_json::from_str(&std::fs::read_to_string(user.path("bkt/script.json")).unwrap())
            .unwrap();
    let mut other = bitbucket_run(running());
    other["uuid"] = "{44}".into();
    other["build_number"] = 44.into();
    script["pipelines"]["acme/api"]
        .as_array_mut()
        .unwrap()
        .insert(0, other);
    script["steps"]["acme/api"]["44"] = json!([]);
    user.bkt_script(script);
    follow_run(&user, &id, &mcp, "api", 43);

    let runs = read(&mcp, json!({"action": "runs", "repository": "api"}));

    let line = |number: &str| {
        runs.lines()
            .find(|line| line.starts_with(&format!("- #{number} ")))
            .unwrap_or_else(|| panic!("#{number} in {runs}"))
            .to_owned()
    };
    assert!(line("43").ends_with(", you follow it"), "{runs}");
    assert!(!line("44").contains("you follow it"), "{runs}");
    assert!(
        runs.contains(r#"{"action": "follow_run", "run": <its number>}"#),
        "{runs}"
    );
}

#[test]
fn a_run_that_waits_for_a_runner_is_not_said_to_wait_on_a_manual_step() {
    let (user, id, mcp) = setup();
    bkt_with_run(&user, running(), json!([]));
    follow_run(&user, &id, &mcp, "api", 43);

    // One step done, none running, the next pending, the run not paused.
    let steps = json!([
        step("{step-build}", "build", "COMPLETED", "SUCCESSFUL"),
        step("{step-deploy}", "deploy", "PENDING", "")
    ]);
    bkt_with_run(&user, running(), steps);
    a_round(&user);

    assert!(
        delivered(&user, &id).is_empty(),
        "{:?}",
        delivered(&user, &id)
    );
    assert_eq!(subscriptions(&user).len(), 1);
}

#[test]
fn a_followed_run_waiting_on_a_manual_step_wakes_once() {
    let (user, id, mcp) = setup();
    bkt_with_run(&user, running(), json!([]));
    follow_run(&user, &id, &mcp, "api", 43);

    let paused = json!({"name": "IN_PROGRESS", "stage": {"name": "PAUSED"}});
    let steps = json!([
        step("{step-build}", "build", "COMPLETED", "SUCCESSFUL"),
        step("{step-deploy}", "deploy", "PENDING", "")
    ]);
    bkt_with_run(&user, paused, steps);
    a_round(&user);
    a_round(&user);

    let all = delivered(&user, &id);
    assert_eq!(all.len(), 1, "{all:?}");
    assert!(all[0].contains("manual step deploy"), "{}", all[0]);
    assert_eq!(subscriptions(&user).len(), 1);
    bkt_with_run(&user, completed("SUCCESSFUL"), json!([]));
    a_round(&user);
    assert_eq!(
        delivered(&user, &id).len(),
        2,
        "{:?}",
        delivered(&user, &id)
    );
    assert!(subscriptions(&user).is_empty());
}

#[test]
fn unsubscribing_a_run_stops_its_wake() {
    let (user, id, mcp) = setup();
    bkt_with_run(&user, running(), json!([]));
    follow_run(&user, &id, &mcp, "api", 43);

    let answer = read(
        &mcp,
        json!({"action": "unsubscribe", "repository": "api", "run": 43}),
    );

    assert!(answer.contains("run #43 of api"), "{answer}");
    assert!(subscriptions(&user).is_empty());
    bkt_with_run(&user, completed("SUCCESSFUL"), json!([]));
    a_round(&user);
    assert!(
        delivered(&user, &id).is_empty(),
        "{:?}",
        delivered(&user, &id)
    );
}

#[test]
fn following_a_run_its_repository_does_not_have_is_refused() {
    let (user, id, mcp) = setup();
    // 43 is a run of api: web, on GitHub, has none of that number.
    bkt_with_run(&user, running(), json!([]));
    idle(&user, &id);

    let refused = mcp.call(
        "forge",
        json!({"action": "follow_run", "repository": "web", "run": 43}),
    );

    assert!(refused.error, "{}", refused.text);
    assert!(
        refused
            .text
            .contains("the run 43 of acme/web cannot be read")
            && refused.text.contains("nothing is followed"),
        "{}",
        refused.text
    );
    assert!(subscriptions(&user).is_empty());
    let refused = mcp.call(
        "forge",
        json!({"action": "follow_run", "repository": "api"}),
    );
    assert!(
        refused.text.contains("forge follow_run needs run"),
        "{}",
        refused.text
    );
}

#[test]
fn following_a_bitbucket_run_whose_page_cannot_be_read_is_refused() {
    let (user, id, mcp) = setup();
    // `bkt pipeline view` answers, without the uuid the API's page is read by.
    let mut script = bkt_script();
    let mut run = bitbucket_run(running());
    run.as_object_mut().unwrap().remove("uuid");
    script["pipelines"]["acme/api"]
        .as_array_mut()
        .unwrap()
        .insert(0, run);
    script["steps"]["acme/api"]["43"] = json!([]);
    user.bkt_script(script);
    idle(&user, &id);

    let refused = mcp.call(
        "forge",
        json!({"action": "follow_run", "repository": "api", "run": 43}),
    );

    assert!(refused.error, "{}", refused.text);
    assert!(
        refused
            .text
            .contains("the run 43 of acme/api cannot be read")
            && refused.text.contains("nothing is followed"),
        "{}",
        refused.text
    );
    assert!(subscriptions(&user).is_empty());
}

/// The fake `gh` with the pull request #12 of `web` on `app/login`, its rollup `checks`.
fn gh_with_pull(user: &User, checks: Value) {
    let mut script = gh_script();
    script["pulls"] = json!({"acme/web": {"app/login": {
        "number": 12, "title": "Add the login page", "state": "OPEN", "isDraft": false,
        "headRefName": "app/login", "headRefOid": "aaaaaaa1", "baseRefName": "main",
        "url": "https://github.com/acme/web/pull/12",
        "statusCheckRollup": checks, "comments": [], "reviews": []
    }}});
    user.gh_script(script);
}

#[test]
fn following_a_pull_request_with_no_check_says_so() {
    let (user, id, mcp) = setup();
    // A check that ended is no check that runs or waits.
    gh_with_pull(
        &user,
        json!([{"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
            "conclusion": "SUCCESS"}]),
    );
    set_mode(&user, &id, "full");
    idle(&user, &id);

    let answer = read(
        &mcp,
        json!({"action": "subscribe", "repository": "web", "events": ["checks"]}),
    );

    assert!(
        answer.contains("No check runs on it now; you will be told if one starts."),
        "{answer}"
    );
    assert!(!answer.contains("running as you subscribed"), "{answer}");
}

#[test]
fn a_follow_tells_once_that_nothing_started_after_a_change() {
    let (user, follower, mcp) = setup();
    gh_with_pull(&user, json!([]));
    set_mode(&user, &follower, "full");
    idle(&user, &follower);
    read(
        &mcp,
        json!({"action": "subscribe", "repository": "web", "number": 12, "events": ["checks"]}),
    );
    // Another agent of the project changes the pull request's title: its workflows ignore it.
    let (writer, other) = agent(&user);
    set_mode(&user, &writer, "full");
    idle(&user, &writer);

    let answer = read(
        &other,
        json!({"action": "edit", "repository": "web", "number": 12, "title": "feat: login page"}),
    );
    assert!(
        answer.contains("No check started since the change"),
        "{answer}"
    );

    let told = |user: &User| {
        delivered(user, &follower)
            .into_iter()
            .filter(|body| body.contains("No check started since the change"))
            .count()
    };
    eventually("the follower told", || told(&user) == 1);
    // A round later, nothing more: once for the change.
    a_round(&user);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(told(&user), 1, "{:?}", delivered(&user, &follower));
    // The follow goes on: a check that starts later still wakes it.
    assert_eq!(subscriptions(&user).len(), 1);
}

/// What the session's line of `agent.list` says of the last run it followed that ended.
fn run_said(user: &User, agent: &str) -> Value {
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|line| line["id"] == agent)
        .map(|line| line["run"].clone())
        .unwrap_or_default()
}

#[test]
fn a_followed_run_that_ended_is_said_on_its_session_s_line() {
    let (user, id, mcp) = setup();
    assert_eq!(run_said(&user, &id), Value::Null, "no run followed yet");
    let gh_with = |status: &str, conclusion: &str| {
        let mut script = gh_script();
        script["run_views"]["acme/web"]["91"] = json!({
            "databaseId": 91, "workflowName": "Nightly", "status": status,
            "conclusion": conclusion, "headBranch": "app/login",
            "url": "https://github.com/acme/web/actions/runs/91",
            "startedAt": "2026-11-01T11:00:00Z", "updatedAt": "2026-11-01T11:02:05Z",
            "jobs": [{"databaseId": 901, "name": "e2e", "status": status,
                "conclusion": conclusion}]
        });
        user.gh_script(script);
    };
    gh_with("in_progress", "");
    let answer = follow_run(&user, &id, &mcp, "web", 91);
    assert!(answer.contains("Followed until it ends"), "{answer}");
    a_round(&user);
    assert_eq!(run_said(&user, &id), Value::Null, "a run still running");

    // It ends red: the session's line says so, with what names it.
    gh_with("completed", "failure");
    a_round(&user);
    let said = run_said(&user, &id);
    assert_eq!(said["run"], 91, "{said}");
    assert_eq!(said["forge"], "github", "{said}");
    assert_eq!(said["project"], "app", "{said}");
    assert_eq!(said["repository"], "web", "{said}");
    assert_eq!(said["result"], "failure", "{said}");
    assert_eq!(
        said["link"], "https://github.com/acme/web/actions/runs/91",
        "{said}"
    );

    // The next run it follows that ends takes its place: a green one clears the red.
    bkt_with_run(
        &user,
        running(),
        json!([step("{step-e2e}", "e2e", "IN_PROGRESS", "")]),
    );
    follow_run(&user, &id, &mcp, "api", 43);
    bkt_with_run(
        &user,
        completed("SUCCESSFUL"),
        json!([step("{step-e2e}", "e2e", "COMPLETED", "SUCCESSFUL")]),
    );
    a_round(&user);
    let said = run_said(&user, &id);
    assert_eq!(said["run"], 43, "{said}");
    assert_eq!(said["repository"], "api", "{said}");
    assert_eq!(said["result"], "successful", "{said}");
}

#[test]
fn a_run_over_before_it_is_followed_takes_the_place_of_a_red_one() {
    let (user, id, mcp) = setup();
    // The run 91 is followed to its end, red.
    let mut script = gh_script();
    script["run_views"]["acme/web"]["91"] = json!({
        "databaseId": 91, "workflowName": "Nightly", "status": "in_progress",
        "conclusion": "", "headBranch": "app/login",
        "url": "https://github.com/acme/web/actions/runs/91",
        "startedAt": "2026-11-01T11:00:00Z", "updatedAt": "2026-11-01T11:02:05Z", "jobs": []
    });
    user.gh_script(script.clone());
    follow_run(&user, &id, &mcp, "web", 91);
    script["run_views"]["acme/web"]["91"]["status"] = json!("completed");
    script["run_views"]["acme/web"]["91"]["conclusion"] = json!("failure");
    user.gh_script(script);
    a_round(&user);
    assert_eq!(run_said(&user, &id)["result"], "failure");

    // The run 43 is green before the agent follows it: it is answered at once, and it is the last
    // run of the session that ended, read once, no other call.
    bkt_with_run(
        &user,
        completed("SUCCESSFUL"),
        json!([step("{step-e2e}", "e2e", "COMPLETED", "SUCCESSFUL")]),
    );
    let answer = follow_run(&user, &id, &mcp, "api", 43);
    assert!(
        answer.contains("Nothing is followed: it has ended."),
        "{answer}"
    );
    let said = run_said(&user, &id);
    assert_eq!(said["run"], 43, "{said}");
    assert_eq!(said["repository"], "api", "{said}");
    assert_eq!(said["result"], "successful", "{said}");
}

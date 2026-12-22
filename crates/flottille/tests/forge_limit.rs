//! The scenarios of GitHub's limit (`docs/forges.md`, "GitHub's limit" and "One read for every
//! reader"): what the daemon asks of GitHub on its own, how much of it GitHub counts, and what it
//! does once the limit is reached. Through the fake `gh`, which answers conditional requests and
//! notes those GitHub does not count; no test ever calls GitHub.

use crate::common;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// Changed long before any test's clock.
const OLD: &str = "2020-01-01T00:00:00Z";
/// Changed after `OLD`, and still before any round.
const LATER: &str = "2020-01-02T00:00:00Z";
/// GitHub's limit, an hour.
const LIMIT: usize = 5000;

/// The project `app` on GitHub's `acme/api`, with the ready workspaces named.
fn fixture(user: &User, workspaces: &[String]) {
    project(user, "app", workspaces);
}

fn project(user: &User, name: &str, workspaces: &[String]) {
    let folder = user.path(&format!("work/{name}"));
    let dir = folder.join("api");
    user.git_init(&dir);
    std::fs::write(dir.join("README.md"), "api\n").unwrap();
    user.git(&dir, &["add", "."]);
    user.git(&dir, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path(&format!("remotes/{name}.git"));
    let remote = remote.to_str().unwrap();
    user.git(&user.path(""), &["init", "--quiet", "--bare", remote]);
    user.git(&dir, &["remote", "add", "origin", remote]);
    user.git(&dir, &["push", "--quiet", "origin", "main"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
    for workspace in workspaces {
        let made = user
            .call(
                "workspace.create",
                json!({"project": name, "name": workspace, "branch": format!("app/{workspace}")}),
            )
            .unwrap();
        assert_eq!(made["state"], "ready", "{made}");
    }
    user.git(
        &dir,
        &["remote", "set-url", "origin", "git@github.com:acme/api.git"],
    );
    user.call(
        "project.set_settings",
        json!({"name": name, "repositories": [{"path": "api",
            "forge": {"kind": "github", "repository": "acme/api"}}]}),
    )
    .unwrap();
}

fn user() -> User {
    User::with_fake_agent()
        .with_fake_gh()
        .with_fetcher()
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
}

fn names(count: usize) -> Vec<String> {
    (1..=count).map(|n| format!("w{n}")).collect()
}

/// The pull request `number` of the branch `app/w<number>`, one check in the state given.
fn pull(number: u64, updated: &str, status: &str, conclusion: &str) -> Value {
    json!({
        "number": number, "title": format!("Work {number}"), "state": "OPEN", "isDraft": false,
        "baseRefName": "main", "headRefOid": format!("{number:040x}"),
        "url": format!("https://github.com/acme/api/pull/{number}"),
        "author": {"login": "someone"}, "assignees": [], "labels": [],
        "updatedAt": updated, "mergeable": "MERGEABLE", "reviewDecision": "REVIEW_REQUIRED",
        "statusCheckRollup": [{"__typename": "CheckRun", "name": "build", "status": status,
            "conclusion": conclusion}],
        "comments": [], "reviews": []
    })
}

/// The script holding `pulls`, each on its branch.
fn script(pulls: &[Value]) -> Value {
    let held: serde_json::Map<String, Value> = pulls
        .iter()
        .map(|pull| (format!("app/w{}", pull["number"]), pull.clone()))
        .collect();
    json!({"pulls": {"acme/api": held}})
}

fn calls(user: &User) -> Vec<String> {
    lines(user.gh_received())
}

fn lines(records: Vec<Value>) -> Vec<String> {
    records
        .iter()
        .map(|call| {
            let args = call["args"].as_array().unwrap();
            let words: Vec<&str> = args.iter().map(|a| a.as_str().unwrap()).collect();
            words.join(" ")
        })
        .collect()
}

/// How many calls GitHub counted: neither those answered "not modified" nor what is left.
fn spent(user: &User) -> usize {
    let free = std::fs::read_to_string(user.path("gh/free.jsonl")).unwrap_or_default();
    let all = calls(user);
    let left = all.iter().filter(|c| c.starts_with("api rate_limit"));
    all.len() - left.count() - free.lines().count()
}

fn count(user: &User, start: &str) -> usize {
    calls(user).iter().filter(|c| c.starts_with(start)).count()
}

/// Moves the clock, and gives its new time.
fn advance(user: &User, ms: u64) -> u64 {
    user.call("test.advance", json!({"ms": ms})).unwrap()["now"]
        .as_u64()
        .unwrap()
}

/// Waits until no call of `gh` came for a moment.
fn quiet(user: &User) {
    let (mut last, mut since) = (calls(user).len(), Instant::now());
    let deadline = Instant::now() + Duration::from_secs(60);
    while since.elapsed() < Duration::from_millis(500) {
        assert!(Instant::now() < deadline, "the calls of gh never stop");
        std::thread::sleep(Duration::from_millis(50));
        let now = calls(user).len();
        if now != last {
            (last, since) = (now, Instant::now());
        }
    }
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A window's connection, watching each workspace `(project, name)` as its session pages do.
struct Window {
    stream: UnixStream,
    answers: BufReader<UnixStream>,
}

impl Window {
    fn open(user: &User, workspaces: &[(&str, &str)]) -> Window {
        let stream = UnixStream::connect(user.path("runtime/flottille/daemon.sock")).unwrap();
        let answers = BufReader::new(stream.try_clone().unwrap());
        let mut window = Window { stream, answers };
        window.ask("events.watch", json!({"client": "window"}));
        for (project, name) in workspaces {
            window.ask(
                "workspace.forge",
                json!({"project": project, "name": name, "watch": true}),
            );
        }
        window
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        writeln!(
            self.stream,
            "{}",
            json!({"id": method, "method": method, "params": params})
        )
        .unwrap();
        loop {
            let mut line = String::new();
            assert!(self.answers.read_line(&mut line).unwrap() > 0, "it closed");
            let said: Value = serde_json::from_str(&line).unwrap();
            if said["id"] == method {
                assert!(said.get("error").is_none(), "{said}");
                return said["result"].clone();
            }
        }
    }
}

fn state(user: &User, name: &str) -> Value {
    user.call("workspace.forge", json!({"project": "app", "name": name}))
        .unwrap()["repositories"][0]
        .clone()
}

/// The events of that name stored so far.
fn stored(user: &User, name: &str) -> Vec<Value> {
    user.watch(&["--after", "0"])
        .within(Duration::from_millis(1500))
        .into_iter()
        .filter(|event| event["name"] == name)
        .collect()
}

#[test]
fn a_day_of_polling_a_dozen_pull_requests_stays_far_under_the_hourly_limit() {
    let user = user();
    let names = names(12);
    fixture(&user, &names);
    // Half of them have their CI running, as a bot's sessions at work do.
    let mut pulls: Vec<Value> = (1..=12)
        .map(|n| match n % 2 {
            0 => pull(n, OLD, "IN_PROGRESS", ""),
            _ => pull(n, OLD, "COMPLETED", "SUCCESS"),
        })
        .collect();
    user.gh_script(script(&pulls));
    let watched: Vec<(&str, &str)> = names.iter().map(|name| ("app", name.as_str())).collect();
    let _window = Window::open(&user, &watched);
    advance(&user, 0);
    quiet(&user);

    // The first minutes read everything once.
    for _ in 0..3 {
        advance(&user, 61_000);
        quiet(&user);
    }
    // Then a third of an hour, a pull request moving every five minutes.
    let (asked, before) = (calls(&user).len(), spent(&user));
    for minute in 0..20 {
        if minute % 5 == 0 {
            let moved = minute / 5;
            pulls[moved] = pull(moved as u64 + 1, LATER, "COMPLETED", "FAILURE");
            user.gh_script(script(&pulls));
        }
        advance(&user, 61_000);
        quiet(&user);
    }
    let asked = calls(&user).len() - asked;
    let an_hour = (spent(&user) - before) * 3;
    assert!(
        an_hour < LIMIT / 10,
        "{an_hour} an hour counted, {} asked: {:#?}",
        asked * 3,
        calls(&user)
    );
    assert_eq!(state(&user, "w4")["pull_request"]["mark"], "failing");
}

#[test]
fn unchanged_answers_do_not_count_and_the_status_says_what_was_asked_by_whom() {
    let user = user();
    fixture(&user, &names(1));
    user.gh_script(script(&[pull(1, OLD, "IN_PROGRESS", "")]));
    let _window = Window::open(&user, &[("app", "w1")]);
    advance(&user, 0);
    quiet(&user);
    for _ in 0..3 {
        advance(&user, 61_000);
        quiet(&user);
    }

    let before = spent(&user);
    let asked = calls(&user).len();
    advance(&user, 61_000);
    quiet(&user);
    assert!(calls(&user).len() > asked, "it still asks");
    assert_eq!(spent(&user), before, "{:#?}", calls(&user));

    let github = user.call("daemon.status", json!({})).unwrap()["github"].clone();
    let day = &github["day"];
    assert!(day["unchanged"].as_u64().unwrap() > 0, "{github}");
    assert!(
        day["by"]["pull requests"]["asked"].as_u64().unwrap() > 0
            && day["by"]["workspaces"]["asked"].as_u64().unwrap() > 0,
        "{github}"
    );
    assert_eq!(github["limited_until"], Value::Null, "{github}");
    let said = String::from_utf8_lossy(&user.run(&["status"]).stdout).into_owned();
    assert!(said.contains("GitHub: "), "{said}");
}

#[test]
fn a_pull_request_that_moves_is_read_once_whatever_the_number_of_its_readers() {
    let user = user();
    // Two projects on one repository, each with a workspace on the pull request's branch.
    project(&user, "app", &names(1));
    project(&user, "site", &names(1));
    user.gh_script(script(&[pull(1, OLD, "COMPLETED", "SUCCESS")]));
    let _window = Window::open(&user, &[("app", "w1"), ("site", "w1")]);
    advance(&user, 0);
    quiet(&user);
    for _ in 0..3 {
        advance(&user, 61_000);
        quiet(&user);
    }

    let mut moved = pull(1, LATER, "COMPLETED", "SUCCESS");
    moved["reviewDecision"] = json!("APPROVED");
    user.gh_script(script(&[moved]));
    let before = count(&user, "pr view 1 ");
    advance(&user, 61_000);
    quiet(&user);

    assert_eq!(
        count(&user, "pr view 1 "),
        before + 1,
        "{:#?}",
        calls(&user)
    );
    assert_eq!(state(&user, "w1")["pull_request"]["review"], "approved");
}

#[test]
fn checks_that_start_again_without_the_pull_request_moving_are_seen() {
    let user = user();
    fixture(&user, &names(1));
    user.gh_script(script(&[pull(1, OLD, "COMPLETED", "FAILURE")]));
    let _window = Window::open(&user, &[("app", "w1")]);
    for _ in 0..3 {
        advance(&user, 61_000);
        quiet(&user);
    }
    assert_eq!(state(&user, "w1")["pull_request"]["mark"], "failing");

    user.gh_script(script(&[pull(1, OLD, "IN_PROGRESS", "")]));
    advance(&user, 61_000);
    quiet(&user);

    assert_eq!(state(&user, "w1")["pull_request"]["mark"], "pending");
}

#[test]
fn a_change_the_search_lists_late_is_not_missed() {
    let user = user();
    fixture(&user, &[]);
    user.gh_script(script(&[pull(1, OLD, "COMPLETED", "SUCCESS")]));
    let _window = Window::open(&user, &[]);
    for _ in 0..3 {
        advance(&user, 61_000);
        quiet(&user);
    }
    // A new one, which the list says a minute after the answer that something changed.
    let both = [
        pull(1, OLD, "COMPLETED", "SUCCESS"),
        pull(2, "2999-01-01T00:00:00Z", "COMPLETED", "SUCCESS"),
    ];
    let mut late = script(&both);
    late["unlisted"] = json!({"acme/api": [2]});
    user.gh_script(late);
    advance(&user, 61_000);
    quiet(&user);
    user.gh_script(script(&both));
    advance(&user, 61_000);
    quiet(&user);

    let items = user.call("items.list", json!({"project": "app"})).unwrap();
    let keys: Vec<&Value> = items["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| &item["key"])
        .collect();
    assert!(keys.contains(&&json!("2")), "{items}");
}

#[test]
fn at_the_limit_the_reads_wait_for_the_reset_and_one_notice_is_shown() {
    let user = user();
    fixture(&user, &names(3));
    let pulls: Vec<Value> = (1..=3).map(|n| pull(n, OLD, "IN_PROGRESS", "")).collect();
    user.gh_script(script(&pulls));
    let _window = Window::open(&user, &[("app", "w1"), ("app", "w2"), ("app", "w3")]);
    let now = advance(&user, 61_000);
    quiet(&user);

    let mut limited = script(&pulls);
    limited["limited"] = json!(true);
    let reset = now / 1000 + 40 * 60;
    limited["rate_reset"] = json!(reset);
    user.gh_script(limited);
    advance(&user, 61_000);
    quiet(&user);
    let asked = calls(&user).len();
    for _ in 0..5 {
        advance(&user, 61_000);
    }
    quiet(&user);
    assert_eq!(calls(&user).len(), asked, "{:#?}", calls(&user));

    // What was read before the limit is still what is said, not a wall of failures.
    assert_eq!(state(&user, "w2")["pull_request"]["number"], 2);
    let notices = || -> Vec<Value> {
        user.call("notifications.list", json!({})).unwrap()["notifications"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["kind"] == "limit")
            .cloned()
            .collect()
    };
    eventually("the notice", || !notices().is_empty());
    let shown = notices();
    assert_eq!(shown.len(), 1, "{shown:?}");
    let title = shown[0]["title"].as_str().unwrap();
    assert!(
        title.starts_with("GitHub's limit is reached until "),
        "{title}"
    );
    assert_eq!(stored(&user, "forge.limited").len(), 1);
    let github = user.call("daemon.status", json!({})).unwrap()["github"].clone();
    assert_eq!(github["limited_until"], json!(reset * 1000), "{github}");

    // The reset comes: the reads go on, and the notice is resolved.
    let mut ended = pulls.clone();
    ended[1] = pull(2, LATER, "COMPLETED", "SUCCESS");
    user.gh_script(script(&ended));
    advance(&user, 40 * 60_000);
    quiet(&user);
    assert_eq!(state(&user, "w2")["pull_request"]["mark"], "passing");
    eventually("the notice is resolved", || {
        notices()[0]["resolved"] == true
    });
    let sources = user.call("items.list", json!({"project": "app"})).unwrap()["sources"].clone();
    assert_eq!(sources[0]["problem"], Value::Null, "{sources}");
}

#[test]
fn an_agent_s_forge_call_at_the_limit_says_once_when_it_can_retry() {
    let user = user();
    fixture(&user, &names(1));
    user.gh_script(script(&[pull(1, OLD, "COMPLETED", "SUCCESS")]));
    let opened = user.received_requests("session/new").len();
    user.call(
        "agent.run",
        json!({"project": "app", "workspace": "w1", "message": "hello"}),
    )
    .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);

    let now = advance(&user, 0);
    let mut limited = script(&[pull(1, OLD, "COMPLETED", "SUCCESS")]);
    limited["limited"] = json!(true);
    limited["rate_reset"] = json!(now / 1000 + 40 * 60);
    user.gh_script(limited);

    let first = mcp.call("forge", json!({"action": "show", "number": 1}));
    assert!(
        first.text.contains("GitHub's limit is reached until "),
        "{}",
        first.text
    );
    assert!(first.text.contains("try again after it"), "{}", first.text);
    assert!(!first.text.contains("403"), "{}", first.text);
    // The next one asks nothing of GitHub, and says the same.
    let asked = calls(&user).len();
    let second = mcp.call("forge", json!({"action": "show", "number": 1}));
    assert_eq!(second.text, first.text);
    assert_eq!(calls(&user).len(), asked);
}

#[test]
fn a_limit_with_no_reset_said_is_waited_a_minute() {
    let user = user();
    fixture(&user, &names(1));
    let pulls = [pull(1, OLD, "COMPLETED", "SUCCESS")];
    let mut limited = script(&pulls);
    limited["limited"] = json!("secondary");
    user.gh_script(limited);
    let said = user
        .call("workspace.forge", json!({"project": "app", "name": "w1"}))
        .unwrap();
    let problem = said["problem"].as_str().unwrap_or_default();
    assert!(
        problem.starts_with("GitHub's limit is reached until "),
        "{said}"
    );

    user.gh_script(script(&pulls));
    advance(&user, 61_000);
    assert_eq!(state(&user, "w1")["pull_request"]["number"], 1);
}

#[test]
fn little_left_keeps_the_rest_for_the_agents_and_the_user() {
    let user = user();
    fixture(&user, &names(1));
    let mut low = script(&[pull(1, OLD, "IN_PROGRESS", "")]);
    low["rate_left"] = json!(100);
    user.gh_script(low.clone());
    let _window = Window::open(&user, &[("app", "w1")]);
    let now = advance(&user, 0);
    low["rate_reset"] = json!(now / 1000 + 50 * 60);
    user.gh_script(low);
    quiet(&user);
    // What is left is read after a few minutes of asking.
    advance(&user, 6 * 60_000);
    quiet(&user);
    assert_eq!(count(&user, "api rate_limit"), 1);

    let asked = calls(&user).len();
    advance(&user, 61_000);
    advance(&user, 61_000);
    quiet(&user);
    assert_eq!(calls(&user).len(), asked, "{:#?}", calls(&user));
    // The user's own ask is answered.
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    assert!(calls(&user).len() > asked);
}

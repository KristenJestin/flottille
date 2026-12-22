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
/// Changed after any cursor: what GitHub's search lists as changed since the last round.
const FUTURE: &str = "2999-01-01T00:00:00Z";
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

/// Lets that many minutes pass, one by one, each with its reads.
fn minutes(user: &User, count: usize) {
    for _ in 0..count {
        advance(user, 61_000);
        quiet(user);
    }
}

/// The notices of GitHub's limit in the centre, the first first.
fn notices(user: &User) -> Vec<Value> {
    let rows = user.call("notifications.list", json!({})).unwrap();
    let rows = rows["notifications"].as_array().unwrap();
    rows.iter()
        .filter(|row| row["kind"] == "limit")
        .cloned()
        .collect()
}

fn github(user: &User) -> Value {
    user.call("daemon.status", json!({})).unwrap()["github"].clone()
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
        an_hour < LIMIT / 40,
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

    // `gh` fails on each answer that did not change: no sign-in is checked again for it.
    let before = spent(&user);
    let asked = calls(&user).len();
    let checks = count(&user, "auth status");
    minutes(&user, 5);
    assert!(calls(&user).len() > asked, "it still asks");
    assert_eq!(count(&user, "auth status"), checks, "{:#?}", calls(&user));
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

/// The keys of the pull requests stored of `app`.
fn keys(user: &User) -> Vec<String> {
    let items = user.call("items.list", json!({"project": "app"})).unwrap();
    let items = items["items"].as_array().unwrap();
    items
        .iter()
        .map(|item| item["key"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_change_the_search_lists_three_minutes_late_is_not_missed() {
    let user = user();
    fixture(&user, &[]);
    user.gh_script(script(&[pull(1, OLD, "COMPLETED", "SUCCESS")]));
    let _window = Window::open(&user, &[]);
    minutes(&user, 3);
    // A new one, which the search does not list for three minutes.
    let both = [
        pull(1, OLD, "COMPLETED", "SUCCESS"),
        pull(2, FUTURE, "COMPLETED", "SUCCESS"),
    ];
    let mut late = script(&both);
    late["unlisted"] = json!({"acme/api": [2]});
    user.gh_script(late);
    minutes(&user, 3);
    user.gh_script(script(&both));
    minutes(&user, 1);

    assert!(keys(&user).contains(&"2".to_owned()), "{:?}", keys(&user));
}

#[test]
fn a_comment_whose_pull_request_is_said_as_before_for_a_round_is_told() {
    let user = user();
    // Watched too: its reads and the rounds' are not two sayings of the same thing.
    fixture(&user, &names(1));
    let before = pull(1, OLD, "COMPLETED", "SUCCESS");
    user.gh_script(script(std::slice::from_ref(&before)));
    let _window = Window::open(&user, &[("app", "w1")]);
    minutes(&user, 3);
    let mut commented = pull(1, LATER, "COMPLETED", "SUCCESS");
    commented["comments"] = json!([{"author": {"login": "alice"}, "body": "Looks good",
        "createdAt": LATER, "url": "https://github.com/acme/api/pull/1#issuecomment-9"}]);
    let mut late = script(std::slice::from_ref(&commented));
    late["view_stale"] = json!({"acme/api": {"1": before}});
    user.gh_script(late);
    minutes(&user, 1);
    user.gh_script(script(&[commented]));
    minutes(&user, 2);

    let told = stored(&user, "item.commented");
    assert_eq!(told.len(), 1, "{told:?}\n{:#?}", calls(&user));
}

#[test]
fn an_issue_whose_detail_never_says_its_change_is_not_read_at_every_round() {
    let user = user();
    fixture(&user, &[]);
    let issue = |updated: &str| {
        json!({"number": 5, "title": "Sign in", "state": "OPEN", "body": "",
            "url": "https://github.com/acme/api/issues/5", "author": {"login": "someone"},
            "assignees": [], "labels": [], "updatedAt": updated, "comments": []})
    };
    user.gh_script(json!({"issues": {"acme/api": {"5": issue(OLD)}}}));
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [{"path": "api",
            "forge": {"kind": "github", "repository": "acme/api"}}],
            "tracker": {"kind": "github", "repository": "api"}}),
    )
    .unwrap();
    let _window = Window::open(&user, &[]);
    minutes(&user, 3);
    let before = count(&user, "issue view 5 ");
    user.gh_script(json!({"issues": {"acme/api": {"5": issue(LATER)}},
        "view_stale": {"acme/api": {"5": issue(OLD)}}}));
    minutes(&user, 5);

    let read = count(&user, "issue view 5 ") - before;
    assert_eq!(read, 3, "{:#?}", calls(&user));
}

#[test]
fn more_changes_than_one_page_says_listed_three_minutes_late_are_not_missed() {
    let user = user();
    fixture(&user, &[]);
    user.gh_script(script(&[pull(100, OLD, "COMPLETED", "SUCCESS")]));
    let _window = Window::open(&user, &[]);
    minutes(&user, 3);
    // Forty at once: the page says thirty, and not the last.
    let mut many: Vec<Value> = (1..=40)
        .map(|n| pull(n, FUTURE, "COMPLETED", "SUCCESS"))
        .collect();
    many.push(pull(100, OLD, "COMPLETED", "SUCCESS"));
    let mut late = script(&many);
    late["unlisted"] = json!({"acme/api": [40]});
    user.gh_script(late);
    minutes(&user, 3);
    assert!(!keys(&user).contains(&"40".to_owned()), "it is not listed");
    user.gh_script(script(&many));
    minutes(&user, 1);

    assert_eq!(keys(&user).len(), 41, "{:?}", keys(&user));
    // Once surely listed, nothing is listed again.
    minutes(&user, 4);
    let before = count(&user, "pr list");
    minutes(&user, 2);
    assert_eq!(count(&user, "pr list"), before, "{:#?}", calls(&user));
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
    let notices = || notices(&user);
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
fn a_secondary_limit_then_the_hourly_one_is_one_notice_that_says_the_longer() {
    let user = user();
    fixture(&user, &names(1));
    let pulls = [pull(1, OLD, "COMPLETED", "SUCCESS")];
    user.gh_script(script(&pulls));
    let _window = Window::open(&user, &[("app", "w1")]);
    minutes(&user, 1);
    let mut fast = script(&pulls);
    fast["limited"] = json!("secondary");
    user.gh_script(fast);
    minutes(&user, 1);
    advance(&user, 0);
    eventually("the notice", || notices(&user).len() == 1);
    let first = notices(&user)[0]["title"].clone();

    // It ends, and the first read after it meets the hour's limit.
    let now = advance(&user, 0);
    let reset = now / 1000 + 40 * 60;
    let mut hourly = script(&pulls);
    hourly["limited"] = json!(true);
    hourly["rate_reset"] = json!(reset);
    user.gh_script(hourly);
    minutes(&user, 2);
    advance(&user, 0);

    eventually("the longer one is said", || {
        notices(&user)[0]["title"] != first && notices(&user)[0]["resolved"] == false
    });
    assert_eq!(notices(&user).len(), 1, "{:?}", notices(&user));
    assert_eq!(github(&user)["limited_until"], json!(reset * 1000));
    // Never said over while the reads wait.
    minutes(&user, 5);
    assert_eq!(notices(&user)[0]["resolved"], false, "{:?}", notices(&user));
    user.gh_script(script(&pulls));
    advance(&user, 40 * 60_000);
    eventually("it is over", || notices(&user)[0]["resolved"] == true);
}

#[test]
fn a_secondary_limit_that_comes_back_shows_its_notice_again() {
    let user = user();
    fixture(&user, &names(1));
    let pulls = [pull(1, OLD, "COMPLETED", "SUCCESS")];
    let mut fast = script(&pulls);
    fast["limited"] = json!("secondary");
    user.gh_script(script(&pulls));
    let _window = Window::open(&user, &[("app", "w1")]);
    minutes(&user, 1);
    user.gh_script(fast.clone());
    minutes(&user, 1);
    advance(&user, 0);
    eventually("the notice", || notices(&user).len() == 1);
    user.gh_script(script(&pulls));
    minutes(&user, 2);
    eventually("it is over", || notices(&user)[0]["resolved"] == true);

    user.gh_script(fast);
    minutes(&user, 1);
    advance(&user, 0);

    eventually("it is shown again", || {
        notices(&user)[0]["resolved"] == false && notices(&user)[0]["read_at"].is_null()
    });
    assert_eq!(notices(&user).len(), 1, "{:?}", notices(&user));
}

#[test]
fn retry_after_is_how_long_the_reads_wait() {
    let user = user();
    fixture(&user, &names(1));
    let pulls = [pull(1, OLD, "COMPLETED", "SUCCESS")];
    user.gh_script(script(&pulls));
    let _window = Window::open(&user, &[("app", "w1")]);
    minutes(&user, 1);
    let mut fast = script(&pulls);
    fast["limited"] = json!("secondary");
    fast["retry_after"] = json!(600);
    user.gh_script(fast);
    let now = advance(&user, 61_000);
    quiet(&user);

    let until = github(&user)["limited_until"].as_u64().unwrap();
    let wait = until.saturating_sub(now);
    assert!((595_000..=610_000).contains(&wait), "{wait}");
}

#[test]
fn another_account_starts_clean_of_the_limit_of_the_one_before() {
    let user = user();
    fixture(&user, &names(1));
    let pulls = [pull(1, OLD, "COMPLETED", "SUCCESS")];
    user.gh_script(script(&pulls));
    let _window = Window::open(&user, &[("app", "w1")]);
    let now = advance(&user, 61_000);
    quiet(&user);
    let mut limited = script(&pulls);
    limited["limited"] = json!(true);
    limited["rate_reset"] = json!(now / 1000 + 40 * 60);
    user.gh_script(limited);
    minutes(&user, 1);
    assert!(github(&user)["limited_until"].is_u64());

    // Signed in as another by hand: the settings' check sees it.
    let mut other = script(&[pull(1, LATER, "COMPLETED", "FAILURE")]);
    other["user"] = json!({"login": "jdoe"});
    user.gh_script(other);
    user.call("project.programs", json!({"name": "app"}))
        .unwrap();

    assert_eq!(github(&user)["limited_until"], Value::Null);
    minutes(&user, 1);
    // The line of the open page is read for it, with nobody asking: what it says now is told.
    let told = stored(&user, "workspace.forge");
    let last = &told.last().expect("the workspace was read")["data"];
    assert_eq!(
        last["repositories"][0]["pull_request"]["mark"], "failing",
        "{last}"
    );
}

/// A window on the pull request of `w1`, with that much left of GitHub's limit for 50 minutes.
fn with_left(user: &User, left: u64) -> (Window, Value) {
    fixture(user, &names(1));
    let now = advance(user, 0);
    let mut held = script(&[pull(1, OLD, "COMPLETED", "SUCCESS")]);
    user.gh_script(held.clone());
    let window = Window::open(user, &[("app", "w1")]);
    minutes(user, 3);
    held["rest_left"] = json!(left);
    held["rate_reset"] = json!(now / 1000 + 50 * 60);
    user.gh_script(held.clone());
    minutes(user, 1);
    (window, held)
}

/// What `held` says with its pull request moved to `at`, its checks failing.
fn moved(held: &Value, at: &str) -> Value {
    let mut moved = held.clone();
    moved["pulls"]["acme/api"]["app/w1"] = pull(1, at, "COMPLETED", "FAILURE");
    moved
}

#[test]
fn under_a_quarter_left_the_free_requests_keep_their_rhythm_and_what_moves_is_read_less_often() {
    let user = user();
    let (_window, held) = with_left(&user, 1000);
    // A minute asks as many times as with everything left.
    let asked = |user: &User| {
        let before = count(user, "api repos/acme/api/pulls?");
        minutes(user, 3);
        count(user, "api repos/acme/api/pulls?") - before
    };
    assert_eq!(asked(&user), 3);

    // It moves: read once, then not again before four minutes, whatever moves meanwhile.
    minutes(&user, 1);
    let before = count(&user, "pr view 1 ");
    user.gh_script(moved(&held, LATER));
    minutes(&user, 1);
    assert_eq!(count(&user, "pr view 1 "), before + 1);
    user.gh_script(moved(&held, "2020-01-03T00:00:00Z"));
    minutes(&user, 2);
    assert_eq!(count(&user, "pr view 1 "), before + 1, "too soon");
    minutes(&user, 3);
    assert_eq!(count(&user, "pr view 1 "), before + 2, "it is not lost");
    assert!(notices(&user).is_empty(), "nothing waits for the reset");
}

#[test]
fn under_a_twentieth_left_only_what_counts_waits_and_it_is_said_once_something_does() {
    let user = user();
    let (_window, held) = with_left(&user, 100);
    // Nothing moves: the free requests go on, nothing waits, nothing is said.
    let (free, before) = (calls(&user).len(), spent(&user));
    minutes(&user, 3);
    assert!(calls(&user).len() > free, "the free requests go on");
    assert_eq!(spent(&user), before, "{:#?}", calls(&user));
    assert!(notices(&user).is_empty(), "{:?}", notices(&user));
    assert_eq!(github(&user)["limit"], Value::Null);

    // It moves: its read waits, and that is said everywhere, once.
    let views = count(&user, "pr view 1 ");
    user.gh_script(moved(&held, FUTURE));
    minutes(&user, 2);
    advance(&user, 0);
    assert_eq!(count(&user, "pr view 1 "), views, "it waits");
    eventually("the notice", || notices(&user).len() == 1);
    let said = "GitHub's limit is nearly reached: some reads wait until ";
    let title = notices(&user)[0]["title"].as_str().unwrap().to_owned();
    assert!(title.starts_with(said), "{title}");
    assert_eq!(github(&user)["limit"], json!(title));
    let sources = user.call("items.list", json!({"project": "app"})).unwrap()["sources"].clone();
    assert_eq!(sources[0]["problem"], json!(title), "{sources}");
    // What was read last is still shown, and the user's own ask is answered.
    assert_eq!(state(&user, "w1")["pull_request"]["number"], 1);
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    assert!(count(&user, "pr view 1 ") > views);

    // The reset comes: what waited is read, and the notice is over.
    let mut whole = moved(&held, FUTURE);
    whole.as_object_mut().unwrap().remove("rest_left");
    whole.as_object_mut().unwrap().remove("rate_reset");
    user.gh_script(whole);
    advance(&user, 50 * 60_000);
    quiet(&user);
    minutes(&user, 1);
    assert_eq!(state(&user, "w1")["pull_request"]["mark"], "failing");
    eventually("it is over", || notices(&user)[0]["resolved"] == true);
}

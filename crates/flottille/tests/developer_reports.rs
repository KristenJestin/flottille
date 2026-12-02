//! The scenarios of the findings (`docs/developer.md`, "The findings"): while the developer mode
//! is on an agent files what Flottille itself got wrong, searches the open findings first, adds an
//! occurrence to the one that already describes its bug, and the maintainer exports them for the
//! lead agent. The agents are fake ACP agents, in throwaway repositories and temporary XDG folders.

use crate::common;

use std::path::PathBuf;

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// A token of the kind `secrets` recognises anywhere. Invented.
const TOKEN: &str = "ghp_fakefakefakefakefakefakefakefake0002";

/// A project `app` over a throwaway repository, and the session of a root agent working in it:
/// the agent's id and its MCP session.
fn session(user: &User) -> (String, Mcp) {
    let folder: PathBuf = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    (id, Mcp::initialize(&url, &authorization))
}

fn developer(user: &User, args: &[&str]) -> String {
    let mut all = vec!["developer"];
    all.extend(args);
    let output = user.run(&all);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The findings, as `flottille developer reports --json` says them.
fn findings(user: &User) -> Vec<Value> {
    let said: Value =
        serde_json::from_str(&developer(user, &["reports", "--json"])).expect("one JSON document");
    said["findings"].as_array().expect("findings").clone()
}

/// What `services report` is given for a new finding.
fn bug(title: &str) -> Value {
    json!({"action": "report", "title": title,
        "called": "tickets {\"action\": \"list\"}",
        "expected": "the open tickets",
        "happened": "an empty answer with no error"})
}

fn report(mcp: &Mcp, args: Value) -> String {
    let answer = mcp.call("services", args);
    assert!(!answer.error, "{}", answer.text);
    answer.text
}

/// The `action` values `services` offers its caller.
fn actions(mcp: &Mcp) -> Vec<String> {
    let tools = mcp.tools();
    let services = tools
        .iter()
        .find(|tool| tool["name"] == "services")
        .expect("services is listed");
    services["inputSchema"]["properties"]["action"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|action| action.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_report_action_is_offered_only_in_developer_mode() {
    let user = User::with_fake_agent();
    let (_, mcp) = session(&user);

    assert!(!actions(&mcp).contains(&"report".to_owned()));
    let refused = mcp.call("services", bug("Tickets list answers empty"));
    assert!(refused.error, "{}", refused.text);
    assert!(refused.text.contains("developer mode"), "{}", refused.text);

    developer(&user, &["on"]);

    // A session that lists its tools again is given them (a client keeps the list it holds
    // until it is told or starts over).
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);
    let on = actions(&mcp);
    assert!(on.contains(&"report".to_owned()), "{on:?}");
    assert!(on.contains(&"find_reports".to_owned()), "{on:?}");
    // The guide that tells an agent when to report is in the description, not only in the schema.
    let tools = mcp.tools();
    let description = tools.iter().find(|t| t["name"] == "services").unwrap()["description"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(description.contains("Flottille itself"), "{description}");
}

#[test]
fn an_agent_reports_a_finding_and_it_is_listed() {
    let user = User::with_fake_agent();
    developer(&user, &["on"]);
    let (agent, mcp) = session(&user);

    let answer = report(&mcp, bug("Tickets list answers empty"));
    assert!(answer.contains("#1"), "{answer}");

    let all = findings(&user);
    assert_eq!(all.len(), 1, "{all:?}");
    let finding = &all[0];
    assert_eq!(finding["title"], "Tickets list answers empty");
    assert_eq!(finding["expected"], "the open tickets");
    assert_eq!(finding["count"], 1);
    assert_eq!(finding["filed"], Value::Null);
    let first = &finding["occurrences"][0];
    assert_eq!(first["session"], agent.as_str());
    assert_eq!(first["called"], "tickets {\"action\": \"list\"}");
    assert_eq!(first["happened"], "an empty answer with no error");
    assert!(first["at"].is_u64(), "{first}");

    let text = developer(&user, &["reports"]);
    assert!(text.contains("Tickets list answers empty"), "{text}");
    assert!(text.contains("#1"), "{text}");
}

#[test]
fn the_agent_finds_an_open_finding_before_it_reports() {
    let user = User::with_fake_agent();
    developer(&user, &["on"]);
    let (_, mcp) = session(&user);
    report(&mcp, bug("Tickets list answers empty"));
    let mut other = bug("A refusal that makes no sense");
    other["happened"] = json!("fs_write refused a file inside the workspace");
    report(&mcp, other);

    let found = report(
        &mcp,
        json!({"action": "find_reports", "query": "refusal workspace"}),
    );

    assert!(found.contains("#2"), "{found}");
    assert!(found.contains("A refusal that makes no sense"), "{found}");
    assert!(!found.contains("Tickets list answers empty"), "{found}");
    let none = report(
        &mcp,
        json!({"action": "find_reports", "query": "kubernetes"}),
    );
    assert!(none.contains("No open finding"), "{none}");
}

#[test]
fn a_second_report_of_the_same_bug_adds_an_occurrence() {
    let user = User::with_fake_agent();
    developer(&user, &["on"]);
    let (agent, mcp) = session(&user);
    report(&mcp, bug("Tickets list answers empty"));

    let answer = report(
        &mcp,
        json!({"action": "report", "finding": 1,
            "called": "tickets {\"action\": \"list\", \"state\": \"open\"}",
            "happened": "empty again, after a retry",
            "differs": "it filtered on state this time"}),
    );
    assert!(answer.contains("#1"), "{answer}");

    let all = findings(&user);
    assert_eq!(all.len(), 1, "a second finding was made: {all:?}");
    let finding = &all[0];
    assert_eq!(finding["count"], 2);
    let occurrences = finding["occurrences"].as_array().unwrap();
    assert_eq!(occurrences.len(), 2);
    let second = &occurrences[1];
    assert_eq!(second["session"], agent.as_str());
    assert_eq!(second["happened"], "empty again, after a retry");
    assert_eq!(second["differs"], "it filtered on state this time");
    assert!(
        second["called"].as_str().unwrap().contains("\"state\""),
        "{second}"
    );
    assert!(finding["first_at"].as_u64().unwrap() <= finding["last_at"].as_u64().unwrap());
    assert_eq!(finding["first_at"], occurrences[0]["at"]);
    assert_eq!(finding["last_at"], second["at"]);
    let text = developer(&user, &["reports"]);
    assert!(text.contains("2 occurrences"), "{text}");
    let unknown = report_refused(
        &mcp,
        json!({"action": "report", "finding": 99,
        "called": "x", "happened": "y"}),
    );
    assert!(unknown.contains("no finding"), "{unknown}");
}

fn report_refused(mcp: &Mcp, args: Value) -> String {
    let answer = mcp.call("services", args);
    assert!(answer.error, "{}", answer.text);
    answer.text
}

#[test]
fn a_secret_in_a_finding_is_masked_before_it_is_stored() {
    let user = User::with_fake_agent();
    developer(&user, &["on"]);
    let (_, mcp) = session(&user);
    let mut leaky = bug(&format!("Header {TOKEN} shown back"));
    leaky["happened"] = json!(format!("the answer carried {TOKEN}"));
    report(&mcp, leaky);
    report(
        &mcp,
        json!({"action": "report", "finding": 1, "called": format!("web read with {TOKEN}"),
            "happened": format!("again {TOKEN}"), "differs": format!("{TOKEN} in the url")}),
    );

    // The store's own bytes, its write-ahead log too: a secret stored anywhere would be in them.
    for file in ["flottille.db", "flottille.db-wal"] {
        let bytes = std::fs::read(user.path("state/flottille").join(file)).unwrap_or_default();
        let found = bytes
            .windows(TOKEN.len())
            .any(|window| window == TOKEN.as_bytes());
        assert!(!found, "{file} holds the secret");
    }
    let said = developer(&user, &["reports", "--json"]);
    assert!(!said.contains(TOKEN), "{said}");
    assert!(said.contains(flottille_core::secrets::MASK), "{said}");
}

#[test]
fn the_export_holds_the_findings_and_their_occurrences() {
    let user = User::with_fake_agent();
    developer(&user, &["on"]);
    let (_, mcp) = session(&user);
    report(&mcp, bug("Tickets list answers empty"));
    report(
        &mcp,
        json!({"action": "report", "finding": 1, "called": "tickets list again",
            "happened": "empty", "differs": "nothing"}),
    );

    let said = developer(&user, &["reports", "--export"]);

    let file = user.path("state/flottille/findings.json");
    assert!(said.contains(file.to_str().unwrap()), "{said}");
    let exported: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(exported["findings"], json!(findings(&user)));
    assert_eq!(
        exported["findings"][0]["occurrences"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // Every field of a finding and nothing else: no path of the machine, no credential.
    let keys: Vec<&str> = exported["findings"][0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    for key in [
        "id",
        "title",
        "expected",
        "count",
        "first_at",
        "last_at",
        "filed",
        "occurrences",
    ] {
        assert!(keys.contains(&key), "{key} missing in {keys:?}");
    }
    assert!(
        !std::fs::read_to_string(&file)
            .unwrap()
            .contains(user.path("").to_str().unwrap())
    );
}

#[test]
fn a_finding_marked_filed_keeps_the_issue_address_and_leaves_the_open_findings() {
    let user = User::with_fake_agent();
    developer(&user, &["on"]);
    let (_, mcp) = session(&user);
    report(&mcp, bug("Tickets list answers empty"));

    developer(
        &user,
        &[
            "reports",
            "filed",
            "1",
            "https://example.com/acme/app/issues/12",
        ],
    );

    let all = findings(&user);
    assert_eq!(all[0]["filed"], "https://example.com/acme/app/issues/12");
    let found = report(&mcp, json!({"action": "find_reports", "query": "tickets"}));
    assert!(found.contains("No open finding"), "{found}");
    // A bug that comes back after its issue is a new finding: the agent files it again.
    let text = developer(&user, &["reports"]);
    assert!(
        text.contains("https://example.com/acme/app/issues/12"),
        "{text}"
    );
}

/// What `services report` is given for a new friction.
fn friction(title: &str) -> Value {
    json!({"action": "report", "kind": "friction", "title": title,
        "task": "Checking which tickets of the project are still open.",
        "called": "tickets {\"action\": \"show\"}, once for each ticket",
        "expected": "the state of every ticket in the list",
        "happened": "five calls, one ticket each"})
}

/// What `services report` is given for a new idea.
fn idea(title: &str) -> Value {
    json!({"action": "report", "kind": "idea", "title": title,
        "task": "Renaming a function used across the repository.",
        "called": "search, then fs_edit on each file",
        "expected": "one call that renames it everywhere",
        "happened": "edited nine files one by one"})
}

#[test]
fn a_friction_is_filed_with_what_the_agent_had_to_do_instead() {
    let user = User::with_fake_agent();
    developer(&user, &["on"]);
    let (agent, mcp) = session(&user);

    // The listed tool says the kinds and asks the task, and its guide says when.
    let (url, authorization) = server_of(&user, 0);
    let tools = Mcp::initialize(&url, &authorization).tools();
    let services = tools.iter().find(|t| t["name"] == "services").unwrap();
    let fields = &services["inputSchema"]["properties"];
    assert_eq!(fields["kind"]["enum"], json!(["bug", "friction", "idea"]));
    assert_eq!(fields["task"]["type"], "string");
    let guide = services["description"].as_str().unwrap();
    for words in [
        "friction",
        "idea",
        "just did",
        "never a wish list",
        "one per need",
    ] {
        assert!(guide.contains(words), "{words}: {guide}");
    }

    report(&mcp, friction("Tickets are shown one call at a time"));

    let all = findings(&user);
    assert_eq!(all.len(), 1, "{all:?}");
    let finding = &all[0];
    assert_eq!(finding["kind"], "friction");
    assert_eq!(finding["expected"], "the state of every ticket in the list");
    let first = &finding["occurrences"][0];
    assert_eq!(first["session"], agent.as_str());
    assert_eq!(first["happened"], "five calls, one ticket each");
    assert_eq!(
        first["task"],
        "Checking which tickets of the project are still open."
    );

    // Without its task, nothing is kept: a friction is judged against a real need.
    let mut taskless = friction("Another cost");
    taskless.as_object_mut().unwrap().remove("task");
    let refused = report_refused(&mcp, taskless);
    assert!(refused.contains("task"), "{refused}");
    assert_eq!(findings(&user).len(), 1);
}

#[test]
fn an_idea_is_filed_with_the_task_it_would_have_helped() {
    let user = User::with_fake_agent();
    developer(&user, &["on"]);
    let (_, mcp) = session(&user);
    let mut leaky = idea("A rename across files");
    leaky["task"] = json!(format!("Replacing {TOKEN} everywhere."));

    report(&mcp, leaky);

    let all = findings(&user);
    assert_eq!(all[0]["kind"], "idea");
    let task = all[0]["occurrences"][0]["task"].as_str().unwrap();
    // The task is masked as every text of a finding.
    assert!(task.starts_with("Replacing "), "{task}");
    assert!(!task.contains(TOKEN), "{task}");

    let mut taskless = idea("A tool to move a file");
    taskless["task"] = json!("  ");
    let refused = report_refused(&mcp, taskless);
    assert!(refused.contains("task"), "{refused}");
    let unknown = report_refused(
        &mcp,
        json!({"action": "report", "kind": "wish", "title": "x", "called": "x",
            "expected": "x", "happened": "x"}),
    );
    assert!(unknown.contains("friction"), "{unknown}");
    assert_eq!(findings(&user).len(), 1);
}

#[test]
fn a_report_with_no_kind_is_a_bug() {
    let user = User::with_fake_agent();
    developer(&user, &["on"]);
    let (_, mcp) = session(&user);

    report(&mcp, bug("Tickets list answers empty"));

    let all = findings(&user);
    assert_eq!(all[0]["kind"], "bug");
    assert_eq!(all[0]["occurrences"][0]["task"], Value::Null);
}

#[test]
fn find_reports_finds_ideas_and_frictions_too() {
    let user = User::with_fake_agent();
    developer(&user, &["on"]);
    let (_, mcp) = session(&user);
    report(&mcp, bug("Tickets list answers empty"));
    report(&mcp, friction("Tickets are shown one call at a time"));
    report(&mcp, idea("A rename across files"));

    let found = report(&mcp, json!({"action": "find_reports", "query": "tickets"}));
    assert!(
        found.contains("#1 bug: Tickets list answers empty"),
        "{found}"
    );
    assert!(
        found.contains("#2 friction: Tickets are shown one call at a time"),
        "{found}"
    );
    // The words of the task are searched with the rest.
    let found = report(
        &mcp,
        json!({"action": "find_reports", "query": "renaming function"}),
    );
    assert!(found.contains("#3 idea: A rename across files"), "{found}");
}

#[test]
fn an_occurrence_counts_an_idea_met_again() {
    let user = User::with_fake_agent();
    developer(&user, &["on"]);
    let (_, mcp) = session(&user);
    report(&mcp, idea("A rename across files"));
    let again = json!({"action": "report", "finding": 1,
        "called": "search, then fs_edit", "happened": "edited four files by hand"});

    let refused = report_refused(&mcp, again.clone());
    assert!(refused.contains("task"), "{refused}");
    let mut with_task = again.clone();
    with_task["task"] = json!("Renaming a field of a record.");
    report(&mcp, with_task.clone());
    // The kind is the finding's: an occurrence does not say one.
    let mut kinded = with_task;
    kinded["kind"] = json!("bug");
    let refused = report_refused(&mcp, kinded);
    assert!(refused.contains("kind"), "{refused}");

    let all = findings(&user);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0]["kind"], "idea");
    assert_eq!(all[0]["count"], 2);
    assert_eq!(
        all[0]["occurrences"][1]["task"],
        "Renaming a field of a record."
    );
}

#[test]
fn the_export_carries_the_kind_of_each_finding() {
    let user = User::with_fake_agent();
    developer(&user, &["on"]);
    let (_, mcp) = session(&user);
    report(&mcp, bug("Tickets list answers empty"));
    report(&mcp, friction("Tickets are shown one call at a time"));
    report(&mcp, idea("A rename across files"));

    developer(&user, &["reports", "--export"]);

    let file = user.path("state/flottille/findings.json");
    let exported: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let kinds: Vec<&str> = exported["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["kind"].as_str().unwrap_or("none"))
        .collect();
    assert_eq!(kinds, ["bug", "friction", "idea"]);
}

#[test]
fn developer_reports_lists_bugs_first_then_frictions_then_ideas() {
    let user = User::with_fake_agent();
    developer(&user, &["on"]);
    let (_, mcp) = session(&user);
    report(&mcp, idea("A rename across files"));
    report(&mcp, friction("Tickets are shown one call at a time"));
    report(&mcp, bug("Tickets list answers empty"));
    report(&mcp, bug("A refusal that makes no sense"));
    // A filed bug comes after the open ones of its kind, before the frictions.
    developer(
        &user,
        &[
            "reports",
            "filed",
            "3",
            "https://example.com/acme/app/issues/12",
        ],
    );

    let text = developer(&user, &["reports"]);

    let heads: Vec<&str> = text.lines().filter(|line| line.starts_with('#')).collect();
    let starts = [
        "#4 bug: A refusal",
        "#3 bug: Tickets list",
        "#2 friction: Tickets are shown",
        "#1 idea: A rename",
    ];
    assert_eq!(heads.len(), starts.len(), "{text}");
    for (head, start) in heads.iter().zip(starts) {
        assert!(head.starts_with(start), "{head} / {start}: {text}");
    }
    assert!(
        text.contains("task: Renaming a function used across the repository."),
        "{text}"
    );
}

/// A user with the fake `gh`, the developer mode on, and one finding per title, each filed under
/// the address of the same position in `issues`.
fn user_with_filed(issues: &[&str]) -> User {
    let user = User::with_fake_agent().with_fake_gh();
    developer(&user, &["on"]);
    let (_, mcp) = session(&user);
    for (at, issue) in issues.iter().enumerate() {
        report(&mcp, bug(&format!("A bug {}", at + 1)));
        developer(&user, &["reports", "filed", &(at + 1).to_string(), issue]);
    }
    user
}

/// What the daemon says of the issues of the filed findings, by finding.
fn issue_states(user: &User) -> Value {
    let said = user.call("developer.report_issues", json!({})).unwrap();
    let mut by_id = serde_json::Map::new();
    for issue in said["issues"].as_array().expect("issues") {
        by_id.insert(issue["id"].to_string(), issue.clone());
    }
    Value::Object(by_id)
}

const OPEN: &str = "https://github.com/acme/flottille/issues/1540";
const CLOSED: &str = "https://github.com/acme/flottille/issues/1541";
const SHIPPED: &str = "https://github.com/acme/flottille/issues/1542";
const WAITING: &str = "https://github.com/acme/flottille/issues/1543";

fn issue_view_calls(user: &User) -> usize {
    user.gh_received()
        .iter()
        .filter(|call| call["args"][0] == "issue" && call["args"][1] == "view")
        .count()
}

#[test]
fn a_filed_finding_says_its_issue_s_state() {
    let user = user_with_filed(&[OPEN, CLOSED]);
    user.gh_script(json!({"signed_in": true, "issues": {"acme/flottille": {
        "1540": {"state": "OPEN", "closedByPullRequestsReferences": []},
        "1541": {"state": "CLOSED", "closedByPullRequestsReferences": []},
    }}}));

    let states = issue_states(&user);

    assert_eq!(states["1"]["issue"], OPEN);
    assert_eq!(states["1"]["state"], "open");
    assert_eq!(states["2"]["state"], "closed");
    // Closed by no pull request: Flottille cannot tell where it shipped, so it says closed only.
    assert_eq!(states["2"]["fixed_in"], Value::Null);
}

#[test]
fn fixed_in_is_said_only_when_the_closing_pull_request_s_merge_is_in_a_release() {
    let user = user_with_filed(&[SHIPPED, WAITING]);
    let closed_by = |number: u64| json!([{"number": number, "url": format!("https://github.com/acme/flottille/pull/{number}")}]);
    user.gh_script(json!({"signed_in": true,
        "issues": {"acme/flottille": {
            "1542": {"state": "CLOSED", "closedByPullRequestsReferences": closed_by(77)},
            "1543": {"state": "CLOSED", "closedByPullRequestsReferences": closed_by(78)},
        }},
        "pulls": {"acme/flottille": {
            "fix/1542-a": {"number": 77, "state": "MERGED", "mergeCommit": {"oid": "aaa111"}},
            "fix/1543-b": {"number": 78, "state": "MERGED", "mergeCommit": {"oid": "bbb222"}},
        }},
        // Newest first, as the forge lists them. 0.4.5 is the first that holds `aaa111`.
        "releases": {"acme/flottille": ["v0.4.6", "v0.4.5", "v0.4.4"]},
        "contains": {"acme/flottille": {"v0.4.6": ["aaa111"], "v0.4.5": ["aaa111"]}},
    }));

    let states = issue_states(&user);

    assert_eq!(states["1"]["state"], "closed");
    assert_eq!(states["1"]["fixed_in"], "0.4.5");
    // Merged, but in no release yet: closed, never a guess.
    assert_eq!(states["2"]["state"], "closed");
    assert_eq!(states["2"]["fixed_in"], Value::Null);
}

/// The issue 1542 and 1543, closed by the merged pull requests 77 and 78 (commits `aaa111` and
/// `bbb222`), as the forge says it, with the given releases (newest first) and what each holds.
fn shipped_script(releases: Value, contains: Value) -> Value {
    let closed_by = |number: u64| json!([{"number": number, "url": format!("https://github.com/acme/flottille/pull/{number}")}]);
    json!({"signed_in": true,
        "issues": {"acme/flottille": {
            "1542": {"state": "CLOSED", "closedByPullRequestsReferences": closed_by(77)},
            "1543": {"state": "CLOSED", "closedByPullRequestsReferences": closed_by(78)},
        }},
        "pulls": {"acme/flottille": {
            "fix/1542-a": {"number": 77, "state": "MERGED", "mergeCommit": {"oid": "aaa111"}},
            "fix/1543-b": {"number": 78, "state": "MERGED", "mergeCommit": {"oid": "aaa111"}},
        }},
        "releases": {"acme/flottille": releases},
        "contains": {"acme/flottille": contains},
    })
}

fn api_calls(user: &User, needle: &str) -> usize {
    user.gh_received()
        .iter()
        .filter(|call| call["args"][0] == "api" && call["args"][1].to_string().contains(needle))
        .count()
}

#[test]
fn a_fix_older_than_the_newest_releases_names_the_release_that_first_held_it() {
    let user = user_with_filed(&[SHIPPED]);
    // The ten newest releases are pre-releases, a beta and a draft; the stable ones come after.
    let mut releases: Vec<Value> = (1..=8)
        .rev()
        .map(|n| json!({"tag": format!("v0.4.6-{n}"), "prerelease": true}))
        .collect();
    releases.push(json!({"tag": "v0.5.0-beta.1", "prerelease": true}));
    releases.push(json!({"tag": "v0.4.5-draft", "draft": true}));
    releases.extend(["v0.4.5", "v0.4.4", "v0.4.3", "v0.4.2"].map(Value::from));
    let held = json!(["aaa111"]);
    let mut contains = serde_json::Map::new();
    for tag in [
        "v0.5.0-beta.1",
        "v0.4.5-draft",
        "v0.4.5",
        "v0.4.4",
        "v0.4.3",
    ] {
        contains.insert(tag.to_owned(), held.clone());
    }
    for n in 1..=8 {
        contains.insert(format!("v0.4.6-{n}"), held.clone());
    }
    user.gh_script(shipped_script(json!(releases), Value::Object(contains)));

    let states = issue_states(&user);

    // 0.4.5 and 0.4.4 hold it too, and 0.4.2 does not: the first that did is 0.4.3.
    assert_eq!(states["1"]["fixed_in"], "0.4.3");
}

#[test]
fn a_fix_in_the_first_release_is_named_without_one_before_it() {
    let user = user_with_filed(&[SHIPPED]);
    user.gh_script(shipped_script(
        json!(["v0.4.5", "v0.4.4"]),
        json!({"v0.4.5": ["aaa111"], "v0.4.4": ["aaa111"]}),
    ));

    assert_eq!(issue_states(&user)["1"]["fixed_in"], "0.4.4");
}

#[test]
fn releases_past_the_first_page_are_read() {
    let user = user_with_filed(&[SHIPPED]);
    // 105 stable releases, newest first: the fix is in the third oldest, on the second page.
    let releases: Vec<String> = (0..105).rev().map(|n| format!("v1.0.{n}")).collect();
    let contains: serde_json::Map<String, Value> = (2..105)
        .map(|n| (format!("v1.0.{n}"), json!(["aaa111"])))
        .collect();
    user.gh_script(shipped_script(json!(releases), Value::Object(contains)));

    assert_eq!(issue_states(&user)["1"]["fixed_in"], "1.0.2");
}

#[test]
fn the_releases_of_a_repository_are_read_once_for_all_its_findings() {
    let user = user_with_filed(&[SHIPPED, WAITING]);
    user.gh_script(shipped_script(
        json!(["v0.4.5", "v0.4.4", "v0.4.3"]),
        json!({"v0.4.5": ["aaa111"], "v0.4.4": ["aaa111"]}),
    ));

    let states = issue_states(&user);

    assert_eq!(states["1"]["fixed_in"], "0.4.4");
    assert_eq!(states["2"]["fixed_in"], "0.4.4");
    // Both pull requests merged as the same commit: one list of releases, each compare once.
    assert_eq!(api_calls(&user, "/releases"), 1);
    assert_eq!(api_calls(&user, "/compare/aaa111...v0.4.3"), 1);
    assert_eq!(api_calls(&user, "/compare/aaa111...v0.4.4"), 1);
}

#[test]
fn a_closing_pull_request_that_is_not_merged_says_closed_only() {
    let user = user_with_filed(&[SHIPPED]);
    user.gh_script(json!({"signed_in": true,
        "issues": {"acme/flottille": {"1542": {"state": "CLOSED",
            "closedByPullRequestsReferences": [{"number": 77,
                "url": "https://github.com/acme/flottille/pull/77"}]}}},
        "pulls": {"acme/flottille": {"fix/1542-a": {"number": 77, "state": "CLOSED",
            "mergeCommit": null}}},
        "releases": {"acme/flottille": ["v0.4.5"]},
        "contains": {"acme/flottille": {"v0.4.5": ["aaa111"]}},
    }));

    let states = issue_states(&user);

    assert_eq!(states["1"]["state"], "closed");
    assert_eq!(states["1"]["fixed_in"], Value::Null);
}

#[test]
fn a_forge_out_of_reach_says_no_state_and_no_error() {
    let user = user_with_filed(&[OPEN, "https://tracker.example/browse/ABC-12"]);
    user.gh_script(json!({"signed_in": true,
        "fail": {"acme/flottille": "HTTP 502: Bad Gateway"}}));

    let states = issue_states(&user);

    assert_eq!(states["1"]["issue"], OPEN);
    assert_eq!(states["1"]["state"], Value::Null);
    assert_eq!(states["1"]["fixed_in"], Value::Null);
    // An address that is not a GitHub issue is never asked of the forge.
    assert_eq!(states["2"]["state"], Value::Null);
    assert!(
        user.gh_received()
            .iter()
            .all(|call| !call["args"].to_string().contains("ABC-12"))
    );
}

#[test]
fn an_address_on_another_host_is_shown_alone_and_never_asked_of_the_forge() {
    let user = user_with_filed(&["https://git.example/acme/flottille/issues/7"]);
    user.gh_script(json!({"signed_in": true, "issues": {"acme/flottille": {
        "7": {"state": "OPEN", "closedByPullRequestsReferences": []}}}}));

    let states = issue_states(&user);

    assert_eq!(
        states["1"]["issue"],
        "https://git.example/acme/flottille/issues/7"
    );
    assert_eq!(states["1"]["state"], Value::Null);
    assert_eq!(issue_view_calls(&user), 0);
}

#[test]
fn the_state_of_an_issue_is_read_once_and_cached() {
    let user = user_with_filed(&[OPEN]);
    user.gh_script(json!({"signed_in": true, "issues": {"acme/flottille": {
        "1540": {"state": "OPEN", "closedByPullRequestsReferences": []}}}}));

    issue_states(&user);
    issue_states(&user);

    assert_eq!(issue_view_calls(&user), 1);
}

#[test]
fn the_export_holds_the_open_findings_only() {
    let user = User::with_fake_agent();
    developer(&user, &["on"]);
    let (_, mcp) = session(&user);
    report(&mcp, bug("A bug the issue exists for"));
    report(&mcp, bug("A bug nobody filed"));
    developer(&user, &["reports", "filed", "1", OPEN]);

    let said = developer(&user, &["reports", "--export"]);

    assert!(said.starts_with("1 finding(s) written to"), "{said}");
    let file = user.path("state/flottille/findings.json");
    let exported: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let ids: Vec<&Value> = exported["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| &finding["id"])
        .collect();
    assert_eq!(ids, [&json!(2)]);
    // The listing still has every finding, with its address.
    assert_eq!(findings(&user).len(), 2);
}

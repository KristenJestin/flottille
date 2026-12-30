//! The scenarios of the items (`docs/items.md`): every pull request and every ticket of a project,
//! kept up to date by the daemon through a fake `gh`, `bkt` and `acli` on its `PATH`, in a
//! throwaway repository whose `origin` says where its forge is. No test ever calls a forge or a
//! tracker.

use crate::common;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// A time long past: what the incremental reads never ask again.
const OLD: &str = "2020-01-01T00:00:00Z";
/// A time ahead of any cursor: what changed since the last round.
const NEW: &str = "2999-01-01T00:00:00Z";

/// A user whose daemon keeps the items, with the fake `gh`, `bkt` and `acli`, on a test clock.
fn user() -> User {
    User::new()
        .with_fake_gh()
        .with_fake_bkt()
        .with_fake_acli()
        .with_fetcher()
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
}

/// A project `app` of one repository, `api`, whose `origin` is `url`; nothing declared.
fn project(user: &User, url: &str) {
    let dir = user.path("work/app/api");
    user.git_init(&dir);
    std::fs::write(dir.join("README.md"), "api\n").unwrap();
    user.git(&dir, &["add", "."]);
    user.git(&dir, &["commit", "--quiet", "-m", "start"]);
    user.git(&dir, &["remote", "add", "origin", url]);
    user.call(
        "project.add",
        json!({"folder": user.path("work/app"), "name": "app"}),
    )
    .unwrap();
}

/// Declares `api`'s forge and the project's tracker, as the user does in the project's settings.
fn declare(user: &User, forge: Value, tracker: Value) {
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [{"path": "api", "forge": forge}],
            "tracker": tracker}),
    )
    .unwrap();
}

fn github() -> Value {
    json!({"kind": "github", "repository": "acme/api"})
}

fn jira() -> Value {
    json!({"kind": "jira", "site": "example.atlassian.net", "projects": ["ABC"]})
}

/// What `gh pr list --json` answers of a pull request of `acme/api`.
fn pull(number: u64, title: &str, state: &str, updated: &str) -> Value {
    json!({
        "number": number, "title": title, "state": state, "isDraft": false,
        "headRefName": format!("feature-{number}"), "baseRefName": "main",
        "headRefOid": "0123456789abcdef0123456789abcdef01234567",
        "url": format!("https://github.com/acme/api/pull/{number}"),
        "author": {"login": "someone"}, "assignees": [], "labels": [{"name": "backend"}],
        "updatedAt": updated, "mergeable": "MERGEABLE", "reviewDecision": "REVIEW_REQUIRED",
        "statusCheckRollup": [], "comments": [], "reviews": []
    })
}

/// What `gh issue list --json` answers of an issue of `acme/api`.
fn issue(number: u64, title: &str, updated: &str) -> Value {
    json!({
        "number": number, "title": title, "state": "OPEN", "body": "",
        "url": format!("https://github.com/acme/api/issues/{number}"),
        "author": {"login": "other"}, "assignees": [{"login": "someone"}], "labels": [],
        "updatedAt": updated, "comments": []
    })
}

/// What `acli jira workitem search --json` is assumed to print of a work item of ABC.
fn work_item(key: &str, summary: &str, status: &str) -> Value {
    json!({
        "key": key,
        "self": "https://example.atlassian.net/rest/api/3/issue/10001",
        "fields": {
            "summary": summary,
            "status": {"name": status, "statusCategory": {"key": "indeterminate"}},
            "assignee": {"displayName": "Alice"},
            "labels": ["web"],
            "issuetype": {"name": "Story"},
            "priority": {"name": "High"},
            "updated": "2026-10-01T10:00:00.000+0000"
        }
    })
}

/// Each call of a fake, its arguments joined.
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

fn refresh(user: &User) -> Value {
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap()
}

fn list(user: &User, filters: Value) -> Vec<Value> {
    let mut params = json!({"project": "app"});
    params
        .as_object_mut()
        .unwrap()
        .extend(filters.as_object().unwrap().clone());
    user.call("items.list", params).unwrap()["items"]
        .as_array()
        .unwrap()
        .clone()
}

/// The stored events named `item.*`, the first first.
fn item_events(user: &User) -> Vec<Value> {
    let watch = user.watch(&["--after", "0"]);
    watch
        .within(Duration::from_millis(1500))
        .into_iter()
        .filter(|e| e["name"].as_str().is_some_and(|n| n.starts_with("item.")))
        .collect()
}

/// Waits until `until` holds, for 10 s at most.
fn eventually(what: &str, until: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !until() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn advance(user: &User, ms: u64) {
    user.call("test.advance", json!({"ms": ms})).unwrap();
}

/// How many rounds asked the fake `gh` whether the pull requests changed.
fn pull_rounds(user: &User) -> usize {
    calls(user.gh_received())
        .iter()
        .filter(|c| c.starts_with("api repos/acme/api/pulls?"))
        .count()
}

#[test]
fn a_project_with_a_declared_github_forge_stores_its_pulls_and_issues_at_its_first_round_and_emits_nothing()
 {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    user.gh_script(json!({
        "pulls": {"acme/api": {"feature-1": pull(1, "Add the login", "OPEN", OLD),
                                "feature-2": pull(2, "Old work", "MERGED", OLD)}},
        "issues": {"acme/api": {"5": issue(5, "Users cannot sign in", OLD)}}
    }));
    declare(
        &user,
        github(),
        json!({"kind": "github", "repository": "api"}),
    );
    refresh(&user);

    let items = list(&user, json!({}));
    let keys: Vec<(String, String)> = items
        .iter()
        .map(|i| {
            (
                i["kind"].as_str().unwrap().to_owned(),
                i["key"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(keys.len(), 3, "{items:?}");
    for key in [("pull", "1"), ("pull", "2"), ("ticket", "5")] {
        assert!(
            keys.contains(&(key.0.into(), key.1.into())),
            "{key:?}: {items:?}"
        );
    }
    let first = items.iter().find(|i| i["key"] == "1").unwrap();
    assert_eq!(first["source"], "github");
    assert_eq!(first["repository"], "api");
    assert_eq!(first["title"], "Add the login");
    assert_eq!(first["state"], "open");
    assert_eq!(first["author"], "someone");
    assert_eq!(first["labels"], json!(["backend"]));
    assert_eq!(first["updated_at"], OLD);
    assert_eq!(first["details"]["head"], "feature-1");
    let merged = items.iter().find(|i| i["key"] == "2").unwrap();
    assert_eq!(merged["state"], "merged");
    // The first round reads everything, all states, with no search.
    let pulls: Vec<String> = calls(user.gh_received())
        .into_iter()
        .filter(|c| c.starts_with("pr list"))
        .collect();
    assert!(pulls[0].contains("--state all"), "{pulls:?}");
    assert!(!pulls[0].contains("--search"), "{pulls:?}");
    // The history is listed cheaply: the checks, reviews and comments are read of the open ones
    // alone, one by one.
    for expensive in ["statusCheckRollup", "comments", "reviews"] {
        assert!(!pulls[0].contains(expensive), "{pulls:?}");
    }
    let all = calls(user.gh_received());
    let issues: Vec<&String> = all.iter().filter(|c| c.starts_with("issue list")).collect();
    assert!(!issues[0].contains("comments"), "{issues:?}");
    assert!(all.iter().any(|c| c.starts_with("pr view 1 ")), "{all:?}");
    assert!(!all.iter().any(|c| c.starts_with("pr view 2 ")), "{all:?}");
    assert!(
        all.iter()
            .any(|c| c.starts_with("issue view 5 ") && c.ends_with("--json comments,body")),
        "{all:?}"
    );
    assert_eq!(first["details"]["comments"], 0);
    assert_eq!(merged["details"].get("comments"), None);
    assert_eq!(item_events(&user), Vec::<Value>::new());
}

#[test]
fn the_next_round_asks_only_what_changed_since_the_cursor_and_emits_item_changed() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    let script = |title: &str, updated: &str| {
        json!({"pulls": {"acme/api": {
            "feature-1": pull(1, title, "OPEN", updated),
            "feature-2": pull(2, "Untouched", "OPEN", OLD)
        }}})
    };
    user.gh_script(script("Add the login", OLD));
    declare(&user, github(), Value::Null);
    refresh(&user);
    user.gh_script(script("Add the login page", NEW));
    refresh(&user);

    let last = calls(user.gh_received())
        .into_iter()
        .rfind(|c| c.starts_with("pr list"))
        .unwrap();
    assert!(last.contains("--state all"), "{last}");
    assert!(last.contains("--search updated:>="), "{last}");
    let changed: Vec<Value> = item_events(&user);
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert_eq!(changed[0]["name"], "item.changed");
    let data = &changed[0]["data"];
    assert_eq!(data["project"], "app");
    assert_eq!(data["kind"], "pull");
    assert_eq!(data["key"], "1");
    assert_eq!(
        data["changes"]["title"],
        json!({"from": "Add the login", "to": "Add the login page"})
    );
    let stored = user
        .call(
            "items.show",
            json!({"project": "app", "kind": "pull", "id": "1"}),
        )
        .unwrap();
    assert_eq!(stored["title"], "Add the login page");
    assert_eq!(stored["updated_at"], NEW);
}

#[test]
fn nothing_reads_the_history_of_an_item_nobody_subscribes_to() {
    // A change no one is told of needs no author: its history costs a call and is not read.
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    let script = |state: &str, updated: &str| {
        json!({
            "pulls": {"acme/api": {"feature-1": pull(1, "Add the login", state, updated)}},
            "events": {"acme/api": {"1": [
                {"event": "merged", "actor": {"login": "maya", "type": "User"},
                 "created_at": NEW}
            ]}}
        })
    };
    user.gh_script(script("OPEN", OLD));
    declare(&user, github(), Value::Null);
    refresh(&user);
    user.gh_script(script("MERGED", NEW));
    refresh(&user);

    let merged: Vec<Value> = item_events(&user)
        .into_iter()
        .filter(|e| e["name"] == "item.merged")
        .collect();
    assert_eq!(merged.len(), 1, "{merged:?}");
    assert_eq!(merged[0]["data"].get("actor"), None, "{merged:?}");
    let asked: Vec<String> = calls(user.gh_received())
        .into_iter()
        .filter(|c| c.contains("/events"))
        .collect();
    assert!(asked.is_empty(), "{asked:?}");
}

#[test]
fn checks_that_end_between_two_rounds_without_the_pull_moving_emit_item_checks() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    let with_check = |status: &str, conclusion: Value| {
        let mut pull = pull(1, "Add the login", "OPEN", OLD);
        pull["statusCheckRollup"] = json!([{"__typename": "CheckRun", "name": "test",
            "status": status, "conclusion": conclusion,
            "startedAt": "2026-10-01T10:00:00Z", "completedAt": null,
            "detailsUrl": "https://github.com/acme/api/actions/runs/1/job/2"}]);
        json!({"pulls": {"acme/api": {"feature-1": pull}}})
    };
    user.gh_script(with_check("IN_PROGRESS", Value::Null));
    declare(&user, github(), Value::Null);
    refresh(&user);
    let show = |user: &User| {
        user.call(
            "items.show",
            json!({"project": "app", "kind": "pull", "id": "1"}),
        )
        .unwrap()
    };
    assert_eq!(show(&user)["checks"][0]["state"], "pending");
    user.gh_script(with_check("COMPLETED", json!("FAILURE")));
    refresh(&user);

    let events = item_events(&user);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["name"], "item.checks");
    assert_eq!(events[0]["data"]["checks"], "failing");
    assert_eq!(
        events[0]["data"]["ended"],
        json!([{"name": "test", "state": "failing"}])
    );
    // Its checks were read on their own: the pull request itself did not change.
    assert!(
        calls(user.gh_received())
            .iter()
            .any(|c| c.starts_with("pr view 1 ") && c.ends_with("--json statusCheckRollup")),
        "{:?}",
        calls(user.gh_received())
    );
    let checks = &show(&user)["checks"];
    assert_eq!(checks[0]["state"], "failing");
    assert_eq!(
        checks[0]["link"],
        "https://github.com/acme/api/actions/runs/1/job/2"
    );
}

#[test]
fn bitbucket_cloud_passes_q_and_sort_as_params_and_a_new_comment_emits_item_commented() {
    let user = user();
    project(&user, "git@bitbucket.org:acme/api.git");
    let script = |comments: Value, updated: &str| {
        let count = comments.as_array().unwrap().len();
        json!({
            "contexts": [{"name": "cloud", "host": "bitbucket.org", "active": true}],
            "api": {
                "/repositories/acme/api/pullrequests": {"values": [{
                    "id": 2, "title": "Old work", "state": "MERGED",
                    "author": {"display_name": "Alice"},
                    "source": {"branch": {"name": "old"}, "commit": {"hash": "abcdef2"},
                        "repository": {"full_name": "acme/api"}},
                    "destination": {"branch": {"name": "main"},
                        "repository": {"full_name": "acme/api"}},
                    "links": {"html": {"href": "https://bitbucket.org/acme/api/pull-requests/2"}},
                    "comment_count": 0, "updated_on": "2020-01-01T00:00:00+00:00",
                    "created_on": "2020-01-01T00:00:00+00:00"
                }, {
                    "id": 3, "title": "Add the login", "state": "OPEN",
                    "author": {"display_name": "Alice"},
                    "source": {"branch": {"name": "login"}, "commit": {"hash": "abcdef1"},
                        "repository": {"full_name": "acme/api"}},
                    "destination": {"branch": {"name": "main"},
                        "repository": {"full_name": "acme/api"}},
                    "links": {"html": {"href": "https://bitbucket.org/acme/api/pull-requests/3"}},
                    "comment_count": count, "updated_on": updated
                }]},
                "/repositories/acme/api/pullrequests/3": {"participants": []},
                "/repositories/acme/api/pullrequests/3/comments": {"values": comments},
                "/repositories/acme/api/pullrequests/3/diffstat": {"values": []}
            },
            "checks": {"acme/api": {"3": []}}
        })
    };
    user.bkt_script(script(json!([]), "2020-01-01T00:00:00+00:00"));
    declare(
        &user,
        json!({"kind": "bitbucket-cloud", "repository": "acme/api"}),
        Value::Null,
    );
    refresh(&user);
    assert_eq!(list(&user, json!({})).len(), 2);
    // The merged one is listed, never read in full.
    assert!(
        !calls(user.bkt_received())
            .iter()
            .any(|c| c.contains("pullrequests/2")),
        "{:?}",
        calls(user.bkt_received())
    );
    user.bkt_script(script(
        json!([{"content": {"raw": "Please rename it"}, "user": {"display_name": "Bob"},
            "deleted": false}]),
        "2999-01-01T00:00:00+00:00",
    ));
    refresh(&user);

    let lists: Vec<String> = calls(user.bkt_received())
        .into_iter()
        .filter(|c| c.starts_with("api /repositories/acme/api/pullrequests --"))
        .collect();
    let last = lists.last().unwrap();
    assert!(last.contains("--param sort=-updated_on"), "{last}");
    assert!(last.contains("--param q=updated_on>=\""), "{last}");
    assert!(!last.contains('?'), "{last}");
    let events = item_events(&user);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["name"], "item.commented");
    assert_eq!(events[0]["data"]["source"], "bitbucket");
    assert_eq!(events[0]["data"]["comments"][0]["author"], "Bob");
    assert_eq!(
        events[0]["data"]["comments"][0]["excerpt"],
        "Please rename it"
    );
}

#[test]
fn jira_asks_what_was_updated_and_a_status_change_emits_item_changed_with_the_status() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    user.acli_script(json!({"search": [work_item("ABC-1", "Log in", "To Do")]}));
    user.call(
        "project.set_settings",
        json!({"name": "app", "tracker": jira()}),
    )
    .unwrap();
    refresh(&user);
    let first = list(&user, json!({}));
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(first[0]["source"], "jira");
    assert_eq!(first[0]["state"], "open");
    assert_eq!(first[0]["details"]["status"], "To Do");
    assert_eq!(first[0]["details"]["type"], "Story");
    user.acli_script(json!({"search": [work_item("ABC-1", "Log in", "In Progress")]}));
    refresh(&user);

    let searches: Vec<String> = calls(user.acli_received())
        .into_iter()
        .filter(|c| c.starts_with("jira workitem search") && !c.contains("currentUser()"))
        .collect();
    assert_eq!(searches.len(), 2, "{searches:?}");
    assert!(!searches[0].contains("updated >="), "{searches:?}");
    assert!(
        searches[1].contains("project = \"ABC\" AND updated >= "),
        "{searches:?}"
    );
    let events = item_events(&user);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["name"], "item.changed");
    assert_eq!(events[0]["data"]["key"], "ABC-1");
    assert_eq!(
        events[0]["data"]["changes"]["status"],
        json!({"from": "To Do", "to": "In Progress"})
    );
}

#[test]
fn the_items_round_of_a_jira_project_asks_only_allowed_fields() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    user.acli_script(json!({"search": [work_item("ABC-1", "Log in", "To Do")]}));
    user.call(
        "project.set_settings",
        json!({"name": "app", "tracker": jira()}),
    )
    .unwrap();
    refresh(&user);

    let items = list(&user, json!({}));
    assert_eq!(items.len(), 1, "{items:?}");
    let sources = user.call("items.list", json!({"project": "app"})).unwrap()["sources"].clone();
    assert!(
        sources
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["problem"] == Value::Null),
        "{sources}"
    );
    let fields: Vec<String> = user
        .acli_received()
        .iter()
        .filter_map(|call| {
            let args: Vec<&str> = call["args"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .collect();
            let at = args.iter().position(|a| *a == "--fields")?;
            (args[2] == "search").then(|| args[at + 1].to_owned())
        })
        .collect();
    assert!(!fields.is_empty());
    for asked in fields.iter().flat_map(|f| f.split(',')) {
        assert!(
            !matches!(asked, "updated" | "created"),
            "asked {asked}: {fields:?}"
        );
    }
}

#[test]
fn a_jira_item_without_dates_is_listed_without_them() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    let mut item = work_item("ABC-1", "Log in", "To Do");
    item["fields"].as_object_mut().unwrap().remove("updated");
    user.acli_script(json!({"search": [item]}));
    user.call(
        "project.set_settings",
        json!({"name": "app", "tracker": jira()}),
    )
    .unwrap();
    refresh(&user);

    let items = list(&user, json!({}));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["key"], "ABC-1");
    assert_eq!(items[0]["updated_at"], Value::Null);
}

#[test]
fn a_project_with_no_forge_nor_tracker_set_is_never_read() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    user.gh_script(json!({"pulls": {"acme/api": {"feature-1": pull(1, "x", "OPEN", OLD)}}}));
    refresh(&user);
    advance(&user, 10 * 60_000);
    std::thread::sleep(Duration::from_millis(1000));

    assert_eq!(calls(user.gh_received()), Vec::<String>::new());
    assert_eq!(calls(user.bkt_received()), Vec::<String>::new());
    assert_eq!(calls(user.acli_received()), Vec::<String>::new());
    assert_eq!(list(&user, json!({})), Vec::<Value>::new());
}

#[test]
fn a_source_that_could_not_be_checked_keeps_its_items_and_says_they_could_not_be_refreshed() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    user.gh_script(json!({"pulls": {"acme/api": {"feature-1": pull(1, "x", "OPEN", OLD)}}}));
    declare(&user, github(), json!(null));
    refresh(&user);
    let before = list(&user, json!({}));
    assert_eq!(before.len(), 1, "{before:?}");

    // The service is down: gh's own check fails, which says nothing of who is signed in.
    user.gh_script(json!({
        "status_fail": "error connecting to api.github.com",
        "pulls": {"acme/api": {"feature-1": pull(1, "x", "OPEN", OLD)}}
    }));
    advance(&user, 5 * 60_000 + 1000);
    refresh(&user);

    assert_eq!(list(&user, json!({})), before, "what was known stays");
    let sources = user.call("items.list", json!({"project": "app"})).unwrap()["sources"].clone();
    let github = sources
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["source"] == "github")
        .unwrap();
    let problem = github["problem"].as_str().unwrap();
    assert!(problem.contains("could not be refreshed"), "{sources}");
    assert!(
        problem.contains("error connecting to api.github.com"),
        "{sources}"
    );
    assert!(!problem.contains("not signed in"), "{sources}");
}

#[test]
fn a_source_signed_out_backs_off_and_says_why_while_the_others_still_update() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    user.gh_script(json!({"signed_in": false}));
    user.acli_script(json!({"search": [work_item("ABC-1", "Log in", "To Do")]}));
    declare(&user, github(), jira());
    refresh(&user);

    let items = list(&user, json!({}));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["key"], "ABC-1");
    let sources = user.call("items.list", json!({"project": "app"})).unwrap()["sources"].clone();
    let github = sources
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["source"] == "github")
        .unwrap();
    assert!(
        github["problem"]
            .as_str()
            .unwrap()
            .contains("gh is not signed in"),
        "{sources}"
    );
    let jira_source = sources
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["source"] == "jira")
        .unwrap();
    assert_eq!(jira_source["problem"], Value::Null, "{sources}");

    // Five minutes on, Jira is read again and GitHub waits twice as long.
    let gh_calls = user.gh_received().len();
    let searches = |user: &User| {
        calls(user.acli_received())
            .iter()
            .filter(|c| c.starts_with("jira workitem search"))
            .count()
    };
    let before = searches(&user);
    advance(&user, 5 * 60_000 + 1000);
    eventually("Jira is read again", || searches(&user) > before);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(user.gh_received().len(), gh_calls);
    advance(&user, 5 * 60_000 + 1000);
    eventually("gh is asked again", || user.gh_received().len() > gh_calls);
}

#[test]
fn items_list_answers_from_the_store_with_seen_at_filtered_by_kind_state_repository_and_mine() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    let mut theirs = pull(2, "Their work", "MERGED", OLD);
    theirs["author"] = json!({"login": "other"});
    user.gh_script(json!({
        "user": {"login": "someone"},
        "pulls": {"acme/api": {"feature-1": pull(1, "Mine", "OPEN", OLD), "feature-2": theirs}}
    }));
    user.acli_script(json!({"search": [work_item("ABC-1", "Log in", "To Do")]}));
    declare(&user, github(), jira());
    refresh(&user);

    let keys = |items: Vec<Value>| -> Vec<String> {
        let mut keys: Vec<String> = items
            .iter()
            .map(|i| i["key"].as_str().unwrap().to_owned())
            .collect();
        keys.sort();
        keys
    };
    let all = list(&user, json!({}));
    assert_eq!(keys(all.clone()), ["1", "2", "ABC-1"]);
    assert!(
        all.iter().all(|i| i["seen_at"].as_u64().is_some()),
        "{all:?}"
    );
    assert_eq!(keys(list(&user, json!({"kind": "pull"}))), ["1", "2"]);
    assert_eq!(keys(list(&user, json!({"kind": "ticket"}))), ["ABC-1"]);
    assert_eq!(keys(list(&user, json!({"state": "open"}))), ["1", "ABC-1"]);
    assert_eq!(keys(list(&user, json!({"state": "merged"}))), ["2"]);
    assert_eq!(keys(list(&user, json!({"repository": "api"}))), ["1", "2"]);
    assert_eq!(keys(list(&user, json!({"mine": true}))), ["1"]);
}

#[test]
fn a_connected_window_makes_a_round_every_minute_and_none_every_five_both_from_the_config() {
    let user = user();
    std::fs::create_dir_all(user.path("config/flottille")).unwrap();
    std::fs::write(
        user.path("config/flottille/daemon.toml"),
        "[items]\nwindow_minutes = 2\nminutes = 7\n",
    )
    .unwrap();
    project(&user, "git@github.com:acme/api.git");
    user.gh_script(json!({"pulls": {"acme/api": {"feature-1": pull(1, "x", "OPEN", OLD)}}}));
    declare(&user, github(), Value::Null);
    advance(&user, 0);
    eventually("the first round", || pull_rounds(&user) == 1);

    // No window: a round every 7 minutes.
    advance(&user, 2 * 60_000 + 1000);
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(pull_rounds(&user), 1);
    advance(&user, 5 * 60_000);
    eventually("a round 7 minutes on", || pull_rounds(&user) == 2);

    // A window connected: every 2 minutes.
    let mut window = UnixStream::connect(user.path("runtime/flottille/daemon.sock")).unwrap();
    writeln!(
        window,
        "{}",
        json!({"id": "1", "method": "events.watch", "params": {"client": "window"}})
    )
    .unwrap();
    let mut answer = String::new();
    BufReader::new(window.try_clone().unwrap())
        .read_line(&mut answer)
        .unwrap();
    assert!(answer.contains("\"result\""), "{answer}");
    advance(&user, 2 * 60_000 + 1000);
    eventually("a round 2 minutes on", || pull_rounds(&user) == 3);
    drop(window);
}

#[test]
fn the_items_of_a_repository_whose_forge_is_unset_go_with_it() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    user.gh_script(json!({"pulls": {"acme/api": {"feature-1": pull(1, "x", "OPEN", OLD)}}}));
    declare(&user, github(), Value::Null);
    refresh(&user);
    assert_eq!(list(&user, json!({})).len(), 1);
    declare(&user, Value::Null, Value::Null);
    advance(&user, 0);
    eventually("the items are forgotten", || {
        list(&user, json!({})).is_empty()
    });
}

/// The stored events named `items.forgotten`, the first first.
fn forgotten(user: &User) -> Vec<Value> {
    let watch = user.watch(&["--after", "0"]);
    watch
        .within(Duration::from_millis(1500))
        .into_iter()
        .filter(|e| e["name"] == "items.forgotten")
        .collect()
}

#[test]
fn a_source_removed_from_the_settings_emits_items_forgotten_once_and_its_items_leave_the_list() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    user.gh_script(
        json!({"pulls": {"acme/api": {"feature-1": pull(1, "x", "OPEN", OLD),
        "feature-2": pull(2, "y", "OPEN", OLD)}}}),
    );
    user.acli_script(json!({"search": [work_item("ABC-1", "Log in", "To Do")]}));
    declare(&user, github(), jira());
    refresh(&user);
    assert_eq!(list(&user, json!({})).len(), 3);

    // The forge unset, the tracker kept: its pull requests alone go.
    declare(&user, Value::Null, jira());
    advance(&user, 0);
    eventually("the pull requests are forgotten", || {
        list(&user, json!({})).len() == 1
    });
    advance(&user, 0);
    let events = forgotten(&user);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(
        events[0]["data"],
        json!({"project": "app", "kind": "pull", "source": "github", "repository": "api",
            "items": 2})
    );
    assert_eq!(list(&user, json!({}))[0]["key"], "ABC-1");

    // The project removed: its tickets go, said too.
    user.call("project.remove", json!({"name": "app"})).unwrap();
    advance(&user, 0);
    eventually("the tickets are forgotten", || forgotten(&user).len() == 2);
    assert_eq!(forgotten(&user)[1]["data"]["kind"], "ticket");
}

#[test]
fn an_item_whose_description_alone_changed_emits_item_changed_naming_it_and_one_unchanged_none() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    let script = |body: &str, updated: &str| {
        let mut one = pull(1, "Add the login", "OPEN", updated);
        one["body"] = json!(body);
        let mut two = pull(2, "Untouched", "OPEN", OLD);
        two["body"] = json!("Stays.");
        json!({"pulls": {"acme/api": {"feature-1": one, "feature-2": two}}})
    };
    user.gh_script(script("First words.", OLD));
    declare(&user, github(), Value::Null);
    refresh(&user);
    // GitHub moves `updatedAt` when a description is edited.
    user.gh_script(script("Second words.", NEW));
    refresh(&user);

    let events = item_events(&user);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["name"], "item.changed");
    let data = &events[0]["data"];
    assert_eq!(data["key"], "1");
    assert_eq!(data["fields"], json!(["description"]), "{data}");
    assert_eq!(data["changes"], json!({}), "{data}");
    assert!(!data.to_string().contains("words"), "no text: {data}");
}

/// Milliseconds since 1970 in RFC 3339, UTC (Howard Hinnant's `civil_from_days`).
fn rfc3339(ms: u64) -> String {
    let seconds = (ms / 1000) as i64;
    let (days, time) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        time / 3600,
        time % 3600 / 60,
        time % 60
    )
}

/// A pull request the fake `gh` lists, as many as asked, merged long ago.
fn history(count: u64) -> Value {
    let pulls: serde_json::Map<String, Value> = (1..=count)
        .map(|n| (format!("feature-{n}"), pull(n, "Old", "MERGED", OLD)))
        .collect();
    Value::Object(pulls)
}

#[test]
fn a_detail_that_fails_keeps_what_was_read_and_the_next_round_details_only_what_is_left() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    let pulls = json!({
        "feature-1": pull(1, "One", "OPEN", OLD),
        "feature-2": pull(2, "Two", "OPEN", OLD),
        "feature-3": pull(3, "Three", "OPEN", OLD)
    });
    user.gh_script(json!({"pulls": {"acme/api": pulls},
        "view_fail": {"acme/api": {"1": "HTTP 502: Bad Gateway"}}}));
    declare(&user, github(), Value::Null);
    let answer = refresh(&user);
    assert!(
        answer["sources"][0]["problem"]
            .as_str()
            .unwrap()
            .contains("502"),
        "{answer}"
    );
    // The newest first: 3 and 2 were read, and are kept.
    let mut kept: Vec<String> = list(&user, json!({}))
        .iter()
        .map(|i| i["key"].as_str().unwrap().to_owned())
        .collect();
    kept.sort();
    assert_eq!(kept, ["2", "3"]);
    user.gh_script(json!({"pulls": {"acme/api": pulls}}));
    let views = |user: &User| -> Vec<String> {
        calls(user.gh_received())
            .into_iter()
            .filter(|c| c.starts_with("pr view"))
            .collect()
    };
    let before = views(&user).len();
    refresh(&user);
    let after = views(&user);
    assert_eq!(after.len(), before + 1, "{after:?}");
    assert!(after.last().unwrap().starts_with("pr view 1 "), "{after:?}");
    assert_eq!(list(&user, json!({})).len(), 3);
}

#[test]
fn bitbucket_data_center_pages_every_open_pull_and_details_only_those_that_changed() {
    let user = user();
    project(&user, "ssh://git@bitbucket.example.com:7999/APP/web.git");
    let dc_pull = |id: u64, version: u64, state: &str| {
        let repository = json!({"slug": "web", "project": {"key": "APP"}});
        json!({"id": id, "title": format!("Pull {id}"), "state": state, "version": version,
            "createdDate": 1_600_000_000_000u64, "updatedDate": 1_600_000_000_000u64 + version,
            "author": {"user": {"name": "alice", "displayName": "Alice"}},
            "fromRef": {"displayId": format!("b{id}"), "latestCommit": "abcdef1",
                "repository": repository},
            "toRef": {"displayId": "main", "latestCommit": "abcdef2", "repository": repository},
            "participants": [],
            "links": {"self": [{"href": format!("https://bitbucket.example.com/projects/APP/repos/web/pull-requests/{id}")}]}})
    };
    let script = |open: Vec<Value>, single: Option<Value>| {
        let mut api = serde_json::Map::new();
        api.insert(
            "/rest/api/1.0/projects/APP/repos/web/pull-requests".into(),
            json!({"values": open}),
        );
        for id in 1..=60u64 {
            api.insert(
                format!("/rest/api/1.0/projects/APP/repos/web/pull-requests/{id}/activities"),
                json!({"values": []}),
            );
            api.insert(
                format!("/rest/api/1.0/projects/APP/repos/web/pull-requests/{id}/merge"),
                json!({"conflicted": false}),
            );
        }
        if let Some(single) = single {
            api.insert(
                "/rest/api/1.0/projects/APP/repos/web/pull-requests/60".into(),
                single,
            );
        }
        json!({"contexts": [{"name": "work", "host": "bitbucket.example.com:7990", "active": true}],
            "api": api})
    };
    let open: Vec<Value> = (1..=60).map(|id| dc_pull(id, 1, "OPEN")).collect();
    user.bkt_script(script(open.clone(), None));
    declare(
        &user,
        json!({"kind": "bitbucket-data-center", "host": "bitbucket.example.com",
            "repository": "APP/web"}),
        Value::Null,
    );
    let answer = refresh(&user);
    // Sixty open pull requests, past the first page of fifty.
    assert_eq!(list(&user, json!({})).len(), 60, "{answer}");
    let note = answer["sources"][0]["note"].as_str().unwrap_or_default();
    assert!(note.contains("mine"), "{answer}");
    let checks = |user: &User| {
        calls(user.bkt_received())
            .iter()
            .filter(|c| c.starts_with("pr checks"))
            .count()
    };
    let before = checks(&user);
    // One changed, one merged: it leaves the open list and is read alone.
    let mut next: Vec<Value> = open[..59].to_vec();
    next[0] = dc_pull(1, 2, "OPEN");
    user.bkt_script(script(next, Some(dc_pull(60, 2, "MERGED"))));
    refresh(&user);
    // The one changed, and the one merged, once each; none of the 58 others.
    assert_eq!(checks(&user), before + 2);
    let merged = user
        .call(
            "items.show",
            json!({"project": "app", "kind": "pull", "id": "60"}),
        )
        .unwrap();
    assert_eq!(merged["state"], "merged");
}

#[test]
fn the_checks_of_a_pull_that_is_no_longer_open_are_not_read_again() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    let with_check = |state: &str, updated: &str| {
        let mut pull = pull(1, "Add the login", state, updated);
        pull["statusCheckRollup"] =
            json!([{"__typename": "StatusContext", "context": "ci", "state": "PENDING"}]);
        json!({"pulls": {"acme/api": {"feature-1": pull}}})
    };
    user.gh_script(with_check("OPEN", OLD));
    declare(&user, github(), Value::Null);
    refresh(&user);
    // Merged now, by the daemon's clock: a round an hour on no longer lists it.
    let now = user.call("test.advance", json!({"ms": 0})).unwrap()["now"]
        .as_u64()
        .unwrap();
    user.gh_script(with_check("MERGED", &rfc3339(now)));
    refresh(&user);
    let checked = |user: &User| {
        calls(user.gh_received())
            .iter()
            .filter(|c| c.ends_with("--json statusCheckRollup"))
            .count()
    };
    let before = checked(&user);
    advance(&user, 60 * 60_000);
    refresh(&user);
    // The window's start, to the second, against the merge: comparing the hour alone failed in
    // the first minutes of an hour, when the overlap reaches back into the hour of the merge.
    let calls = calls(user.gh_received());
    let since = calls
        .iter()
        .rev()
        .find_map(|c| c.split("updated:>=").nth(1))
        .map(|rest| rest[..19].to_owned())
        .expect("a round lists what changed since the last one");
    assert!(
        since.as_str() > &rfc3339(now)[..19],
        "the merged pull request is out of the last list's window: {since}"
    );
    assert_eq!(checked(&user), before);
}

#[test]
fn a_list_cut_at_its_cap_says_so_and_an_old_item_seen_later_is_not_opened() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    user.gh_script(json!({"pulls": {"acme/api": history(1001)}}));
    declare(&user, github(), Value::Null);
    let answer = refresh(&user);
    let note = answer["sources"][0]["note"].as_str().unwrap_or_default();
    assert!(note.contains("1000"), "{answer}");
    // Number 1 was past the cap: it shows up when it changes, created long ago.
    let mut pulls = history(1001);
    let mut old = pull(1, "Old, edited", "MERGED", NEW);
    old["createdAt"] = json!(OLD);
    pulls["feature-1"] = old;
    let mut new = pull(1002, "Brand new", "OPEN", NEW);
    new["createdAt"] = json!(NEW);
    pulls["feature-1002"] = new;
    user.gh_script(json!({"pulls": {"acme/api": pulls}}));
    refresh(&user);
    let opened: Vec<Value> = item_events(&user)
        .into_iter()
        .filter(|e| e["name"] == "item.opened")
        .collect();
    assert_eq!(opened.len(), 1, "{opened:?}");
    assert_eq!(opened[0]["data"]["key"], "1002");
}

/// The next round lists what changed alone, and is not cut: what was past the cap is missing still.
#[test]
fn the_count_of_a_list_that_was_cut_stays_at_least() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    let open = |user: &User| {
        let answer = user.call("items.followed", json!({"project": "app"}));
        answer.unwrap()["open"].clone()
    };
    assert_eq!(open(&user), json!({"pull": null, "ticket": null}));
    let mut pulls = history(1001);
    pulls["feature-900"] = pull(900, "Add the export", "OPEN", OLD);
    user.gh_script(json!({"pulls": {"acme/api": pulls}}));
    declare(&user, github(), Value::Null);
    refresh(&user);
    let cut = json!({"pull": {"count": 1, "at_least": true}, "ticket": null});
    assert_eq!(open(&user), cut);

    pulls["feature-901"] = pull(901, "Old, edited", "MERGED", NEW);
    user.gh_script(json!({"pulls": {"acme/api": pulls}}));
    let answer = refresh(&user);

    assert!(answer["sources"][0]["note"].is_null(), "{answer}");
    assert_eq!(open(&user), cut);
}

#[test]
fn a_project_removed_during_a_round_keeps_none_of_its_items() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    user.gh_script(
        json!({"pulls": {"acme/api": {"feature-1": pull(1, "x", "MERGED", OLD)}},
        "list_delay_ms": 1500}),
    );
    declare(&user, github(), Value::Null);
    let removing = {
        let socket = user.path("runtime/flottille/daemon.sock");
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            let mut stream = UnixStream::connect(socket).unwrap();
            writeln!(
                stream,
                "{}",
                json!({"id": "1", "method": "project.remove", "params": {"name": "app"}})
            )
            .unwrap();
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line).unwrap();
        })
    };
    let _ = user.call("items.refresh", json!({"project": "app"}));
    removing.join().unwrap();
    user.call(
        "project.add",
        json!({"folder": user.path("work/app"), "name": "app"}),
    )
    .unwrap();
    assert_eq!(list(&user, json!({})), Vec::<Value>::new());
}

#[test]
fn mine_holds_for_github_issues_and_jira_work_items() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    let mut theirs = issue(6, "Not mine", OLD);
    theirs["assignees"] = json!([]);
    user.gh_script(json!({"user": {"login": "someone"},
        "issues": {"acme/api": {"5": issue(5, "Mine", OLD), "6": theirs}}}));
    declare(
        &user,
        github(),
        json!({"kind": "github", "repository": "api"}),
    );
    refresh(&user);
    let mine: Vec<Value> = list(&user, json!({"kind": "ticket", "mine": true}));
    assert_eq!(mine.len(), 1, "{mine:?}");
    assert_eq!(mine[0]["key"], "5");

    user.acli_script(json!({
        "search": [work_item("ABC-1", "Mine", "To Do"), work_item("ABC-2", "Theirs", "To Do")],
        "mine_search": [work_item("ABC-1", "Mine", "To Do")]
    }));
    user.call(
        "project.set_settings",
        json!({"name": "app", "tracker": jira()}),
    )
    .unwrap();
    refresh(&user);
    // The issues of the tracker it had go at the next sweep.
    advance(&user, 0);
    eventually("the issues go", || {
        list(&user, json!({"kind": "ticket"}))
            .iter()
            .all(|i| i["source"] == "jira")
    });
    let mine: Vec<Value> = list(&user, json!({"kind": "ticket", "mine": true}));
    assert_eq!(mine.len(), 1, "{mine:?}");
    assert_eq!(mine[0]["key"], "ABC-1");
    assert!(
        calls(user.acli_received())
            .iter()
            .any(|c| c.contains("assignee = currentUser() OR reporter = currentUser()")),
        "{:?}",
        calls(user.acli_received())
    );
}

/// A Data Center pull request of `APP/web` as its list says it, open, at `version`.
fn dc_open_pull(id: u64, version: u64) -> Value {
    let repository = json!({"slug": "web", "project": {"key": "APP"}});
    json!({"id": id, "title": format!("Pull {id}"), "state": "OPEN", "version": version,
        "createdDate": 1_600_000_000_000u64, "updatedDate": 1_600_000_000_000u64 + version,
        "author": {"user": {"name": "alice", "displayName": "Alice"}},
        "fromRef": {"displayId": format!("b{id}"), "latestCommit": "abcdef1",
            "repository": repository},
        "toRef": {"displayId": "main", "latestCommit": "abcdef2", "repository": repository},
        "participants": [],
        "links": {"self": [{"href": format!("https://bitbucket.example.com/projects/APP/repos/web/pull-requests/{id}")}]}})
}

#[test]
fn a_data_center_pull_whose_checks_end_without_it_moving_emits_item_checks() {
    let user = user();
    project(&user, "ssh://git@bitbucket.example.com:7999/APP/web.git");
    let script = |state: &str| {
        json!({"contexts": [{"name": "work", "host": "bitbucket.example.com:7990", "active": true}],
            "api": {
                "/rest/api/1.0/projects/APP/repos/web/pull-requests": {"values": [dc_open_pull(1, 1)]},
                "/rest/api/1.0/projects/APP/repos/web/pull-requests/1/activities": {"values": []},
                "/rest/api/1.0/projects/APP/repos/web/pull-requests/1/merge": {"conflicted": false}
            },
            "checks": {"APP/web": {"1": [{"state": state, "name": "build"}]}}})
    };
    user.bkt_script(script("INPROGRESS"));
    declare(
        &user,
        json!({"kind": "bitbucket-data-center", "host": "bitbucket.example.com",
            "repository": "APP/web"}),
        Value::Null,
    );
    refresh(&user);
    // Data Center lists it again, unchanged: only its checks moved.
    user.bkt_script(script("SUCCESSFUL"));
    refresh(&user);
    let events = item_events(&user);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["name"], "item.checks");
    assert_eq!(events[0]["data"]["checks"], "passing");
}

#[test]
fn an_item_made_during_a_long_first_round_is_opened_at_the_next() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    let started = user.call("test.advance", json!({"ms": 0})).unwrap()["now"]
        .as_u64()
        .unwrap();
    user.gh_script(
        json!({"pulls": {"acme/api": {"feature-1": pull(1, "x", "MERGED", OLD)}},
        "list_delay_ms": 1500}),
    );
    declare(&user, github(), Value::Null);
    // The first round lasts ten minutes by the daemon's clock.
    let advancing = {
        let connect = user.connector();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            let mut stream = connect().unwrap();
            writeln!(
                stream,
                "{}",
                json!({"id": "1", "method": "test.advance", "params": {"ms": 10 * 60_000}})
            )
            .unwrap();
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line).unwrap();
        })
    };
    refresh(&user);
    advancing.join().unwrap();
    // Made two minutes into that round, after its list.
    let mut made = pull(2, "Made meanwhile", "OPEN", NEW);
    made["createdAt"] = json!(rfc3339(started + 2 * 60_000));
    user.gh_script(json!({"pulls": {"acme/api": {
        "feature-1": pull(1, "x", "MERGED", OLD), "feature-2": made}}}));
    refresh(&user);
    let opened: Vec<Value> = item_events(&user)
        .into_iter()
        .filter(|e| e["name"] == "item.opened")
        .collect();
    assert_eq!(opened.len(), 1, "{opened:?}");
    assert_eq!(opened[0]["data"]["key"], "2");
}

#[test]
fn mine_is_kept_while_the_forge_does_not_say_who_the_user_is() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    let first = user.call("test.advance", json!({"ms": 0})).unwrap()["now"]
        .as_u64()
        .unwrap();
    let issues = |updated: &str, with_seven: bool| {
        let mut issues = json!({"5": issue(5, "Mine", updated)});
        if with_seven {
            issues["7"] = issue(7, "Mine too", &rfc3339(first));
        }
        issues
    };
    user.gh_script(json!({"user": {"login": "someone"},
        "issues": {"acme/api": issues(OLD, false)}}));
    declare(
        &user,
        github(),
        json!({"kind": "github", "repository": "api"}),
    );
    refresh(&user);
    let mine = |user: &User| -> Vec<String> {
        let mut keys: Vec<String> = list(user, json!({"kind": "ticket", "mine": true}))
            .iter()
            .map(|i| i["key"].as_str().unwrap().to_owned())
            .collect();
        keys.sort();
        keys
    };
    assert_eq!(mine(&user), ["5"]);
    // A new daemon, which `gh api user` does not answer: 5 changes, 7 is new.
    assert!(user.run(&["daemon", "stop"]).status.success());
    user.gh_script(json!({"user_fail": "HTTP 502: Bad Gateway",
        "issues": {"acme/api": issues(NEW, true)}}));
    advance(&user, 20 * 60_000);
    refresh(&user);
    assert_eq!(mine(&user), ["5"]);
    let unknown = |user: &User| refresh(user)["sources"][0]["mine_unknown"].clone();
    assert!(unknown(&user).is_string(), "the window is told why");
    // It answers again: 7, which did not change and is no longer listed, is the user's too.
    user.gh_script(json!({"user": {"login": "someone"},
        "issues": {"acme/api": issues(NEW, true)}}));
    advance(&user, 10 * 60_000);
    refresh(&user);
    assert_eq!(mine(&user), ["5", "7"]);
    assert!(unknown(&user).is_null());
}

#[test]
fn a_github_issue_or_pull_that_stops_being_listed_is_read_alone_once_an_hour() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    let mut moved = issue(5, "Moved", OLD);
    let mut closed = issue(8, "Closed", OLD);
    user.gh_script(json!({
        "pulls": {"acme/api": {"feature-1": pull(1, "Gone", "OPEN", OLD)}},
        "issues": {"acme/api": {"5": moved, "6": issue(6, "Deleted", OLD), "8": closed}}
    }));
    declare(
        &user,
        github(),
        json!({"kind": "github", "repository": "api"}),
    );
    refresh(&user);
    // What gh really does: a transferred issue is no longer listed, and its old number answers
    // with its new url; a deleted issue or pull request is no longer listed nor found. A closed
    // issue whose update the search missed (an index late) is no longer open.
    moved["url"] = json!("https://github.com/acme/other/issues/9");
    closed["state"] = json!("CLOSED");
    let script = json!({
        "pulls": {"acme/api": {}},
        "issues": {"acme/api": {"5": moved, "8": closed}},
        "unlisted": {"acme/api": [5, 8]},
        "view_fail": {"acme/api": {"1": "GraphQL: Could not resolve to a PullRequest with the number of 1. (repository.pullRequest)"}}
    });
    user.gh_script(script);
    refresh(&user);
    let open_lists = |user: &User| {
        calls(user.gh_received())
            .iter()
            .filter(|c| c.contains("--state open") && c.ends_with("--json number"))
            .count()
    };
    // Within the hour, nothing is read alone.
    assert_eq!(open_lists(&user), 0);
    let state = |user: &User, kind: &str, id: &str| {
        user.call(
            "items.show",
            json!({"project": "app", "kind": kind, "id": id}),
        )
        .unwrap()
    };
    assert_eq!(state(&user, "ticket", "5")["state"], "open");
    advance(&user, 61 * 60_000);
    refresh(&user);
    assert_eq!(open_lists(&user), 2, "{:?}", calls(user.gh_received()));
    for (kind, id) in [("ticket", "5"), ("ticket", "6"), ("pull", "1")] {
        let item = state(&user, kind, id);
        assert_eq!(item["state"], "closed", "{item}");
        assert_eq!(item["details"]["removed"], true, "{item}");
    }
    let item = state(&user, "ticket", "8");
    assert_eq!(item["state"], "closed", "{item}");
    assert_eq!(item["details"].get("removed"), None, "{item}");
    let closed = item_events(&user)
        .into_iter()
        .filter(|e| e["name"] == "item.closed")
        .count();
    assert_eq!(closed, 4);
    // The next round within the hour lists no open numbers again.
    advance(&user, 10 * 60_000);
    refresh(&user);
    assert_eq!(open_lists(&user), 2);
}

#[test]
fn a_merged_pull_whose_checks_cannot_be_found_stays_merged() {
    let user = user();
    project(&user, "git@bitbucket.org:acme/api.git");
    let script = |updated: &str| {
        json!({
            "contexts": [{"name": "cloud", "host": "bitbucket.org", "active": true}],
            "api": {
                "/repositories/acme/api/pullrequests": {"values": [{
                    "id": 2, "title": "Old work", "state": "MERGED",
                    "author": {"display_name": "Alice"},
                    "source": {"branch": {"name": "old"}, "commit": {"hash": "abcdef2"},
                        "repository": {"full_name": "acme/api"}},
                    "destination": {"branch": {"name": "main"},
                        "repository": {"full_name": "acme/api"}},
                    "links": {"html": {"href": "https://bitbucket.org/acme/api/pull-requests/2"}},
                    "comment_count": 0, "updated_on": updated,
                    "created_on": "2020-01-01T00:00:00+00:00"
                }]},
                "/repositories/acme/api/pullrequests/2": {"participants": []},
                "/repositories/acme/api/pullrequests/2/comments": {"values": []},
                "/repositories/acme/api/pullrequests/2/diffstat": {"values": []}
            },
            "checks_fail": {"acme/api": {"2": "Error: 404 Not Found: the commit's statuses"}}
        })
    };
    user.bkt_script(script("2020-01-01T00:00:00+00:00"));
    declare(
        &user,
        json!({"kind": "bitbucket-cloud", "repository": "acme/api"}),
        Value::Null,
    );
    refresh(&user);
    // It changed: its details are read, and its checks are not found.
    user.bkt_script(script("2999-01-01T00:00:00+00:00"));
    refresh(&user);
    let item = user
        .call(
            "items.show",
            json!({"project": "app", "kind": "pull", "id": "2"}),
        )
        .unwrap();
    assert_eq!(item["state"], "merged", "{item}");
    assert_eq!(item["details"].get("removed"), None, "{item}");
    let events = item_events(&user);
    assert!(
        events.iter().all(|e| e["name"] != "item.closed"),
        "{events:?}"
    );
}

#[test]
fn items_show_holds_the_description_and_the_discussion_of_a_pull_and_an_issue_read_in_full() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    let mut open = pull(1, "Add the login", "OPEN", OLD);
    open["body"] = json!("Adds the **login** form.");
    open["comments"] = json!([
        {"author": {"login": "someone"}, "body": "Looks good"},
        {"author": {"login": "someone"}, "body": "Rebased\n\n<!-- flottille -->"}
    ]);
    open["reviews"] = json!([
        {"author": {"login": "other"}, "state": "CHANGES_REQUESTED", "body": "Name the field"}
    ]);
    let mut ticket = issue(5, "Users cannot sign in", OLD);
    ticket["body"] = json!("The form *refuses* them.");
    ticket["comments"] = json!([{"author": {"login": "other"}, "body": "Seen it too"}]);
    user.gh_script(json!({
        "pulls": {"acme/api": {"feature-1": open}},
        "issues": {"acme/api": {"5": ticket}}
    }));
    declare(
        &user,
        github(),
        json!({"kind": "github", "repository": "api"}),
    );
    refresh(&user);

    let shown = user
        .call(
            "items.show",
            json!({"project": "app", "kind": "pull", "id": "1"}),
        )
        .unwrap();
    let details = &shown["details"];
    assert_eq!(
        details["description"], "Adds the **login** form.",
        "{shown}"
    );
    assert_eq!(
        details["discussion"],
        json!([
            {"kind": "comment", "author": "someone", "bot": false, "by_agent": false,
             "state": null, "body": "Looks good"},
            {"kind": "comment", "author": "someone", "bot": false, "by_agent": true,
             "state": null, "body": "Rebased"},
            {"kind": "review", "author": "other", "bot": false, "by_agent": false,
             "state": "changes requested", "body": "Name the field"}
        ]),
        "{shown}"
    );
    let shown = user
        .call(
            "items.show",
            json!({"project": "app", "kind": "ticket", "id": "5"}),
        )
        .unwrap();
    let details = &shown["details"];
    assert_eq!(
        details["description"], "The form *refuses* them.",
        "{shown}"
    );
    assert_eq!(details["discussion"][0]["body"], "Seen it too", "{shown}");
    assert_eq!(details["discussion"][0]["kind"], "comment", "{shown}");
}

#[test]
fn items_list_leaves_out_the_texts_and_items_show_keeps_them_cut_with_the_newest_comments() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    let mut open = pull(1, "Add the login", "OPEN", OLD);
    open["body"] = json!("d".repeat(30_000));
    open["comments"] = (0..40)
        .map(|at| json!({"author": {"login": "someone"}, "body": format!("{at} {}", "c".repeat(5_000))}))
        .collect();
    user.gh_script(json!({"pulls": {"acme/api": {"feature-1": open}}}));
    declare(&user, github(), Value::Null);
    refresh(&user);

    let listed = list(&user, json!({}));
    assert_eq!(listed[0]["details"].get("description"), None, "{listed:?}");
    assert_eq!(listed[0]["details"].get("discussion"), None, "{listed:?}");
    let shown = user
        .call(
            "items.show",
            json!({"project": "app", "kind": "pull", "id": "1"}),
        )
        .unwrap();
    let details = &shown["details"];
    let description = details["description"].as_str().unwrap();
    assert_eq!(
        description.chars().count(),
        20_000 + "… (cut)".chars().count()
    );
    let discussion = details["discussion"].as_array().unwrap();
    assert_eq!(discussion.len(), 30);
    assert_eq!(
        details["discussion_older"], 10,
        "the comments left out are counted"
    );
    let first = discussion[0]["body"].as_str().unwrap();
    assert!(first.starts_with("10 "), "the newest are kept");
    assert_eq!(first.chars().count(), 4_000 + "… (cut)".chars().count());
}

#[test]
fn a_bitbucket_pull_never_read_in_full_keeps_the_description_its_list_says() {
    let user = user();
    project(&user, "git@bitbucket.org:acme/api.git");
    user.bkt_script(json!({
        "contexts": [{"name": "cloud", "host": "bitbucket.org", "active": true}],
        "api": {"/repositories/acme/api/pullrequests": {"values": [{
            "id": 2, "title": "Old work", "state": "MERGED", "description": "Moves the **old** work.",
            "author": {"display_name": "Alice"},
            "source": {"branch": {"name": "old"}, "commit": {"hash": "abcdef2"},
                "repository": {"full_name": "acme/api"}},
            "destination": {"branch": {"name": "main"}, "repository": {"full_name": "acme/api"}},
            "links": {"html": {"href": "https://bitbucket.org/acme/api/pull-requests/2"}},
            "comment_count": 0, "updated_on": "2020-01-01T00:00:00+00:00",
            "created_on": "2020-01-01T00:00:00+00:00"
        }]}}
    }));
    declare(
        &user,
        json!({"kind": "bitbucket-cloud", "repository": "acme/api"}),
        Value::Null,
    );
    refresh(&user);

    let shown = user
        .call(
            "items.show",
            json!({"project": "app", "kind": "pull", "id": "2"}),
        )
        .unwrap();
    assert_eq!(
        shown["details"]["description"], "Moves the **old** work.",
        "{shown}"
    );
}

/// A project `app` whose tracker is Jira, read once from the fake `acli`'s `script`.
fn jira_project(user: &User, script: Value) {
    project(user, "git@github.com:acme/api.git");
    user.acli_script(script);
    user.call(
        "project.set_settings",
        json!({"name": "app", "tracker": jira()}),
    )
    .unwrap();
    refresh(user);
}

/// The keys of the stored tickets that are the user's, sorted.
fn mine_keys(user: &User) -> Vec<String> {
    let mut keys: Vec<String> = list(user, json!({"kind": "ticket", "mine": true}))
        .iter()
        .map(|i| i["key"].as_str().unwrap().to_owned())
        .collect();
    keys.sort();
    keys
}

#[test]
fn jira_items_assigned_to_the_user_are_mine() {
    let user = user();
    let mut assigned = work_item("ABC-1", "Assigned to me", "To Do");
    assigned["fields"]["assignee"] = json!({"displayName": "Casey Example"});
    jira_project(
        &user,
        json!({"search": [assigned.clone(), work_item("ABC-2", "Theirs", "To Do")],
            "mine_search": [assigned]}),
    );
    assert_eq!(mine_keys(&user), ["ABC-1"]);
}

#[test]
fn jira_items_reported_by_the_user_are_mine() {
    let user = user();
    let mut reported = work_item("ABC-3", "Reported by me", "To Do");
    reported["fields"]["reporter"] = json!({"displayName": "Casey Example"});
    jira_project(
        &user,
        json!({"search": [work_item("ABC-2", "Theirs", "To Do"), reported.clone()],
            "mine_search": [reported]}),
    );
    assert_eq!(mine_keys(&user), ["ABC-3"]);
}

#[test]
fn mine_survives_a_later_read_that_lists_the_item_again() {
    let user = user();
    let script = |status: &str| {
        let item = work_item("ABC-1", "Mine", status);
        json!({"search": [item.clone(), work_item("ABC-2", "Theirs", "To Do")],
            "mine_search": [item]})
    };
    jira_project(&user, script("To Do"));
    assert_eq!(mine_keys(&user), ["ABC-1"]);
    // It changed: the next read, of what changed since, lists it again.
    user.acli_script(script("In Progress"));
    advance(&user, 5 * 60_000);
    refresh(&user);
    let searches: Vec<String> = calls(user.acli_received())
        .into_iter()
        .filter(|c| c.contains("currentUser()") && c.contains("updated >= "))
        .collect();
    assert!(!searches.is_empty(), "{:?}", calls(user.acli_received()));
    assert_eq!(mine_keys(&user), ["ABC-1"]);
}

#[test]
fn mine_is_right_beyond_the_first_two_hundred_items() {
    let user = user();
    let items: Vec<Value> = (1..=250)
        .map(|n| work_item(&format!("ABC-{n}"), "An item", "To Do"))
        .collect();
    let theirs: Vec<Value> = [3, 230, 250].iter().map(|n| items[n - 1].clone()).collect();
    // `acli` prints a page of 200 unless asked every page.
    jira_project(
        &user,
        json!({"search": items, "mine_search": theirs, "page": 200}),
    );
    assert_eq!(list(&user, json!({"kind": "ticket"})).len(), 250);
    assert_eq!(mine_keys(&user), ["ABC-230", "ABC-250", "ABC-3"]);
}

#[test]
fn a_jira_mine_search_that_answers_only_nulls_fails_the_read_and_says_so() {
    let user = user();
    jira_project(
        &user,
        json!({"search": [work_item("ABC-1", "Mine", "To Do")], "mine_search": [null, null]}),
    );
    let sources = user.call("items.list", json!({"project": "app"})).unwrap()["sources"].clone();
    let problem = sources[0]["problem"].as_str().unwrap_or_default();
    assert!(problem.contains("null"), "{sources}");
    assert!(sources[0]["mine_unknown"].is_string(), "{sources}");
    assert_eq!(list(&user, json!({"kind": "ticket"})), Vec::<Value>::new());
}

#[test]
fn a_jira_round_says_in_the_developer_log_how_many_items_the_mine_search_found() {
    let user = user();
    assert!(user.run(&["developer", "on"]).status.success());
    let item = work_item("ABC-1", "Mine", "To Do");
    jira_project(
        &user,
        json!({"search": [item.clone(), work_item("ABC-2", "Theirs", "To Do")],
            "mine_search": [item]}),
    );
    let text = std::fs::read_to_string(user.path("state/flottille/developer.log")).unwrap();
    let line = text
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| line["kind"] == "items" && line["tracker"] == "ABC")
        .unwrap_or_else(|| panic!("{text}"));
    assert_eq!(line["listed"], 2, "{line}");
    assert_eq!(line["mine"], 1, "{line}");
    assert_eq!(line["nulls"], 0, "{line}");
    assert_eq!(line["project"], "app", "{line}");
    assert!(line["agent"].is_null(), "{line}");
}

#[test]
fn every_work_item_beyond_a_page_and_the_old_limit_is_stored_and_every_one_of_the_users_is_mine() {
    let user = user();
    assert!(user.run(&["developer", "on"]).status.success());
    let items: Vec<Value> = (1..=2100)
        .map(|n| work_item(&format!("ABC-{n}"), "An item", "To Do"))
        .collect();
    // The user's: one in seven, the newest and the oldest among them.
    let theirs: Vec<Value> = items.iter().step_by(7).cloned().collect();
    let started = Instant::now();
    jira_project(
        &user,
        json!({"search": items, "mine_search": theirs, "page": 100}),
    );
    let took = started.elapsed();
    let stored = list(&user, json!({"kind": "ticket"}));
    assert_eq!(stored.len(), 2100);
    let mine = list(&user, json!({"kind": "ticket", "mine": true}));
    assert_eq!(mine.len(), 300);
    assert!(
        mine.iter().any(|i| i["key"] == "ABC-2003"),
        "beyond a thousand"
    );
    let searches: Vec<String> = calls(user.acli_received())
        .into_iter()
        .filter(|c| c.starts_with("jira workitem search"))
        .collect();
    assert!(
        searches.iter().all(|c| c.contains("--paginate")),
        "{searches:?}"
    );
    let text = std::fs::read_to_string(user.path("state/flottille/developer.log")).unwrap();
    let line = text
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| line["kind"] == "items")
        .unwrap_or_else(|| panic!("{text}"));
    assert_eq!(line["cut"], false, "{line}");
    let size: u64 = std::fs::read_dir(user.path("state/flottille"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(".db"))
        .map(|entry| entry.metadata().unwrap().len())
        .sum();
    eprintln!("first read of 2100 work items: {took:?}, store files {size} bytes");
}

/// #2247: a merged pull request stored before its merge date was is never read again for it: a
/// repository of a thousand would cost the account's limit at the first start.
#[test]
fn a_merged_pull_request_stored_without_its_date_is_not_read_again() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    declare(&user, github(), Value::Null);
    let mut old = pull(7, "Old work", "MERGED", "2026-01-01T10:00:00Z");
    old["mergedAt"] = json!("2026-01-01T10:00:00Z");
    user.gh_script(json!({"pulls": {"acme/api": {"old": old}}}));
    refresh(&user);
    let stored = |store: &flottille_core::store::Store| {
        let all = flottille_core::item::Filter::default();
        store.items("app", &all).unwrap()
    };
    let mut store =
        flottille_core::store::Store::open(&user.path("state/flottille/flottille.db")).unwrap();
    let mut items = stored(&store);
    for item in &mut items {
        item.details.as_object_mut().unwrap().remove("merged_at");
    }
    store.put_items(&items, Vec::new()).unwrap();
    let before = user.gh_received().len();
    refresh(&user);
    let calls: Vec<String> = user.gh_received()[before..]
        .iter()
        .map(|call| call["args"].to_string())
        .collect();
    assert!(
        !calls.iter().any(|call| call.contains("\"view\"")),
        "{calls:?}"
    );
    assert!(
        calls
            .iter()
            .filter(|call| call.contains("\"all\""))
            .all(|call| call.contains("--search")),
        "the whole list again: {calls:?}"
    );
}

/// Another head than [`pull`]'s: what a push leaves.
const PUSHED: &str = "89abcdef0123456789abcdef0123456789abcdef";

/// `api`'s pull request #1 on GitHub, pushed to (`PUSHED`) or not, with `checks`.
fn pushed_pull(pushed: bool, checks: Value) -> Value {
    let mut pull = pull(1, "Add the login", "OPEN", if pushed { NEW } else { OLD });
    if pushed {
        pull["headRefOid"] = json!(PUSHED);
    }
    pull["statusCheckRollup"] = checks;
    json!({"pulls": {"acme/api": {"feature-1": pull}}})
}

/// The one check of a pull request of GitHub, in the state given.
fn check_run(status: &str, conclusion: &str) -> Value {
    json!([{"__typename": "CheckRun", "name": "test", "status": status,
        "conclusion": conclusion}])
}

/// `api`'s pull request #1 on Bitbucket Cloud, pushed to or not, with `checks`.
fn pushed_bitbucket_pull(pushed: bool, checks: Value) -> Value {
    let (commit, updated) = match pushed {
        true => ("abcdef2", "2999-01-01T00:00:00+00:00"),
        false => ("abcdef1", "2020-01-01T00:00:00+00:00"),
    };
    let repository = json!({"full_name": "acme/api"});
    json!({
        "contexts": [{"name": "cloud", "host": "bitbucket.org", "active": true}],
        "api": {
            "/repositories/acme/api/pullrequests": {"values": [{
                "id": 1, "title": "Add the login", "state": "OPEN",
                "author": {"display_name": "Alice"},
                "source": {"branch": {"name": "login"}, "commit": {"hash": commit},
                    "repository": repository},
                "destination": {"branch": {"name": "main"}, "repository": repository},
                "links": {"html": {"href": "https://bitbucket.org/acme/api/pull-requests/1"}},
                "comment_count": 0, "updated_on": updated
            }]},
            "/repositories/acme/api/pullrequests/1": {"participants": []},
            "/repositories/acme/api/pullrequests/1/comments": {"values": []},
            "/repositories/acme/api/pullrequests/1/diffstat": {"values": []}
        },
        "checks": {"acme/api": {"1": checks}}
    })
}

fn bitbucket() -> Value {
    json!({"kind": "bitbucket-cloud", "repository": "acme/api"})
}

/// The daemon's own next round, `ms` later, once it ended.
fn next_round(user: &User, ms: u64) {
    let round_at = || {
        user.call("items.list", json!({"project": "app"})).unwrap()["sources"][0]["round_at"]
            .as_u64()
    };
    let before = round_at();
    advance(user, ms);
    eventually("the next round", || round_at() != before);
}

/// The next round of a daemon no window is connected to.
fn five_minutes(user: &User) {
    next_round(user, 5 * 60_000 + 1000);
}

/// What the events `item.checks` say: the mark, and the checks that ended.
fn ends(user: &User) -> Vec<(Value, Value)> {
    item_events(user)
        .iter()
        .filter(|e| e["name"] == "item.checks")
        .map(|e| (e["data"]["checks"].clone(), e["data"]["ended"].clone()))
        .collect()
}

#[test]
fn a_run_that_starts_after_the_push_was_read_is_told_when_it_ends() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    user.gh_script(pushed_pull(false, check_run("COMPLETED", "SUCCESS")));
    declare(&user, github(), Value::Null);
    refresh(&user);
    // The round reads the push before its run exists.
    user.gh_script(pushed_pull(true, json!([])));
    five_minutes(&user);
    assert_eq!(list(&user, json!({}))[0]["details"]["head_commit"], PUSHED);
    assert_eq!(list(&user, json!({}))[0]["checks"], json!([]));

    user.gh_script(pushed_pull(true, check_run("IN_PROGRESS", "")));
    five_minutes(&user);
    assert_eq!(
        list(&user, json!({}))[0]["checks"][0]["state"],
        "pending",
        "the run that started is seen"
    );
    assert_eq!(ends(&user), []);
    user.gh_script(pushed_pull(true, check_run("COMPLETED", "FAILURE")));
    five_minutes(&user);
    five_minutes(&user);

    assert_eq!(
        ends(&user),
        [(
            json!("failing"),
            json!([{"name": "test", "state": "failing"}])
        )]
    );
}

#[test]
fn a_run_that_starts_and_ends_between_two_rounds_after_the_push_was_read_is_told() {
    let user = user();
    project(&user, "git@github.com:acme/api.git");
    user.gh_script(pushed_pull(false, check_run("COMPLETED", "SUCCESS")));
    declare(&user, github(), Value::Null);
    refresh(&user);
    user.gh_script(pushed_pull(true, json!([])));
    five_minutes(&user);
    user.gh_script(pushed_pull(true, check_run("COMPLETED", "SUCCESS")));
    five_minutes(&user);
    five_minutes(&user);

    assert_eq!(
        ends(&user),
        [(
            json!("passing"),
            json!([{"name": "test", "state": "passing"}])
        )]
    );
}

#[test]
fn a_bitbucket_run_that_starts_after_the_push_was_read_is_told_when_it_ends() {
    let user = user();
    project(&user, "git@bitbucket.org:acme/api.git");
    let build = |state: &str| json!([{"state": state, "name": "build"}]);
    user.bkt_script(pushed_bitbucket_pull(false, build("SUCCESSFUL")));
    declare(&user, bitbucket(), Value::Null);
    refresh(&user);
    user.bkt_script(pushed_bitbucket_pull(true, json!([])));
    five_minutes(&user);
    assert_eq!(list(&user, json!({}))[0]["checks"], json!([]));
    user.bkt_script(pushed_bitbucket_pull(true, build("INPROGRESS")));
    five_minutes(&user);
    assert_eq!(ends(&user), []);
    user.bkt_script(pushed_bitbucket_pull(true, build("SUCCESSFUL")));
    five_minutes(&user);
    five_minutes(&user);

    assert_eq!(
        ends(&user),
        [(
            json!("passing"),
            json!([{"name": "build", "state": "passing"}])
        )]
    );
}

/// A round every minute with no window: the most reads a push may be given.
fn every_minute(user: &User) {
    std::fs::create_dir_all(user.path("config/flottille")).unwrap();
    std::fs::write(
        user.path("config/flottille/daemon.toml"),
        "[items]\nminutes = 1\n",
    )
    .unwrap();
}

#[test]
fn a_repository_without_ci_is_not_asked_for_ever() {
    let user = user();
    every_minute(&user);
    project(&user, "git@github.com:acme/api.git");
    user.gh_script(pushed_pull(false, json!([])));
    declare(&user, github(), Value::Null);
    refresh(&user);
    let count = |what: &str| {
        calls(user.gh_received())
            .iter()
            .filter(|c| c.contains(what))
            .count()
    };
    // One stored at the first round is not waited for: nothing says it was just pushed to.
    for _ in 0..3 {
        next_round(&user, 61_000);
    }
    assert_eq!((count("/check-runs"), count("pr view 1 ")), (0, 1));

    user.gh_script(pushed_pull(true, json!([])));
    for _ in 0..14 {
        next_round(&user, 61_000);
    }

    // Asked 1, 2, 4 and 8 minutes after the push was read, then never again: four conditional
    // requests of its runs and as many of its statuses, those unchanged being free, and one more
    // read of the pull request at the first.
    let asked = (
        count(&format!("commits/{PUSHED}/check-runs")),
        count(&format!("commits/{PUSHED}/status")),
        count("pr view 1 "),
    );
    assert_eq!(asked, (4, 4, 3), "{:?}", calls(user.gh_received()));
    assert_eq!(ends(&user), []);
}

#[test]
fn a_bitbucket_repository_without_ci_is_not_asked_for_ever() {
    let user = user();
    every_minute(&user);
    project(&user, "git@bitbucket.org:acme/api.git");
    user.bkt_script(pushed_bitbucket_pull(false, json!([])));
    declare(&user, bitbucket(), Value::Null);
    refresh(&user);
    let count = || {
        calls(user.bkt_received())
            .iter()
            .filter(|c| c.starts_with("pr checks 1"))
            .count()
    };
    let before = count();
    user.bkt_script(pushed_bitbucket_pull(true, json!([])));
    for _ in 0..14 {
        next_round(&user, 61_000);
    }

    // Read with the push, then four times alone.
    assert_eq!(count() - before, 5, "{:?}", calls(user.bkt_received()));
    assert_eq!(ends(&user), []);
}

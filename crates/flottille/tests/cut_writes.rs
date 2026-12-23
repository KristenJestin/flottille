//! A write to a forge or a tracker whose program never answers (#2354, `docs/forges.md`, "A write
//! cut off"): what the program did is not known, so it is read back, and the answer is the thing
//! made when it is found; else that it is not known, with what to look for, never that it failed.
//! The fakes do the write then sleep (`crates/flottille-fake-gh/src/cut.rs`), and the daemon's calls
//! are cut after a few seconds instead of thirty.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

const GITHUB: &str = "git@github.com:acme/app.git";
const BITBUCKET: &str = "git@bitbucket.org:acme/app.git";
const UNKNOWN: &str = "it is not known whether";
/// How a call that was cut is said.
const CUT: &str = "no answer in 5 s";

pub(crate) fn user() -> User {
    User::with_fake_agent()
        .with_fake_gh()
        .with_fake_bkt()
        .with_fake_acli()
        .with_env("FLOTTILLE_FORGE_TIMEOUT_MS", "4500")
}

/// A project `app` of one repository whose `origin` is `origin`, declared as `forge`, its tracker
/// `tracker` (the table's keys), and its ready workspace `login` on `app/login`, pushed: an agent
/// of that workspace.
fn agent_on(user: &User, origin: &str, forge: &str, tracker: &str) -> Mcp {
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
            "folder = \"{}\"\n\n[[repositories]]\npath = \".\"\nforge = {{ kind = \"{forge}\", \
             repository = \"acme/app\" }}\n\n{tracker}",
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
    let opened = user.received_requests("session/new").len();
    user.call(
        "agent.run",
        json!({"project": "app", "workspace": "login", "message": "hello"}),
    )
    .unwrap();
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

pub(crate) fn on_github(user: &User) -> Mcp {
    let tracker = "[tracker]\nkind = \"github\"\nrepository = \".\"\n";
    agent_on(user, GITHUB, "github", tracker)
}

pub(crate) fn on_bitbucket(user: &User) -> Mcp {
    agent_on(user, BITBUCKET, "bitbucket-cloud", "")
}

pub(crate) fn on_jira(user: &User) -> Mcp {
    let tracker =
        "[tracker]\nkind = \"jira\"\nsite = \"example.atlassian.net\"\nprojects = [\"ABC\"]\n";
    agent_on(user, GITHUB, "github", tracker)
}

/// A write of `tool`, allowed by the user: the answer the agent is handed for it, an error when it
/// was not done.
pub(crate) fn write(user: &User, mcp: &Mcp, tool: &str, args: Value) -> Answer {
    let answer = mcp.call(tool, args);
    assert!(!answer.error, "{}", answer.text);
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
    let deadline = Instant::now() + Duration::from_secs(60);
    while store().delivery(&id).unwrap().is_none() {
        assert!(Instant::now() < deadline, "the write was never answered");
        std::thread::sleep(Duration::from_millis(50));
    }
    let text = store().delivery(&id).unwrap().unwrap().body;
    Answer {
        error: !text.contains("and Flottille has now done it"),
        text,
    }
}

/// How many calls of a fake start with `start`.
pub(crate) fn count(received: Vec<Value>, start: &str) -> usize {
    received
        .iter()
        .filter(|call| {
            let words: Vec<&str> = call["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|word| word.as_str().unwrap())
                .collect();
            words.join(" ").starts_with(start)
        })
        .count()
}

/// The answer of a write found done: it says `made`, and nothing of a failure.
pub(crate) fn found(answer: &Answer, made: &str) {
    assert!(!answer.error, "{}", answer.text);
    assert!(answer.text.contains(made), "{}", answer.text);
    assert!(!answer.text.contains(UNKNOWN), "{}", answer.text);
    assert!(!answer.text.contains("nothing was"), "{}", answer.text);
}

/// The answer of a write nothing says the end of: that, how it was cut, and never that nothing
/// was done.
fn unknown(answer: &Answer) {
    assert!(answer.error, "{}", answer.text);
    for said in [UNKNOWN, CUT, "before asking for it again"] {
        assert!(answer.text.contains(said), "{said}: {}", answer.text);
    }
    for never in ["nothing was", "no ticket was", "refused", "the call failed"] {
        assert!(!answer.text.contains(never), "{never}: {}", answer.text);
    }
}

pub(crate) fn issue(number: u64, title: &str, created: &str) -> Value {
    json!({"number": number, "title": title, "state": "OPEN", "body": "", "createdAt": created,
        "url": format!("https://github.com/acme/app/issues/{number}")})
}

pub(crate) fn work_item(key: &str, title: &str, created: &str) -> Value {
    json!({"key": key, "self": "https://example.atlassian.net/rest/api/3/issue/10007",
        "fields": {"summary": title, "created": created,
            "status": {"name": "To Do", "statusCategory": {"key": "new"}}}})
}

/// The pull request #12 of `app/login` on GitHub, green.
pub(crate) fn pull(more: Value) -> Value {
    let mut pull = json!({"number": 12, "title": "Add the login page", "state": "OPEN",
        "isDraft": false, "baseRefName": "main", "headRefName": "app/login",
        "isCrossRepository": false, "createdAt": "$now",
        "url": "https://github.com/acme/app/pull/12",
        "statusCheckRollup": [{"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
            "conclusion": "SUCCESS"}]});
    for (key, value) in more.as_object().unwrap() {
        pull[key] = value.clone();
    }
    pull
}

/// A script of `gh` that holds that pull request, `cut` being its writes that are cut.
pub(crate) fn gh_with_a_pull(user: &User, cut: Value) {
    user.gh_script(json!({"pulls": {"acme/app": {"app/login": pull(json!({}))}}, "cut": cut}));
}

/// The pull request #12 of `app/login` on Bitbucket Cloud.
pub(crate) fn cloud_pull(created: &str) -> Value {
    json!({"id": 12, "title": "Add the login page", "state": "OPEN", "created_on": created,
        "source": {"branch": {"name": "app/login"}, "repository": {"full_name": "acme/app"}},
        "destination": {"branch": {"name": "main"}, "repository": {"full_name": "acme/app"}},
        "links": {"html": {"href": "https://bitbucket.org/acme/app/pull-requests/12"}}})
}

const TITLE: &str = "The form loses its input";

#[test]
fn a_ticket_created_by_a_program_that_never_answers_is_found() {
    // On Jira, assigned: the answer was that nothing was created.
    let user = user();
    let mcp = on_jira(&user);
    let made = work_item("ABC-7", TITLE, "$now_jira");
    let old = work_item("ABC-3", TITLE, "2026-01-05T09:00:00.000+0000");
    user.acli_script(json!({"items": {"ABC-3": old},
        "cut": {"jira workitem create": {"items": {"ABC-7": made}}}}));

    let answer = write(
        &user,
        &mcp,
        "tickets",
        json!({"action": "create", "title": TITLE, "assignee": "me"}),
    );

    found(&answer, "https://example.atlassian.net/browse/ABC-7");
    // One of the same title that was there before is not taken for it.
    assert!(!answer.text.contains("ABC-3"), "{}", answer.text);
    assert_eq!(count(user.acli_received(), "jira workitem create"), 1);

    // On GitHub.
    let user = self::user();
    let mcp = on_github(&user);
    user.gh_script(json!({
        "issues": {"acme/app": {"3": issue(3, TITLE, "2026-01-05T09:00:00Z")}},
        "cut": {"issue create": {"issues": {"acme/app": {"7": issue(7, TITLE, "$now")}}}}}));

    let answer = write(
        &user,
        &mcp,
        "tickets",
        json!({"action": "create", "title": TITLE, "body": "It is lost on reload."}),
    );

    found(&answer, "https://github.com/acme/app/issues/7");
    assert_eq!(count(user.gh_received(), "issue create"), 1);
}

#[test]
fn two_tickets_of_the_title_are_both_named_and_none_is_chosen() {
    let user = user();
    let mcp = on_github(&user);
    user.gh_script(
        json!({"issues": {"acme/app": {}}, "cut": {"issue create": {"issues": {
        "acme/app": {"7": issue(7, TITLE, "$now"), "8": issue(8, TITLE, "$now")}}}}}),
    );

    let answer = write(
        &user,
        &mcp,
        "tickets",
        json!({"action": "create", "title": TITLE}),
    );

    unknown(&answer);
    for link in ["acme/app/issues/7", "acme/app/issues/8"] {
        assert!(answer.text.contains(link), "{}", answer.text);
    }
}

#[test]
fn a_pull_request_opened_by_a_cut_call_is_found_and_not_opened_twice() {
    let create = json!({"action": "create", "repository": ".", "title": "Add the login page",
        "body": "What it does"});

    let user = user();
    let mcp = on_github(&user);
    user.gh_script(json!({"pulls": {"acme/app": {}}, "cut": {"pr create": {
        "pulls": {"acme/app": {"app/login": pull(json!({}))}}}}}));
    let answer = write(&user, &mcp, "forge", create.clone());
    found(&answer, "https://github.com/acme/app/pull/12");
    assert_eq!(count(user.gh_received(), "pr create"), 1);

    let user = self::user();
    let mcp = on_bitbucket(&user);
    user.bkt_script(json!({"pulls": {"acme/app": []}, "cut": {"pr create": {
        "pulls": {"acme/app": [cloud_pull("$now")]}}}}));
    let answer = write(&user, &mcp, "forge", create);
    found(&answer, "https://bitbucket.org/acme/app/pull-requests/12");
    assert_eq!(count(user.bkt_received(), "pr create"), 1);
}

#[test]
fn a_cut_comment_and_a_cut_merge_say_what_is_known() {
    let comment = json!({"action": "comment", "repository": ".", "number": 12,
        "body": "Ready to be read."});
    let merge = json!({"action": "merge", "repository": "."});
    let user = user();
    let mcp = on_github(&user);

    // Posted: the comment of those words, the user's, made since the call began.
    let posted = json!({"author": {"login": "someone"}, "viewerDidAuthor": true,
        "body": "Ready to be read.", "createdAt": "$now",
        "url": "https://github.com/acme/app/pull/12#issuecomment-9"});
    gh_with_a_pull(
        &user,
        json!({"pr comment": {"pulls": {"acme/app": {"app/login": {"comments": [posted]}}}}}),
    );
    found(
        &write(&user, &mcp, "forge", comment.clone()),
        "The comment was posted on pull request #12",
    );
    // Not among the comments.
    gh_with_a_pull(&user, json!({"pr comment": {}}));
    unknown(&write(&user, &mcp, "forge", comment.clone()));

    // Merged, then not merged when it is read back.
    gh_with_a_pull(&user, json!({"pr merge": {}}));
    let answer = write(&user, &mcp, "forge", merge.clone());
    unknown(&answer);
    assert!(answer.text.contains("is still open"), "{}", answer.text);
    gh_with_a_pull(
        &user,
        json!({"pr merge": {"pulls": {"acme/app": {"app/login": {"state": "MERGED",
            "mergedBy": {"login": "someone"}, "mergedAt": "$now"}}}}}),
    );
    found(
        &write(&user, &mcp, "forge", merge),
        "the pull request #12 of app/login in acme/app is merged, by someone",
    );

    // Bitbucket's comments are its API's.
    let user = self::user();
    let mcp = on_bitbucket(&user);
    let path = "/repositories/acme/app/pullrequests/12/comments";
    let posted = json!({"id": 9, "user": {"display_name": "Casey Example"},
        "content": {"raw": "Ready to be read."}, "created_on": "$now"});
    let held = json!({"pulls": {"acme/app": [cloud_pull("2026-01-05T09:00:00Z")]},
        "api": {path: {"values": []}, "/user": {"display_name": "Casey Example"}},
        "cut": {"pr comment": {"api": {path: {"values": [posted]}}}}});
    user.bkt_script(held.clone());
    found(
        &write(&user, &mcp, "forge", comment.clone()),
        "The comment was posted on pull request #12",
    );
    let mut held = held;
    held["cut"] = json!({"pr comment": {}});
    user.bkt_script(held);
    unknown(&write(&user, &mcp, "forge", comment));
}

#[test]
fn a_cut_write_that_cannot_be_read_back_says_so() {
    let user = user();
    let mcp = on_github(&user);
    let gone = "HTTP 502: Bad Gateway";
    user.gh_script(json!({"issues": {"acme/app": {}},
        "cut": {"issue create": {"fail": {"acme/app": gone}}}}));
    let answer = write(
        &user,
        &mcp,
        "tickets",
        json!({"action": "create", "title": TITLE}),
    );
    unknown(&answer);
    assert!(answer.text.contains(gone), "{}", answer.text);
    assert!(answer.text.contains(TITLE), "{}", answer.text);
    gh_with_a_pull(
        &user,
        json!({"pr merge": {"view_fail": {"acme/app": {"12": gone}}}}),
    );
    let answer = write(
        &user,
        &mcp,
        "forge",
        json!({"action": "merge", "repository": "."}),
    );
    unknown(&answer);
    assert!(answer.text.contains(gone), "{}", answer.text);

    let user = self::user();
    let mcp = on_jira(&user);
    user.acli_script(json!({"items": {}, "cut": {"jira workitem create":
        {"fail": {"search": "Error: the search could not be made"}}}}));
    let answer = write(
        &user,
        &mcp,
        "tickets",
        json!({"action": "create", "title": TITLE, "assignee": "me"}),
    );
    unknown(&answer);
    assert!(
        answer.text.contains("the search could not be made"),
        "{}",
        answer.text
    );
}

#[test]
fn a_cut_edit_is_done_when_what_it_asked_is_read_back() {
    let user = user();
    let mcp = on_github(&user);
    let edit = json!({"action": "edit", "repository": ".", "number": 12, "title": "Sign in",
        "labels_add": ["login"]});
    gh_with_a_pull(
        &user,
        json!({"pr edit": {"pulls": {"acme/app": {"app/login": {"title": "Sign in",
            "labels": [{"name": "login"}]}}}}}),
    );
    found(
        &write(&user, &mcp, "forge", edit.clone()),
        "Pull request #12 of acme/app was changed",
    );
    // Half of it is there: which half is said.
    gh_with_a_pull(
        &user,
        json!({"pr edit": {"pulls": {"acme/app": {"app/login": {"title": "Sign in"}}}}}),
    );
    let answer = write(&user, &mcp, "forge", edit);
    unknown(&answer);
    assert!(
        answer
            .text
            .contains("as asked: its title; not as asked: its labels"),
        "{}",
        answer.text
    );

    let user = self::user();
    let mcp = on_jira(&user);
    let before = work_item("ABC-7", "Old words", "2026-01-05T09:00:00.000+0000");
    user.acli_script(
        json!({"items": {"ABC-7": before}, "cut": {"jira workitem edit":
        {"items": {"ABC-7": {"fields": {"summary": TITLE}}}}}}),
    );
    found(
        &write(
            &user,
            &mcp,
            "tickets",
            json!({"action": "edit", "ticket": "ABC-7", "title": TITLE}),
        ),
        "ABC-7 was changed.",
    );
}

/// Bitbucket Cloud's comments of #12, `/user` and the rest of its script, `cut` its writes cut.
fn cloud_script(comments: Value, cut: Value) -> Value {
    json!({"pulls": {"acme/app": [cloud_pull("2026-01-05T09:00:00Z")]},
        "api": {"/repositories/acme/app/pullrequests/12/comments": {"values": comments},
            "/repositories/acme/app/pullrequests/12": {"id": 12, "state": "OPEN",
                "source": {"commit": {"hash": "0123456789abcdef0123456789abcdef01234567"}},
                "participants": []},
            "/user": {"display_name": "Casey Example"}},
        "cut": cut})
}

/// A comment of Bitbucket Cloud on the line `line` of `src/a.rs`, made now.
fn line_comment(id: u64, line: u64) -> Value {
    json!({"id": id, "user": {"display_name": "Casey Example"}, "content": {"raw": "Same words."},
        "inline": {"path": "src/a.rs", "to": line}, "created_on": "$now"})
}

/// The start of the call that posts "Same words." on that line, as the fake is given it.
fn line_call(line: &str) -> String {
    format!(
        "pr comment 12 --context cloud --workspace acme --repo app --text Same words. --file \
         src/a.rs --to-line {line}"
    )
}

#[test]
fn a_review_comment_never_posted_is_not_answered_as_done() {
    let user = user();
    let mcp = on_bitbucket(&user);
    let path = "/repositories/acme/app/pullrequests/12/comments";
    let review = |second: u64| {
        json!({"action": "review", "repository": ".", "number": 12, "verdict": "comment",
            "body": "Two things.", "comments": [
                {"path": "src/a.rs", "line": 3, "body": "Same words."},
                {"path": "src/a.rs", "line": second, "body": "Same words."}]})
    };

    // The first line comment is there, the second was cut and never posted.
    let only_first = json!({"api": {path: {"values": [line_comment(1, 3)]}}});
    user.bkt_script(cloud_script(
        json!([]),
        json!({line_call("20"): only_first}),
    ));
    unknown(&write(&user, &mcp, "forge", review(20)));

    // It was posted: found on its own line.
    let user = self::user();
    let mcp = on_bitbucket(&user);
    let both = json!({"api": {path: {"values": [line_comment(2, 20), line_comment(1, 3)]}}});
    user.bkt_script(cloud_script(json!([]), json!({line_call("20"): both})));
    found(&write(&user, &mcp, "forge", review(20)), "The review");
}

#[test]
fn a_comment_flottille_recorded_is_not_taken_for_the_cut_one() {
    let user = user();
    let mcp = on_github(&user);
    let comment = json!({"action": "comment", "repository": ".", "number": 12,
        "body": "Ready to be read."});
    let link = |id: u64| {
        json!({"author": {"login": "someone"}, "viewerDidAuthor": true,
            "body": "Ready to be read.", "createdAt": "$now",
            "url": format!("https://github.com/acme/app/pull/12#issuecomment-{id}")})
    };
    // Posted, and recorded by the id its link gives (1).
    gh_with_a_pull(&user, json!({}));
    assert!(!write(&user, &mcp, "forge", comment.clone()).error);

    // The same words again, cut: the one that is there is the first.
    gh_with_a_pull(
        &user,
        json!({"pr comment": {"pulls": {"acme/app": {"app/login": {"comments": [link(1)]}}}}}),
    );
    unknown(&write(&user, &mcp, "forge", comment.clone()));

    // An older one of the user's own hand is not it either; the new one is.
    let mut old = link(4);
    old["createdAt"] = json!("2026-01-05T09:00:00Z");
    let comments = json!([old, link(1), link(5)]);
    gh_with_a_pull(
        &user,
        json!({"pr comment": {"pulls": {"acme/app": {"app/login": {"comments": comments}}}}}),
    );
    found(
        &write(&user, &mcp, "forge", comment),
        "The comment was posted on pull request #12",
    );
}

#[test]
fn a_review_stopped_after_a_comment_that_was_found_says_what_is_posted_and_what_is_not() {
    let user = user();
    let mcp = on_bitbucket(&user);
    let path = "/repositories/acme/app/pullrequests/12/comments";
    let body = json!({"id": 9, "user": {"display_name": "Casey Example"},
        "content": {"raw": "Good to go."}, "created_on": "$now"});
    user.bkt_script(cloud_script(
        json!([]),
        json!({"pr comment": {"api": {path: {"values": [body]}}}}),
    ));

    let answer = write(
        &user,
        &mcp,
        "forge",
        json!({"action": "review", "repository": ".", "number": 12, "verdict": "approve",
            "body": "Good to go."}),
    );

    found(
        &answer,
        "what is posted of the review: the review's comment",
    );
    assert!(
        answer.text.contains("not sent: the approval"),
        "{}",
        answer.text
    );
    assert_eq!(count(user.bkt_received(), "pr approve"), 0);
}

#[test]
fn a_thing_whose_date_cannot_be_read_is_named_and_not_taken() {
    let user = user();
    let mcp = on_github(&user);
    let mut undated = issue(7, TITLE, "");
    undated.as_object_mut().unwrap().remove("createdAt");
    user.gh_script(json!({"issues": {"acme/app": {}},
        "cut": {"issue create": {"issues": {"acme/app": {"7": undated}}}}}));

    let answer = write(
        &user,
        &mcp,
        "tickets",
        json!({"action": "create", "title": TITLE}),
    );

    unknown(&answer);
    assert!(answer.text.contains("acme/app/issues/7"), "{}", answer.text);
}

#[test]
fn a_cut_close_says_what_became_of_its_comment() {
    let user = user();
    let mcp = on_github(&user);
    let close = json!({"action": "close", "repository": ".", "number": 12,
        "comment": "Done elsewhere."});
    // Closed, and its comment is not there.
    let closed = json!({"state": "CLOSED"});
    gh_with_a_pull(
        &user,
        json!({"pr close": {"pulls": {"acme/app": {"app/login": closed}}}}),
    );
    let answer = write(&user, &mcp, "forge", close.clone());
    unknown(&answer);
    assert!(
        answer.text.contains("as asked: its state")
            && answer.text.contains("not as asked: its comment"),
        "{}",
        answer.text
    );
    // Both are.
    let closed = json!({"state": "CLOSED", "comments": [{"author": {"login": "someone"},
        "viewerDidAuthor": true, "body": "Done elsewhere.", "createdAt": "$now",
        "url": "https://github.com/acme/app/pull/12#issuecomment-9"}]});
    gh_with_a_pull(
        &user,
        json!({"pr close": {"pulls": {"acme/app": {"app/login": closed}}}}),
    );
    found(
        &write(&user, &mcp, "forge", close),
        "The pull request #12 of acme/app was closed",
    );
}

#[test]
fn a_gateway_s_error_is_a_cut_and_a_refusal_stays_one() {
    let user = user();
    let mcp = on_github(&user);
    let create = json!({"action": "create", "title": TITLE});
    user.gh_script(
        json!({"issues": {"acme/app": {}}, "gateway": {"issue create":
        {"issues": {"acme/app": {"7": issue(7, TITLE, "$now")}}}}}),
    );
    found(
        &write(&user, &mcp, "tickets", create.clone()),
        "https://github.com/acme/app/issues/7",
    );

    user.gh_script(json!({"issues": {"acme/app": {}}, "gateway": {"issue create": {}}}));
    let answer = write(&user, &mcp, "tickets", create.clone());
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(UNKNOWN), "{}", answer.text);
    assert!(answer.text.contains("HTTP 504"), "{}", answer.text);

    user.gh_script(json!({"fail": {"acme/app": "HTTP 422: Validation Failed"}}));
    let answer = write(&user, &mcp, "tickets", create);
    assert!(answer.error, "{}", answer.text);
    assert!(!answer.text.contains(UNKNOWN), "{}", answer.text);
    assert!(answer.text.contains("nothing was done"), "{}", answer.text);
}

#[test]
fn a_merge_read_back_is_claimed_by_nobody_not_even_the_user() {
    // By someone else, then by the user, who may have done it in the browser meanwhile.
    for by in ["maya", "someone"] {
        let user = user();
        let mcp = on_github(&user);
        gh_with_a_pull(
            &user,
            json!({"pr merge": {"pulls": {"acme/app": {"app/login": {"state": "MERGED",
                "mergedBy": {"login": by}, "mergedAt": "$now"}}}}}),
        );

        let answer = write(
            &user,
            &mcp,
            "forge",
            json!({"action": "merge", "repository": "."}),
        );

        found(&answer, &format!("is merged, by {by}"));
        assert!(!answer.text.contains("squash"), "{}", answer.text);
        let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
        let posts = store.posts("app", "github", ".", "12").unwrap();
        assert!(posts.iter().all(|post| post.kind != "change"), "{posts:?}");
    }
}

#[test]
fn a_command_refused_after_its_first_step_says_what_is_done_and_what_is_not() {
    let half = |cut: Value| {
        json!({"pulls": {"acme/app": {"app/login": pull(json!({}))}},
            "branches": {"acme/app": ["app/login", "main"]}, "half": cut})
    };
    let user = user();
    let mcp = on_github(&user);

    // Merged, then the branch's deletion was refused.
    user.gh_script(half(
        json!({"pr merge": {"pulls": {"acme/app": {"app/login":
        {"state": "MERGED", "mergedBy": {"login": "someone"}, "mergedAt": "$now"}}}}}),
    ));
    let answer = write(
        &user,
        &mcp,
        "forge",
        json!({"action": "merge", "repository": ".", "delete_branch": true}),
    );
    found(
        &answer,
        "is merged, by someone; its branch app/login is still there",
    );
    assert!(answer.text.contains("HTTP 422"), "{}", answer.text);

    // Commented, then the closing was refused.
    let comment = json!({"author": {"login": "someone"}, "viewerDidAuthor": true,
        "body": "Done elsewhere.", "createdAt": "$now",
        "url": "https://github.com/acme/app/pull/12#issuecomment-9"});
    user.gh_script(half(
        json!({"pr close": {"pulls": {"acme/app": {"app/login":
        {"comments": [comment]}}}}}),
    ));
    let close = json!({"action": "close", "repository": ".", "number": 12,
        "comment": "Done elsewhere."});
    found(
        &write(&user, &mcp, "forge", close.clone()),
        "as asked: its comment; not as asked: its state",
    );

    // Nothing of it was done: the refusal stands.
    user.gh_script(half(json!({"pr close": {}})));
    let answer = write(&user, &mcp, "forge", close);
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("nothing was done"), "{}", answer.text);

    // Opened, then its label was refused.
    user.gh_script(json!({"pulls": {"acme/app": {}}, "half": {"pr create": {
        "pulls": {"acme/app": {"app/login": pull(json!({}))}}}}}));
    let answer = write(
        &user,
        &mcp,
        "forge",
        json!({"action": "create", "repository": ".", "title": "Add the login page",
            "body": "What it does", "labels": ["ghost"]}),
    );
    found(&answer, "https://github.com/acme/app/pull/12");
    assert!(
        answer.text.contains("not as asked: its labels"),
        "{}",
        answer.text
    );
}

#[test]
fn an_edit_refused_after_its_first_request_says_what_is_done_and_what_is_not() {
    let user = user();
    let mcp = on_github(&user);
    let held = |over: Value| {
        json!({"issues": {"acme/app": {"3": issue(3, "Old words", "2026-01-05T09:00:00Z")}},
            "pulls": {"acme/app": {"app/login": pull(json!({}))}}, "half": over})
    };
    let of_the_pull = json!({"action": "edit", "repository": ".", "number": 12,
        "title": "Sign in", "labels_add": ["ghost"]});
    let of_the_issue = json!({"action": "edit", "ticket": "#3", "title": "Sign in",
        "labels": ["ghost"], "assignees": ["casey"]});

    // The title is changed, then the label is refused.
    user.gh_script(held(json!({"pr edit": {"pulls": {"acme/app": {"app/login":
        {"title": "Sign in"}}}}})));
    let answer = write(&user, &mcp, "forge", of_the_pull.clone());
    found(&answer, "as asked: its title; not as asked: its labels");
    assert!(answer.text.contains("HTTP 422"), "{}", answer.text);
    user.gh_script(held(json!({"issue edit": {"issues": {"acme/app": {"3":
        {"title": "Sign in"}}}}})));
    let answer = write(&user, &mcp, "tickets", of_the_issue.clone());
    found(
        &answer,
        "as asked: its title; not as asked: its labels, its assignees",
    );
    // An assignment that may not be done is not recorded as the agent's.
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let posts = store.posts("app", "github", ".", "3").unwrap();
    assert!(posts.iter().all(|post| post.kind != "change"), "{posts:?}");

    // Nothing of it was done: the refusal stands.
    user.gh_script(held(json!({"pr edit": {}, "issue edit": {}})));
    for (tool, args) in [("forge", of_the_pull), ("tickets", of_the_issue)] {
        let answer = write(&user, &mcp, tool, args);
        assert!(answer.error, "{}", answer.text);
        assert!(answer.text.contains("HTTP 422"), "{}", answer.text);
        assert!(answer.text.contains("nothing was done"), "{}", answer.text);
    }
}

#[test]
fn a_cut_decline_on_bitbucket_cloud_finds_its_comment_in_the_reason() {
    let user = user();
    let mcp = on_bitbucket(&user);
    let page = "/repositories/acme/app/pullrequests/12";
    let close = json!({"action": "close", "repository": ".", "number": 12,
        "comment": "Done elsewhere."});
    let declined = |reason: &str| json!({"pr decline": {"api": {page: {"state": "DECLINED", "reason": reason}}}});
    user.bkt_script(cloud_script(json!([]), declined("Done elsewhere.")));
    found(
        &write(&user, &mcp, "forge", close.clone()),
        "The pull request #12 of acme/app was declined",
    );

    user.bkt_script(cloud_script(json!([]), declined("")));
    let answer = write(&user, &mcp, "forge", close);
    unknown(&answer);
    assert!(
        answer.text.contains("not as asked: its comment"),
        "{}",
        answer.text
    );
}

#[test]
fn an_older_pull_request_of_the_branch_is_not_the_one_a_cut_call_opened() {
    let user = user();
    let mcp = on_github(&user);
    let old = pull(json!({"createdAt": "2026-01-05T09:00:00Z"}));
    user.gh_script(json!({"pulls": {"acme/app": {"app/login": old}}, "cut": {"pr create": {}}}));

    unknown(&write(
        &user,
        &mcp,
        "forge",
        json!({"action": "create", "repository": ".", "title": "Add the login page",
            "body": "What it does"}),
    ));
}

#[test]
fn a_direct_call_that_is_cut_is_not_said_to_have_failed_and_its_event_says_unknown() {
    let user = user();
    let mcp = on_github(&user);
    // In Full, the call goes through no request.
    let agents = user.call("agent.list", json!({})).unwrap();
    let id = agents["agents"][0]["id"].as_str().unwrap().to_owned();
    let output = user.run(&["agent", "mode", &id, "full"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    gh_with_a_pull(&user, json!({"pr comment": {}}));

    let answer = mcp.call(
        "forge",
        json!({"action": "comment", "repository": ".", "number": 12, "body": "Ready."}),
    );

    unknown(&answer);
    assert!(answer.text.starts_with(UNKNOWN), "{}", answer.text);
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let events = store.events_named(&["agent.tool_served"], 0).unwrap();
    let served = events.last().unwrap();
    assert_eq!(served.data["outcome"], "failed", "{:?}", served.data);
    assert_eq!(served.data["unknown"], true, "{:?}", served.data);
}

#[test]
fn a_request_whose_end_is_not_known_is_kept_as_failed_with_unknown_beside() {
    let user = user();
    let mcp = on_github(&user);
    gh_with_a_pull(&user, json!({"pr comment": {}}));

    unknown(&write(
        &user,
        &mcp,
        "forge",
        json!({"action": "comment", "repository": ".", "number": 12, "body": "Ready."}),
    ));

    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let events = store.events_named(&["approval.settled"], 0).unwrap();
    let settled = events.last().unwrap();
    assert_eq!(settled.data["outcome"], "failed", "{:?}", settled.data);
    assert_eq!(settled.data["unknown"], true, "{:?}", settled.data);
}

#[test]
fn a_cut_resolve_of_a_thread_is_read_back() {
    let user = user();
    let mcp = on_bitbucket(&user);
    let comments = "/repositories/acme/app/pullrequests/12/comments";
    let resolve = json!({"action": "resolve", "repository": ".", "number": 12, "thread": "1",
        "resolved": true});
    let call = format!("api {comments}/1/resolve");
    let mut resolved = line_comment(1, 3);
    resolved["resolution"] = json!({"type": "comment_resolution"});
    user.bkt_script(cloud_script(
        json!([line_comment(1, 3)]),
        json!({&call: {"api": {comments: {"values": [resolved]}}}}),
    ));
    found(
        &write(&user, &mcp, "forge", resolve.clone()),
        "is now resolved",
    );

    user.bkt_script(cloud_script(
        json!([line_comment(1, 3)]),
        json!({&call: {}}),
    ));
    unknown(&write(&user, &mcp, "forge", resolve));
}

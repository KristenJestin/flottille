//! A document sent to a ticket or a pull request (`docs/documents.md`, "Out of its page"), as a
//! comment of the user's: the exact text is said first and that text alone is posted, once, through
//! the fake `gh`, `bkt` and `acli`, by the machine of the project. No agent has a way to it. No test
//! ever calls a forge or a tracker.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// A value of the daemon's environment, which every text that leaves is masked of.
const SECRET: &str = "s3cr3t-sent-value-7315";

const WEEK: &str = "# The week\n\nTwo pull requests merged.\n- The sign-in\n- The export\n";

fn github() -> Value {
    json!({"kind": "github", "repository": "acme/api"})
}

/// A user whose project `app` has one repository, `api`, on `forge`, and `tracker`; the fakes hold
/// the issue 21, the pull requests 12 and the work item ABC-7.
fn user(forge: Value, url: &str, tracker: Value) -> User {
    let user = User::with_fake_agent()
        .with_fake_gh()
        .with_fake_bkt()
        .with_fake_acli()
        .with_env("SENT_SECRET", SECRET);
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "Ready."}]}]}));
    let folder = user.path("work/app/api");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "api\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.git(&folder, &["remote", "add", "origin", url]);
    user.call(
        "project.add",
        json!({"folder": user.path("work/app"), "name": "app"}),
    )
    .unwrap();
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [{"path": "api", "forge": forge}],
            "tracker": tracker}),
    )
    .unwrap();
    user.gh_script(gh(json!({})));
    user.bkt_script(
        json!({"pulls": {"acme/api": [{"id": 12, "title": "The export",
        "state": "OPEN"}]}}),
    );
    user.acli_script(json!({"items": {"ABC-7": {"key": "ABC-7",
        "self": "https://example.atlassian.net/rest/api/3/issue/10007",
        "fields": {"summary": "Magic link sign-in",
            "status": {"name": "To Do", "statusCategory": {"key": "new"}},
            "comment": {"comments": [], "total": 0}}}}}));
    user
}

/// The fake `gh`'s issue 21 and pull request 12, with `more`.
fn gh(more: Value) -> Value {
    let mut script = json!({
        "issues": {"acme/api": {"21": {"number": 21, "title": "Keep the old export?",
            "state": "OPEN", "body": "", "url": "https://github.com/acme/api/issues/21",
            "author": {"login": "other"}, "assignees": [], "labels": [], "comments": [],
            "updatedAt": "2026-10-01T10:00:00Z"}}},
        "pulls": {"acme/api": {"feature-12": {"number": 12, "title": "The export",
            "state": "OPEN", "url": "https://github.com/acme/api/pull/12", "comments": []}}}
    });
    for (key, value) in more.as_object().unwrap() {
        script[key] = value.clone();
    }
    script
}

fn on_github() -> User {
    user(
        github(),
        "git@github.com:acme/api.git",
        json!({"kind": "github", "repository": "api"}),
    )
}

/// The words of each comment `gh` was asked to post: `issue` or `pr`, its number and its text.
fn commented(user: &User) -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    for call in user.gh_received() {
        let args: Vec<&str> = (call["args"].as_array().unwrap().iter())
            .map(|arg| arg.as_str().unwrap())
            .collect();
        if let [kind, "comment", number, ..] = args.as_slice() {
            let at = args.iter().position(|arg| *arg == "--body").unwrap();
            found.push(((*kind).into(), (*number).into(), args[at + 1].into()));
        }
    }
    found
}

fn to_ticket(text: &str, post: bool) -> Value {
    json!({"project": "app", "kind": "ticket", "id": "#21", "text": text, "post": post})
}

fn to_pull(text: &str, post: bool) -> Value {
    json!({"project": "app", "kind": "pull", "id": "12", "text": text, "post": post})
}

fn posted(kind: &str, number: &str, text: &str) -> (String, String, String) {
    (kind.into(), number.into(), text.into())
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// A session of `app` that handed `text`: its MCP session and the document's id.
fn handed(user: &User, text: &str) -> (Mcp, String) {
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "Start."}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let answer = mcp.call(
        "document",
        json!({"action": "hand", "title": "The week", "kind": "summary", "text": text}),
    );
    assert!(!answer.error, "{}", answer.text);
    let listed = user.call("document.list", json!({})).unwrap();
    let id = listed["documents"][0]["id"].as_str().unwrap().to_owned();
    (mcp, id)
}

fn run(user: &User, args: &[&str]) -> (bool, String) {
    let output = user.run(args);
    let said = [output.stdout, output.stderr].concat();
    (output.status.success(), String::from_utf8(said).unwrap())
}

#[test]
fn a_document_is_sent_to_a_ticket_once_its_exact_text_was_confirmed() {
    let user = on_github();
    let text = format!("{WEEK}\nThe key is {SECRET}.\n");

    let first = user.call("items.comment", to_ticket(&text, false)).unwrap();

    let exact = format!("{}\n\nThe key is [masked].", WEEK.trim_end());
    assert_eq!(first["text"], exact, "{first}");
    assert_eq!(first["posted"], false);
    assert_eq!(first["problem"], Value::Null);
    assert_eq!(first["reference"], "#21");
    assert_eq!(first["service"], "GitHub");
    assert_eq!(commented(&user), []);

    // Another text than the one said is not posted.
    let other = user
        .call("items.comment", to_ticket(&text, true))
        .unwrap_err();
    assert_eq!(other.0, "refused", "{other:?}");
    assert!(!other.1.contains(SECRET), "{other:?}");
    assert_eq!(commented(&user), []);

    let sent = user.call("items.comment", to_ticket(&exact, true)).unwrap();
    assert_eq!(sent["posted"], true, "{sent}");
    assert_eq!(commented(&user), [posted("issue", "21", &exact)]);
}

#[test]
fn a_document_is_sent_to_a_pull_request_once_its_exact_text_was_confirmed() {
    let user = on_github();
    let first = user.call("items.comment", to_pull(WEEK, false)).unwrap();
    assert_eq!(first["repository"], "api", "{first}");
    assert_eq!(commented(&user), []);

    let exact = first["text"].as_str().unwrap();
    user.call("items.comment", to_pull(exact, true)).unwrap();

    assert_eq!(commented(&user), [posted("pr", "12", WEEK.trim_end())]);
}

#[test]
fn a_document_is_sent_to_bitbucket_in_the_markdown_it_reads() {
    let user = user(
        json!({"kind": "bitbucket-cloud", "repository": "acme/api"}),
        "git@bitbucket.org:acme/api.git",
        Value::Null,
    );
    let first = user.call("items.comment", to_pull(WEEK, false)).unwrap();
    // The blank line Bitbucket needs before a list is said before it goes.
    let exact = "# The week\n\nTwo pull requests merged.\n\n- The sign-in\n- The export";
    assert_eq!(first["text"], exact, "{first}");
    assert_eq!(first["limit"], 32_767);

    user.call("items.comment", to_pull(exact, true)).unwrap();

    let texts: Vec<String> = (user.bkt_received().iter())
        .filter(|call| call["args"][1] == "comment")
        .map(|call| {
            let args = call["args"].as_array().unwrap();
            let at = args.iter().position(|arg| arg == "--text").unwrap();
            args[at + 1].as_str().unwrap().to_owned()
        })
        .collect();
    assert_eq!(texts, [exact]);
}

#[test]
fn a_document_is_sent_to_a_jira_work_item() {
    let user = user(
        github(),
        "git@github.com:acme/api.git",
        json!({"kind": "jira", "site": "example.atlassian.net", "projects": ["ABC"]}),
    );
    let mut asked = json!({"project": "app", "kind": "ticket", "id": "abc-7", "text": WEEK});
    let first = user.call("items.comment", asked.clone()).unwrap();
    assert_eq!(first["service"], "Jira", "{first}");
    assert_eq!(first["id"], "ABC-7");

    asked["text"] = first["text"].clone();
    asked["post"] = json!(true);
    user.call("items.comment", asked).unwrap();

    let comments = (user.acli_received().into_iter())
        .filter(|call| call["args"][2] == "comment" && call["args"][3] == "create")
        .collect::<Vec<_>>();
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert!(comments[0].to_string().contains("The sign-in"));
}

#[test]
fn a_text_too_long_for_its_ticket_is_said_before_it_is_sent() {
    let user = on_github();
    let long = "é".repeat(65_537);

    let first = user.call("items.comment", to_ticket(&long, false)).unwrap();

    assert_eq!(first["length"], 65_537);
    assert_eq!(first["limit"], 65_536);
    assert_eq!(
        first["problem"],
        "the text is 65,537 characters long, and a comment on GitHub holds 65,536 at most"
    );
    let refused = user
        .call("items.comment", to_ticket(&long, true))
        .unwrap_err();
    assert_eq!(refused.0, "refused", "{refused:?}");
    assert!(refused.1.starts_with("nothing was sent: "), "{refused:?}");
    assert_eq!(commented(&user), []);
    // Characters are counted, not bytes.
    let fits = "é".repeat(60_000);
    let first = user.call("items.comment", to_ticket(&fits, false)).unwrap();
    assert_eq!(first["problem"], Value::Null, "{}", first["problem"]);
}

#[test]
fn a_comment_whose_answer_was_lost_is_not_posted_again() {
    let user = on_github();
    user.gh_script(gh(
        json!({"step_fail": {"acme/api": {"comment": "HTTP 502: Bad Gateway"}}}),
    ));
    let text = WEEK.trim_end();

    let lost = user
        .call_within(
            "items.comment",
            to_pull(text, true),
            Duration::from_secs(60),
        )
        .unwrap_err();

    // No refusal: it may be there.
    assert_eq!(lost.0, "unavailable", "{lost:?}");
    assert!(lost.1.contains("not known whether"), "{lost:?}");
    assert_eq!(commented(&user).len(), 1, "asked once");
}

#[test]
fn a_comment_the_forge_refused_was_not_sent() {
    let user = on_github();
    user.gh_script(gh(
        json!({"step_fail": {"acme/api": {"comment": "GraphQL: the pull request is locked"}}}),
    ));

    let refused = user
        .call("items.comment", to_pull(WEEK.trim_end(), true))
        .unwrap_err();

    assert_eq!(refused.0, "refused", "{refused:?}");
    assert!(refused.1.starts_with("nothing was sent: "), "{refused:?}");
    assert!(refused.1.contains("locked"), "{refused:?}");
}

#[test]
fn a_document_is_sent_from_the_command_line() {
    let user = on_github();
    let (_mcp, id) = handed(&user, WEEK);

    let (ok, said) = run(&user, &["document", "send", &id, "--ticket", "21"]);
    assert!(ok, "{said}");
    assert!(said.contains(WEEK.trim_end()), "{said}");
    assert!(said.contains("Not sent"), "{said}");
    assert_eq!(commented(&user), []);

    let (ok, said) = run(&user, &["document", "send", &id, "--pull", "12", "--post"]);
    assert!(
        ok && said.contains("Sent to pull request #12 of app"),
        "{said}"
    );
    assert_eq!(commented(&user), [posted("pr", "12", WEEK.trim_end())]);
}

#[test]
fn a_bots_document_asks_whose_ticket_it_is() {
    let user = on_github();
    let opened = user.received_requests("session/new").len();
    let bot = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "role": ""}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    user.call("bot.send", json!({"bot": bot, "message": "hello"}))
        .unwrap();
    eventually("the bot's process", || {
        user.received_requests("session/new").len() > opened
    });
    let (url, authorization) = server_of(&user, opened);
    let ada = Mcp::initialize(&url, &authorization);
    let answer = ada.call(
        "document",
        json!({"action": "hand", "title": "The week", "kind": "summary", "text": WEEK}),
    );
    assert!(!answer.error, "{}", answer.text);
    let listed = user.call("document.list", json!({})).unwrap();
    let id = listed["documents"][0]["id"].as_str().unwrap().to_owned();

    let (ok, said) = run(
        &user,
        &["document", "send", &id, "--ticket", "21", "--post"],
    );
    assert!(!ok && said.contains("--project"), "{said}");
    assert_eq!(commented(&user), []);

    let send = [
        "document",
        "send",
        &id,
        "--project",
        "app",
        "--ticket",
        "21",
        "--post",
    ];
    let (ok, said) = run(&user, &send);
    assert!(ok, "{said}");
    assert_eq!(commented(&user), [posted("issue", "21", WEEK.trim_end())]);
}

#[test]
fn no_agent_reaches_the_users_comment() {
    let user = on_github();
    let (mcp, id) = handed(&user, WEEK);

    for tool in mcp.tools() {
        let said = tool.to_string();
        assert!(!said.contains("items.comment"), "{said}");
    }
    let asked = mcp.call(
        "document",
        json!({"action": "send", "document": id, "ticket": "21"}),
    );
    assert!(asked.error, "{}", asked.text);
    assert_eq!(commented(&user), []);
    // Asked over the door of another machine, one that may only view is refused: it writes.
    assert_eq!(
        flottille_protocol::class("items.comment"),
        Some(flottille_protocol::Class::Drive)
    );
}

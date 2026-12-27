//! What an edit does with each field it is given (#2356, `docs/tools.md`, "The forge"): one given
//! empty is not one left out. An empty `body` empties the description, on GitHub, Bitbucket and
//! Jira; any other field given empty, and one the edit does not take, is refused by its name,
//! never dropped under an answer that says "was changed".

use crate::common;
use crate::cut_writes::{
    cloud_pull, count, found, gh_with_a_pull, issue, on_bitbucket, on_github, on_jira, pull, user,
    work_item, write,
};

use common::User;
use common::mcp::Mcp;
use serde_json::{Value, json};

/// How the answer of an edit that emptied a description ends.
const EMPTY: &str = "Its description is empty now.";
const OLD: &str = "2026-01-05T09:00:00Z";

fn forge_edit(fields: Value) -> Value {
    with(
        json!({"action": "edit", "repository": ".", "number": 12}),
        fields,
    )
}

fn with(mut args: Value, fields: Value) -> Value {
    args.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    args
}

/// What each call of a fake that starts with `start` gave `flag`; none for a call without it.
fn given(received: Vec<Value>, start: &str, flag: &str) -> Vec<Option<String>> {
    received
        .iter()
        .map(|call| -> Vec<String> { serde_json::from_value(call["args"].clone()).unwrap() })
        .filter(|words| words.join(" ").starts_with(start))
        .map(|words| {
            let at = words.iter().position(|word| word == flag)?;
            Some(words[at + 1].clone())
        })
        .collect()
}

/// What the user reads on the card of the only request that waits.
fn card(user: &User) -> String {
    let requests = user.call("approval.list", json!({})).unwrap();
    requests["requests"][0]["says"].to_string()
}

/// A call refused before the user is asked: what the agent is told.
fn refused(user: &User, mcp: &Mcp, tool: &str, args: Value) -> String {
    let answer = mcp.call(tool, args.clone());
    assert!(answer.error, "{args}: {}", answer.text);
    assert!(
        answer.text.starts_with("refused:"),
        "{args}: {}",
        answer.text
    );
    let requests = user.call("approval.list", json!({})).unwrap();
    assert_eq!(requests["requests"], json!([]), "{args} was held");
    answer.text
}

fn github_issue(user: &User) {
    user.gh_script(
        json!({"issues": {"acme/app": {"3": issue(3, "Sign in", OLD)}},
        "pulls": {"acme/app": {"app/login": pull(json!({}))}}}),
    );
}

#[test]
fn an_empty_body_empties_the_description() {
    // A pull request, on GitHub then on Bitbucket: alone, then beside a title.
    let github = user();
    let mcp = on_github(&github);
    github_issue(&github);
    for fields in [
        json!({"body": ""}),
        json!({"body": " \n", "title": "Login"}),
    ] {
        let answer = write(&github, &mcp, "forge", forge_edit(fields));
        found(&answer, "Pull request #12 of acme/app was changed");
        assert!(answer.text.contains(EMPTY), "{}", answer.text);
    }
    let empty = || Some(String::new());
    assert_eq!(
        given(github.gh_received(), "pr edit", "--body"),
        [empty(), empty()]
    );
    assert_eq!(
        given(github.gh_received(), "pr edit", "--title"),
        [None, Some("Login".to_owned())]
    );

    // A GitHub issue.
    let ticket = json!({"action": "edit", "ticket": "#3"});
    for fields in [json!({"body": ""}), json!({"body": "", "title": "Login"})] {
        let answer = write(&github, &mcp, "tickets", with(ticket.clone(), fields));
        found(&answer, "#3 of acme/app was changed");
        assert!(answer.text.contains(EMPTY), "{}", answer.text);
    }
    assert_eq!(
        given(github.gh_received(), "issue edit", "--body"),
        [empty(), empty()]
    );

    let bitbucket = user();
    let mcp = on_bitbucket(&bitbucket);
    bitbucket.bkt_script(json!({"pulls": {"acme/app": [cloud_pull(OLD)]},
        "api": {"/repositories/acme/app/pullrequests/12": cloud_pull(OLD)}}));
    for fields in [json!({"body": ""}), json!({"body": "", "title": "Login"})] {
        let answer = write(&bitbucket, &mcp, "forge", forge_edit(fields));
        found(&answer, "Pull request #12 of acme/app was changed");
        assert!(answer.text.contains(EMPTY), "{}", answer.text);
    }
    assert_eq!(
        given(bitbucket.bkt_received(), "pr edit", "--description"),
        [empty(), empty()]
    );

    // A Jira work item: the document `acli` is given holds no words.
    let jira = user();
    let mcp = on_jira(&jira);
    jira.acli_script(json!({"items": {"ABC-7": work_item("ABC-7", "Sign in",
        "2026-01-05T09:00:00.000+0000")}}));
    let ticket = json!({"action": "edit", "ticket": "ABC-7"});
    for fields in [json!({"body": ""}), json!({"body": "", "title": "Login"})] {
        let answer = write(&jira, &mcp, "tickets", with(ticket.clone(), fields));
        found(&answer, "ABC-7 was changed.");
        assert!(answer.text.contains(EMPTY), "{}", answer.text);
    }
    let edits: Vec<Value> = jira
        .acli_received()
        .into_iter()
        .filter(|call| call["args"][2] == "edit")
        .collect();
    assert_eq!(edits.len(), 2, "{edits:?}");
    for edit in edits {
        assert_eq!(
            edit["files"][0]["adf"],
            json!({"type": "doc", "version": 1, "content": [{"type": "paragraph"}]}),
            "{edit}"
        );
    }
}

#[test]
fn the_card_says_that_the_description_is_emptied() {
    let user = user();
    let mcp = on_github(&user);
    github_issue(&user);

    let answer = mcp.call("forge", forge_edit(json!({"body": ""})));

    assert!(answer.text.starts_with("Waiting for"), "{}", answer.text);
    let card = card(&user);
    assert!(card.contains("It empties its description"), "{card}");
    assert!(!card.contains("Its body"), "{card}");
}

#[test]
fn the_answer_gives_back_the_description_it_emptied() {
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let was = format!("What it does, with {token}. {}", "long ".repeat(500));
    let github = user();
    let mcp = on_github(&github);
    github.gh_script(json!({"pulls": {"acme/app": {"app/login": pull(json!({"body": was}))}}}));
    let bitbucket = user();
    let on_bitbucket = on_bitbucket(&bitbucket);
    let mut page = cloud_pull(OLD);
    page["description"] = json!(was);
    bitbucket.bkt_script(json!({"pulls": {"acme/app": [page]},
        "api": {"/repositories/acme/app/pullrequests/12": page}}));

    for (user, mcp) in [(&github, &mcp), (&bitbucket, &on_bitbucket)] {
        let edit = forge_edit(json!({"title": "Login", "body": ""}));
        let answer = write(user, mcp, "forge", edit);
        let (_, given) = answer.text.split_once(EMPTY).expect(&answer.text);
        let start = " It was (its first 2,000 characters): What it does, with ";
        assert!(given.starts_with(start), "{given}");
        assert!(!answer.text.contains(&token), "{}", answer.text);
        let long = given.matches("long").count();
        assert!((300..400).contains(&long), "{long}: {given}");

        // One that is not emptied is not given back.
        let answer = write(user, mcp, "forge", forge_edit(json!({"title": "Login"})));
        assert!(!answer.text.contains(EMPTY), "{}", answer.text);
        assert!(!answer.text.contains("It was"), "{}", answer.text);
    }
}

#[test]
fn an_emptied_description_that_was_cut_is_read_back_as_asked() {
    let user = user();
    let mcp = on_github(&user);
    let edit = forge_edit(json!({"body": ""}));
    let held =
        |body: &str| json!({"pr edit": {"pulls": {"acme/app": {"app/login": {"body": body}}}}});

    gh_with_a_pull(&user, held(""));
    let answer = write(&user, &mcp, "forge", edit.clone());
    found(&answer, "Pull request #12 of acme/app was changed");

    gh_with_a_pull(&user, held("What it does"));
    let answer = write(&user, &mcp, "forge", edit);
    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("not as asked: its text"),
        "{}",
        answer.text
    );
}

#[test]
fn an_empty_title_is_refused_by_name() {
    let github = user();
    let mcp = on_github(&github);
    github_issue(&github);
    let jira = user();
    let on_jira = on_jira(&jira);
    let bitbucket = user();
    let on_bitbucket = on_bitbucket(&bitbucket);

    for fields in [
        json!({"title": ""}),
        json!({"title": "  ", "body": "What it does"}),
    ] {
        for (user, mcp, tool, args) in [
            (&github, &mcp, "forge", forge_edit(fields.clone())),
            (
                &bitbucket,
                &on_bitbucket,
                "forge",
                forge_edit(fields.clone()),
            ),
            (
                &github,
                &mcp,
                "tickets",
                with(json!({"action": "edit", "ticket": "#3"}), fields.clone()),
            ),
            (
                &jira,
                &on_jira,
                "tickets",
                with(json!({"action": "edit", "ticket": "ABC-7"}), fields.clone()),
            ),
        ] {
            let said = refused(user, mcp, tool, args);
            assert!(
                said.starts_with(&format!("refused: {tool} edit: title is given empty")),
                "{said}"
            );
        }
    }
    assert_eq!(count(github.gh_received(), "pr edit"), 0);
    assert_eq!(count(github.gh_received(), "issue edit"), 0);
}

#[test]
fn no_edit_drops_a_field_it_was_given() {
    let github = user();
    let mcp = on_github(&github);
    github.gh_script(json!({
        "issues": {"acme/app": {"3": issue(3, "Sign in", OLD)}},
        "milestones": {"acme/app": [{"number": 1, "title": "v1", "state": "open",
            "description": "First", "due_on": null, "open_issues": 1, "closed_issues": 0}]},
        "pulls": {"acme/app": {"app/login": pull(json!({}))}}}));
    let jira = user();
    let on_jira = on_jira(&jira);
    jira.call(
        "key.set",
        json!({"feature": "tracker:app", "secret": "never-shown", "account": "dev@example.com"}),
    )
    .unwrap();

    // Each beside a change that is right: given empty, or not a field of the edit.
    let forge = forge_edit(json!({"body": "What it does"}));
    let ticket = |key: &str| json!({"action": "edit", "ticket": key, "body": "What it does"});
    let milestone = json!({"action": "milestone_edit", "milestone": "v1", "description": "Next"});
    let worklog = json!({"action": "worklog_edit", "ticket": "ABC-7", "worklog": "13600",
        "duration": "1h"});
    for (user, mcp, tool, args, fields) in [
        (
            &github,
            &mcp,
            "forge",
            forge,
            json!({"title": "", "base": "", "labels_add": [], "labels_remove": [""],
                "reviewers_add": [], "reviewers_remove": [], "branch": "main", "state": "closed"}),
        ),
        (
            &github,
            &mcp,
            "tickets",
            ticket("#3"),
            json!({"title": "", "labels": [], "remove_labels": [" "], "assignees": [],
                "remove_assignees": [], "milestone": "", "parent": "", "fields": {},
                "assignee": null, "status": "Done", "state": "closed", "type": "Bug"}),
        ),
        (
            &jira,
            &on_jira,
            "tickets",
            ticket("ABC-7"),
            json!({"title": "", "labels": [], "assignee": "", "milestone": "", "parent": "",
                "fields": {}, "sprint": "", "status": "Done", "type": "Bug", "comment": "Hi"}),
        ),
        (
            &github,
            &mcp,
            "tickets",
            milestone,
            json!({"title": "", "due": "", "state": "", "labels": ["bug"]}),
        ),
        (
            &jira,
            &on_jira,
            "tickets",
            worklog,
            json!({"started": "", "comment": " "}),
        ),
    ] {
        for (key, value) in fields.as_object().unwrap() {
            let said = refused(user, mcp, tool, with(args.clone(), json!({key: value})));
            assert!(said.contains(key), "{tool} {args} with {key}: {said}");
        }
    }
    for write in ["pr edit", "issue edit"] {
        assert_eq!(count(github.gh_received(), write), 0, "{write}");
    }
    assert_eq!(count(jira.acli_received(), "jira workitem edit"), 0);

    // A milestone's description is emptied as a ticket's is.
    let answer = write(
        &github,
        &mcp,
        "tickets",
        json!({"action": "milestone_edit", "milestone": "v1", "description": ""}),
    );
    found(&answer, "was changed");
    assert!(answer.text.contains(EMPTY), "{}", answer.text);
    assert_eq!(
        given(
            github.gh_received(),
            "api repos/acme/app/milestones/1",
            "-f"
        ),
        [Some("description=".to_owned())]
    );
}

#[test]
fn the_edits_of_the_project_and_of_the_user_drop_no_field_either() {
    let user = user();
    let mcp = on_github(&user);
    user.call(
        "command.add",
        json!({"project": "app", "name": "ship", "description": "Ship it",
            "instructions": "Push."}),
    )
    .unwrap();
    user.call(
        "setup.add",
        json!({"project": "app", "step": {"run": "make"}}),
    )
    .unwrap();
    for (tool, args, key) in [
        (
            "commands",
            json!({"action": "edit", "name": "ship", "description": "Ship", "template": "open-prs"}),
            "template",
        ),
        (
            "setup",
            json!({"action": "edit", "number": 1, "step": {"run": "make all"}, "to": 2}),
            "to",
        ),
    ] {
        let said = refused(&user, &mcp, tool, args);
        assert!(said.contains(&format!("edit takes no {key}")), "{said}");
    }
}

//! A ticket's description read and edited a part at a time (#1836, `docs/tickets.md`, "A long
//! description"): `show` gives a long description's outline, one section whole (`section`) or the
//! passages that hold some words (`find`); `edit` adds at the end (`append`), replaces one quoted
//! passage (`replace` + `with`) or one section (`section` + `body`), on the tracker's own document:
//! Jira's ADF, compared node by node with what the fake `acli` was given, and GitHub's Markdown.
//! The trackers are the fake `acli` and `gh`; nothing reaches a site or anyone's sign-in.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

/// A project `app` of one repository on GitHub, its tracker `tracker`, and its ready workspace
/// `login`.
fn fixture(user: &User, tracker: Value) -> PathBuf {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.git(
        &folder,
        &["remote", "add", "origin", "git@github.com:acme/app.git"],
    );
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}],
            "tracker": tracker}),
    )
    .unwrap();
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login", "offline": true}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    folder
}

fn user() -> User {
    User::with_fake_agent().with_fake_gh().with_fake_acli()
}

/// A root started in the workspace: its MCP session.
fn root_in(user: &User) -> Mcp {
    let opened = user.received_requests("session/new").len();
    user.call(
        "agent.run",
        json!({"project": "app", "workspace": "login", "message": "hello"}),
    )
    .unwrap();
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

fn requests(user: &User) -> Vec<Value> {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .clone()
}

/// A read: answered at once, nothing held for the user.
fn read(user: &User, answer: Answer) -> String {
    assert!(!answer.error, "{}", answer.text);
    assert!(!answer.text.contains("Waiting for"), "{}", answer.text);
    assert!(requests(user).is_empty());
    answer.text
}

/// A call held for the user: its request's number.
fn held(answer: &Answer) -> u64 {
    assert!(!answer.error, "{}", answer.text);
    answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .map(|(number, _)| number.parse().unwrap())
        .unwrap_or_else(|| panic!("not held: {}", answer.text))
}

/// The user allows request `number`: the text the agent is handed for it.
fn allow(user: &User, number: u64) -> String {
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    let id = format!("approval-{number}");
    let deadline = Instant::now() + Duration::from_secs(15);
    while store(user).delivery(&id).unwrap().is_none() {
        assert!(Instant::now() < deadline, "the answer never came");
        std::thread::sleep(Duration::from_millis(50));
    }
    store(user).delivery(&id).unwrap().unwrap().body
}

/// A write: held, then allowed: what the agent is handed.
fn written(user: &User, mcp: &Mcp, args: Value) -> String {
    let number = held(&mcp.call("tickets", args));
    let done = allow(user, number);
    assert!(done.contains("and Flottille has now done it"), "{done}");
    done
}

/// A write refused before anything is asked of the user: what the agent is told.
fn refused_at_once(user: &User, mcp: &Mcp, args: Value) -> String {
    let answer = mcp.call("tickets", args.clone());
    assert!(answer.error, "{args}: {}", answer.text);
    assert!(answer.text.contains("refused"), "{}", answer.text);
    assert!(requests(user).is_empty(), "{args} was held");
    answer.text
}

/// Sentences of filler, numbered so that no two passages are alike: `count` of them.
fn filler(topic: &str, count: usize) -> String {
    (1..=count)
        .map(|n| format!("The {topic} note number {n} says what the form does on a slow network."))
        .collect::<Vec<_>>()
        .join(" ")
}

fn text(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

fn paragraph(content: Value) -> Value {
    json!({"type": "paragraph", "content": content})
}

fn heading(level: u64, title: &str) -> Value {
    json!({"type": "heading", "attrs": {"level": level}, "content": [text(title)]})
}

/// A long Jira description: sections Context, Setup, Steps and Notes, with nodes that a text
/// rendering would lose (an underline, an emoji, a link card, a node's own attributes).
fn long_document() -> Value {
    json!({"type": "doc", "version": 1, "content": [
        heading(1, "Context"),
        paragraph(json!([text(&filler("context", 60))])),
        heading(2, "Setup"),
        paragraph(json!([text("Install the tools first.")])),
        {"type": "bulletList", "content": [
            {"type": "listItem", "content": [paragraph(json!([text("a database")]))]},
            {"type": "listItem", "content": [paragraph(json!([text("a mail server")]))]}
        ]},
        heading(2, "Steps"),
        {"type": "paragraph", "attrs": {"localId": "p-7"}, "content": [
            text("Open the "),
            {"type": "text", "text": "settings", "marks": [{"type": "underline"}]},
            text(" page then save. "),
            {"type": "emoji", "attrs": {"shortName": ":tada:", "text": "🎉"}},
            text(" See "),
            {"type": "inlineCard", "attrs": {"url": "https://example.com/guide"}}
        ]},
        paragraph(json!([text(&filler("steps", 60))])),
        heading(2, "Notes"),
        paragraph(json!([text("The token rotates every day.")])),
        paragraph(json!([text("Clear the cache, then clear the cache again.")]))
    ]})
}

fn work_item(description: Value) -> Value {
    json!({
        "key": "ABC-1",
        "id": "10001",
        "self": "https://example.atlassian.net/rest/api/3/issue/10001",
        "fields": {
            "summary": "The login is slow",
            "status": {"name": "In Progress", "statusCategory": {"key": "indeterminate"}},
            "description": description,
            "comment": {"comments": [], "total": 0}
        }
    })
}

fn on_jira(user: &User) -> Mcp {
    fixture(
        user,
        json!({"kind": "jira", "site": "example.atlassian.net", "projects": ["ABC"]}),
    );
    user.acli_script(json!({"items": {"ABC-1": work_item(long_document())}}));
    root_in(user)
}

/// The Markdown body of a long GitHub issue, in the same sections.
fn long_body() -> String {
    format!(
        "# Context\n\n{}\n\n## Setup\n\nInstall the tools first.\n\n- a database\n- a mail \
         server\n\n## Steps\n\nOpen the <u>settings</u> page then save. :tada:\n\n```sh\n# not a \
         heading\nmake\n```\n\n{}\n\n## Notes\n\nThe token rotates every day.\n\nClear the cache, \
         then clear the cache again.\n",
        filler("context", 60),
        filler("steps", 60)
    )
}

fn on_github(user: &User) -> Mcp {
    fixture(user, json!({"kind": "github", "repository": "."}));
    user.gh_script(json!({"issues": {"acme/app": {"7": {
        "number": 7,
        "title": "The login is slow",
        "state": "OPEN",
        "body": long_body(),
        "url": "https://github.com/acme/app/issues/7",
        "comments": []
    }}}}));
    root_in(user)
}

/// The ADF documents the fake `acli` was given for a description, in order.
fn descriptions_sent(user: &User) -> Vec<Value> {
    user.acli_received()
        .iter()
        .flat_map(|call| call["files"].as_array().cloned().unwrap_or_default())
        .filter(|file| file["flag"] == "--description-file")
        .map(|file| {
            assert!(file["invalid"].is_null(), "{file}");
            file["adf"].clone()
        })
        .collect()
}

/// The bodies the fake `gh` was given by `issue edit`, in order.
fn bodies_sent(user: &User) -> Vec<String> {
    user.gh_received()
        .iter()
        .filter_map(|call| {
            let args: Vec<&str> = call["args"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .collect();
            if !args.starts_with(&["issue", "edit"]) {
                return None;
            }
            let at = args.iter().position(|arg| *arg == "--body")?;
            Some(args[at + 1].to_owned())
        })
        .collect()
}

fn content(document: &Value) -> Vec<Value> {
    document["content"].as_array().unwrap().clone()
}

#[test]
fn a_long_description_s_outline_is_given_and_one_section_read_whole() {
    for tracker in ["jira", "github"] {
        // An answer longer than the user's limit is cut, as it is for everyone.
        let user = user().with_cut_results();
        let (mcp, ticket) = match tracker {
            "jira" => (on_jira(&user), "ABC-1"),
            _ => (on_github(&user), "#7"),
        };

        let shown = read(
            &user,
            mcp.call("tickets", json!({"action": "show", "ticket": ticket})),
        );
        let outline = shown
            .find("Outline of the description")
            .unwrap_or_else(|| panic!("{tracker}: no outline: {shown}"));
        let after = &shown[outline..];
        for title in ["Context", "Setup", "Steps", "Notes"] {
            assert!(
                after.contains(&format!("{title} (")),
                "{tracker}: {title}: {after}"
            );
        }
        assert!(after.contains("characters)"), "{tracker}: {after}");
        assert!(after.contains("\"section\""), "{tracker}: {after}");
        assert!(
            !after.contains("not a heading ("),
            "{tracker}: a line of code is no heading: {after}"
        );

        let section = read(
            &user,
            mcp.call(
                "tickets",
                json!({"action": "show", "ticket": ticket, "section": "steps"}),
            ),
        );
        assert!(
            section.contains("The steps note number 60 says"),
            "{tracker}: the section is whole: {section}"
        );
        assert!(section.contains("page then save"), "{tracker}: {section}");
        assert!(
            !section.contains("context note") && !section.contains("token rotates"),
            "{tracker}: only that section: {section}"
        );

        let missing = mcp.call(
            "tickets",
            json!({"action": "show", "ticket": ticket, "section": "Deployment"}),
        );
        assert!(missing.error, "{tracker}: {}", missing.text);
        assert!(
            missing.text.contains("no section \"Deployment\"")
                && missing.text.contains("Context, Setup, Steps, Notes"),
            "{tracker}: {}",
            missing.text
        );
    }
}

#[test]
fn a_short_description_reads_as_before_with_no_outline() {
    let user = user().with_cut_results();
    fixture(
        &user,
        json!({"kind": "jira", "site": "example.atlassian.net", "projects": ["ABC"]}),
    );
    let short = json!({"type": "doc", "version": 1, "content": [
        heading(2, "Setup"), paragraph(json!([text("Install the tools first.")]))
    ]});
    user.acli_script(json!({"items": {"ABC-1": work_item(short)}}));
    let mcp = root_in(&user);

    let shown = read(
        &user,
        mcp.call("tickets", json!({"action": "show", "ticket": "ABC-1"})),
    );

    assert!(!shown.contains("Outline"), "{shown}");
    assert!(
        shown.contains("Description:\n## Setup\n\nInstall the tools first."),
        "{shown}"
    );
}

#[test]
fn a_passage_found_by_its_words_with_its_context() {
    for tracker in ["jira", "github"] {
        let user = user();
        let (mcp, ticket) = match tracker {
            "jira" => (on_jira(&user), "ABC-1"),
            _ => (on_github(&user), "#7"),
        };

        let found = read(
            &user,
            mcp.call(
                "tickets",
                json!({"action": "show", "ticket": ticket, "find": "TOKEN rotates"}),
            ),
        );
        assert!(
            found.contains("\"TOKEN rotates\" is found 1 time"),
            "{tracker}: {found}"
        );
        assert!(
            found.contains("The token rotates every day."),
            "{tracker}: {found}"
        );
        assert!(found.contains("in \"Notes\""), "{tracker}: {found}");
        // A little context around it, not the whole description.
        assert!(found.contains("Clear the cache"), "{tracker}: {found}");
        assert!(
            !found.contains("context note number 1 "),
            "{tracker}: {found}"
        );

        let twice = read(
            &user,
            mcp.call(
                "tickets",
                json!({"action": "show", "ticket": ticket, "find": "the cache"}),
            ),
        );
        assert!(twice.contains("is found 2 times"), "{tracker}: {twice}");

        let none = read(
            &user,
            mcp.call(
                "tickets",
                json!({"action": "show", "ticket": ticket, "find": "kubernetes"}),
            ),
        );
        assert!(
            none.contains("No passage of the description holds \"kubernetes\""),
            "{tracker}: {none}"
        );
    }
}

#[test]
fn append_adds_at_the_end_and_keeps_the_formatting_of_the_rest() {
    let user = user();
    let mcp = on_jira(&user);

    let done = written(
        &user,
        &mcp,
        json!({"action": "edit", "ticket": "ABC-1", "append": "A **new** line."}),
    );

    assert!(done.contains("ABC-1 was changed."), "{done}");
    let sent = descriptions_sent(&user);
    assert_eq!(sent.len(), 1, "{sent:?}");
    let (before, after) = (content(&long_document()), content(&sent[0]));
    assert_eq!(after.len(), before.len() + 1, "{}", sent[0]);
    for (at, node) in before.iter().enumerate() {
        assert_eq!(&after[at], node, "node {at} changed");
    }
    assert_eq!(
        after[before.len()],
        paragraph(json!([text("A "),
            {"type": "text", "text": "new", "marks": [{"type": "strong"}]}, text(" line.")]))
    );

    let user = self::user();
    let mcp = on_github(&user);
    written(
        &user,
        &mcp,
        json!({"action": "edit", "ticket": "#7", "append": "A **new** line."}),
    );
    assert_eq!(
        bodies_sent(&user),
        [format!("{}\n\nA **new** line.", long_body().trim_end())]
    );
}

#[test]
fn replace_changes_one_quoted_passage_and_one_found_twice_or_not_at_all_is_refused() {
    let user = user();
    let mcp = on_jira(&user);

    // Within one text: the rest of its paragraph keeps its marks, its emoji and its card.
    written(
        &user,
        &mcp,
        json!({"action": "edit", "ticket": "ABC-1", "replace": "page then save",
            "with": "page, then save"}),
    );
    // Across a block: that block is written again from its words, the others are untouched.
    written(
        &user,
        &mcp,
        json!({"action": "edit", "ticket": "ABC-1", "replace": "The token rotates every day.",
            "with": "The token rotates *every hour*."}),
    );

    let sent = descriptions_sent(&user);
    assert_eq!(sent.len(), 2, "{sent:?}");
    let before = content(&long_document());
    let first = content(&sent[0]);
    assert_eq!(first.len(), before.len());
    for (at, node) in before.iter().enumerate() {
        if at == 6 {
            let mut changed = node.clone();
            changed["content"][2]["text"] = json!(" page, then save. ");
            assert_eq!(first[at], changed);
        } else {
            assert_eq!(&first[at], node, "node {at} changed");
        }
    }
    let second = content(&sent[1]);
    assert_eq!(second.len(), before.len());
    for (at, node) in before.iter().enumerate() {
        if at == 9 {
            assert_eq!(
                second[at],
                paragraph(json!([text("The token rotates "),
                    {"type": "text", "text": "every hour", "marks": [{"type": "em"}]},
                    text(".")]))
            );
        } else {
            assert_eq!(&second[at], node, "node {at} changed");
        }
    }

    let twice = refused_at_once(
        &user,
        &mcp,
        json!({"action": "edit", "ticket": "ABC-1", "replace": "the cache", "with": "it"}),
    );
    assert!(twice.contains("found 2 times"), "{twice}");
    let nowhere = refused_at_once(
        &user,
        &mcp,
        json!({"action": "edit", "ticket": "ABC-1", "replace": "kubernetes", "with": "it"}),
    );
    assert!(nowhere.contains("not found"), "{nowhere}");
    assert_eq!(descriptions_sent(&user).len(), 2, "nothing more was sent");

    let user = self::user();
    let mcp = on_github(&user);
    written(
        &user,
        &mcp,
        json!({"action": "edit", "ticket": "#7", "replace": "every day", "with": "every hour"}),
    );
    assert_eq!(
        bodies_sent(&user),
        [long_body().replace("every day", "every hour")]
    );
    let twice = refused_at_once(
        &user,
        &mcp,
        json!({"action": "edit", "ticket": "#7", "replace": "the cache", "with": "it"}),
    );
    assert!(twice.contains("found 2 times"), "{twice}");
}

#[test]
fn a_section_replaced_by_its_heading_the_others_untouched() {
    let user = user();
    let mcp = on_jira(&user);

    written(
        &user,
        &mcp,
        json!({"action": "edit", "ticket": "ABC-1", "section": "Setup",
            "body": "Run `make` once."}),
    );

    let sent = descriptions_sent(&user);
    assert_eq!(sent.len(), 1, "{sent:?}");
    let before = content(&long_document());
    let after = content(&sent[0]);
    // The heading kept; its paragraph and list replaced by the one new paragraph.
    assert_eq!(after[..3], before[..3]);
    assert_eq!(
        after[3],
        paragraph(json!([text("Run "),
            {"type": "text", "text": "make", "marks": [{"type": "code"}]}, text(" once.")]))
    );
    assert_eq!(after[4..], before[5..]);

    let user = self::user();
    let mcp = on_github(&user);
    written(
        &user,
        &mcp,
        json!({"action": "edit", "ticket": "#7", "section": "Setup", "body": "Run `make` once."}),
    );
    assert_eq!(
        bodies_sent(&user),
        [long_body().replace(
            "## Setup\n\nInstall the tools first.\n\n- a database\n- a mail server\n\n",
            "## Setup\n\nRun `make` once.\n\n"
        )]
    );
}

#[test]
fn the_card_of_a_partial_edit_shows_only_the_part_changed() {
    let user = user();
    let mcp = on_jira(&user);

    held(&mcp.call(
        "tickets",
        json!({"action": "edit", "ticket": "ABC-1", "section": "Setup",
            "body": "Run `make` once."}),
    ));

    let says: Vec<String> = requests(&user)[0]["says"]
        .as_array()
        .unwrap()
        .iter()
        .map(|said| said.as_str().unwrap().to_owned())
        .collect();
    let card = says.join("\n");
    assert!(card.contains("only the section \"Setup\""), "{card}");
    assert!(
        card.contains("Before: Install the tools first.\n\n- a database\n- a mail server"),
        "{card}"
    );
    assert!(card.contains("After: Run `make` once."), "{card}");
    assert!(!card.contains("Its body"), "{card}");
    assert!(!card.contains("context note"), "only the part: {card}");
    assert!(
        descriptions_sent(&user).is_empty(),
        "sent before it was allowed"
    );
}

#[test]
fn a_partial_edit_takes_one_way_at_a_time() {
    let user = user();
    let mcp = on_jira(&user);

    for (args, said) in [
        (
            json!({"action": "edit", "ticket": "ABC-1", "append": "a", "body": "b"}),
            "one of",
        ),
        (
            json!({"action": "edit", "ticket": "ABC-1", "replace": "a"}),
            "with",
        ),
        (
            json!({"action": "edit", "ticket": "ABC-1", "with": "a"}),
            "replace",
        ),
        (
            json!({"action": "edit", "ticket": "ABC-1", "section": "Setup"}),
            "body",
        ),
    ] {
        let refused = refused_at_once(&user, &mcp, args.clone());
        assert!(refused.contains(said), "{args}: {refused}");
    }
}

/// A Jira project whose work item ABC-1 holds `description`.
fn on_jira_with(user: &User, description: Value) -> Mcp {
    fixture(
        user,
        json!({"kind": "jira", "site": "example.atlassian.net", "projects": ["ABC"]}),
    );
    user.acli_script(json!({"items": {"ABC-1": work_item(description)}}));
    root_in(user)
}

fn doc(content: Value) -> Value {
    json!({"type": "doc", "version": 1, "content": content})
}

fn cell(kind: &str, attrs: Value, content: Value) -> Value {
    json!({"type": kind, "attrs": attrs, "content": content})
}

#[test]
fn a_table_with_merged_cells_or_a_list_in_a_cell_is_not_written_again_from_its_words() {
    let user = user();
    let mcp = on_jira_with(
        &user,
        doc(json!([{"type": "table",
        "attrs": {"isNumberColumnEnabled": false, "layout": "default", "localId": "t-1"},
        "content": [
            {"type": "tableRow", "content": [
                cell("tableHeader", json!({}), json!([paragraph(json!([text("Name")]))])),
                cell("tableHeader", json!({}), json!([paragraph(json!([text("Notes")]))]))
            ]},
            {"type": "tableRow", "content": [
                cell("tableCell", json!({"colspan": 2}),
                    json!([paragraph(json!([text("Alpha merged")]))]))
            ]},
            {"type": "tableRow", "content": [
                cell("tableCell", json!({}), json!([paragraph(json!([text("Beta")]))])),
                cell("tableCell", json!({}), json!([{"type": "bulletList", "content": [
                    {"type": "listItem", "content": [paragraph(json!([text("one item")]))]}
                ]}]))
            ]}
        ]}])),
    );

    for passage in ["Alpha merged", "one item"] {
        let refused = refused_at_once(
            &user,
            &mcp,
            json!({"action": "edit", "ticket": "ABC-1", "replace": passage,
                "with": "**changed**"}),
        );
        assert!(refused.contains("writing it again would lose"), "{refused}");
    }
    assert!(descriptions_sent(&user).is_empty());
}

#[test]
fn a_passage_quoted_from_a_code_block_changes_the_code_block_not_the_same_words_elsewhere() {
    let user = user();
    let original = doc(json!([
        paragraph(json!([text("clear the *cache*")])),
        {"type": "codeBlock", "content": [text("clear the *cache*")]}
    ]));
    let mcp = on_jira_with(&user, original.clone());

    // The paragraph reads `clear the \*cache\*`: the words quoted as they are are the code's.
    written(
        &user,
        &mcp,
        json!({"action": "edit", "ticket": "ABC-1", "replace": "clear the *cache*",
            "with": "clear the store"}),
    );

    let sent = content(&descriptions_sent(&user)[0]);
    assert_eq!(
        sent[0], original["content"][0],
        "the paragraph is untouched"
    );
    assert_eq!(sent[1]["type"], "codeBlock");
    assert_eq!(sent[1]["content"][0]["text"], "clear the store");
}

#[test]
fn a_section_holding_what_a_read_does_not_show_is_not_replaced() {
    let panel = json!({"type": "panel", "attrs": {"panelType": "info"},
        "content": [paragraph(json!([text("Mind the gap.")]))]});
    let emoji = paragraph(json!([text("Done "),
        {"type": "emoji", "attrs": {"shortName": ":tada:", "text": "🎉"}}]));
    let inner = json!({"type": "panel", "attrs": {"panelType": "note"},
        "content": [heading(2, "Inner"), paragraph(json!([text("Inside.")]))]});
    for (held, said) in [(panel, "panel"), (emoji, "emoji"), (inner, "does not end")] {
        let user = user();
        let mcp = on_jira_with(
            &user,
            doc(json!([
                heading(2, "Setup"),
                held,
                heading(2, "Notes"),
                paragraph(json!([text("Kept.")]))
            ])),
        );
        let refused = refused_at_once(
            &user,
            &mcp,
            json!({"action": "edit", "ticket": "ABC-1", "section": "Setup", "body": "New."}),
        );
        assert!(refused.contains(said), "{said}: {refused}");
        assert!(descriptions_sent(&user).is_empty());
    }
}

/// The long document with the paragraph `at` (a single text) saying `words`.
fn long_document_with(at: usize, words: &str) -> Value {
    let mut changed = long_document();
    changed["content"][at] = paragraph(json!([text(words)]));
    changed
}

#[test]
fn a_part_changed_before_the_user_allows_it_is_not_written() {
    let user = user();
    let mcp = on_jira(&user);
    let number = held(&mcp.call(
        "tickets",
        json!({"action": "edit", "ticket": "ABC-1", "section": "Setup", "body": "New."}),
    ));

    // Someone changes the section on the site meanwhile.
    user.acli_script(json!({"items": {"ABC-1": work_item(
        long_document_with(3, "Install the tools last."))}}));
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    let again = user.asked_again(number);

    assert!(
        again["says"]
            .to_string()
            .contains("Install the tools last."),
        "{again}"
    );
    assert!(descriptions_sent(&user).is_empty(), "nothing was sent");
}

#[test]
fn the_rest_changed_before_the_user_allows_it_is_kept_in_what_is_sent() {
    let user = user();
    let mcp = on_jira(&user);
    let number = held(&mcp.call(
        "tickets",
        json!({"action": "edit", "ticket": "ABC-1", "section": "Setup", "body": "New."}),
    ));

    // Someone changes another section on the site meanwhile.
    let changed = long_document_with(9, "The token rotates every week.");
    user.acli_script(json!({"items": {"ABC-1": work_item(changed.clone())}}));
    let answer = allow(&user, number);

    assert!(answer.contains("has now done it"), "{answer}");
    let sent = content(&descriptions_sent(&user)[0]);
    let before = content(&changed);
    // Setup's two blocks are one now: Notes' paragraph is a block earlier.
    assert_eq!(sent[8], before[9], "the other edit is kept");
    assert_eq!(sent[3], paragraph(json!([text("New.")])));
}

#[test]
fn a_partial_edit_records_nothing_as_the_agent_s() {
    let posts = |user: &User, source: &str, repository: &str, key: &str| {
        store(user)
            .posts("app", source, repository, key)
            .unwrap()
            .len()
    };
    let user = user();
    let mcp = on_jira(&user);
    written(
        &user,
        &mcp,
        json!({"action": "edit", "ticket": "ABC-1", "append": "More."}),
    );
    assert_eq!(posts(&user, "jira", "", "ABC-1"), 0);
    // A whole description is the agent's, as before.
    written(
        &user,
        &mcp,
        json!({"action": "edit", "ticket": "ABC-1", "body": "All of it."}),
    );
    assert_eq!(posts(&user, "jira", "", "ABC-1"), 1);

    let user = self::user();
    let mcp = on_github(&user);
    written(
        &user,
        &mcp,
        json!({"action": "edit", "ticket": "#7", "section": "Setup", "body": "New."}),
    );
    assert_eq!(posts(&user, "github", ".", "7"), 0);
}

#[test]
fn a_jira_description_held_as_plain_text_is_not_edited_a_part_at_a_time() {
    let user = user();
    let mcp = on_jira_with(&user, json!("Plain words.\n\nMore plain words."));

    let refused = refused_at_once(
        &user,
        &mcp,
        json!({"action": "edit", "ticket": "ABC-1", "append": "Added."}),
    );

    assert!(refused.contains("plain text"), "{refused}");
    assert!(refused.contains("body"), "{refused}");
}

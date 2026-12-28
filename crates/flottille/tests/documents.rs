//! The scenarios of the documents (`docs/documents.md`): a bot or a session hands its user a
//! Markdown text, both write it, and nothing either wrote is lost; the agent reads the user's
//! corrections once; it stays when its session closes and through a compaction; the user reads,
//! compares, restores, exports and removes it with `flottille document`. The agents are fake ACP
//! agents (`crates/flottille-fake-agent`), in throwaway repositories and temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// A value of the daemon's environment, which every text kept is masked of.
const SECRET: &str = "s3cr3t-document-value-8261";

const PLAN: &str = "# Plan\n\nWe build it on Monday.\n\nWe ship it on Friday.\n";

fn told(text: &str) -> Value {
    json!({"mcp": {"tool": "tell", "arguments": {"text": text}}})
}

/// A user with a project `app`; their bot answers with `tell`, and `FULL` takes its context past
/// the size that compacts it.
fn user() -> User {
    let user = User::with_fake_agent()
        .with_env("DOCUMENT_SECRET", SECRET)
        .with_env("FLOTTILLE_BOT_BACK_MS", "500");
    user.fake_script(json!({"turns": [
        {"when": "<checkpoint>", "do": [{"say": "Picking up."},
            {"usage": {"used": 25_000, "size": 200_000}}]},
        {"when": "Before Flottille compacts your conversation", "do": [
            {"say": "## Goal\nAnswer the user.\n## Next\nWait for their next message."}]},
        {"when": "FULL", "do": [told("Working."), {"say": "A long piece of work."},
            {"usage": {"used": 150_000, "size": 200_000}}]},
        {"when": "HOLD", "do": [{"hold": "release"}, told("Held."), {"say": "Answered."}]},
        {"when": "Start here.", "do": [{"say": "Started."}]},
        {"when": "[flottille:user]", "do": [told("Yes."), {"say": "Answered."}]}
    ]}));
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn turns(user: &User, agent: &str) -> usize {
    user.call("agent.show", json!({"agent": agent})).unwrap()["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "agent.turn_ended")
        .count()
}

fn send(user: &User, bot: &str, message: &str) {
    let before = turns(user, bot);
    user.call("bot.send", json!({"bot": bot, "message": message}))
        .unwrap();
    eventually("the bot's answer", || turns(user, bot) > before);
}

/// A bot named Ada that answered a first message: its id and its MCP session.
fn bot(user: &User) -> (String, Mcp) {
    let id = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "role": ""}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let opened = user.received_requests("session/new").len();
    send(user, &id, "hello");
    let (url, authorization) = server_of(user, opened);
    (id, Mcp::initialize(&url, &authorization))
}

/// A session of `app`, its first turn ended: its id and its MCP session.
fn session(user: &User) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let id = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "Start here."}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("its first turn", || turns(user, &id) > 0);
    (id, Mcp::initialize(&url, &authorization))
}

fn done(mcp: &Mcp, arguments: Value) -> String {
    let answer = mcp.call("document", arguments);
    assert!(!answer.error, "{}", answer.text);
    answer.text
}

fn refused(mcp: &Mcp, arguments: Value) -> String {
    let answer = mcp.call("document", arguments);
    assert!(answer.error, "not refused: {}", answer.text);
    assert!(answer.text.starts_with("refused: "), "{}", answer.text);
    answer.text
}

/// Hands `text` as "Plan": the document's id.
fn handed(user: &User, mcp: &Mcp, text: &str) -> String {
    done(
        mcp,
        json!({"action": "hand", "title": "Plan", "kind": "plan", "text": text}),
    );
    let listed = user.call("document.list", json!({})).unwrap();
    listed["documents"][0]["id"].as_str().unwrap().to_owned()
}

fn change(mcp: &Mcp, id: &str, text: &str, changed: &str) -> String {
    done(
        mcp,
        json!({"action": "change", "document": id, "text": text, "changed": changed}),
    )
}

fn show(user: &User, id: &str) -> Value {
    user.call("document.show", json!({"document": id})).unwrap()
}

fn correct(user: &User, id: &str, text: &str) -> Value {
    user.call("document.edit", json!({"document": id, "text": text}))
        .unwrap()
}

fn history(user: &User, id: &str) -> Vec<(u64, String, String)> {
    user.call("document.history", json!({"document": id}))
        .unwrap()["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|version| {
            let text = |key: &str| version[key].as_str().unwrap().to_owned();
            (
                version["number"].as_u64().unwrap(),
                text("by"),
                text("said"),
            )
        })
        .collect()
}

fn of(number: u64, by: &str, said: &str) -> (u64, String, String) {
    (number, by.to_owned(), said.to_owned())
}

fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .map(|prompt| prompt["params"]["prompt"].to_string())
        .collect()
}

/// The files of the project as they are, git's own left out, which a read of its state refreshes.
fn project_files(user: &User) -> Vec<String> {
    let mut files = common::snapshot(&user.path("work"));
    files.retain(|file| !file.contains("/.git"));
    files
}

/// What `flottille <args>` prints, and whether it succeeded.
fn run(user: &User, args: &[&str]) -> (bool, String) {
    let output = user.run(args);
    let said = [output.stdout, output.stderr].concat();
    (output.status.success(), String::from_utf8(said).unwrap())
}

#[test]
fn a_correction_survives_the_next_version() {
    let user = user();
    let (bot, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);

    // Two corrections between two versions of the bot's are one version.
    correct(&user, &id, &PLAN.replace("on Friday", "on Tuesday"));
    correct(&user, &id, &PLAN.replace("on Friday", "on Thursday"));
    let said = change(
        &mcp,
        &id,
        &PLAN.replace("on Monday", "on Wednesday"),
        "The new start",
    );

    assert!(said.contains("version 3"), "{said}");
    assert!(said.contains("The user corrected it"), "{said}");
    let shown = show(&user, &id);
    assert_eq!(
        shown["text"],
        "# Plan\n\nWe build it on Wednesday.\n\nWe ship it on Thursday.\n"
    );
    assert_eq!(shown["choices"], json!([]));
    assert_eq!(
        history(&user, &id),
        [
            of(1, "agent", "First version"),
            of(2, "user", "1 changed"),
            of(3, "agent", "The new start"),
        ]
    );
    // One passage of its own text, the user's correction left as it is.
    done(
        &mcp,
        json!({"action": "change", "document": id, "passage": "# Plan", "with": "# The plan",
            "changed": "The title"}),
    );
    assert_eq!(
        show(&user, &id)["text"],
        "# The plan\n\nWe build it on Wednesday.\n\nWe ship it on Thursday.\n"
    );
    // Its conversation says each version it handed.
    let events = user.call("agent.show", json!({"agent": bot})).unwrap()["events"].clone();
    let versions: Vec<&Value> = events
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "agent.document_handed")
        .map(|event| &event["data"]["version"])
        .collect();
    assert_eq!(versions, [&json!(1), &json!(3), &json!(4)]);
}

#[test]
fn a_version_says_what_the_document_is_about_and_where_each_change_is() {
    let user = user();
    let (bot, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);
    let next = "# Plan\n\nWe build it on **Tuesday**.\n\nWe test it.\n";
    change(&mcp, &id, next, "Tuesday, and no date");

    let events = user.call("agent.show", json!({"agent": bot})).unwrap()["events"].clone();
    let lines: Vec<&Value> = events
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "agent.document_handed")
        .map(|event| &event["data"]["line"])
        .collect();
    let said = [
        json!("We build it on Monday."),
        json!("We build it on Tuesday."),
    ];
    assert_eq!(lines, [&said[0], &said[1]]);

    let compared = user
        .call("document.compare", json!({"document": id}))
        .unwrap();
    let places: Vec<(u64, u64)> = compared["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|change| {
            let of = |key: &str| change[key].as_u64().unwrap();
            assert_eq!(of("passages") == 0, change["after"].is_null(), "{change}");
            (of("at"), of("passages"))
        })
        .collect();
    assert_eq!(places[0], (1, 1), "{compared}");
}

#[test]
fn both_wrote_the_same_passage_nothing_is_lost() {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);
    let mine = PLAN.replace("on Friday", "once it is tested");
    let its = PLAN.replace("on Friday", "on Saturday");

    correct(&user, &id, &mine);
    let said = change(&mcp, &id, &its, "A later date");

    assert!(said.contains("1 passage you both wrote"), "{said}");
    let shown = show(&user, &id);
    assert_eq!(shown["text"], mine.as_str());
    assert_eq!(shown["given"], its.as_str(), "what the bot wrote is kept");
    let choice = &shown["choices"][0];
    assert_eq!(choice["mine"], "We ship it once it is tested.");
    assert_eq!(choice["other"], "We ship it on Saturday.");

    // Still to choose after another version that says the same there.
    change(
        &mcp,
        &id,
        &its.replace("on Monday", "on Sunday"),
        "The start",
    );
    let shown = show(&user, &id);
    assert_eq!(shown["choices"].as_array().unwrap().len(), 1, "{shown}");

    // The user takes the bot's: a version of theirs, and the words they had are in the one before.
    let taken = user
        .call(
            "document.choose",
            json!({"document": id, "choice": shown["choices"][0]["id"], "take": true}),
        )
        .unwrap();
    assert_eq!(taken["document"]["choices"], 0);
    assert_eq!(
        show(&user, &id)["text"],
        "# Plan\n\nWe build it on Sunday.\n\nWe ship it on Saturday.\n"
    );
    let before = user
        .call("document.show", json!({"document": id, "version": 2}))
        .unwrap();
    assert_eq!(before["text"], mine.as_str());
}

#[test]
fn a_deleted_passage_that_changed_is_shown() {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);

    correct(&user, &id, "# Plan\n\nWe build it on Monday.\n");
    change(
        &mcp,
        &id,
        &PLAN.replace("on Friday", "on Saturday"),
        "A later date",
    );

    let shown = show(&user, &id);
    assert_eq!(shown["text"], "# Plan\n\nWe build it on Monday.\n");
    assert_eq!(shown["choices"][0]["mine"], Value::Null);
    assert_eq!(shown["choices"][0]["other"], "We ship it on Saturday.");
    let (ok, said) = run(&user, &["document", "show", &id]);
    assert!(ok && said.contains("We ship it on Saturday."), "{said}");
    // Kept as the user left it, it is settled.
    let (ok, said) = run(&user, &["document", "edit", &id, "--keep", "1"]);
    assert!(ok, "{said}");
    let shown = show(&user, &id);
    assert_eq!(shown["choices"], json!([]));
    assert_eq!(shown["text"], "# Plan\n\nWe build it on Monday.\n");
}

#[test]
fn a_document_stays_when_its_session_closes() {
    let user = user();
    let (session, mcp) = session(&user);
    let id = handed(&user, &mcp, PLAN);
    let listed = user.call("document.list", json!({})).unwrap();
    assert_eq!(listed["documents"][0]["closed"], false);

    user.call("agent.stop", json!({"agent": session})).unwrap();
    eventually("its end", || {
        user.call("agent.show", json!({"agent": session})).unwrap()["agent"]["state"] == "ended"
    });

    let listed = user
        .call("document.list", json!({"project": "app"}))
        .unwrap();
    assert_eq!(listed["documents"][0]["id"], id.as_str());
    assert_eq!(listed["documents"][0]["closed"], true);
    assert_eq!(
        listed["documents"][0]["line"].as_str(),
        flottille_core::document::reading::line(PLAN).as_deref()
    );
    // The user still corrects it, and only they remove it.
    correct(&user, &id, "# Plan\n\nWe wait.\n");
    assert_eq!(show(&user, &id)["text"], "# Plan\n\nWe wait.\n");
    let (ok, said) = run(&user, &["document", "remove", &id]);
    assert!(ok, "{said}");
    let listed = user.call("document.list", json!({})).unwrap();
    assert_eq!(listed["documents"], json!([]));
}

#[test]
fn a_list_longer_than_one_answer_is_read_whole_the_last_changed_first() {
    let user = user();
    let (_, mcp) = session(&user);
    let first = handed(&user, &mcp, PLAN);
    // 200 more made before it, of 10,000 characters each: twice what one answer holds.
    let mut db = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let writing = db.transaction().unwrap();
    for n in 1..=200 {
        writing
            .execute(
                "INSERT INTO documents (id, agent, project, title, kind, known, created_at) \
                 SELECT ?1, agent, project, ?2, kind, known, created_at - ?3 FROM documents \
                 WHERE id = ?4",
                rusqlite::params![format!("d{n:03}"), "x".repeat(10_000), n, first],
            )
            .unwrap();
        writing
            .execute(
                "INSERT INTO document_versions SELECT ?1, number, writer, said, text, given, \
                 at - ?2 FROM document_versions WHERE document = ?3",
                rusqlite::params![format!("d{n:03}"), n, first],
            )
            .unwrap();
    }
    writing.commit().unwrap();

    let page = user.call("document.list", json!({})).unwrap();
    assert_eq!(page["more"], true);
    assert!(page["documents"].as_array().unwrap().len() < 201);
    let (ok, said) = run(&user, &["document", "list", "--json"]);
    assert!(ok, "{said}");
    let listed: Value = serde_json::from_str(&said).unwrap();
    assert_eq!(listed["more"], false);
    let ids: Vec<&str> = listed["documents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|document| document["id"].as_str().unwrap())
        .collect();
    let made: Vec<String> = (1..=200).map(|n| format!("d{n:03}")).collect();
    assert_eq!(ids[0], first);
    assert_eq!(ids[1..], made);
}

#[test]
fn the_corrections_are_read_once() {
    let user = user();
    let (bot, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);
    correct(&user, &id, &PLAN.replace("on Friday", "on Thursday"));

    send(&user, &bot, "What do you think?");
    let first = prompts(&user).pop().unwrap();
    assert!(first.contains("What do you think?"), "{first}");
    assert!(first.contains("[flottille:document-corrected]"), "{first}");
    assert!(first.contains("was: We ship it on Friday."), "{first}");
    assert!(first.contains("now: We ship it on Thursday."), "{first}");
    assert!(!first.contains("We build it on Monday."), "{first}");

    send(&user, &bot, "And now?");
    let second = prompts(&user).pop().unwrap();
    assert!(second.contains("And now?"), "{second}");
    assert!(!second.contains("document-corrected"), "{second}");

    // Another correction is told alone.
    let corrected = PLAN
        .replace("on Friday", "on Thursday")
        .replace("# Plan", "# Our plan");
    correct(&user, &id, &corrected);
    send(&user, &bot, "Look again.");
    let third = prompts(&user).pop().unwrap();
    assert!(third.contains("now: # Our plan"), "{third}");
    assert!(!third.contains("Thursday"), "{third}");
}

#[test]
fn an_export_writes_only_where_the_user_said() {
    let user = user();
    let (_, mcp) = session(&user);
    let before = project_files(&user);
    let id = handed(&user, &mcp, PLAN);
    correct(&user, &id, "# Plan\n\nWe wait.\n");
    assert_eq!(project_files(&user), before);

    let to = user.path("out.md");
    let named = to.to_str().unwrap();
    let (ok, said) = run(&user, &["document", "export", &id, "--to", named]);
    assert!(ok, "{said}");
    assert_eq!(
        std::fs::read_to_string(&to).unwrap(),
        "# Plan\n\nWe wait.\n"
    );
    assert_eq!(project_files(&user), before);

    // A file that is there stays, unless the user says so.
    let first = [
        "document",
        "export",
        id.as_str(),
        "--to",
        named,
        "--version",
        "1",
    ];
    let (ok, said) = run(&user, &first);
    assert!(!ok && said.contains("--force"), "{said}");
    assert_eq!(
        std::fs::read_to_string(&to).unwrap(),
        "# Plan\n\nWe wait.\n"
    );
    let (ok, said) = run(&user, &[&first[..], &["--force"]].concat());
    assert!(ok, "{said}");
    assert_eq!(std::fs::read_to_string(&to).unwrap(), PLAN);
}

#[test]
fn a_correction_written_from_an_older_text_is_merged() {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);
    change(
        &mcp,
        &id,
        &PLAN.replace("on Monday", "on Sunday"),
        "The start",
    );

    // Written from the first version, while the bot made the second.
    let file = user.path("mine.md");
    std::fs::write(&file, PLAN.replace("on Friday", "on Thursday")).unwrap();
    let file = file.to_str().unwrap();
    let args = [
        "document",
        "edit",
        id.as_str(),
        "--file",
        file,
        "--since",
        "1",
    ];
    let (ok, said) = run(&user, &args);

    assert!(ok, "{said}");
    assert_eq!(
        show(&user, &id)["text"],
        "# Plan\n\nWe build it on Sunday.\n\nWe ship it on Thursday.\n"
    );
}

#[test]
fn versions_are_compared_and_one_is_restored() {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);
    correct(&user, &id, &PLAN.replace("on Friday", "on Thursday"));

    let (ok, said) = run(&user, &["document", "compare", &id]);
    assert!(ok, "{said}");
    assert!(said.contains("- We ship it on Friday."), "{said}");
    assert!(said.contains("+ We ship it on Thursday."), "{said}");
    assert!(!said.contains("Monday"), "{said}");

    let (ok, said) = run(&user, &["document", "restore", &id, "1"]);
    assert!(ok, "{said}");
    assert_eq!(show(&user, &id)["text"], PLAN);
    assert_eq!(
        history(&user, &id),
        [
            of(1, "agent", "First version"),
            of(2, "user", "1 changed"),
            of(3, "user", "Restored version 1"),
        ]
    );
    let (ok, said) = run(&user, &["document", "history", &id]);
    assert!(ok && said.contains("Restored version 1"), "{said}");
    let (ok, said) = run(&user, &["document", "list"]);
    assert!(ok && said.contains("Plan (plan, from Ada)"), "{said}");
}

#[test]
fn a_document_is_its_authors_alone_among_the_agents() {
    let user = user();
    let (_, ada) = bot(&user);
    let id = handed(&user, &ada, PLAN);
    let (_, other) = session(&user);

    for action in [
        json!({"action": "read", "document": id}),
        json!({"action": "change", "document": id, "text": "Mine.", "changed": "All"}),
    ] {
        let said = refused(&other, action);
        assert!(said.contains("you have no document"), "{said}");
    }
    assert_eq!(
        done(&other, json!({"action": "list"})),
        "You handed no document."
    );
    assert!(done(&ada, json!({"action": "list"})).contains("Plan"));
    // It reads its own with what the user made of it.
    correct(&user, &id, &PLAN.replace("on Friday", "on Thursday"));
    let read = done(&ada, json!({"action": "read", "document": id}));
    assert!(read.contains("We ship it on Thursday."), "{read}");
    assert!(read.contains("was: We ship it on Friday."), "{read}");
}

#[test]
fn a_change_that_cannot_be_made_is_refused_and_leaves_the_document() {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, "Same.\n\nSame.\n");

    for (arguments, why) in [
        (json!({"action": "hand", "title": "Plan"}), "whole text"),
        (
            json!({"action": "hand", "title": "Plan", "text": " "}),
            "has a text",
        ),
        (
            json!({"action": "change", "document": id, "text": "Other."}),
            "in one line",
        ),
        (
            json!({"action": "change", "document": id, "passage": "Same.", "with": "Other.",
                "changed": "One"}),
            "2 times",
        ),
        (
            json!({"action": "change", "document": id, "passage": "Not there.", "with": "x",
                "changed": "One"}),
            "does not hold",
        ),
        (
            json!({"action": "change", "document": id, "text": "Same.\n\nSame.",
                "changed": "Nothing"}),
            "nothing changes",
        ),
        (
            json!({"action": "change", "document": id, "text": "a".repeat(100_001),
                "changed": "Long"}),
            "100000 at most",
        ),
    ] {
        let said = refused(&mcp, arguments);
        assert!(said.contains(why), "{why}: {said}");
    }
    assert_eq!(history(&user, &id).len(), 1);
}

#[test]
fn a_secret_is_masked_in_what_either_writes() {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, &format!("The key is {SECRET}.\n"));
    assert_eq!(show(&user, &id)["text"], "The key is [masked].\n");

    correct(&user, &id, &format!("Mine is {SECRET} too.\n"));
    assert_eq!(show(&user, &id)["text"], "Mine is [masked] too.\n");
}

#[test]
fn a_secret_that_a_passage_completes_is_masked() {
    let user = user();
    let (_, mcp) = bot(&user);
    let (start, end) = SECRET.split_at(14);
    let id = handed(&user, &mcp, &format!("The key is {start}HERE.\n"));

    done(
        &mcp,
        json!({"action": "change", "document": id, "passage": "HERE", "with": end,
            "changed": "The key"}),
    );

    let shown = show(&user, &id);
    assert_eq!(shown["text"], "The key is [masked].\n");
    assert!(!shown.to_string().contains(SECRET), "{shown}");
}

#[test]
fn after_its_compaction_a_bot_has_the_list_of_its_documents() {
    let user = user();
    let (bot, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);

    user.call("bot.send", json!({"bot": bot, "message": "FULL"}))
        .unwrap();
    eventually("the compaction", || {
        prompts(&user)
            .iter()
            .any(|prompt| prompt.contains("<checkpoint>"))
    });

    let opened = prompts(&user)
        .into_iter()
        .find(|prompt| prompt.contains("<checkpoint>"))
        .unwrap();
    assert!(opened.contains("<documents>"), "{opened}");
    assert!(opened.contains(&id), "{opened}");
}

#[test]
fn the_agent_rewrites_what_the_user_corrected_when_it_quotes_it() {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);
    let mine = "# Plan\n\nWe build it on Tuesday.\n\nWe ship it on Thursday.\n\nThen we rest.\n";
    correct(&user, &id, mine);

    // The text it had, sent whole, writes over nothing: it is told how to go on.
    let said = refused(
        &mcp,
        json!({"action": "change", "document": id, "text": PLAN, "changed": "As before"}),
    );
    assert!(said.contains("quote them as passage"), "{said}");

    // "Rewrite the date I corrected", "remove the line I added".
    let quote = |passage: &str, with: &str| {
        done(
            &mcp,
            json!({"action": "change", "document": id, "passage": passage, "with": with,
                "changed": "As you asked"}),
        )
    };
    quote("We ship it on Thursday.", "It ships on Thursday, tested.");
    quote("\n\nThen we rest.", "");
    assert_eq!(
        show(&user, &id)["text"],
        "# Plan\n\nWe build it on Tuesday.\n\nIt ships on Thursday, tested.\n"
    );
    assert_eq!(show(&user, &id)["choices"], json!([]));

    // What it did not quote is still the user's, against a text written from memory.
    change(
        &mcp,
        &id,
        "# The plan\n\nWe build it on Monday.\n\nIt ships on Thursday, tested.\n",
        "The title",
    );
    assert_eq!(
        show(&user, &id)["text"],
        "# The plan\n\nWe build it on Tuesday.\n\nIt ships on Thursday, tested.\n"
    );
}

#[test]
fn the_agent_is_told_when_the_passage_it_quotes_was_written_over() {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);
    correct(&user, &id, &PLAN.replace("on Friday", "on Thursday"));

    let said = done(
        &mcp,
        json!({"action": "change", "document": id, "passage": "We ship it on Friday.",
            "with": "We ship it on Sunday.", "changed": "The date"}),
    );

    assert!(said.contains("no longer in it"), "{said}");
    assert!(said.contains("1 passage you both wrote"), "{said}");
    assert_eq!(
        show(&user, &id)["choices"][0]["other"],
        "We ship it on Sunday."
    );
}

#[test]
fn an_edit_from_a_file_starts_a_version() {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);
    let mine = PLAN.replace("on Friday", "on Thursday");
    correct(&user, &id, &mine);
    let file = user.path("mine.md");
    std::fs::write(&file, PLAN.replace("on Friday", "in May")).unwrap();
    let args = [
        "document",
        "edit",
        id.as_str(),
        "--file",
        file.to_str().unwrap(),
    ];

    let (ok, said) = run(&user, &[&args[..], &["--since", "2"]].concat());

    assert!(ok, "{said}");
    assert_eq!(history(&user, &id).len(), 3);
    let before = user
        .call("document.show", json!({"document": id, "version": 2}))
        .unwrap();
    assert_eq!(before["text"], mine.as_str());
}

#[test]
fn an_edit_from_a_file_asks_for_the_version_it_was_written_from() {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);
    let (_, said) = run(&user, &["document", "show", &id]);
    assert!(said.contains("--since 1"), "{said}");
    let file = user.path("mine.md");
    std::fs::write(&file, format!("{PLAN}\nThe key is {SECRET}.\n")).unwrap();
    let args = [
        "document",
        "edit",
        id.as_str(),
        "--file",
        file.to_str().unwrap(),
    ];

    let (ok, said) = run(&user, &args);
    assert!(!ok && said.contains("--since 1"), "{said}");
    assert_eq!(show(&user, &id)["text"], PLAN);

    let (ok, said) = run(&user, &[&args[..], &["--since", "1"]].concat());
    assert!(ok, "{said}");
    assert!(said.contains("was masked"), "{said}");
    assert_eq!(
        show(&user, &id)["text"],
        format!("{PLAN}\nThe key is [masked].\n")
    );
}

#[test]
fn the_users_own_words_are_never_written_over() {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);
    let mine = PLAN.replace("on Friday", "on Thursday");
    correct(&user, &id, &mine);
    // Dropping most of it is a version of its own: what they wrote is in the one before.
    correct(&user, &id, "# Plan\n");
    assert_eq!(history(&user, &id).len(), 3);
    let before = user
        .call("document.show", json!({"document": id, "version": 2}))
        .unwrap();
    assert_eq!(before["text"], mine.as_str());

    // So is taking the agent's words, after a correction as after a version of the agent's.
    let id = handed(&user, &mcp, PLAN);
    correct(&user, &id, &mine);
    change(
        &mcp,
        &id,
        &PLAN.replace("on Friday", "on Saturday"),
        "The date",
    );
    let corrected = mine.replace("on Monday", "on Sunday");
    correct(&user, &id, &corrected);
    let (ok, said) = run(&user, &["document", "edit", &id, "--take", "1"]);
    assert!(ok, "{said}");
    assert_eq!(history(&user, &id).len(), 5);
    let before = user
        .call("document.show", json!({"document": id, "version": 4}))
        .unwrap();
    assert_eq!(before["text"], corrected.as_str());
}

#[test]
fn a_text_both_made_too_long_is_said_and_the_correction_kept() {
    let user = user();
    let (_, mcp) = bot(&user);
    let long = format!("{}\n", "word ".repeat(19_990).trim_end());
    let id = handed(&user, &mcp, &long);
    let mine = format!("{long}\n{}\n", "A sentence of mine.".repeat(5));

    let edited = correct(&user, &id, &mine);
    assert_eq!(edited["changed"], true);
    let over = edited["over"].as_str().unwrap();
    assert!(over.contains("100000 at most"), "{over}");
    assert_eq!(show(&user, &id)["text"], mine.as_str());

    let said = change(&mcp, &id, &format!("More.\n\n{long}"), "One more");
    assert!(said.contains("shorten yours"), "{said}");
}

/// Kills the last process the fake agent started, and waits until the daemon saw it die.
fn killed(user: &User) {
    let pid = user
        .received()
        .iter()
        .rev()
        .find(|record| record["started"] == true)
        .and_then(|record| record["pid"].as_i64())
        .unwrap();
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    let process = std::path::PathBuf::from(format!("/proc/{pid}"));
    eventually("the end of the process", || !process.exists());
}

#[test]
fn the_corrections_are_read_after_a_process_that_died() {
    let user = user();
    let (bot, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);
    correct(&user, &id, &PLAN.replace("on Friday", "on Thursday"));

    // It dies before the message, then in the turn that tells it: it is told, and told again.
    killed(&user);
    user.call("bot.send", json!({"bot": bot, "message": "HOLD"}))
        .unwrap();
    let told = || -> usize {
        prompts(&user)
            .iter()
            .filter(|prompt| prompt.contains("now: We ship it on Thursday."))
            .count()
    };
    eventually("the corrections", || told() == 1);
    killed(&user);
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    eventually("the corrections again", || told() == 2);
}

#[test]
fn the_corrections_are_read_after_a_compaction() {
    let user = user();
    let (bot, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);
    user.call("bot.send", json!({"bot": bot, "message": "FULL"}))
        .unwrap();
    eventually("the compaction", || {
        prompts(&user)
            .iter()
            .any(|prompt| prompt.contains("<checkpoint>"))
    });
    correct(&user, &id, &PLAN.replace("on Friday", "on Thursday"));

    user.call("bot.send", json!({"bot": bot, "message": "And now?"}))
        .unwrap();

    let told = |prompt: &String| prompt.contains("now: We ship it on Thursday.");
    eventually("the corrections", || prompts(&user).iter().any(told));
    let prompt = prompts(&user).into_iter().find(told).unwrap();
    assert!(prompt.contains("And now?"), "{prompt}");
}

#[test]
fn the_agent_writes_while_the_user_does_and_both_are_kept() {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, "The user is at 0.\n\nThe agent is at 0.\n");
    let rounds = 12;

    std::thread::scope(|scope| {
        scope.spawn(|| {
            for round in 1..=rounds {
                // As the window does: from the text it shows.
                let from = show(&user, &id)["text"].as_str().unwrap().to_owned();
                let rest = from.split_once("\n\n").unwrap().1;
                let text = format!("The user is at {round}.\n\n{rest}");
                user.call(
                    "document.edit",
                    json!({"document": id, "text": text, "from": from}),
                )
                .unwrap();
            }
        });
        for round in 1..=rounds {
            change(
                &mcp,
                &id,
                &format!("The user is at 0.\n\nThe agent is at {round}.\n"),
                &format!("Round {round}"),
            );
        }
    });

    let shown = show(&user, &id);
    assert_eq!(
        shown["text"],
        format!("The user is at {rounds}.\n\nThe agent is at {rounds}.\n")
    );
    assert_eq!(shown["choices"], json!([]));
    let versions = history(&user, &id);
    let by_agent = versions.iter().filter(|(_, by, _)| by == "agent").count();
    assert_eq!(by_agent, rounds + 1, "{versions:?}");
}

#[test]
fn a_change_whose_client_was_told_it_did_not_answer_is_not_made_afterwards() {
    let user = user();
    let held = user.path("held-document");
    let user = user
        .with_env("FLOTTILLE_TEST_HELD_DOCUMENT_FILE", held.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_SYSTEM_WAIT_MS", "2000");
    assert!(user.run(&["daemon", "stop"]).status.success());
    let (_, mcp) = bot(&user);
    let id = handed(&user, &mcp, PLAN);
    // A passage left to choose.
    let mine = PLAN.replace("on Friday", "on Thursday");
    correct(&user, &id, &mine);
    change(
        &mcp,
        &id,
        &PLAN.replace("on Friday", "on Saturday"),
        "Later",
    );
    let choice = show(&user, &id)["choices"][0]["id"].clone();
    let edit = |from: &str, text: &str| {
        let params = json!({"document": id, "from": from, "text": text});
        user.call("document.edit", params)
    };
    let sunday = mine.replace("on Monday", "on Sunday");
    let tuesday = mine.replace("on Monday", "on Tuesday");
    let slow = [
        (
            "document.edit",
            json!({"document": id, "from": mine, "text": mine.replace("# Plan", "# Late")}),
            (&mine, &sunday),
        ),
        (
            "document.choose",
            json!({"document": id, "choice": choice, "take": false}),
            (&sunday, &tuesday),
        ),
    ];
    for (method, params, (from, next)) in slow {
        std::fs::write(&held, "").unwrap();
        let failed = user.call(method, params).unwrap_err();
        assert!(
            format!("{failed:?}").contains("did not answer"),
            "{failed:?}"
        );
        std::fs::remove_file(&held).unwrap();
        // Made in its turn, after the slow one went on.
        edit(from, next).unwrap();
    }

    let shown = show(&user, &id);
    assert_eq!(shown["text"], tuesday.as_str());
    assert_eq!(shown["choices"].as_array().unwrap().len(), 1, "{shown}");
}

//! The scenarios of a bot's memory (`docs/bots.md`, "Its memory"; `docs/memory.md`, "A bot's
//! memory"): two kinds of memory, each with one role. A bot's note about a project goes into
//! that project's memory, tagged with the bot; its note about its own way of working into its own
//! memory, which only it reads. Its
//! notes are not counted, and its digest is built again at each new session. The fake ACP agent
//! plays the bots, the sessions and the memory writer, by the prompt each is given; throwaway
//! repositories and temporary XDG folders, never a real agent.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// What the writer's prompt starts with: the turns of the fake that play the writer match it.
const BATCH: &str = "File the notes of this batch";

/// The checkpoint the bot writes in the memory-first turn of its compaction.
const CHECKPOINT: &str = "## Goal\nAnswer the user.\n## Next\nWait for their next message.";

/// A call of `memory`, by the bot, a session or the writer.
fn memory(arguments: Value) -> Value {
    json!({"mcp": {"tool": "memory", "arguments": arguments}})
}

/// A user whose bots, sessions and memory writer are the fake agent playing `turns` (after the
/// turns of a bot's compaction), with projects `app` and `kit`.
fn user(turns: Value) -> User {
    scripted(turns, |_| {})
}

/// `user`, with `edit` made to the fake agent's script once its turns are in.
fn scripted(turns: Value, edit: impl FnOnce(&mut Value)) -> User {
    scripted_on(User::with_fake_agent(), turns, edit)
}

/// `scripted`, from `user` as made.
fn scripted_on(user: User, turns: Value, edit: impl FnOnce(&mut Value)) -> User {
    let user = user
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
        .with_env("FLOTTILLE_BOT_BACK_MS", "1500");
    let mut all = vec![
        json!({"when": "<checkpoint>", "do": [{"say": "Picking up."},
            {"usage": {"used": 25_000, "size": 200_000}}]}),
        json!({"when": "Before Flottille compacts your conversation", "do": [{"say": CHECKPOINT}]}),
        json!({"when": "FULL", "do": [{"say": "A long piece of work."},
            {"usage": {"used": 150_000, "size": 200_000}}]}),
        json!({"when": "hello", "do": [{"say": "Hello from the bot."}]}),
    ];
    all.extend(turns.as_array().unwrap().iter().cloned());
    let mut script = json!({"turns": all});
    edit(&mut script);
    user.fake_script(script);
    let config = user.path("config/flottille");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("memory.toml"),
        "[writer]\nprovider = \"claude\"\n",
    )
    .unwrap();
    for name in ["app", "kit"] {
        let folder = user.path(&format!("work/{name}"));
        user.git_init(&folder);
        std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
        user.git(&folder, &["add", "."]);
        user.git(&folder, &["commit", "--quiet", "-m", "start"]);
        user.call("project.add", json!({"folder": folder, "name": name}))
            .unwrap();
    }
    user
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A bot `name`, covering `scope`.
fn bot(user: &User, name: &str, scope: Value) -> String {
    user.call(
        "bot.create",
        json!({"name": name, "look": {"colour": "#3b82f6"}, "role": "", "scope": scope}),
    )
    .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn said(user: &User, id: &str) -> String {
    user.call("agent.show", json!({"agent": id})).unwrap()["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "agent.message")
        .filter_map(|event| event["data"]["text"].as_str())
        .collect()
}

/// Tells the bot `message`, which its turn answers with `answer`.
fn tell(user: &User, id: &str, message: &str, answer: &str) {
    user.call("bot.send", json!({"bot": id, "message": message}))
        .unwrap();
    eventually(&format!("the bot's answer to {message}"), || {
        said(user, id).contains(answer)
    });
}

fn agent_state(user: &User, id: &str) -> String {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A root of `project` told `message`, once its first turn ended: its id.
fn session(user: &User, project: &str, message: &str) -> String {
    let answer = user
        .call("agent.run", json!({"project": project, "message": message}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its first turn", || {
        matches!(agent_state(user, &id).as_str(), "idle" | "failed")
    });
    id
}

/// What the tools answered the fake's calls, each as its text, oldest first.
fn answers(user: &User) -> Vec<String> {
    user.received()
        .into_iter()
        .filter_map(|entry| entry.get("mcp").map(|mcp| mcp["body"].to_string()))
        .collect()
}

/// The answers of the calls made since `before` of them.
fn answers_since(user: &User, before: usize) -> String {
    answers(user)[before..].join("\n")
}

fn listed(user: &User, params: Value) -> Vec<Value> {
    user.call("memory.list", params).unwrap()["entries"]
        .as_array()
        .unwrap()
        .clone()
}

fn no_note_waiting(user: &User) {
    eventually("every note filed", || {
        user.call("memory.notes", json!({})).unwrap()["notes"]
            .as_array()
            .unwrap()
            .is_empty()
    });
}

/// What the bot was told of how the user wants the wiki of `app` written, one note each:
/// distinct enough that the writer finds none close to another.
const DOCS_WAY: [&str; 3] = [
    "The app wiki is written in French, in a wiki voice",
    "Rewrite borrowed text, never copy it",
    "Each draft waits for the user's validation",
];

#[test]
fn a_bots_three_notes_on_how_the_user_wants_a_projects_docs_written_are_its_own_memory() {
    // The writer leaves the scope out, as its guide says of a bot's notes.
    let writes: Vec<Value> = DOCS_WAY
        .iter()
        .enumerate()
        .map(|(at, title)| {
            memory(json!({"action": "write", "type": "lesson", "title": title,
                "notes": [format!("N-{}", at + 1)]}))
        })
        .collect();
    let notes: Vec<Value> = DOCS_WAY
        .iter()
        .map(|text| memory(json!({"action": "note", "text": text})))
        .chain([json!({"say": "Noted the docs."})])
        .collect();
    let user = user(json!([
        {"when": BATCH, "do": writes},
        {"when": "NOTE-DOCS", "do": notes}
    ]));
    let ada = bot(&user, "Ada", json!("all"));
    tell(&user, &ada, "NOTE-DOCS", "Noted the docs.");
    no_note_waiting(&user);

    let own = listed(&user, json!({"bot": ada}));
    let mut titles: Vec<&str> = own.iter().filter_map(|e| e["title"].as_str()).collect();
    titles.sort();
    let mut expected = DOCS_WAY.to_vec();
    expected.sort();
    assert_eq!(titles, expected, "{own:#?}");
    for entry in &own {
        assert_eq!(entry["scope"], "bot", "{entry}");
        assert_eq!(entry["noted_by"][0]["bot"], "Ada", "{entry}");
    }
    for project in ["app", "kit"] {
        let entries = listed(&user, json!({"project": project, "scope": "project"}));
        assert!(entries.is_empty(), "{project}: {entries:#?}");
    }
}

#[test]
fn a_bots_note_is_never_filed_into_a_projects_memory() {
    let user = user(json!([
        {"when": BATCH, "do": [memory(json!({"action": "write", "type": "decision",
            "scope": "project", "project": "kit",
            "title": "Releases of kit are cut on Fridays only",
            "fields": {"why": "the store reviews builds over the weekend"},
            "notes": ["N-1"]}))]},
        {"when": "NOTE-KIT", "do": [
            memory(json!({"action": "note",
                "text": "kit releases are cut on Fridays only",
                "why": "the store reviews builds over the weekend"})),
            {"say": "Noted about kit."}]}
    ]));
    let ada = bot(&user, "Ada", json!("all"));
    tell(&user, &ada, "NOTE-KIT", "Noted about kit.");
    eventually("the writer's write refused", || {
        answers(&user)
            .iter()
            .any(|answer| answer.contains("nothing is filed into a project's memory"))
    });

    for project in ["app", "kit"] {
        let entries = listed(&user, json!({"project": project, "scope": "project"}));
        assert!(entries.is_empty(), "{project}: {entries:#?}");
    }
}

#[test]
fn a_sessions_note_in_a_project_of_the_bots_scope_is_recalled_by_the_bot() {
    let user = user(json!([
        {"when": BATCH, "do": [memory(json!({"action": "write", "type": "lesson",
            "scope": "project", "title": "The upload tests need the fake storage built first",
            "notes": ["N-1"]}))]},
        {"when": "NOTE-UPLOADS", "do": [
            memory(json!({"action": "note",
                "text": "Build fake-storage before the upload tests"})),
            {"say": "noted"}]},
        {"when": "RECALL-UPLOADS", "do": [
            memory(json!({"action": "recall", "words": "upload"})),
            {"say": "Recalled the uploads."}]}
    ]));
    let in_scope = bot(&user, "Ada", json!(["kit", "app"]));
    let out_of_scope = bot(&user, "Bea", json!(["kit"]));
    session(&user, "app", "NOTE-UPLOADS");
    no_note_waiting(&user);

    let before = answers(&user).len();
    tell(&user, &in_scope, "RECALL-UPLOADS", "Recalled the uploads.");
    let recalled = answers_since(&user, before);
    assert!(
        recalled.contains("The upload tests need the fake storage built first"),
        "{recalled}"
    );

    // A bot whose scope leaves app out reads nothing of it.
    let before = answers(&user).len();
    tell(
        &user,
        &out_of_scope,
        "RECALL-UPLOADS",
        "Recalled the uploads.",
    );
    let recalled = answers_since(&user, before);
    assert!(!recalled.contains("fake storage"), "{recalled}");
}

#[test]
fn a_bots_note_about_its_way_of_working_lands_in_its_own_memory_that_only_it_recalls() {
    let user = user(json!([
        {"when": BATCH, "do": [memory(json!({"action": "write", "type": "lesson",
            "scope": "bot", "title": "Report to the user in three lines at most",
            "notes": ["N-1"]}))]},
        {"when": "NOTE-WAY", "do": [
            memory(json!({"action": "note",
                "text": "The user wants my reports in three lines at most"})),
            {"say": "Noted my way."}]},
        {"when": "RECALL-WAY", "do": [
            memory(json!({"action": "recall", "words": "three lines"})),
            {"say": "Recalled my way."}]}
    ]));
    let ada = bot(&user, "Ada", json!("all"));
    let bea = bot(&user, "Bea", json!("all"));
    tell(&user, &ada, "NOTE-WAY", "Noted my way.");
    no_note_waiting(&user);

    let own = listed(&user, json!({"bot": ada}));
    assert_eq!(own.len(), 1, "{own:#?}");
    assert_eq!(own[0]["scope"], "bot", "{}", own[0]);
    assert_eq!(own[0]["bot"], ada.as_str(), "{}", own[0]);
    assert_eq!(own[0]["noted_by"][0]["bot"], "Ada", "{}", own[0]);
    // Of no project, nor of another bot.
    assert!(listed(&user, json!({})).is_empty());
    assert!(listed(&user, json!({"project": "app"})).is_empty());
    assert!(listed(&user, json!({"bot": bea})).is_empty());

    let title = "Report to the user in three lines at most";
    let before = answers(&user).len();
    tell(&user, &ada, "RECALL-WAY", "Recalled my way.");
    let recalled = answers_since(&user, before);
    assert!(recalled.contains(title), "{recalled}");
    // Shown to it by its id; to nobody else.
    let id = own[0]["id"].as_str().unwrap();

    let before = answers(&user).len();
    tell(&user, &bea, "RECALL-WAY", "Recalled my way.");
    assert!(!answers_since(&user, before).contains(title));
    let before = answers(&user).len();
    session(&user, "app", "RECALL-WAY");
    assert!(!answers_since(&user, before).contains(title));

    user.fake_script(json!({"turns": [
        {"when": "SHOW", "do": [memory(json!({"action": "show", "id": id})), {"say": "shown"}]}
    ]}));
    let before = answers(&user).len();
    session(&user, "app", "SHOW");
    let shown = answers_since(&user, before);
    assert!(!shown.contains(title), "{shown}");
    assert!(shown.contains(&format!("no entry {id}")), "{shown}");
}

#[test]
fn a_bots_own_memory_works_with_every_projects_memory_off() {
    let user = user(json!([
        {"when": BATCH, "do": [memory(json!({"action": "write", "type": "lesson",
            "scope": "bot", "title": "Report to the user in three lines at most",
            "notes": ["N-1"]}))]},
        {"when": "NOTE-WAY", "do": [
            memory(json!({"action": "note",
                "text": "The user wants my reports in three lines at most"})),
            {"say": "Noted my way."}]},
        {"when": "RECALL-WAY", "do": [
            memory(json!({"action": "recall", "words": "three lines"})),
            {"say": "Recalled my way."}]}
    ]));
    for project in ["app", "kit"] {
        user.call("memory.set", json!({"project": project, "on": false}))
            .unwrap();
    }
    let ada = bot(&user, "Ada", json!(["app"]));
    tell(&user, &ada, "NOTE-WAY", "Noted my way.");
    no_note_waiting(&user);

    let own = listed(&user, json!({"bot": ada}));
    assert_eq!(own.len(), 1, "{own:#?}");
    assert_eq!(own[0]["scope"], "bot", "{}", own[0]);
    let before = answers(&user).len();
    tell(&user, &ada, "RECALL-WAY", "Recalled my way.");
    let recalled = answers_since(&user, before);
    assert!(
        recalled.contains("Report to the user in three lines at most"),
        "{recalled}"
    );
    assert!(!recalled.contains("the memory is off"), "{recalled}");
}

#[test]
fn a_bots_note_about_the_user_goes_to_its_own_memory_and_nowhere_else() {
    let title = "The user never squashes commits by hand";
    let user = user(json!([
        {"when": BATCH, "do": [
            memory(json!({"action": "write", "type": "lesson", "scope": "global",
                "title": title, "notes": ["N-1"]})),
            memory(json!({"action": "write", "type": "lesson",
                "title": title, "notes": ["N-1"]}))]},
        {"when": "NOTE-USER", "do": [
            memory(json!({"action": "note", "text": title})),
            {"say": "Noted of the user."}]}
    ]));
    let ada = bot(&user, "Ada", json!("all"));
    tell(&user, &ada, "NOTE-USER", "Noted of the user.");
    no_note_waiting(&user);

    let own = listed(&user, json!({"bot": ada}));
    assert_eq!(own.len(), 1, "{own:#?}");
    assert_eq!(own[0]["title"], title);
    assert_eq!(own[0]["scope"], "bot");
    assert!(listed(&user, json!({})).is_empty());
    assert!(listed(&user, json!({"project": "app"})).is_empty());
    let answers = answers(&user);
    assert!(
        answers
            .iter()
            .any(|a| a.contains("scope is bot, not global")),
        "{answers:?}"
    );
}

#[test]
fn a_bots_own_notes_are_not_refused_by_the_session_cap() {
    let user = user(json!([]));
    let ada = bot(&user, "Ada", json!("all"));
    let opened = user.received_requests("session/new").len();
    tell(&user, &ada, "hello", "Hello from the bot.");
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    for n in 1..=25 {
        let taken = mcp.call(
            "memory",
            json!({"action": "note", "text": format!("Fact number {n} worth keeping")}),
        );
        assert!(!taken.error, "{n}: {}", taken.text);
    }
}

#[test]
fn a_bot_past_20_notes_in_a_day_still_keeps_one_the_user_asked_for() {
    let mut steps: Vec<Value> = (1..=20)
        .map(|n| memory(json!({"action": "note", "text": format!("Fact number {n}")})))
        .collect();
    steps.push(memory(
        json!({"action": "note", "text": "Reports are written in French",
        "asked_by_user": "always write my reports in French"}),
    ));
    steps.push(json!({"say": "Kept."}));
    let user = user(json!([
        {"when": BATCH, "do": [{"say": "later"}]},
        {"when": "always write my reports in French", "do": steps}
    ]));
    let ada = bot(&user, "Ada", json!("all"));
    tell(
        &user,
        &ada,
        "From now on, always write my reports in French.",
        "Kept.",
    );
    let answers = answers(&user);
    assert!(
        answers.iter().any(|answer| answer.contains("noted (N-21)")),
        "{answers:?}"
    );
}

#[test]
fn after_a_compaction_the_bots_digest_holds_an_entry_written_since_its_start() {
    let user = user(json!([]));
    user.call(
        "memory.write",
        json!({"scope": "project", "project": "app", "type": "memo",
            "title": "The staging database is reset every night"}),
    )
    .unwrap();
    let ada = bot(&user, "Ada", json!("all"));
    tell(&user, &ada, "hello", "Hello from the bot.");
    let first = user.received_requests("session/prompt");
    let first = first.iter().map(|p| p["params"]["prompt"].to_string());
    let first: Vec<String> = first.collect();
    assert!(
        first
            .iter()
            .any(|prompt| prompt.contains("The staging database is reset every night")),
        "its digest at its start: {first:#?}"
    );

    // Written after its start: its first digest did not have it.
    user.call(
        "memory.write",
        json!({"scope": "project", "project": "kit", "type": "memo",
            "title": "The kit mirror moved to the new host"}),
    )
    .unwrap();
    let opened = user.received_requests("session/new").len();
    tell(&user, &ada, "FULL", "A long piece of work.");
    eventually("its new session", || {
        user.received_requests("session/new").len() > opened
    });
    eventually("its new session's first prompt", || {
        user.received_requests("session/prompt")
            .iter()
            .any(|prompt| {
                prompt["params"]["prompt"]
                    .to_string()
                    .contains("<checkpoint>")
            })
    });
    let prompts = user.received_requests("session/prompt");
    let at = prompts
        .iter()
        .position(|prompt| {
            prompt["params"]["prompt"]
                .to_string()
                .contains("<checkpoint>")
        })
        .unwrap();
    let resumed = prompts[at]["params"]["prompt"].to_string();
    assert!(resumed.contains("<flottille_memory"), "{resumed}");
    assert!(
        resumed.contains("The kit mirror moved to the new host"),
        "{resumed}"
    );
    assert!(
        resumed.contains("The staging database is reset every night"),
        "{resumed}"
    );
}

/// What the first prompt of a bot's session that replaces a lost one says.
const STARTED_AGAIN: &str = "Flottille started you again in a new session";

/// The decision the bot notes, in the user's own words, which its writer files in the bot's own
/// memory: solid, so said in its digest.
const DECIDED: &str = "always keep the legacy importer";

/// A user whose bot notes `DECIDED` when told `NOTE-DECISION`, answers the first prompt of a new
/// session first, whatever it holds, and `edit` made to the script.
fn noting(edit: impl FnOnce(&mut Value)) -> User {
    scripted(
        json!([
            {"when": BATCH, "do": [memory(json!({"action": "write", "type": "decision",
                "scope": "bot", "title": "The legacy importer stays",
                "fields": {"why": "the new one drops the old exports", "user_said": DECIDED},
                "notes": ["N-1"]}))]},
            {"when": "NOTE-DECISION", "do": [
                memory(json!({"action": "note", "text": "The user decided the legacy importer stays"})),
                {"say": "Noted the decision."}]}
        ]),
        |script| {
            script["turns"].as_array_mut().unwrap().insert(
                0,
                json!({"when": STARTED_AGAIN, "do": [{"say": "Back with you."}]}),
            );
            edit(script);
        },
    )
}

fn bot_state(user: &User, bot: &str) -> Value {
    user.call("bot.show", json!({"bot": bot})).unwrap()["bot"]["state"].clone()
}

/// The text of the first prompt of the session that replaced the bot's: its digest included.
fn started_again(user: &User) -> String {
    let mut first = None;
    eventually("its new session's first prompt", || {
        first = user
            .received_requests("session/prompt")
            .iter()
            .map(|prompt| prompt["params"]["prompt"].to_string())
            .find(|prompt| prompt.contains(STARTED_AGAIN));
        first.is_some()
    });
    first.unwrap()
}

/// The bot told `NOTE-DECISION: <DECIDED>`, its note filed in its own memory.
fn noted(user: &User, bot: &str) {
    tell(
        user,
        bot,
        &format!("NOTE-DECISION: {DECIDED}"),
        "Noted the decision.",
    );
    no_note_waiting(user);
    let own = listed(user, json!({"bot": bot}));
    assert_eq!(own.len(), 1, "{own:#?}");
}

#[test]
fn a_bots_session_lost_and_renewed_gets_a_digest_holding_what_it_noted_since_its_start() {
    let user = noting(|script| script["load_error"] = "the session file is gone".into());
    let ada = bot(&user, "Ada", json!("all"));
    noted(&user, &ada);

    // Its process killed and its session file gone: the next message starts a new session.
    // The bot's process, the one told to note: not the memory writer's, started after it.
    let pid = user
        .received()
        .iter()
        .find(|record| record["received"].to_string().contains("NOTE-DECISION"))
        .and_then(|record| record["pid"].as_i64())
        .unwrap();
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    eventually("the bot offline", || bot_state(&user, &ada) == "offline");
    eventually("the bot back", || bot_state(&user, &ada) == "at_rest");
    user.call("bot.send", json!({"bot": ada, "message": "BACK"}))
        .unwrap();

    let first = started_again(&user);
    assert!(first.contains("its session is gone"), "{first}");
    assert!(first.contains("<flottille_memory"), "{first}");
    assert!(first.contains(DECIDED), "{first}");
}

#[test]
fn removing_a_bot_removes_its_own_memory_and_keeps_the_projects() {
    let user = user(json!([
        {"when": BATCH, "do": [memory(json!({"action": "write", "type": "lesson",
            "title": "The kit mirror is read only on Sundays", "notes": ["N-1"]}))]},
        {"when": "NOTE-KIT", "do": [
            memory(json!({"action": "note", "text": "The kit mirror is read only on Sundays"})),
            {"say": "Noted about kit."}]}
    ]));
    let ada = bot(&user, "Ada", json!("all"));
    tell(&user, &ada, "NOTE-KIT", "Noted about kit.");
    no_note_waiting(&user);
    user.call(
        "memory.write",
        json!({"scope": "bot", "bot": ada, "type": "memo",
            "title": "Report to the user in three lines"}),
    )
    .unwrap();
    let project = user
        .call(
            "memory.write",
            json!({"scope": "project", "project": "kit", "type": "memo",
                "title": "The kit mirror lives on the backup host"}),
        )
        .unwrap()["entry"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let own: Vec<String> = listed(&user, json!({"bot": ada}))
        .iter()
        .map(|entry| entry["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(own.len(), 2, "{own:#?}");

    user.call("bot.remove", json!({"bot": ada})).unwrap();

    for id in &own {
        assert!(user.call("memory.show", json!({"id": id})).is_err(), "{id}");
    }
    let kept = listed(&user, json!({"project": "kit", "scope": "project"}));
    assert_eq!(kept.len(), 1, "{kept:#?}");
    assert_eq!(kept[0]["id"], project.as_str());
}

/// The prompts of the memory writer's runs.
fn writer_prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .into_iter()
        .filter_map(|request| {
            request["params"]["prompt"][0]["text"]
                .as_str()
                .map(str::to_owned)
        })
        .filter(|text| text.starts_with(BATCH))
        .collect()
}

#[test]
fn notes_left_open_by_a_daemon_stop_are_never_filed_with_a_bots_in_one_run() {
    let user = user(json!([
        // The writer drops each note, so that each run ends well and the next batch follows.
        {"when": "BOT-FACT", "do": [memory(json!({"action": "drop", "notes": ["N-1"],
            "why": "a test"}))]},
        {"when": "SESSION-FACT", "do": [memory(json!({"action": "drop", "notes": ["N-2"],
            "why": "a test"}))]},
        {"when": "SESSION-HELLO", "do": [{"say": "Hello from the session."}]},
        {"when": "BOT-HELLO", "do": [{"say": "Hi from the bot."}]}
    ]));
    let ada = bot(&user, "Ada", json!("all"));
    let opened = user.received_requests("session/new").len();
    // Not "hello": the writer is given the user's messages, and its turns match what it is given.
    tell(&user, &ada, "BOT-HELLO", "Hi from the bot.");
    let (url, authorization) = server_of(&user, opened);
    let bot_mcp = Mcp::initialize(&url, &authorization);
    let opened = user.received_requests("session/new").len();
    session(&user, "app", "SESSION-HELLO");
    let (url, authorization) = server_of(&user, opened);
    let session_mcp = Mcp::initialize(&url, &authorization);

    // Noted outside any turn: no turn ends to make them a batch before the daemon stops.
    let noted = bot_mcp.call(
        "memory",
        json!({"action": "note", "text": "BOT-FACT the user wants short reports"}),
    );
    assert!(!noted.error, "{}", noted.text);
    let noted = session_mcp.call(
        "memory",
        json!({"action": "note", "text": "SESSION-FACT the upload tests need the fake storage"}),
    );
    assert!(!noted.error, "{}", noted.text);
    assert!(user.run(&["daemon", "stop"]).status.success());

    // At its next start, what was left open is filed, each agent's apart.
    user.call("memory.notes", json!({})).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !["BOT-FACT", "SESSION-FACT"].iter().all(|fact| {
        writer_prompts(&user)
            .iter()
            .any(|prompt| prompt.contains(fact))
    }) {
        assert!(
            Instant::now() < deadline,
            "both notes never given to the writer: {:#?} {:#?} {}",
            answers(&user),
            writer_prompts(&user),
            user.call("memory.notes", json!({})).unwrap()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    for prompt in writer_prompts(&user) {
        assert!(
            !(prompt.contains("BOT-FACT") && prompt.contains("SESSION-FACT")),
            "{prompt}"
        );
    }
}

/// The entries of `project` of the type `kind`.
fn of_type(user: &User, project: &str, kind: &str) -> Vec<Value> {
    listed(
        user,
        json!({"project": project, "scope": "project", "type": kind}),
    )
}

/// A time ahead of any cursor of the items: what changed since the last round.
const NEW: &str = "2999-01-01T00:00:00Z";

/// A pull request of `acme/app`, as `gh pr list --json` answers it.
fn pull(state: &str) -> Value {
    json!({
        "number": 212, "title": "Retry failed uploads", "state": state, "isDraft": false,
        "headRefName": "fix/208-retry", "baseRefName": "main",
        "headRefOid": "0123456789abcdef0123456789abcdef01234567",
        "url": "https://github.com/acme/app/pull/212",
        "author": {"login": "someone"}, "assignees": [], "labels": [],
        "updatedAt": NEW, "mergeable": "MERGEABLE", "reviewDecision": "REVIEW_REQUIRED",
        "statusCheckRollup": [], "comments": [], "reviews": []
    })
}

/// A ticket of `acme/app`, as `gh issue list --json` answers it.
fn issue(state: &str, updated: &str) -> Value {
    json!({
        "number": 208, "title": "Uploads fail on a slow network", "state": state, "body": "",
        "url": "https://github.com/acme/app/issues/208",
        "author": {"login": "other"}, "assignees": [], "labels": [],
        "updatedAt": updated, "comments": []
    })
}

/// The project `app` on GitHub's `acme/app`, its pull request #212 merged and its ticket #208
/// closed, both recorded.
fn merged_and_closed(user: &User) {
    let folder = user.path("work/app");
    user.git(
        &folder,
        &["remote", "add", "origin", "git@github.com:acme/app.git"],
    );
    user.gh_script(json!({"pulls": {"acme/app": {}},
        "issues": {"acme/app": {"208": issue("OPEN", "2020-01-01T00:00:00Z")}}}));
    let repository = user
        .call("project.settings", json!({"name": "app"}))
        .unwrap()["repositories"][0]["path"]
        .clone();
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [{"path": repository,
            "forge": {"kind": "github", "repository": "acme/app"}}],
            "tracker": {"kind": "github", "repository": "."}}),
    )
    .unwrap();
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    user.gh_script(
        json!({"pulls": {"acme/app": {"fix/208-retry": pull("MERGED")}},
        "issues": {"acme/app": {"208": issue("CLOSED", NEW)}}}),
    );
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    eventually("the pull request and the ticket recorded", || {
        !of_type(user, "app", "pull").is_empty() && !of_type(user, "app", "ticket").is_empty()
    });
}

/// A user whose project `app` holds the records of a session, of a request the user denied, of a
/// merged pull request and of a closed ticket, a decision and a lesson of the user's, and a lesson
/// an agent noted that the user pinned; and whose project `kit` holds a decision of the user's.
fn durable_and_events() -> User {
    let user = scripted_on(
        User::with_fake_agent().with_fake_gh().with_fetcher(),
        json!([
            {"when": BATCH, "do": [memory(json!({"action": "write", "type": "lesson",
                "scope": "project", "project": "app",
                "title": "The API answers in snake_case", "notes": ["N-1"]}))]},
            // Before the others: a later digest holds the titles of their sessions.
            {"when": "LATER-TASK", "do": [{"say": "later"}]},
            {"when": "ASK-FILE", "do": [
                {"mcp": {"tool": "fs_read", "arguments": {"path": ".env"}}},
                {"say": "waiting for the user's answer"}]},
            {"when": "NOTE-CASE", "do": [
                memory(json!({"action": "note", "text": "The API answers in snake_case"})),
                {"say": "noted"}]}
        ]),
        |_| {},
    );
    merged_and_closed(&user);
    session(&user, "app", "NOTE-CASE");
    no_note_waiting(&user);
    let lesson = of_type(&user, "app", "lesson");
    assert_eq!(lesson.len(), 1, "{lesson:#?}");
    user.call("memory.pin", json!({"id": lesson[0]["id"], "pinned": true}))
        .unwrap();

    session(&user, "app", "ASK-FILE please");
    let number = user.call("approval.list", json!({})).unwrap()["requests"][0]["number"]
        .as_u64()
        .unwrap();
    user.call("approval.deny", json!({"number": number}))
        .unwrap();
    eventually("the request recorded", || {
        !of_type(&user, "app", "request").is_empty()
    });
    eventually("the sessions recorded", || {
        of_type(&user, "app", "session").len() >= 2
    });

    for (project, kind, title) in [
        ("app", "decision", "The release branch is cut on Mondays"),
        (
            "app",
            "lesson",
            "The upload tests need the fake storage built first",
        ),
        ("kit", "decision", "Kit releases freeze in December"),
    ] {
        let mut entry = json!({"scope": "project", "project": project, "type": kind,
            "title": title});
        if kind == "decision" {
            entry["fields"] = json!({"why": "said by the user"});
        }
        user.call("memory.write", entry).unwrap();
    }
    user
}

/// The first prompt holding `words`, as its text.
fn prompt_with(user: &User, words: &str) -> String {
    let mut found = None;
    eventually(&format!("a prompt with {words}"), || {
        found = user
            .received_requests("session/prompt")
            .iter()
            .map(|prompt| prompt["params"]["prompt"].to_string())
            .find(|prompt| prompt.contains(words));
        found.is_some()
    });
    found.unwrap()
}

#[test]
fn a_bots_digest_lists_the_durable_entries_of_its_scope_and_none_of_the_events() {
    let user = durable_and_events();
    let ada = bot(&user, "Ada", json!(["app"]));
    tell(&user, &ada, "hello Ada", "Hello from the bot.");

    let digest = prompt_with(&user, "hello Ada");
    assert!(digest.contains("<flottille_memory"), "{digest}");
    for durable in [
        "app: The release branch is cut on Mondays",
        "app: The upload tests need the fake storage built first",
        // An agent's reading, which the user pinned.
        "app: The API answers in snake_case",
    ] {
        assert!(digest.contains(durable), "{durable}: {digest}");
    }
    for event in [
        " · session · ",
        " · request · ",
        " · pull · ",
        " · ticket · ",
        "Denied: fs_read",
        "Retry failed uploads",
        "Uploads fail on a slow network",
    ] {
        assert!(!digest.contains(event), "{event}: {digest}");
    }
}

#[test]
fn a_project_outside_the_bots_scope_is_absent_from_its_digest() {
    let user = durable_and_events();
    let ada = bot(&user, "Ada", json!(["app"]));
    tell(&user, &ada, "hello Ada", "Hello from the bot.");

    let digest = prompt_with(&user, "hello Ada");
    assert!(
        digest.contains("The release branch is cut on Mondays"),
        "{digest}"
    );
    assert!(!digest.contains("Kit releases freeze"), "{digest}");
    assert!(!digest.contains("kit: "), "{digest}");
}

#[test]
fn a_sessions_digest_still_lists_what_was_done_before() {
    let user = durable_and_events();
    session(&user, "app", "LATER-TASK");

    let digest = prompt_with(&user, "LATER-TASK");
    assert!(digest.contains(" · pull · Merged #212"), "{digest}");
    assert!(digest.contains(" · ticket · Closed #208"), "{digest}");
    assert!(
        digest.contains("<flottille_memory project=\\\"app\\\""),
        "{digest}"
    );
    assert!(digest.contains("This project, the last 7 days"), "{digest}");
    assert!(
        digest.contains(" · session · \\\"NOTE-CASE\\\""),
        "{digest}"
    );
    assert!(
        digest.contains(" · request · Denied: fs_read .env"),
        "{digest}"
    );
    assert!(
        digest.contains("The release branch is cut on Mondays"),
        "{digest}"
    );
}

/// What a bot notes of where things are: its own working knowledge, which quotes no one.
const WIKI: &str = "The wiki repository is the folder work/wiki";

/// The prompt that opens the bot's session after its compaction: its new digest in it.
fn after_compaction(user: &User, bot: &str) -> String {
    let opened = user.received_requests("session/new").len();
    tell(user, bot, "FULL", "A long piece of work.");
    eventually("its new session", || {
        user.received_requests("session/new").len() > opened
    });
    prompt_with(user, "<checkpoint>")
}

#[test]
fn a_bots_digest_holds_all_of_its_own_memory_what_it_noted_itself_included() {
    let user = user(json!([
        {"when": BATCH, "do": [memory(json!({"action": "write", "type": "lesson",
            "title": WIKI, "notes": ["N-1"]}))]},
        {"when": "NOTE-WIKI", "do": [
            memory(json!({"action": "note", "text": WIKI})),
            {"say": "Noted the wiki."}]}
    ]));
    let ada = bot(&user, "Ada", json!("all"));
    tell(&user, &ada, "NOTE-WIKI", "Noted the wiki.");
    no_note_waiting(&user);
    let own = listed(&user, json!({"bot": ada}));
    assert_eq!(own.len(), 1, "{own:#?}");
    assert_eq!(own[0]["by"], "writer", "{}", own[0]);

    let digest = after_compaction(&user, &ada);
    assert!(digest.contains("Your own memory"), "{digest}");
    assert!(digest.contains(WIKI), "{digest}");
}

/// #2442: the checkpoint no longer repeats what the bot noted, and its digest holds only what was
/// filed.
#[test]
fn a_new_session_starts_with_the_notes_the_memory_writer_has_not_filed_yet() {
    let user = user(json!([
        {"when": BATCH, "do": [], "error": "the model is overloaded"},
        {"when": "NOTE-WIKI", "do": [
            memory(json!({"action": "note", "text": WIKI})),
            {"say": "Noted the wiki."}]}
    ]));
    let ada = bot(&user, "Ada", json!("all"));
    tell(&user, &ada, "NOTE-WIKI", "Noted the wiki.");

    let first = after_compaction(&user, &ada);
    let state = first
        .split_once("<flottille_state>")
        .and_then(|(_, rest)| rest.split_once("</flottille_state>"))
        .map(|(state, _)| state)
        .unwrap_or_else(|| panic!("no state in {first}"));
    assert!(state.contains(WIKI), "{first}");
}

#[test]
fn a_bots_note_is_judged_against_its_own_memory_only() {
    let project = "The wiki repository lives in work/wiki of app";
    let user = user(json!([
        // The writer looks for what the memory holds of the same thing before it files.
        {"when": BATCH, "do": [
            memory(json!({"action": "recall", "words": "wiki repository"})),
            memory(json!({"action": "write", "type": "lesson", "title": WIKI,
                "notes": ["N-1"]}))]},
        {"when": "NOTE-WIKI", "do": [
            memory(json!({"action": "note", "text": WIKI})),
            {"say": "Noted the wiki."}]}
    ]));
    user.call(
        "memory.write",
        json!({"scope": "project", "project": "app", "type": "memo", "title": project}),
    )
    .unwrap();
    let ada = bot(&user, "Ada", json!("all"));
    let before = answers(&user).len();
    tell(&user, &ada, "NOTE-WIKI", "Noted the wiki.");
    no_note_waiting(&user);

    let read = answers_since(&user, before);
    assert!(!read.contains(project), "{read}");
    let own = listed(&user, json!({"bot": ada}));
    assert_eq!(own.len(), 1, "{own:#?}");
    assert_eq!(own[0]["title"], WIKI, "{}", own[0]);
    let app = listed(&user, json!({"project": "app", "scope": "project"}));
    assert_eq!(app.len(), 1, "{app:#?}");
}

#[test]
fn a_note_of_a_bot_removed_since_is_filed_without_its_messages() {
    let user = user(json!([
        {"when": "N-1 ·", "do": [memory(json!({"action": "drop", "notes": ["N-1"],
            "why": "a test's note"}))]}
    ]));
    let ada = bot(&user, "Ada", json!("all"));
    tell(&user, &ada, "hello", "Hello from the bot.");
    user.call("bot.remove", json!({"bot": ada})).unwrap();
    // A note its removal left, as one whose filing failed before is.
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    let by = json!({"agent": ada, "session": ada, "place": "main", "bot": "Ada"}).to_string();
    store
        .execute(
            "INSERT INTO memory_notes (project, agent, noted_by, at, text, batch) \
             VALUES ('', ?1, ?2, 1000, 'Three lines at most', 1)",
            [&ada, &by],
        )
        .unwrap();

    user.call("memory.file_now", json!({})).unwrap();

    no_note_waiting(&user);
    let given = writer_prompts(&user).concat();
    assert!(given.contains("Three lines at most"), "{given}");
    assert!(given.contains("(none)"), "{given}");
}

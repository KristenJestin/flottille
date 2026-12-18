//! The user's corrections and the types (`docs/memory.md`, "The order of the work" 6, #1904):
//! `memory.write`, `.edit`, `.move`, `.remove`, `.pin`, the revisions an edit keeps, `corrected`,
//! the types the user adds, edits and retires (a type the memory writer defined among them), the
//! settings of retention and the cut. Temporary folders, a throwaway repository, never a real
//! agent.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

const DAY: u64 = 24 * 3_600_000;

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "NOTE-THREE", "do": [
            {"mcp": {"tool": "memory", "arguments": {"action": "note", "text": "first"}}},
            {"mcp": {"tool": "memory", "arguments": {"action": "note", "text": "second"}}},
            {"mcp": {"tool": "memory", "arguments": {"action": "note", "text": "third"}}},
            {"say": "noted"}]},
        {"when": "GREET", "do": [{"say": "hello from the fake"}]}
    ]}));
    user
}

/// A project `name` over a throwaway repository.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The entry `memory.write` made of `params`.
fn write(user: &User, params: Value) -> Value {
    user.call("memory.write", params).unwrap()["entry"].clone()
}

/// The code a refused call answered, and its message.
fn refused(user: &User, method: &str, params: Value) -> (String, String) {
    user.call(method, params).unwrap_err()
}

fn show(user: &User, id: &str) -> Value {
    user.call("memory.show", json!({"id": id})).unwrap()
}

fn ids(user: &User, params: Value) -> Vec<String> {
    user.call("memory.list", params).unwrap()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["id"].as_str().unwrap().to_owned())
        .collect()
}

/// The stored events named `name`.
fn events_named(user: &User, name: &str) -> Vec<Value> {
    user.watch(&["--after", "0"])
        .within(Duration::from_millis(1500))
        .into_iter()
        .filter(|event| event["name"] == name)
        .collect()
}

fn memo(user: &User, title: &str) -> Value {
    write(
        user,
        json!({"project": "app", "scope": "project", "type": "memo", "title": title}),
    )
}

/// The type `name` as `memory.types` lists it.
fn type_named(user: &User, name: &str) -> Option<Value> {
    user.call("memory.types", json!({})).unwrap()["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|kind| kind["name"] == name)
        .cloned()
}

fn db(user: &User) -> rusqlite::Connection {
    rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap()
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

/// An entry put straight in the store of a stopped daemon: recorded (`by` flottille) or written
/// by the user, `days` back. Its id.
fn stored(db: &rusqlite::Connection, recorded: bool, days: u64, title: &str) -> String {
    let at = now() - days * DAY;
    let (kind, by, key) = match recorded {
        true => ("session", "\"flottille\"", Some(format!("session:{title}"))),
        false => ("memo", "\"user\"", None),
    };
    let n: i64 = db
        .query_row(
            "INSERT INTO memory_entries (id, project, type, at, written_at, updated_at, by, \
             title, recorded) VALUES ('M-new', 'app', ?1, ?2, ?2, ?2, ?3, ?4, ?5) RETURNING n",
            rusqlite::params![kind, at, by, title, key],
            |row| row.get(0),
        )
        .unwrap();
    db.execute("UPDATE memory_entries SET id = 'M-' || n WHERE n = ?1", [n])
        .unwrap();
    format!("M-{n}")
}

#[test]
fn the_user_writes_an_entry_of_a_type_open_to_them() {
    let user = user();
    project(&user, "app");
    let entry = write(
        &user,
        json!({"project": "app", "scope": "project", "type": "decision",
            "title": "A fixed backoff of 20 s for the upload retry",
            "body": "The storage API limits each key to 30 requests a minute.",
            "fields": {"why": "an exponential backoff reaches its first long wait too late",
                "set_aside": "a token bucket"},
            "at": "2026-11-12T13:41:00Z",
            "sources": [{"kind": "ticket", "value": "#208"}]}),
    );
    assert!(entry["id"].as_str().unwrap().starts_with("M-"), "{entry}");
    assert_eq!(entry["by"], "user");
    assert_eq!(entry["project"], "app");
    assert_eq!(entry["at"], 1_794_490_860_000u64);
    assert_eq!(entry["fields"]["set_aside"], "a token bucket");
    assert_eq!(
        entry["sources"],
        json!([{"kind": "ticket", "value": "#208"}])
    );
    assert_eq!(entry["corrected"], false);
    let written = events_named(&user, "memory.written");
    assert!(
        written
            .iter()
            .any(|event| event["data"]["id"] == entry["id"] && event["data"]["by"] == "user"),
        "{written:?}"
    );
    assert_eq!(
        ids(&user, json!({"project": "app", "words": "backoff"})),
        [entry["id"].as_str().unwrap()]
    );
}

#[test]
fn a_global_entry_of_the_user_is_numbered_g_and_eight_characters() {
    let user = user();
    let entry = write(
        &user,
        json!({"scope": "global", "type": "preference",
            "title": "Commits are never squashed by hand",
            "fields": {"user_said": "never squash my commits by hand"}}),
    );
    let id = entry["id"].as_str().unwrap();
    let rest = id.strip_prefix("G-").unwrap();
    assert_eq!(rest.len(), 8, "{id}");
    assert!(
        rest.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    );
    assert_eq!(entry["project"], Value::Null);
    assert_eq!(entry["scope"], "global");
    assert_eq!(ids(&user, json!({})), [id]);
}

#[test]
fn the_user_cannot_write_a_recorded_type_a_missing_field_or_out_of_its_scopes() {
    let user = user();
    project(&user, "app");
    let (code, why) = refused(
        &user,
        "memory.write",
        json!({"project": "app", "scope": "project", "type": "pull", "title": "Merged #1"}),
    );
    assert_eq!(code, "refused", "{why}");
    assert!(why.contains("recorded"), "{why}");
    let (code, why) = refused(
        &user,
        "memory.write",
        json!({"project": "app", "scope": "project", "type": "decision", "title": "No why"}),
    );
    assert_eq!(code, "invalid-params");
    assert!(why.contains("why"), "{why}");
    let (code, why) = refused(
        &user,
        "memory.write",
        json!({"project": "app", "scope": "project", "type": "memo", "title": "x",
            "fields": {"mood": "good"}}),
    );
    assert_eq!(code, "invalid-params");
    assert!(why.contains("mood"), "{why}");
    user.call(
        "memory.type_set",
        json!({"name": "habit", "when": "How the user works, anywhere.", "scopes": "global"}),
    )
    .unwrap();
    let (code, why) = refused(
        &user,
        "memory.write",
        json!({"project": "app", "scope": "project", "type": "habit", "title": "x"}),
    );
    assert_eq!(code, "refused");
    assert!(why.contains("global"), "{why}");
    let (code, why) = refused(
        &user,
        "memory.write",
        json!({"scope": "global", "type": "memo", "title": "x",
            "sources": [{"kind": "ticket", "value": "#3"}]}),
    );
    assert_eq!(code, "invalid-params");
    assert!(why.contains("project"), "{why}");
    assert!(ids(&user, json!({"project": "app"})).is_empty());
}

#[test]
fn an_edit_keeps_the_old_text_as_a_revision_and_marks_the_entry_corrected() {
    let user = user();
    project(&user, "app");
    let entry = memo(&user, "Uploads retry three times");
    let id = entry["id"].as_str().unwrap();
    let edited = user
        .call(
            "memory.edit",
            json!({"id": id, "title": "Uploads retry five times", "body": "Since November."}),
        )
        .unwrap()["entry"]
        .clone();
    assert_eq!(edited["id"], id, "an edit keeps the id");
    assert_eq!(edited["title"], "Uploads retry five times");
    assert_eq!(edited["corrected"], true);
    assert_eq!(
        edited["at"], entry["at"],
        "an edit keeps its date unless told"
    );
    let shown = show(&user, id);
    let revisions = shown["revisions"].as_array().unwrap();
    assert_eq!(revisions.len(), 1, "{shown}");
    assert_eq!(revisions[0]["title"], "Uploads retry three times");
    assert_eq!(revisions[0]["by"]["by"], "user");
    assert!(ids(&user, json!({"project": "app", "words": "three"})).is_empty());
    assert_eq!(ids(&user, json!({"project": "app", "words": "five"})), [id]);
    let changed = events_named(&user, "memory.changed");
    assert!(
        changed
            .iter()
            .any(|event| event["data"]["id"] == id && event["data"]["change"] == "edited"),
        "{changed:?}"
    );
    let (code, _) = refused(&user, "memory.edit", json!({"id": id}));
    assert_eq!(code, "invalid-params", "an edit says what changes");
}

#[test]
fn a_recorded_entry_is_never_edited_nor_moved_but_removed() {
    let user = user();
    project(&user, "app");
    user.status();
    assert!(user.run(&["daemon", "stop"]).status.success());
    let id = stored(&db(&user), true, 1, "Retry the uploads");
    let (code, why) = refused(&user, "memory.edit", json!({"id": id, "title": "Other"}));
    assert_eq!(code, "refused", "{why}");
    assert!(why.contains("recorded"), "{why}");
    let (code, _) = refused(&user, "memory.move", json!({"id": id, "scope": "global"}));
    assert_eq!(code, "refused");
    user.call("memory.remove", json!({"id": id})).unwrap();
    assert!(ids(&user, json!({"project": "app"})).is_empty());
}

#[test]
fn a_moved_entry_takes_a_new_id_and_the_old_one_leads_to_it() {
    let user = user();
    project(&user, "app");
    let entry = write(
        &user,
        json!({"project": "app", "scope": "project", "type": "lesson",
            "title": "Build the fakes before a test binary alone",
            "sources": [{"kind": "ticket", "value": "#40"}]}),
    );
    let old = entry["id"].as_str().unwrap();
    let moved = user
        .call("memory.move", json!({"id": old, "scope": "global"}))
        .unwrap()["entry"]
        .clone();
    let new = moved["id"].as_str().unwrap();
    assert!(new.starts_with("G-"), "{moved}");
    assert_eq!(moved["project"], Value::Null);
    assert_eq!(
        moved["sources"],
        json!([]),
        "a global entry has no source inside a project"
    );
    assert_eq!(moved["title"], entry["title"]);
    assert_eq!(
        ids(&user, json!({"project": "app", "scope": "project"})),
        Vec::<String>::new()
    );
    assert_eq!(ids(&user, json!({})), [new]);
    let led = show(&user, old);
    assert_eq!(led["entry"]["id"], new, "the old id leads to the new one");
    assert_eq!(led["moved_from"], old);
    let changed = events_named(&user, "memory.changed");
    assert!(
        changed.iter().any(|event| event["data"]["id"] == old
            && event["data"]["change"] == "moved"
            && event["data"]["to"] == new),
        "{changed:?}"
    );

    // Back to a project: a project id again, and both former ids lead to it.
    project(&user, "api");
    let back = user
        .call(
            "memory.move",
            json!({"id": new, "scope": "project", "project": "api"}),
        )
        .unwrap()["entry"]
        .clone();
    let last = back["id"].as_str().unwrap();
    assert!(last.starts_with("M-"), "{back}");
    assert_eq!(back["project"], "api");
    assert_eq!(show(&user, old)["entry"]["id"], last);
    assert_eq!(show(&user, new)["entry"]["id"], last);
    let (code, _) = refused(
        &user,
        "memory.move",
        json!({"id": last, "scope": "project", "project": "api"}),
    );
    assert_eq!(code, "invalid-params", "a move goes somewhere else");
}

#[test]
fn an_entry_moved_to_another_project_keeps_its_id() {
    let user = user();
    project(&user, "app");
    project(&user, "api");
    let entry = memo(&user, "The staging database is reset on Mondays");
    let id = entry["id"].as_str().unwrap();
    let moved = user
        .call(
            "memory.move",
            json!({"id": id, "scope": "project", "project": "api"}),
        )
        .unwrap()["entry"]
        .clone();
    assert_eq!(moved["id"], id);
    assert_eq!(moved["project"], "api");
    assert!(ids(&user, json!({"project": "app", "scope": "project"})).is_empty());
    assert_eq!(
        ids(&user, json!({"project": "api", "scope": "project"})),
        [id]
    );
}

#[test]
fn a_removed_entry_leaves_the_store_with_its_revisions_and_words() {
    let user = user();
    project(&user, "app");
    let entry = memo(&user, "Thumbnails are resized on the server");
    let id = entry["id"].as_str().unwrap().to_owned();
    user.call("memory.edit", json!({"id": id, "body": "With a queue."}))
        .unwrap();
    let removed = user.call("memory.remove", json!({"id": id})).unwrap();
    assert_eq!(removed["removed"], id.as_str());
    let (code, _) = refused(&user, "memory.show", json!({"id": id}));
    assert_eq!(code, "not-found");
    assert!(
        ids(&user, json!({"project": "app", "words": "thumbnails"})).is_empty(),
        "its words leave the index"
    );
    let changed = events_named(&user, "memory.changed");
    assert!(
        changed
            .iter()
            .any(|event| event["data"]["id"] == id.as_str() && event["data"]["change"] == "removed")
    );
    assert!(user.run(&["daemon", "stop"]).status.success());
    let revisions: i64 = db(&user)
        .query_row("SELECT count(*) FROM memory_revisions", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(
        revisions, 0,
        "a removal is a deletion, its revisions with it"
    );
}

#[test]
fn a_pinned_entry_says_so_and_unpinning_takes_it_back() {
    let user = user();
    project(&user, "app");
    let id = memo(&user, "The release is cut on Thursdays")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let pinned = user
        .call("memory.pin", json!({"id": id, "pinned": true}))
        .unwrap()["entry"]
        .clone();
    assert_eq!(pinned["pinned"], true);
    assert_eq!(show(&user, &id)["entry"]["pinned"], true);
    let unpinned = user
        .call("memory.pin", json!({"id": id, "pinned": false}))
        .unwrap()["entry"]
        .clone();
    assert_eq!(unpinned["pinned"], false);
    let changes: Vec<Value> = events_named(&user, "memory.changed")
        .into_iter()
        .map(|event| event["data"]["change"].clone())
        .collect();
    assert_eq!(changes, [json!("pinned"), json!("unpinned")]);
}

#[test]
fn a_replacing_decision_of_the_user_cites_the_one_it_replaces() {
    let user = user();
    project(&user, "app");
    let decision = |title: &str, replaces: Option<&str>| {
        write(
            &user,
            json!({"project": "app", "scope": "project", "type": "decision", "title": title,
                "fields": {"why": "the API's limit"}, "replaces": replaces}),
        )
    };
    let old = decision("A fixed backoff for uploads", None);
    let old_id = old["id"].as_str().unwrap();
    let new = decision("An exponential backoff for uploads", Some(old_id));
    assert_eq!(
        new["links"],
        json!([{"kind": "replaces", "entry": old_id, "way": "to"}])
    );
    assert_eq!(show(&user, old_id)["entry"]["state"], "replaced");
    assert_eq!(
        ids(&user, json!({"project": "app"})),
        [new["id"].as_str().unwrap()]
    );
}

#[test]
fn the_user_adds_a_type_and_writes_with_it() {
    let user = user();
    project(&user, "app");
    let added = user
        .call(
            "memory.type_set",
            json!({"name": "incident", "when": "Something broke in production, and why.",
                "writers": "agents", "scopes": "project",
                "fields": [{"name": "cause", "required": true}]}),
        )
        .unwrap()["type"]
        .clone();
    assert_eq!(added["by"], "user");
    assert_eq!(
        type_named(&user, "incident").unwrap()["when"],
        added["when"]
    );
    let entry = write(
        &user,
        json!({"project": "app", "scope": "project", "type": "incident",
            "title": "Uploads failed for an hour", "fields": {"cause": "an expired key"}}),
    );
    assert_eq!(entry["type"], "incident");
    let (code, why) = refused(
        &user,
        "memory.type_set",
        json!({"name": "Bad Name", "when": "x"}),
    );
    assert_eq!(code, "invalid-params", "{why}");
    let (code, _) = refused(
        &user,
        "memory.type_set",
        json!({"name": "audit", "when": "x", "writers": "flottille"}),
    );
    assert_eq!(code, "invalid-params", "flottille's types are its own");
    let changed = events_named(&user, "memory.type_changed");
    assert!(
        changed
            .iter()
            .any(|event| event["data"]["name"] == "incident" && event["data"]["change"] == "added"),
        "{changed:?}"
    );
}

#[test]
fn a_built_in_types_sentence_is_edited_never_its_writers_nor_retired() {
    let user = user();
    let edited = user
        .call(
            "memory.type_set",
            json!({"name": "lesson", "when": "A trap of the code, learned the hard way."}),
        )
        .unwrap()["type"]
        .clone();
    assert_eq!(edited["when"], "A trap of the code, learned the hard way.");
    assert_eq!(edited["by"], "built-in");
    let (code, _) = refused(
        &user,
        "memory.type_set",
        json!({"name": "lesson", "when": "x", "writers": "user"}),
    );
    assert_eq!(code, "refused");
    let (code, _) = refused(&user, "memory.type_retire", json!({"name": "lesson"}));
    assert_eq!(code, "refused");
    assert_eq!(type_named(&user, "lesson").unwrap()["retired"], false);
}

#[test]
fn a_retired_type_takes_no_new_entry_and_its_entries_stay() {
    let user = user();
    project(&user, "app");
    user.call(
        "memory.type_set",
        json!({"name": "standup", "when": "What the team said at the standup."}),
    )
    .unwrap();
    let entry = write(
        &user,
        json!({"project": "app", "scope": "project", "type": "standup", "title": "Monday"}),
    );
    let retired = user
        .call("memory.type_retire", json!({"name": "standup"}))
        .unwrap()["type"]
        .clone();
    assert_eq!(retired["retired"], true);
    let (code, why) = refused(
        &user,
        "memory.write",
        json!({"project": "app", "scope": "project", "type": "standup", "title": "Tuesday"}),
    );
    assert_eq!(code, "refused");
    assert!(why.contains("retired"), "{why}");
    assert_eq!(
        ids(&user, json!({"project": "app"})),
        [entry["id"].as_str().unwrap()]
    );
}

#[test]
fn the_user_edits_and_retires_a_type_the_writer_defined() {
    let user = user();
    user.status();
    assert!(user.run(&["daemon", "stop"]).status.success());
    db(&user)
        .execute(
            "INSERT INTO memory_types (name, use_when, writers, scopes, made_by) \
             VALUES ('flaky_test', 'A test that fails now and then.', 'agents', 'project', \
             'writer')",
            [],
        )
        .unwrap();
    let listed = type_named(&user, "flaky_test").unwrap();
    assert_eq!(listed["by"], "writer");
    assert_eq!(listed["when"], "A test that fails now and then.");
    let edited = user
        .call(
            "memory.type_set",
            json!({"name": "flaky_test", "when": "A test that fails under load only."}),
        )
        .unwrap()["type"]
        .clone();
    assert_eq!(edited["when"], "A test that fails under load only.");
    assert_eq!(edited["by"], "writer", "who defined it stays said");
    user.call("memory.type_retire", json!({"name": "flaky_test"}))
        .unwrap();
    assert_eq!(type_named(&user, "flaky_test").unwrap()["retired"], true);
}

#[test]
fn the_settings_of_retention_are_read_and_set() {
    let user = user();
    let keep = |answer: &Value| answer["keep"].clone();
    assert_eq!(
        keep(&user.call("memory.settings", json!({})).unwrap()),
        json!({"recorded_days": 365, "written_days": null, "entries": 20000, "notes": 20})
    );
    let set = user
        .call(
            "memory.set",
            json!({"keep": {"recorded_days": 90, "written_days": 730, "entries": 5000}}),
        )
        .unwrap();
    assert_eq!(
        keep(&set),
        json!({"recorded_days": 90, "written_days": 730, "entries": 5000, "notes": 20})
    );
    let back = user
        .call("memory.set", json!({"keep": {"written_days": 0}}))
        .unwrap();
    assert_eq!(keep(&back)["written_days"], Value::Null, "0: until removed");
    let (code, _) = refused(&user, "memory.set", json!({"keep": {"recorded_days": 0}}));
    assert_eq!(code, "invalid-params");
    let (code, _) = refused(&user, "memory.set", json!({"keep": {"entries": 10}}));
    assert_eq!(code, "invalid-params");
    let text = std::fs::read_to_string(user.path("config/flottille/memory.toml")).unwrap();
    assert!(text.contains("recorded_days = 90"), "{text}");
}

#[test]
fn the_notes_per_session_follow_their_setting() {
    let user = user();
    project(&user, "app");
    user.call("memory.set", json!({"keep": {"notes": 2}}))
        .unwrap();
    let id = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "NOTE-THREE"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its turn", || {
        user.received()
            .iter()
            .filter(|entry| entry.get("mcp").is_some())
            .count()
            >= 3
    });
    let refusal = user
        .received()
        .into_iter()
        .filter_map(|entry| entry.get("mcp").map(|mcp| mcp["body"].to_string()))
        .nth(2)
        .unwrap();
    assert!(refusal.contains("noted 2 things"), "{refusal}");
    let mut noted = Vec::new();
    eventually("both notes kept", || {
        noted = events_named(&user, "memory.noted");
        noted.len() >= 2
    });
    assert_eq!(noted.len(), 2, "{id}: {noted:?}");
}

#[test]
fn recorded_entries_older_than_their_days_are_cut_unless_pinned_or_linked() {
    let user = user();
    project(&user, "app");
    user.status();
    assert!(user.run(&["daemon", "stop"]).status.success());
    let db = db(&user);
    let old = stored(&db, true, 400, "old");
    let pinned = stored(&db, true, 400, "pinned");
    db.execute(
        "UPDATE memory_entries SET pinned = 1 WHERE id = ?1",
        [&pinned],
    )
    .unwrap();
    let linked = stored(&db, true, 400, "linked");
    let lesson = stored(&db, false, 400, "a lesson about it");
    db.execute(
        "INSERT INTO memory_links (from_entry, to_entry, kind) VALUES \
         ((SELECT n FROM memory_entries WHERE id = ?1), \
          (SELECT n FROM memory_entries WHERE id = ?2), 'related')",
        [&lesson, &linked],
    )
    .unwrap();
    let recent = stored(&db, true, 300, "recent");
    drop(db);
    user.status();
    eventually("the cut", || !events_named(&user, "memory.cut").is_empty());
    let mut kept = ids(&user, json!({"project": "app"}));
    kept.sort();
    let mut expected = vec![pinned, linked, lesson, recent];
    expected.sort();
    assert_eq!(kept, expected, "{old} alone is cut");
    let cut = events_named(&user, "memory.cut");
    assert_eq!(cut.len(), 1, "said once: {cut:?}");
    assert_eq!(cut[0]["data"]["project"], "app");
    assert_eq!(cut[0]["data"]["aged"], 1);
    assert_eq!(cut[0]["data"]["over_cap"], 0);
}

#[test]
fn written_entries_are_kept_until_removed_unless_their_days_are_set() {
    let user = user().with_env("FLOTTILLE_TEST_CLOCK", "1");
    project(&user, "app");
    user.status();
    assert!(user.run(&["daemon", "stop"]).status.success());
    let db = db(&user);
    let ancient = stored(&db, false, 3_000, "ancient");
    let older = stored(&db, false, 800, "older");
    let young = stored(&db, false, 100, "young");
    drop(db);
    user.status();
    // A sweep ran with nothing to cut: no event, everything kept.
    std::thread::sleep(Duration::from_secs(7));
    assert!(events_named(&user, "memory.cut").is_empty());
    assert_eq!(ids(&user, json!({"project": "app"})).len(), 3);

    user.call("memory.set", json!({"keep": {"written_days": 730}}))
        .unwrap();
    // The cut runs once an hour.
    user.call("test.advance", json!({"ms": 3_600_000})).unwrap();
    eventually("the cut", || !events_named(&user, "memory.cut").is_empty());
    assert_eq!(ids(&user, json!({"project": "app"})), [young]);
    assert!(!ids(&user, json!({"project": "app"})).contains(&ancient));
    assert!(!ids(&user, json!({"project": "app"})).contains(&older));
}

#[test]
fn above_the_cap_the_oldest_recorded_go_first_then_the_oldest_written() {
    let user = user();
    project(&user, "app");
    user.call("memory.set", json!({"keep": {"entries": 100}}))
        .unwrap();
    assert!(user.run(&["daemon", "stop"]).status.success());
    let db = db(&user);
    let recorded: Vec<String> = (0..3)
        .map(|n| stored(&db, true, 200 - n, &format!("recorded {n}")))
        .collect();
    let pinned_recorded = stored(&db, true, 250, "recorded and pinned");
    let pinned_written = stored(&db, false, 250, "written and pinned");
    for id in [&pinned_recorded, &pinned_written] {
        db.execute("UPDATE memory_entries SET pinned = 1 WHERE id = ?1", [id])
            .unwrap();
    }
    // 101 written, the oldest first: with the 5 above, 106, 6 over the cap.
    let written: Vec<String> = (0..101)
        .map(|n| stored(&db, false, 180 - n, &format!("written {n}")))
        .collect();
    drop(db);
    user.status();
    eventually("the cut", || !events_named(&user, "memory.cut").is_empty());
    let kept = {
        let mut kept = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let page = user
                .call(
                    "memory.list",
                    json!({"project": "app", "limit": 200, "cursor": cursor}),
                )
                .unwrap();
            for entry in page["entries"].as_array().unwrap() {
                kept.push(entry["id"].as_str().unwrap().to_owned());
            }
            match page["cursor"].as_str() {
                Some(next) => cursor = Some(next.to_owned()),
                None => break,
            }
        }
        kept
    };
    assert_eq!(kept.len(), 100);
    for gone in recorded.iter().chain(&written[..3]) {
        assert!(!kept.contains(gone), "{gone} goes");
    }
    for stays in [&pinned_recorded, &pinned_written, &written[3]] {
        assert!(kept.contains(stays), "{stays} stays");
    }
    let cut = events_named(&user, "memory.cut");
    assert_eq!(cut[0]["data"]["over_cap"], 6, "{cut:?}");
}

/// An entry of the bot `bot`'s own memory, written `days` ago: of no project, by the writer.
fn bot_stored(db: &rusqlite::Connection, bot: &str, days: u64, title: &str) -> String {
    let at = now() - days * DAY;
    let n: i64 = db
        .query_row(
            "INSERT INTO memory_entries (id, project, bot, type, at, written_at, updated_at, by, \
             title) VALUES ('M-new', NULL, ?1, 'memo', ?2, ?2, ?2, '\"writer\"', ?3) RETURNING n",
            rusqlite::params![bot, at, title],
            |row| row.get(0),
        )
        .unwrap();
    db.execute("UPDATE memory_entries SET id = 'M-' || n WHERE n = ?1", [n])
        .unwrap();
    format!("M-{n}")
}

/// The ids of the bot `bot`'s own entries, read from the store.
fn bot_ids(user: &User, bot: &str) -> Vec<String> {
    let db = db(user);
    let mut statement = db
        .prepare("SELECT id FROM memory_entries WHERE bot = ?1 ORDER BY n")
        .unwrap();
    statement
        .query_map([bot], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn past_the_period_a_bot_s_own_unpinned_entry_retires() {
    let user = user().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.call("memory.set", json!({"keep": {"written_days": 730}}))
        .unwrap();
    assert!(user.run(&["daemon", "stop"]).status.success());
    let db = db(&user);
    let old = bot_stored(&db, "b-dev", 800, "old habit");
    let pinned = bot_stored(&db, "b-dev", 800, "pinned habit");
    db.execute(
        "UPDATE memory_entries SET pinned = 1 WHERE id = ?1",
        [&pinned],
    )
    .unwrap();
    let young = bot_stored(&db, "b-dev", 100, "young habit");
    drop(db);
    user.status();
    eventually("the cut", || !events_named(&user, "memory.cut").is_empty());
    assert_eq!(
        bot_ids(&user, "b-dev"),
        [pinned, young],
        "{old} alone retires"
    );
    let cut = events_named(&user, "memory.cut");
    assert_eq!(cut.len(), 1, "said once: {cut:?}");
    assert_eq!(cut[0]["data"]["bot"], "b-dev");
    assert_eq!(cut[0]["data"]["aged"], 1);
    assert_eq!(cut[0]["data"]["over_cap"], 0);
}

#[test]
fn past_the_cap_a_bot_s_oldest_unpinned_entry_retires() {
    let user = user();
    user.status();
    assert!(user.run(&["daemon", "stop"]).status.success());
    let db = db(&user);
    // The oldest of all, pinned: it stays whatever the cap.
    let pinned = bot_stored(&db, "b-dev", 300, "pinned habit");
    db.execute(
        "UPDATE memory_entries SET pinned = 1 WHERE id = ?1",
        [&pinned],
    )
    .unwrap();
    // With the pinned one, 1,002: two over the cap, the oldest unpinned two go.
    let habits: Vec<String> = (0..1_001)
        .map(|n| bot_stored(&db, "b-dev", 250 - n / 5, &format!("habit {n}")))
        .collect();
    // Another bot's few are not counted with them.
    let other = bot_stored(&db, "b-ops", 290, "another bot's habit");
    drop(db);
    user.status();
    eventually("the cut", || !events_named(&user, "memory.cut").is_empty());
    let kept = bot_ids(&user, "b-dev");
    assert_eq!(kept.len(), 1_000);
    for gone in &habits[..2] {
        assert!(!kept.contains(gone), "{gone} retires");
    }
    assert!(kept.contains(&pinned), "the pinned one stays");
    assert!(kept.contains(&habits[2]));
    assert_eq!(bot_ids(&user, "b-ops"), [other]);
    let cut = events_named(&user, "memory.cut");
    assert_eq!(cut.len(), 1, "{cut:?}");
    assert_eq!(cut[0]["data"]["bot"], "b-dev");
    assert_eq!(cut[0]["data"]["over_cap"], 2, "{cut:?}");
}

#[test]
fn the_command_line_corrects_the_memory_and_its_types() {
    let user = user();
    project(&user, "app");
    let run = |args: &[&str]| {
        let output = user.run(args);
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let written: Value = serde_json::from_str(&run(&[
        "memory",
        "write",
        "--project",
        "app",
        "--type",
        "memo",
        "--title",
        "The demo is on Fridays",
        "--json",
    ]))
    .unwrap();
    let id = written["entry"]["id"].as_str().unwrap().to_owned();
    let edited = run(&["memory", "edit", &id, "--title", "The demo is on Thursdays"]);
    assert!(edited.contains("The demo is on Thursdays"), "{edited}");
    run(&["memory", "pin", &id]);
    assert_eq!(show(&user, &id)["entry"]["pinned"], true);
    run(&["memory", "pin", &id, "--off"]);
    assert_eq!(show(&user, &id)["entry"]["pinned"], false);
    let moved = run(&["memory", "move", &id, "--global"]);
    let global = ids(&user, json!({}));
    assert_eq!(global.len(), 1);
    assert!(moved.contains(&global[0]), "{moved}");
    run(&["memory", "rm", &global[0]]);
    assert!(ids(&user, json!({})).is_empty());

    run(&[
        "memory",
        "type",
        "habit",
        "--when",
        "How the user works.",
        "--scopes",
        "global",
        "--field",
        "user_said!",
    ]);
    let habit = type_named(&user, "habit").unwrap();
    assert_eq!(habit["scopes"], "global");
    assert_eq!(
        habit["fields"],
        json!([{"name": "user_said", "required": true}])
    );
    let types = run(&["memory", "types"]);
    assert!(
        types.contains("habit") && types.contains("How the user works."),
        "{types}"
    );
    run(&["memory", "type", "habit", "--retire"]);
    assert_eq!(type_named(&user, "habit").unwrap()["retired"], true);

    let kept = run(&["memory", "set", "--recorded-days", "30", "--notes", "5"]);
    assert!(kept.contains("30 days"), "{kept}");
    let settings = user.call("memory.settings", json!({})).unwrap();
    assert_eq!(settings["keep"]["recorded_days"], 30);
    assert_eq!(settings["keep"]["notes"], 5);
}

/// What the clean check refuses: a path of the project `app` and a pull request of it.
const NAMES_APP: &str = "The retry in app/src/upload.rs waits for #212";

/// Each kind the clean check found, said in the refusal.
fn names_app(why: &str) {
    for said in [
        "`app/src/upload.rs`",
        "(a path of a project)",
        "`#212`",
        "scope project",
    ] {
        assert!(why.contains(said), "{said}: {why}");
    }
}

#[test]
fn a_global_write_of_the_user_naming_a_project_is_refused_with_the_kind_found() {
    let user = user();
    project(&user, "app");
    let (code, why) = refused(
        &user,
        "memory.write",
        json!({"scope": "global", "type": "memo", "title": NAMES_APP}),
    );
    assert_eq!(code, "refused", "{why}");
    names_app(&why);
    let (code, why) = refused(
        &user,
        "memory.write",
        json!({"scope": "global", "type": "decision", "title": "Retries back off",
            "fields": {"why": NAMES_APP}}),
    );
    assert_eq!(code, "refused", "a field is checked too: {why}");
    names_app(&why);
    assert!(ids(&user, json!({})).is_empty(), "nothing written");
    // The same words stay the project's to keep.
    memo(&user, NAMES_APP);
}

#[test]
fn an_edit_of_a_global_entry_naming_a_project_is_refused() {
    let user = user();
    project(&user, "app");
    let entry = write(
        &user,
        json!({"scope": "global", "type": "memo", "title": "Retries back off"}),
    );
    let id = entry["id"].as_str().unwrap();
    let (code, why) = refused(&user, "memory.edit", json!({"id": id, "body": NAMES_APP}));
    assert_eq!(code, "refused", "{why}");
    names_app(&why);
    assert_eq!(show(&user, id)["entry"]["body"], "");
    assert!(show(&user, id)["revisions"].as_array().unwrap().is_empty());
}

#[test]
fn a_move_to_global_naming_a_project_is_refused() {
    let user = user();
    project(&user, "app");
    let id = memo(&user, NAMES_APP)["id"].as_str().unwrap().to_owned();
    let (code, why) = refused(&user, "memory.move", json!({"id": id, "scope": "global"}));
    assert_eq!(code, "refused", "{why}");
    names_app(&why);
    assert_eq!(show(&user, &id)["entry"]["project"], "app", "it stays");
}

#[test]
fn a_move_to_global_keeps_of_each_note_its_role_and_time_and_drops_the_revisions() {
    let user = user();
    project(&user, "app");
    user.status();
    assert!(user.run(&["daemon", "stop"]).status.success());
    let db = db(&user);
    let id = stored(&db, false, 1, "Retries back off");
    let noted_by = json!([{"agent": "a1b2c3d4e5f6", "session": "a1b2c3d4e5f6",
        "title": "Upload retry in app", "role": "lead", "place": "app", "branch": "fix/208",
        "note": {"id": "N-1", "text": "app/src/upload.rs retries", "why": ""}, "at": 1_000}]);
    db.execute(
        "UPDATE memory_entries SET by = '\"writer\"', noted_by = ?2 WHERE id = ?1",
        rusqlite::params![id, noted_by.to_string()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO memory_revisions (entry, at, by, title, body, fields) VALUES \
         ((SELECT n FROM memory_entries WHERE id = ?1), 1, '{}', 'Retry in app/src/upload.rs', \
         '', '{}')",
        [&id],
    )
    .unwrap();
    drop(db);
    let moved = user
        .call("memory.move", json!({"id": id, "scope": "global"}))
        .unwrap()["entry"]
        .clone();
    assert_eq!(moved["noted_by"], json!([{"role": "lead", "at": 1_000}]));
    let shown = show(&user, moved["id"].as_str().unwrap());
    assert_eq!(
        shown["revisions"],
        json!([]),
        "the texts it had were the project's"
    );
}

#[test]
fn a_global_type_of_the_user_naming_a_project_is_refused() {
    let user = user();
    project(&user, "app");
    project(&user, "orbit");
    let (code, why) = refused(
        &user,
        "memory.type_set",
        json!({"name": "upload_note", "when": "For the retry in app/src/upload.rs",
            "scopes": "both"}),
    );
    assert_eq!(code, "refused", "its sentence: {why}");
    assert!(why.contains("(a path of a project)"), "{why}");
    let (code, why) = refused(
        &user,
        "memory.type_set",
        json!({"name": "orbit_upload", "when": "An upload that failed.", "scopes": "global"}),
    );
    assert_eq!(code, "refused", "its name: {why}");
    let (code, why) = refused(
        &user,
        "memory.type_set",
        json!({"name": "upload", "when": "An upload that failed.", "scopes": "both",
            "fields": [{"name": "orbit_link"}]}),
    );
    assert_eq!(code, "refused", "a field's name: {why}");
    let (code, why) = refused(
        &user,
        "memory.type_set",
        json!({"name": "lesson", "when": "A trap of app/src/upload.rs."}),
    );
    assert_eq!(code, "refused", "a built-in's sentence: {why}");
    // A project's own type may name it; widened to both, it is checked.
    user.call(
        "memory.type_set",
        json!({"name": "upload_note", "when": "For the retry in app/src/upload.rs",
            "scopes": "project"}),
    )
    .unwrap();
    let (code, why) = refused(
        &user,
        "memory.type_set",
        json!({"name": "upload_note", "when": "For the retry in app/src/upload.rs",
            "scopes": "both"}),
    );
    assert_eq!(code, "refused", "widened: {why}");
    assert_eq!(
        type_named(&user, "upload_note").unwrap()["scopes"],
        "project"
    );
    assert!(type_named(&user, "orbit_upload").is_none());
}

#[test]
fn a_types_scopes_are_not_narrowed_while_entries_of_the_other_scope_exist() {
    let user = user();
    user.call(
        "memory.type_set",
        json!({"name": "habit", "when": "How the user works."}),
    )
    .unwrap();
    let id = write(
        &user,
        json!({"scope": "global", "type": "habit", "title": "Small commits"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (code, why) = refused(
        &user,
        "memory.type_set",
        json!({"name": "habit", "when": "How the user works.", "scopes": "project"}),
    );
    assert_eq!(code, "refused", "{why}");
    assert!(why.contains("global"), "{why}");
    user.call("memory.remove", json!({"id": id})).unwrap();
    user.call(
        "memory.type_set",
        json!({"name": "habit", "when": "How the user works.", "scopes": "project"}),
    )
    .unwrap();
}

#[test]
fn with_the_memory_off_on_this_machine_the_cut_removes_nothing() {
    let user = user();
    project(&user, "app");
    user.call("memory.set", json!({"on": false})).unwrap();
    assert!(user.run(&["daemon", "stop"]).status.success());
    let old = stored(&db(&user), true, 400, "old");
    user.status();
    // The sweep runs at once and every 5 seconds: one ran.
    std::thread::sleep(Duration::from_secs(7));
    assert!(events_named(&user, "memory.cut").is_empty());
    assert_eq!(ids(&user, json!({"project": "app"})), [old]);
}

#[test]
fn with_the_memory_off_in_a_project_the_cut_leaves_its_entries() {
    let user = user();
    project(&user, "app");
    project(&user, "api");
    user.call("memory.set", json!({"project": "app", "on": false}))
        .unwrap();
    assert!(user.run(&["daemon", "stop"]).status.success());
    let db = db(&user);
    let kept = stored(&db, true, 400, "app's");
    let cut = stored(&db, true, 400, "api's");
    db.execute(
        "UPDATE memory_entries SET project = 'api' WHERE id = ?1",
        [&cut],
    )
    .unwrap();
    drop(db);
    user.status();
    eventually("the cut", || !events_named(&user, "memory.cut").is_empty());
    let said = events_named(&user, "memory.cut");
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0]["data"]["project"], "api");
    assert_eq!(
        ids(&user, json!({"project": "app", "scope": "project"})),
        [kept]
    );
}

#[test]
fn an_old_recorded_entry_a_kept_entry_names_as_its_source_stays() {
    let user = user();
    project(&user, "app");
    write(
        &user,
        json!({"project": "app", "scope": "project", "type": "memo",
            "title": "The upload retry was hard", "sources": [{"kind": "session", "value": "a1"}]}),
    );
    assert!(user.run(&["daemon", "stop"]).status.success());
    let db = db(&user);
    let named = stored(&db, true, 400, "named");
    db.execute(
        "INSERT INTO memory_sources (entry, kind, value) VALUES \
         ((SELECT n FROM memory_entries WHERE id = ?1), 'session', 'a1')",
        [&named],
    )
    .unwrap();
    let alone = stored(&db, true, 400, "alone");
    drop(db);
    user.status();
    eventually("the cut", || !events_named(&user, "memory.cut").is_empty());
    let kept = ids(&user, json!({"project": "app"}));
    assert!(kept.contains(&named), "{kept:?}");
    assert!(!kept.contains(&alone), "{kept:?}");
}

#[test]
fn above_the_cap_an_entry_linked_to_or_replacing_a_kept_one_stays() {
    let user = user();
    project(&user, "app");
    user.call("memory.set", json!({"keep": {"entries": 100}}))
        .unwrap();
    assert!(user.run(&["daemon", "stop"]).status.success());
    let db = db(&user);
    // The oldest: one a kept entry links to, one that replaces a kept (pinned) entry.
    let linked = stored(&db, false, 300, "linked to");
    let replacing = stored(&db, false, 299, "replacing");
    let replaced = stored(&db, false, 298, "replaced and pinned");
    db.execute(
        "UPDATE memory_entries SET pinned = 1, state = 'replaced' WHERE id = ?1",
        [&replaced],
    )
    .unwrap();
    let written: Vec<String> = (0..102)
        .map(|n| stored(&db, false, 200 - n, &format!("written {n}")))
        .collect();
    let link = |from: &str, to: &str, kind: &str| {
        db.execute(
            "INSERT INTO memory_links (from_entry, to_entry, kind) VALUES \
             ((SELECT n FROM memory_entries WHERE id = ?1), \
              (SELECT n FROM memory_entries WHERE id = ?2), ?3)",
            [from, to, kind],
        )
        .unwrap();
    };
    link(&written[101], &linked, "related");
    link(&replacing, &replaced, "replaces");
    drop(db);
    user.status();
    eventually("the cut", || !events_named(&user, "memory.cut").is_empty());
    let mut kept = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let page = user
            .call(
                "memory.list",
                json!({"project": "app", "limit": 200, "cursor": cursor, "state": "all"}),
            )
            .unwrap();
        for entry in page["entries"].as_array().unwrap() {
            kept.push(entry["id"].as_str().unwrap().to_owned());
        }
        match page["cursor"].as_str() {
            Some(next) => cursor = Some(next.to_owned()),
            None => break,
        }
    }
    assert_eq!(kept.len(), 100);
    for stays in [&linked, &replacing, &replaced, &written[5]] {
        assert!(kept.contains(stays), "{stays} stays");
    }
    for gone in &written[..5] {
        assert!(!kept.contains(gone), "{gone} goes");
    }
}

#[test]
fn a_replaced_entry_whose_replacer_is_removed_or_moved_is_current_again() {
    let user = user();
    project(&user, "app");
    project(&user, "api");
    let decision = |title: &str, replaces: Option<&str>| {
        write(
            &user,
            json!({"project": "app", "scope": "project", "type": "decision", "title": title,
                "fields": {"why": "the API's limit"}, "replaces": replaces}),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let old = decision("A fixed backoff for uploads", None);
    let removed = decision("An exponential backoff for uploads", Some(&old));
    assert_eq!(show(&user, &old)["entry"]["state"], "replaced");
    user.call("memory.remove", json!({"id": removed})).unwrap();
    assert_eq!(show(&user, &old)["entry"]["state"], "current", "removed");

    let moved = decision("A jittered backoff for uploads", Some(&old));
    assert_eq!(show(&user, &old)["entry"]["state"], "replaced");
    user.call(
        "memory.move",
        json!({"id": moved, "scope": "project", "project": "api"}),
    )
    .unwrap();
    assert_eq!(show(&user, &old)["entry"]["state"], "current", "moved");
    let changed = events_named(&user, "memory.changed");
    assert!(
        changed.iter().any(
            |event| event["data"]["id"] == old.as_str() && event["data"]["change"] == "current"
        ),
        "{changed:?}"
    );
}

#[test]
fn an_entry_moved_to_another_project_keeps_of_its_notes_only_role_and_time() {
    let user = user();
    project(&user, "app");
    project(&user, "api");
    assert!(user.run(&["daemon", "stop"]).status.success());
    let db = db(&user);
    let id = stored(&db, false, 1, "Retries back off");
    let noted_by = json!([{"agent": "a1b2c3d4e5f6", "session": "a1b2c3d4e5f6",
        "title": "Upload retry in app", "role": "lead", "place": "app", "branch": "fix/208",
        "note": {"id": "N-1", "text": "app/src/upload.rs retries", "why": ""}, "at": 1_000}]);
    db.execute(
        "UPDATE memory_entries SET by = '\"writer\"', noted_by = ?2 WHERE id = ?1",
        rusqlite::params![id, noted_by.to_string()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO memory_revisions (entry, at, by, title, body, fields) VALUES \
         ((SELECT n FROM memory_entries WHERE id = ?1), 1, '{}', 'Retry in app/src/upload.rs', \
         '', '{}')",
        [&id],
    )
    .unwrap();
    drop(db);
    let moved = user
        .call(
            "memory.move",
            json!({"id": id, "scope": "project", "project": "api"}),
        )
        .unwrap()["entry"]
        .clone();
    assert_eq!(moved["noted_by"], json!([{"role": "lead", "at": 1_000}]));
    assert_eq!(show(&user, &id)["revisions"], json!([]));
}

#[test]
fn the_list_says_its_total_and_filters_by_its_author() {
    let user = user();
    project(&user, "app");
    for title in ["First memo", "Second memo", "Third memo"] {
        memo(&user, title);
    }
    let first = user
        .call(
            "memory.list",
            json!({"project": "app", "by": "user", "limit": 2}),
        )
        .unwrap();
    assert_eq!(first["total"], 3, "{first}");
    assert_eq!(first["entries"].as_array().unwrap().len(), 2);
    let cursor = first["cursor"].as_str().expect("a next page").to_owned();
    let next = user
        .call(
            "memory.list",
            json!({"project": "app", "by": "user", "limit": 2, "cursor": cursor}),
        )
        .unwrap();
    assert_eq!(next["entries"].as_array().unwrap().len(), 1);
    assert!(next.get("total").is_none(), "said with the first page only");
    let recorded = user
        .call("memory.list", json!({"project": "app", "by": "flottille"}))
        .unwrap();
    assert!(
        recorded["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["by"] == "flottille"),
        "{recorded}"
    );
    let (code, _) = refused(&user, "memory.list", json!({"by": "someone"}));
    assert_eq!(code, "invalid-params");
}

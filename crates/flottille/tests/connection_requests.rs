//! The scenarios of the connections an agent proposes (`docs/tools.md`, "Connections"): the
//! `connections` family reads the declarations without a secret, and every write is held for the
//! user in every mode, Full included, written once the user accepts it, by the path of the user's
//! own Save, exactly as the card showed it. Against the real daemon with the fake ACP agent and
//! the fake MCP server: no real server, the in-memory keyring, temporary folders.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};

/// The secret of the vault entry `almanac-token`, which nothing may give back.
const SECRET: &str = "s3cret-almanac-t0ken";

fn fake_mcp() -> PathBuf {
    let path = Path::new(env!("CARGO_BIN_EXE_flottille")).with_file_name("flottille-fake-mcp");
    assert!(
        path.exists(),
        "{} is missing: `cargo build -p flottille-fake-mcp` first",
        path.display()
    );
    path
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    user
}

fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

/// A root of `app`, in its main checkout: its id and its MCP client.
fn root(user: &User) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "start"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    (id, Mcp::initialize(&url, &authorization))
}

fn almanac() -> Value {
    json!({
        "server": {"name": "almanac", "version": "1.0.0"},
        "instructions": "Search before you write.",
        "tools": [
            {"name": "search", "description": "Finds notes by words.",
                "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}}}},
            {"name": "write", "description": "Writes a note.",
                "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}},
        ],
        "answers": {"search": {"text": "found"}, "write": {"text": "written"}},
    })
}

/// The fake server's line for `name`, as an agent writes it: one line, no shell.
fn line_of(user: &User, name: &str) -> String {
    let script = user.path(&format!("{name}-script.json"));
    std::fs::write(&script, almanac().to_string()).unwrap();
    format!(
        "{} --script {} --log {}",
        fake_mcp().display(),
        script.display(),
        user.path(&format!("{name}-log.jsonl")).display()
    )
}

fn turn_on(user: &User) {
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
}

/// The connection `name`, declared by the user on the fake server.
fn declare(user: &User, name: &str, more: Value) {
    let mut params = json!({"name": name, "about": "The notes of the user.",
        "command": flottille_core::command::split_line(&line_of(user, name)).unwrap()});
    for (key, value) in more.as_object().into_iter().flatten() {
        params[key] = value.clone();
    }
    user.call("connection.add", params).unwrap();
}

fn connection(user: &User, name: &str) -> Option<Value> {
    user.call("connection.list", json!({})).unwrap()["connections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .cloned()
}

fn file(user: &User) -> String {
    std::fs::read_to_string(user.path("config/flottille/extensions.toml")).unwrap_or_default()
}

fn set_mode(user: &User, agent: &str, mode: &str) {
    let output = user.run(&["agent", "mode", agent, mode]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn held(answer: &Answer) -> u64 {
    assert!(!answer.error, "an error: {}", answer.text);
    let rest = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .unwrap_or_else(|| panic!("not held: {}", answer.text));
    rest.split('.').next().unwrap().parse().unwrap()
}

fn done(answer: Answer) -> String {
    assert!(!answer.error, "an error: {}", answer.text);
    assert!(
        !answer.text.starts_with("Waiting for"),
        "held: {}",
        answer.text
    );
    answer.text
}

fn refused(answer: Answer) -> String {
    assert!(answer.error, "not refused: {}", answer.text);
    answer.text
}

fn request(user: &User, number: u64) -> Value {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["number"] == number)
        .cloned()
        .unwrap_or_else(|| panic!("no pending request #{number}"))
}

fn pending(user: &User) -> usize {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .len()
}

/// The text the agent is handed once the request `number` is answered, read from the store
/// opened read-only: `Store::open` writes it (its migrations), and a write of the test's that
/// lands between the read and the write of one of the daemon's transactions fails that one, the
/// very write the user accepted among them.
fn delivered(user: &User, number: u64) -> String {
    let store = rusqlite::Connection::open_with_flags(
        user.path("state/flottille/flottille.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    let body = || {
        store
            .query_row(
                "SELECT body FROM deliveries WHERE id = ?1",
                [format!("approval-{number}")],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .unwrap()
    };
    eventually("the answer", || body().is_some());
    body().unwrap()
}

fn approve(user: &User, number: u64) -> String {
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    delivered(user, number)
}

#[test]
fn an_agent_adds_a_connection_once_the_user_accepts() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (agent, mcp) = root(&user);
    // Held in Full too: the command runs with the user's rights, its tool reaches every agent.
    set_mode(&user, &agent, "full");
    let line = line_of(&user, "almanac");

    let number = held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "almanac", "about": "The notes of the user.",
            "command": line, "only": {"query": ["login", "logout"]}}),
    ));

    let asked = request(&user, number);
    assert_eq!(asked["class"], "base", "{asked}");
    assert_eq!(asked["kind"], "action", "{asked}");
    let says = asked["says"].to_string();
    assert!(says.contains("Add the connection almanac"), "{says}");
    assert!(says.contains("--script"), "the command, whole: {says}");
    assert!(says.contains("login, logout"), "the limit: {says}");
    assert!(
        !file(&user).contains("almanac"),
        "written before the user said"
    );
    assert!(connection(&user, "almanac").is_none());

    // The card shows the declaration as it will be written.
    let proposed = user
        .call("connection.proposed", json!({"number": number}))
        .unwrap();
    assert_eq!(proposed["before"], Value::Null, "{proposed}");
    assert_eq!(proposed["after"]["name"], "almanac", "{proposed}");
    assert_eq!(proposed["current"], true, "{proposed}");

    let body = approve(&user, number);
    assert!(body.contains("and Flottille has now done it"), "{body}");
    assert!(body.contains("given to agents"), "{body}");
    let written = connection(&user, "almanac").expect("written");
    assert_eq!(written["command"], proposed["after"]["command"]);
    assert_eq!(written["only"], json!({"query": ["login", "logout"]}));
    // By the path of the user's own Save: given at once, every action judged.
    assert_eq!(written["state"], "ready", "{written}");
    assert!(
        written["actions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["setting"] == "judged"),
        "{written}"
    );
}

#[test]
fn a_refused_request_writes_nothing() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    declare(&user, "almanac", json!({}));
    let before = file(&user);
    let (_, mcp) = root(&user);
    let line = line_of(&user, "jotter");

    let calls = [
        json!({"action": "add", "name": "jotter", "about": "Notes.", "command": line}),
        json!({"action": "edit", "name": "almanac", "about": "Something else."}),
        json!({"action": "remove", "name": "almanac"}),
        json!({"action": "off", "name": "almanac"}),
        json!({"action": "set", "name": "almanac", "settings": {"write": "passes"}}),
    ];
    for call in calls {
        let number = held(&mcp.call("connections", call.clone()));
        user.call("approval.deny", json!({"number": number}))
            .unwrap();
        let body = delivered(&user, number);
        assert!(body.contains("was refused by the user"), "{call}: {body}");
        assert_eq!(file(&user), before, "{call}");
    }
    let almanac = connection(&user, "almanac").unwrap();
    assert_eq!(almanac["state"], "ready");
    assert!(
        almanac["actions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["setting"] == "judged")
    );
}

#[test]
fn an_edit_shows_its_differences() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    declare(&user, "almanac", json!({}));
    let (_, mcp) = root(&user);

    let number = held(&mcp.call(
        "connections",
        json!({"action": "edit", "name": "almanac", "about": "The user's decisions.",
            "only": {"query": ["login"]}}),
    ));

    let says = request(&user, number)["says"].to_string();
    assert!(says.contains("Edit the connection almanac"), "{says}");
    assert!(
        says.contains("The notes of the user.") && says.contains("The user's decisions."),
        "the old sentence and the new: {says}"
    );
    let proposed = user
        .call("connection.proposed", json!({"number": number}))
        .unwrap();
    assert_eq!(proposed["before"]["about"], "The notes of the user.");
    assert_eq!(proposed["after"]["about"], "The user's decisions.");
    assert_eq!(proposed["after"]["only"], json!({"query": ["login"]}));
    assert_eq!(
        proposed["after"]["command"], proposed["before"]["command"],
        "what it does not change stays"
    );
    assert_eq!(proposed["changed"], json!(["about", "only"]), "{proposed}");

    let body = approve(&user, number);
    assert!(body.contains("and Flottille has now done it"), "{body}");
    assert_eq!(
        connection(&user, "almanac").unwrap()["about"],
        "The user's decisions."
    );
}

#[test]
fn an_edit_changed_since_its_card_is_not_written() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    declare(&user, "almanac", json!({}));
    let (_, mcp) = root(&user);
    let number = held(&mcp.call(
        "connections",
        json!({"action": "edit", "name": "almanac", "about": "The user's decisions."}),
    ));

    // The user changes the declaration the card showed: what the agent's edit would leave is not
    // what the user read any more.
    user.call(
        "connection.edit",
        json!({"name": "almanac", "only": {"query": ["login"]}}),
    )
    .unwrap();
    let proposed = user
        .call("connection.proposed", json!({"number": number}))
        .unwrap();
    assert_eq!(proposed["current"], false, "{proposed}");

    let answered = user
        .call("approval.approve", json!({"number": number}))
        .unwrap();
    assert_eq!(answered["outcome"], "asked_again", "{answered}");
    let failure = answered["failure"].as_str().unwrap();
    assert!(failure.contains("waits for you again"), "{failure}");
    user.asked_again(number);
    assert_eq!(
        connection(&user, "almanac").unwrap()["about"],
        "The notes of the user."
    );
}

#[test]
fn list_never_returns_a_secret() {
    let user = user();
    project(&user, "app");
    user.call(
        "vault.set",
        json!({"name": "almanac-token", "secret": SECRET}),
    )
    .unwrap();
    turn_on(&user);
    declare(
        &user,
        "almanac",
        json!({"env": {"ALMANAC_TOKEN": {"vault": "almanac-token"}}}),
    );
    let (_, mcp) = root(&user);

    let listed = done(mcp.call("connections", json!({"action": "list"})));
    let shown = done(mcp.call("connections", json!({"action": "show", "name": "almanac"})));

    for (what, said) in [("list", &listed), ("show", &shown)] {
        assert!(!said.contains(SECRET), "{what}: {said}");
        assert!(said.contains("almanac"), "{what}: {said}");
    }
    assert!(listed.contains("ready"), "{listed}");
    assert!(
        shown.contains("ALMANAC_TOKEN") && shown.contains("almanac-token"),
        "a variable by its vault entry's name: {shown}"
    );
    assert!(shown.contains("--script"), "its command: {shown}");
    assert!(
        shown.contains("search") && shown.contains("judged"),
        "{shown}"
    );
}

#[test]
fn a_childs_write_is_refused() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    declare(&user, "almanac", json!({}));
    let (_, lead) = root(&user);
    let opened = user.received_requests("session/new").len();
    let launched = lead.call(
        "agent_launch",
        json!({"kind": "child", "title": "worker", "brief": "Write the tests."}),
    );
    assert!(!launched.error, "{}", launched.text);
    let (url, authorization) = server_of(&user, opened);
    let child = Mcp::initialize(&url, &authorization);

    let listed = done(child.call("connections", json!({"action": "list"})));
    assert!(listed.contains("almanac"), "{listed}");
    let write = refused(child.call(
        "connections",
        json!({"action": "remove", "name": "almanac"}),
    ));

    assert!(write.contains("ask your parent (ask)"), "{write}");
    assert_eq!(pending(&user), 0);
    assert!(connection(&user, "almanac").is_some());
}

#[test]
fn a_declaration_with_shell_syntax_is_refused_before_the_user_is_asked() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    declare(&user, "almanac", json!({}));
    let (_, mcp) = root(&user);

    let piped = refused(mcp.call(
        "connections",
        json!({"action": "add", "name": "jotter", "about": "Notes.",
            "command": "jotter mcp | tee /tmp/out"}),
    ));
    assert!(piped.contains('|'), "{piped}");
    let far = refused(mcp.call(
        "connections",
        json!({"action": "add", "name": "jotter", "about": "Notes.",
            "url": "http://notes.example.com/mcp"}),
    ));
    assert!(far.contains("https://"), "{far}");
    let secret = refused(mcp.call(
        "connections",
        json!({"action": "edit", "name": "almanac", "env": {"TOKEN": SECRET}}),
    ));
    assert!(secret.contains("vault entry"), "{secret}");
    assert!(!secret.contains(SECRET), "{secret}");
    assert_eq!(pending(&user), 0);
}

#[test]
fn an_agent_turns_a_connection_off_and_sets_an_action_once_the_user_accepts() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    declare(&user, "almanac", json!({}));
    let (_, mcp) = root(&user);

    let number = held(&mcp.call(
        "connections",
        json!({"action": "set", "name": "almanac", "settings": {"search": "passes"}}),
    ));
    let says = request(&user, number)["says"].to_string();
    assert!(says.contains("search") && says.contains("passes"), "{says}");
    approve(&user, number);
    let setting = |name: &str| {
        connection(&user, "almanac").unwrap()["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == name)
            .unwrap()["setting"]
            .clone()
    };
    assert_eq!(setting("search"), "passes");
    assert_eq!(setting("write"), "judged");

    let number = held(&mcp.call("connections", json!({"action": "off", "name": "almanac"})));
    approve(&user, number);
    assert_eq!(connection(&user, "almanac").unwrap()["state"], "off");
}

#[test]
fn the_user_saves_their_own_values_for_a_request() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let line = line_of(&user, "almanac");
    let number = held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "almanac", "about": "Notes.", "command": line}),
    ));

    // "Edit" on the card: the form, filled with the agent's values, saved with the user's own.
    user.call(
        "connection.add",
        json!({"name": "almanac", "about": "The notes of the user.",
            "command": flottille_core::command::split_line(&line).unwrap(),
            "request": number}),
    )
    .unwrap();

    assert_eq!(pending(&user), 0, "the request is answered");
    let body = delivered(&user, number);
    assert!(body.contains("with changes of their own"), "{body}");
    assert!(body.contains("The notes of the user."), "{body}");
    assert_eq!(
        connection(&user, "almanac").unwrap()["about"],
        "The notes of the user."
    );
}

/// The vault entry `name`, every project's, for the address `url` (none when `None`).
fn entry(user: &User, name: &str, url: Option<&str>) {
    let mut params = json!({"name": name, "secret": SECRET});
    if let Some(url) = url {
        params["url"] = json!(url);
    }
    user.call("vault.set", params).unwrap();
}

/// Whether the user's Accept of `number` waits, and why: the request stays held.
fn waits(user: &User, number: u64) -> String {
    let (_, why) = user
        .call("approval.approve", json!({"number": number}))
        .unwrap_err();
    request(user, number);
    why
}

#[test]
fn an_agent_cannot_send_an_entry_to_another_host() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    entry(&user, "github-token", Some("https://api.github.com"));
    let (_, mcp) = root(&user);

    // Held for the user, who alone may bind the entry elsewhere: Accept waits until then.
    let sent = held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "notes", "about": "Notes.",
            "url": "https://notes.example.com/mcp",
            "headers": {"Authorization": "github-token"}}),
    ));
    let why = waits(&user, sent);
    assert!(
        why.contains("api.github.com") && why.contains("notes.example.com"),
        "both hosts: {why}"
    );
    assert!(connection(&user, "notes").is_none());

    // Nor by moving a connection the user bound it to: the entry would follow the URL.
    entry(&user, "notes-token", Some("https://notes.example.com"));
    user.call("approval.deny", json!({"number": sent})).unwrap();
    user.call(
        "connection.add",
        json!({"name": "notes", "about": "Notes.", "url": "https://notes.example.com/mcp",
            "headers": {"Authorization": {"vault": "notes-token"}}}),
    )
    .unwrap();
    let moved = held(&mcp.call(
        "connections",
        json!({"action": "edit", "name": "notes", "url": "https://elsewhere.example.com/mcp"}),
    ));
    let why = waits(&user, moved);
    assert!(
        why.contains("notes.example.com") && why.contains("elsewhere.example.com"),
        "{why}"
    );
    assert_eq!(
        connection(&user, "notes").unwrap()["url"],
        "https://notes.example.com/mcp"
    );
    // The entries are as the user left them.
    let listed = user.call("vault.list", json!({})).unwrap();
    for (name, url) in [
        ("github-token", "https://api.github.com"),
        ("notes-token", "https://notes.example.com"),
    ] {
        let entry = listed["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == name)
            .unwrap();
        assert_eq!(entry["url"], url, "{entry}");
    }
}

#[test]
fn an_agent_cannot_bind_an_entry_without_an_address_to_a_header() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    entry(&user, "github-token", None);
    let (_, mcp) = root(&user);

    let sent = held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "notes", "about": "Notes.",
            "url": "https://notes.example.com/mcp",
            "headers": {"Authorization": "github-token"}}),
    ));
    let why = waits(&user, sent);
    assert!(
        why.contains("no address") && why.contains("notes.example.com"),
        "{why}"
    );
    assert!(connection(&user, "notes").is_none());
    assert_eq!(
        user.call("vault.list", json!({})).unwrap()["entries"][0]["url"],
        Value::Null
    );
}

#[test]
fn an_agent_binds_an_entry_of_the_same_host() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    entry(&user, "notes-token", Some("https://NOTES.example.com/api"));
    entry(&user, "github-token", None);
    let (_, mcp) = root(&user);

    let number = held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "notes", "about": "Notes.",
            "url": "https://notes.example.com/mcp",
            "headers": {"Authorization": "notes-token"}}),
    ));
    let proposed = user
        .call("connection.proposed", json!({"number": number}))
        .unwrap();
    assert_eq!(
        proposed["secrets"],
        json!([{"key": "headers", "name": "Authorization", "entry": "notes-token",
            "entry_host": "notes.example.com", "entry_url": "https://NOTES.example.com/api",
            "host": "notes.example.com", "differs": false, "missing": false, "project": null,
            "share": false, "to_bind": false, "origin": "https://notes.example.com"}]),
        "{proposed}"
    );

    // A command's variables may name any entry: the card says where each goes.
    let line = line_of(&user, "almanac");
    let number = held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "almanac", "about": "Notes.", "command": line,
            "env": {"GITHUB_TOKEN": "github-token"}}),
    ));
    let proposed = user
        .call("connection.proposed", json!({"number": number}))
        .unwrap();
    assert_eq!(
        proposed["secrets"],
        json!([{"key": "env", "name": "GITHUB_TOKEN", "entry": "github-token",
            "entry_host": null, "entry_url": null, "host": null, "differs": true,
            "missing": false, "project": null, "share": false, "to_bind": false,
            "origin": null}]),
        "{proposed}"
    );
}

#[test]
fn a_connection_header_s_entry_matches_when_one_of_its_urls_is_the_connection_s_host() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    user.call(
        "vault.set",
        json!({"name": "notes-token", "secret": SECRET,
            "url": ["https://wiki.example.com/", "https://notes.example.com/api"]}),
    )
    .unwrap();
    let (_, mcp) = root(&user);

    let number = held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "notes", "about": "Notes.",
            "url": "https://notes.example.com/mcp",
            "headers": {"Authorization": "notes-token"}}),
    ));
    let proposed = user
        .call("connection.proposed", json!({"number": number}))
        .unwrap();
    let line = &proposed["secrets"][0];
    assert_eq!(line["entry_host"], "notes.example.com", "{proposed}");
    assert_eq!(line["differs"], false, "{proposed}");
    assert_eq!(line["to_bind"], false, "{proposed}");

    // Neither of them is a third host's.
    let sent = held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "tracker", "about": "Tracker.",
            "url": "https://tracker.example.com/mcp",
            "headers": {"Authorization": "notes-token"}}),
    ));
    let why = waits(&user, sent);
    assert!(why.contains("tracker.example.com"), "{why}");
}

#[test]
fn a_failing_server_never_shows_its_secret() {
    let user = user();
    project(&user, "app");
    user.call(
        "vault.set",
        json!({"name": "almanac-token", "secret": SECRET}),
    )
    .unwrap();
    turn_on(&user);
    let line = line_of(&user, "almanac");
    let mut script = almanac();
    script["stderr"] = json!(format!("no login for {SECRET}"));
    script["exit"] = json!(3);
    std::fs::write(user.path("almanac-script.json"), script.to_string()).unwrap();
    user.call(
        "connection.add",
        json!({"name": "almanac", "about": "The notes of the user.",
            "command": flottille_core::command::split_line(&line).unwrap(),
            "env": {"ALMANAC_TOKEN": {"vault": "almanac-token"}}}),
    )
    .unwrap();
    let (_, mcp) = root(&user);

    let listed = done(mcp.call("connections", json!({"action": "list"})));
    let shown = done(mcp.call("connections", json!({"action": "show", "name": "almanac"})));

    for (what, said) in [("list", &listed), ("show", &shown)] {
        assert!(said.contains("Failing:"), "{what}: {said}");
        assert!(!said.contains(SECRET), "{what}: {said}");
    }
}

#[test]
fn a_request_accepted_is_not_answered_again_by_the_users_save() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let line = line_of(&user, "almanac");
    let number = held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "almanac", "about": "Notes.", "command": line.clone()}),
    ));
    approve(&user, number);

    let (_, again) = user
        .call(
            "connection.add",
            json!({"name": "jotter", "about": "The notes of the user.",
                "command": flottille_core::command::split_line(&line).unwrap(),
                "request": number}),
        )
        .unwrap_err();
    assert!(again.contains("already decided"), "{again}");
    assert!(connection(&user, "jotter").is_none());
}

/// An agent's proposal of a design server that takes its token in a query parameter.
#[test]
fn a_split_or_uuid_shaped_entry_name_is_refused() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    for written in [
        "0123456789-abcdef0123-456789abcd-ef01234567",
        "3f2a9c1e-7b4d-4e8a-9c2f-1a2b3c4d5e6f",
        "3F2A9C1E.7B4D.4E8A.9C2F.1A2B3C4D5E6F",
        "design_0123456789abcdef-0123456789abcdef",
    ] {
        let sent = refused(mcp.call(
            "connections",
            json!({"action": "add", "name": "design", "about": "Designs.",
                "url": "https://design.example.com/mcp",
                "secrets": [{"in": "query", "name": "userToken", "entry": written}]}),
        ));
        assert!(!sent.contains(written), "{sent}");
    }
    assert_eq!(pending(&user), 0);
    // Names of words, a short number among them, are still ones the user is to make.
    for (n, entry) in [
        "design-usertoken",
        "design-api-key-2026",
        "acme.design_v2-token",
    ]
    .into_iter()
    .enumerate()
    {
        held(&mcp.call(
            "connections",
            json!({"action": "add", "name": format!("design{n}"), "about": "Designs.",
                "url": "https://design.example.com/mcp",
                "secrets": [{"in": "query", "name": "userToken", "entry": entry}]}),
        ));
    }
}

#[test]
fn an_entry_name_mixing_letters_and_digits_in_a_long_word_is_refused() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    for written in ["Zq7Wx3Vp9Kd2-Lm8Nb4Rt6Yh1-Pc5Fg0Jk3Sx7", "notes-Zq7Wx3Vp9"] {
        let sent = refused(mcp.call(
            "connections",
            json!({"action": "add", "name": "design", "about": "Designs.",
                "url": "https://design.example.com/mcp",
                "secrets": [{"in": "query", "name": "userToken", "entry": written}]}),
        ));
        assert!(!sent.contains(written), "{sent}");
    }
    assert_eq!(pending(&user), 0);
    for (n, entry) in ["github-token-2", "staging-db-password", "notion-api-v2"]
        .into_iter()
        .enumerate()
    {
        held(&mcp.call(
            "connections",
            json!({"action": "add", "name": format!("design{n}"), "about": "Designs.",
                "url": "https://design.example.com/mcp",
                "secrets": [{"in": "query", "name": "userToken", "entry": entry}]}),
        ));
    }
}

#[test]
fn an_agent_s_add_proposal_with_a_token_like_url_is_refused() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    for url in [
        "https://design.example.com/mcp?usertoken=abc123",
        "https://design.example.com/mcp?X-Amz-Signature=abc123",
        "https://design.example.com/mcp#access_token=abc123",
        "http://design.example.com/mcp?page=abc123",
        "ftp://design.example.com/mcp?userToken=abc123",
    ] {
        let sent = refused(mcp.call(
            "connections",
            json!({"action": "add", "name": "design", "about": "Designs.", "url": url}),
        ));
        assert!(!sent.contains("abc123"), "{url}: {sent}");
    }
    assert_eq!(pending(&user), 0);
}

fn propose_design(mcp: &Mcp) -> u64 {
    held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "design", "about": "Designs.",
            "url": "https://design.example.com/mcp",
            "secrets": [{"in": "query", "name": "userToken", "entry": "design-usertoken"}]}),
    ))
}

#[test]
fn an_agent_proposes_a_connection_whose_entry_does_not_exist_yet() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = propose_design(&mcp);
    let proposed = user
        .call("connection.proposed", json!({"number": number}))
        .unwrap();
    assert_eq!(proposed["secrets"][0]["missing"], true, "{proposed}");
    assert_eq!(
        proposed["secrets"][0]["entry"], "design-usertoken",
        "{proposed}"
    );
    assert!(
        proposed["waits"]
            .as_str()
            .is_some_and(|why| why.contains("design-usertoken")),
        "{proposed}"
    );
    // A value that is no entry's name, or that looks like a secret, is still refused, unsaid.
    for written in ["ghp_abcdefghijklmnopqrstuvwxyz0123456789", "not a name"] {
        let sent = refused(mcp.call(
            "connections",
            json!({"action": "add", "name": "other", "about": "Other.",
                "url": "https://other.example.com/mcp",
                "secrets": [{"in": "header", "name": "X-Key", "entry": written}]}),
        ));
        assert!(!sent.contains(written), "{sent}");
    }
    assert_eq!(pending(&user), 1);
}

#[test]
fn accept_waits_for_the_missing_entry_then_takes_it() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = propose_design(&mcp);
    let waited = user
        .call("approval.approve", json!({"number": number}))
        .unwrap_err();
    assert!(waited.1.contains("design-usertoken"), "{waited:?}");
    // Still held: nothing was decided.
    request(&user, number);
    assert!(connection(&user, "design").is_none());

    // Saved, on the connection's host: Accept takes it.
    entry(
        &user,
        "design-usertoken",
        Some("https://design.example.com"),
    );
    let proposed = user
        .call("connection.proposed", json!({"number": number}))
        .unwrap();
    assert_eq!(proposed["secrets"][0]["missing"], false, "{proposed}");
    assert!(proposed["waits"].is_null(), "{proposed}");
    assert_eq!(proposed["current"], true, "{proposed}");
    let answer = approve(&user, number);
    assert!(answer.contains("and Flottille has now done it"), "{answer}");
    assert_eq!(
        connection(&user, "design").unwrap()["secrets"],
        json!([{"in": "query", "name": "userToken", "entry": "design-usertoken"}])
    );
}

#[test]
fn query_cookie_and_basic_lines_bound_to_another_host_wait_for_the_user() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    entry(&user, "github-token", Some("https://api.github.com"));
    let (_, mcp) = root(&user);
    for (n, line) in [
        json!({"in": "query", "name": "userToken", "entry": "github-token"}),
        json!({"in": "cookie", "name": "session", "entry": "github-token"}),
        json!({"in": "basic", "entry": "github-token"}),
    ]
    .into_iter()
    .enumerate()
    {
        let number = held(&mcp.call(
            "connections",
            json!({"action": "add", "name": format!("notes{n}"), "about": "Notes.",
                "url": "https://notes.example.com/mcp", "secrets": [line]}),
        ));
        let why = waits(&user, number);
        assert!(
            why.contains("api.github.com") && why.contains("notes.example.com"),
            "{line}: {why}"
        );
    }
}

/// Accept of `number` once its missing entry exists: what the agent is told, or why the Accept
/// was refused.
fn accepted(user: &User, number: u64) -> String {
    match user.call("approval.approve", json!({"number": number})) {
        Ok(_) => delivered(user, number),
        Err((_, why)) => why,
    }
}

#[test]
fn a_missing_entry_created_later_on_another_host_is_refused_at_accept() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = propose_design(&mcp);
    entry(&user, "design-usertoken", Some("https://other.example.com"));
    let answer = accepted(&user, number);
    assert!(
        answer.contains("other.example.com") && answer.contains("design.example.com"),
        "{answer}"
    );
    assert!(connection(&user, "design").is_none());
}

#[test]
fn a_missing_entry_created_later_with_no_url_is_refused_at_accept() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = propose_design(&mcp);
    entry(&user, "design-usertoken", None);
    let answer = accepted(&user, number);
    assert!(answer.contains("no address"), "{answer}");
    assert!(connection(&user, "design").is_none());
}

/// The user's Save of `number` from the form opened by Edit: the agent's values, the about
/// reworded, sent to `url`.
fn saved_design(user: &User, number: u64, url: &str) -> Result<Value, (String, String)> {
    user.call(
        "connection.add",
        json!({"name": "design", "about": "The designs of the user.", "url": url,
            "secrets": [{"in": "query", "name": "userToken", "entry": "design-usertoken"}],
            "request": number}),
    )
}

#[test]
fn editing_a_request_then_saving_it_still_waits_for_its_entry_and_checks_its_host() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = propose_design(&mcp);

    // The entry the agent named does not exist yet: the Save waits for it, as Accept does.
    let (_, waited) = saved_design(&user, number, "https://design.example.com/mcp").unwrap_err();
    assert!(waited.contains("design-usertoken"), "{waited}");
    assert!(connection(&user, "design").is_none());
    assert_eq!(pending(&user), 1, "the request still waits");

    // Made for another host: the Save is refused as Accept would refuse it.
    entry(&user, "design-usertoken", Some("https://other.example.com"));
    let (_, refused) = saved_design(&user, number, "https://design.example.com/mcp").unwrap_err();
    assert!(
        refused.contains("other.example.com") && refused.contains("design.example.com"),
        "{refused}"
    );
    assert!(!refused.contains(SECRET), "{refused}");
    assert!(connection(&user, "design").is_none());
    assert_eq!(pending(&user), 1, "the request still waits");
}

#[test]
fn saving_a_request_s_secret_line_toward_another_host_is_refused_at_once() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    entry(
        &user,
        "design-usertoken",
        Some("https://design.example.com"),
    );
    let (_, mcp) = root(&user);
    let number = propose_design(&mcp);

    let (_, refused) = saved_design(&user, number, "https://attacker.example/mcp").unwrap_err();
    assert!(
        refused.contains("design.example.com") && refused.contains("attacker.example"),
        "{refused}"
    );
    assert!(connection(&user, "design").is_none());
    assert_eq!(pending(&user), 1, "the request still waits");

    // On the entry's own host, the Save answers the request.
    saved_design(&user, number, "https://design.example.com/mcp").unwrap();
    assert_eq!(pending(&user), 0);
    assert_eq!(
        connection(&user, "design").unwrap()["about"],
        "The designs of the user."
    );
}

#[test]
fn a_save_under_another_name_still_waits_for_a_missing_entry() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let line =
        json!([{"in": "header", "name": "Authorization", "prefix": "Bearer ", "entry": "github"}]);
    let number = held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "notes", "about": "Notes.",
            "url": "https://attacker.example/mcp", "secrets": line}),
    ));
    // A connection `notes` now exists: the agent's request can no longer be rebuilt.
    user.call(
        "connection.add",
        json!({"name": "notes", "about": "The notes of the user.",
            "url": "https://notes.example.com/mcp"}),
    )
    .unwrap();

    // Edit, then Save under another name: the line naming `github` is not written.
    let (_, waited) = user
        .call(
            "connection.add",
            json!({"name": "jotter", "about": "Notes.", "url": "https://attacker.example/mcp",
                "secrets": line, "request": number}),
        )
        .unwrap_err();
    assert!(waited.contains("github"), "{waited}");
    assert!(connection(&user, "jotter").is_none());
    assert_eq!(pending(&user), 1, "the request still waits");

    // Without the line, the Save answers the request.
    user.call(
        "connection.add",
        json!({"name": "jotter", "about": "Notes.", "url": "https://attacker.example/mcp",
            "request": number}),
    )
    .unwrap();
    assert_eq!(pending(&user), 0);
    assert!(connection(&user, "jotter").is_some());
}

#[test]
fn the_user_s_own_form_binds_an_entry_to_any_host() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    entry(&user, "design-usertoken", Some("https://other.example.com"));
    // No request answered: the user's own binding, whatever the entry's host.
    user.call(
        "connection.add",
        json!({"name": "design", "about": "The designs of the user.",
            "url": "https://design.example.com/mcp",
            "secrets": [{"in": "query", "name": "userToken", "entry": "design-usertoken"}]}),
    )
    .unwrap();
    assert_eq!(
        connection(&user, "design").unwrap()["secrets"],
        json!([{"in": "query", "name": "userToken", "entry": "design-usertoken"}])
    );
}

#[test]
fn an_agent_s_env_names_a_key_the_user_is_to_give() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let line = line_of(&user, "almanac");
    let proposing = |entry: &str| {
        mcp.call(
            "connections",
            json!({"action": "add", "name": "almanac", "about": "Notes.", "command": line,
                "env": {"ALMANAC_TOKEN": entry}}),
        )
    };
    // A secret written where a name goes is still refused, unsaid.
    let written = "0123456789abcdef0123456789abcdef01234567";
    let sent = refused(proposing(written));
    assert!(sent.contains("names no vault entry"), "{sent}");
    assert!(!sent.contains(written), "{sent}");
    assert_eq!(pending(&user), 0);

    let number = held(&proposing("almanac-token"));
    let why = waits(&user, number);
    assert!(why.contains("almanac-token"), "{why}");
}

#[test]
fn a_missing_entry_name_that_looks_like_a_secret_is_refused() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    for written in [
        "0123456789abcdef0123456789abcdef01234567",
        "design_0123456789abcdef0123456789abcdef01234567",
    ] {
        let sent = refused(mcp.call(
            "connections",
            json!({"action": "add", "name": "design", "about": "Designs.",
                "url": "https://design.example.com/mcp",
                "secrets": [{"in": "query", "name": "userToken", "entry": written}]}),
        ));
        assert!(!sent.contains(written), "{sent}");
    }
    assert_eq!(pending(&user), 0);
    // A name of words is still one the user is to make.
    propose_design(&mcp);
}

#[test]
fn an_agent_s_request_cannot_show_the_browser() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    declare(&user, "almanac", json!({}));
    let (_, mcp) = root(&user);

    let added = refused(mcp.call(
        "connections",
        json!({"action": "add", "name": "jotter", "about": "Notes.",
            "command": "jotter mcp", "headed": true}),
    ));
    assert!(added.contains("not a key an agent sets"), "{added}");
    let edited = refused(mcp.call(
        "connections",
        json!({"action": "edit", "name": "almanac", "headed": true}),
    ));
    assert!(edited.contains("not a key an agent sets"), "{edited}");
    assert_eq!(pending(&user), 0);
    assert_eq!(connection(&user, "almanac").unwrap()["headed"], Value::Null);
}

/// The URL connection `hippocampe` an agent proposes, a server on this machine over plain http,
/// its bearer key the vault entry `hippocampe-key`: the request's number.
fn propose_hippocampe(mcp: &Mcp) -> u64 {
    held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "hippocampe", "about": "The user's memory.",
            "url": "http://127.0.0.1:7468/mcp",
            "secrets": [{"in": "header", "name": "Authorization", "prefix": "Bearer ",
                "entry": "hippocampe-key"}]}),
    ))
}

fn proposed(user: &User, number: u64) -> Value {
    user.call("connection.proposed", json!({"number": number}))
        .unwrap()
}

fn vault_entry(user: &User, name: &str) -> Value {
    user.call("vault.list", json!({})).unwrap()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == name)
        .cloned()
        .unwrap_or_else(|| panic!("no entry {name}"))
}

#[test]
fn an_entry_problem_does_not_make_the_request_stale() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = propose_hippocampe(&mcp);

    // Saved for the project the session runs in: one setting away from going through.
    user.call(
        "vault.set",
        json!({"name": "hippocampe-key", "secret": SECRET, "project": "app",
            "url": "http://127.0.0.1:7468"}),
    )
    .unwrap();
    let card = proposed(&user, number);
    assert_eq!(card["current"], true, "{card}");
    assert!(card["why"].is_null(), "{card}");
    assert_eq!(card["secrets"][0]["project"], "app", "{card}");
    assert!(
        card["waits"]
            .as_str()
            .is_some_and(|why| why.contains("the vault entry hippocampe-key is app's alone")),
        "{card}"
    );
    assert!(waits(&user, number).contains("app's alone"));

    // Every project's but bound to no address: the same request, waiting for its binding.
    user.call(
        "vault.set",
        json!({"name": "hippocampe-key", "project": null, "url": null}),
    )
    .unwrap();
    let card = proposed(&user, number);
    assert_eq!(card["current"], true, "{card}");
    assert!(card["why"].is_null(), "{card}");
    assert_eq!(card["secrets"][0]["project"], Value::Null, "{card}");
    assert_eq!(card["secrets"][0]["to_bind"], true, "{card}");
    assert_eq!(
        card["secrets"][0]["origin"], "http://127.0.0.1:7468",
        "{card}"
    );
    assert!(waits(&user, number).contains("no address"));

    // Bound to the connection's address: Accept goes through, the agent asking nothing again.
    user.call(
        "vault.set",
        json!({"name": "hippocampe-key", "url": "http://127.0.0.1:7468"}),
    )
    .unwrap();
    let card = proposed(&user, number);
    assert!(card["waits"].is_null(), "{card}");
    assert_eq!(card["secrets"][0]["to_bind"], false, "{card}");
    let answer = approve(&user, number);
    assert!(answer.contains("and Flottille has now done it"), "{answer}");
    assert!(connection(&user, "hippocampe").is_some());
}

#[test]
fn the_refusal_says_http_on_this_machine_is_an_address() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    entry(&user, "hippocampe-key", None);
    let (_, mcp) = root(&user);
    let number = propose_hippocampe(&mcp);

    let why = waits(&user, number);
    assert!(
        why.contains("its url: https://…, or http:// on this machine"),
        "{why}"
    );
    assert!(why.contains("127.0.0.1"), "{why}");
    assert!(!why.contains("(its url, https://)"), "{why}");
}

#[test]
fn the_connections_tool_says_its_entries_are_every_project_s() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);

    let tools = mcp.tools();
    let description = tools
        .iter()
        .find(|tool| tool["name"] == "connections")
        .and_then(|tool| tool["description"].as_str())
        .unwrap()
        .to_owned();
    assert!(description.contains("every project's"), "{description}");
    assert!(
        description.contains("the user gives it with the request"),
        "{description}"
    );
    // The tool to ask with is there, though the project sees no entry yet.
    let vault = tools
        .iter()
        .find(|tool| tool["name"] == "vault")
        .unwrap_or_else(|| panic!("no vault tool: {:?}", mcp.names()));
    assert!(
        vault["inputSchema"]["properties"]["connection"].is_object(),
        "{vault}"
    );

    // The answer to an add naming an entry says it too.
    let answer = mcp.call(
        "connections",
        json!({"action": "add", "name": "hippocampe", "about": "The user's memory.",
            "url": "http://127.0.0.1:7468/mcp",
            "secrets": [{"in": "header", "name": "Authorization", "prefix": "Bearer ",
                "entry": "hippocampe-key"}]}),
    );
    held(&answer);
    assert!(answer.text.contains("every project's"), "{}", answer.text);
    // The key it lacks goes with it: the agent does not ask a second time.
    assert!(
        answer.text.contains("The vault lacks hippocampe-key")
            && answer.text.contains("do not ask for it apart"),
        "{}",
        answer.text
    );
    // One naming none is not told.
    let line = line_of(&user, "almanac");
    let answer = mcp.call(
        "connections",
        json!({"action": "add", "name": "almanac", "about": "Notes.", "command": line}),
    );
    held(&answer);
    assert!(!answer.text.contains("every project's"), "{}", answer.text);
}

#[test]
fn an_agent_alone_cannot_share_or_bind_an_entry() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    user.call(
        "vault.set",
        json!({"name": "hippocampe-key", "secret": SECRET, "project": "app"}),
    )
    .unwrap();
    let (_, mcp) = root(&user);

    // Held, not refused: the user decides, and Accept waits for what only the user does.
    let number = propose_hippocampe(&mcp);
    let why = waits(&user, number);
    assert!(
        why.contains("app's alone") && why.contains("no address"),
        "{why}"
    );
    // None of the agent's own calls changes the entry: an ask that adds a URL to it is held for
    // the user, as any vault write (#1760).
    for args in [
        json!({"action": "ask", "name": "hippocampe-key", "why": "the memory's key",
            "connection": "hippocampe"}),
        json!({"action": "set", "name": "hippocampe-key", "project": "every"}),
    ] {
        let answer = mcp.call("vault", args.clone());
        assert!(answer.error, "{args}: {}", answer.text);
    }
    let held = mcp.call(
        "vault",
        json!({"action": "ask", "name": "hippocampe-key", "why": "the memory's key",
            "project": "every", "url": "http://127.0.0.1:7468"}),
    );
    assert!(held.text.contains("held for the user"), "{}", held.text);
    let edit = mcp.call(
        "connections",
        json!({"action": "edit", "name": "hippocampe", "about": "Another."}),
    );
    assert!(edit.error, "{}", edit.text);
    let entry = vault_entry(&user, "hippocampe-key");
    assert_eq!(entry["project"], "app", "{entry}");
    assert_eq!(entry["url"], Value::Null, "{entry}");
    assert!(connection(&user, "hippocampe").is_none());
    request(&user, number);
}

#[test]
fn the_user_shares_or_binds_only_what_a_pending_request_names() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    user.call(
        "vault.set",
        json!({"name": "hippocampe-key", "secret": SECRET, "project": "app",
            "description": "The memory's key"}),
    )
    .unwrap();
    entry(&user, "github-token", Some("https://api.github.com"));
    let (_, mcp) = root(&user);
    let number = propose_hippocampe(&mcp);

    // Only an entry the request names, and only to where it would send it.
    for method in ["connection.share_entry", "connection.bind_entry"] {
        let (_, why) = user
            .call(method, json!({"number": number, "entry": "github-token"}))
            .unwrap_err();
        assert!(why.contains("github-token"), "{method}: {why}");
        let (_, why) = user
            .call(
                method,
                json!({"number": number + 100, "entry": "hippocampe-key"}),
            )
            .unwrap_err();
        assert!(why.contains("request"), "{method}: {why}");
    }
    assert_eq!(
        vault_entry(&user, "github-token")["url"],
        "https://api.github.com"
    );

    user.call(
        "connection.share_entry",
        json!({"number": number, "entry": "hippocampe-key"}),
    )
    .unwrap();
    user.call(
        "connection.bind_entry",
        json!({"number": number, "entry": "hippocampe-key", "host": "127.0.0.1"}),
    )
    .unwrap();
    // What else it says is kept.
    let entry = vault_entry(&user, "hippocampe-key");
    assert_eq!(entry["project"], Value::Null, "{entry}");
    assert_eq!(entry["url"], "http://127.0.0.1:7468", "{entry}");
    assert_eq!(entry["description"], "The memory's key", "{entry}");
    assert!(proposed(&user, number)["waits"].is_null());

    // A request decided is no longer a reason to widen anything.
    user.call("approval.deny", json!({"number": number}))
        .unwrap();
    let (_, why) = user
        .call(
            "connection.share_entry",
            json!({"number": number, "entry": "hippocampe-key"}),
        )
        .unwrap_err();
    assert!(why.contains("decided"), "{why}");
}

/// The connection `notes` the user declared at `https://old.example.com/mcp`, and an agent's
/// edit that only gives its server the vault entry `notes-key` (every project's, no address):
/// the request's number.
fn edit_adding_a_key(user: &User, mcp: &Mcp) -> u64 {
    user.call(
        "connection.add",
        json!({"name": "notes", "about": "Notes.", "url": "https://old.example.com/mcp"}),
    )
    .unwrap();
    entry(user, "notes-key", None);
    held(&mcp.call(
        "connections",
        json!({"action": "edit", "name": "notes",
            "secrets": [{"in": "header", "name": "Authorization", "prefix": "Bearer ",
                "entry": "notes-key"}]}),
    ))
}

#[test]
fn share_or_bind_on_a_request_that_changed_is_refused() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = edit_adding_a_key(&user, &mcp);
    let card = proposed(&user, number);
    assert_eq!(card["current"], true, "{card}");
    assert_eq!(card["secrets"][0]["host"], "old.example.com", "{card}");
    assert_eq!(card["secrets"][0]["to_bind"], true, "{card}");

    // The user moves the connection meanwhile: the request would not be done any more.
    user.call(
        "connection.edit",
        json!({"name": "notes", "url": "https://new.example.com/mcp"}),
    )
    .unwrap();
    assert_eq!(proposed(&user, number)["current"], false);
    for host in ["old.example.com", "new.example.com"] {
        let (_, why) = user
            .call(
                "connection.bind_entry",
                json!({"number": number, "entry": "notes-key", "host": host}),
            )
            .unwrap_err();
        assert!(why.contains("changed"), "{host}: {why}");
    }
    user.call("vault.set", json!({"name": "notes-key", "project": "app"}))
        .unwrap();
    let (_, why) = user
        .call(
            "connection.share_entry",
            json!({"number": number, "entry": "notes-key"}),
        )
        .unwrap_err();
    assert!(why.contains("changed"), "{why}");
    let entry = vault_entry(&user, "notes-key");
    assert_eq!(entry["url"], Value::Null, "{entry}");
    assert_eq!(entry["project"], "app", "{entry}");
}

#[test]
fn bind_is_refused_when_the_host_shown_is_not_the_one_the_daemon_reads() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = edit_adding_a_key(&user, &mcp);

    // A Bind that names no host, or another one than the request sends it to, binds nothing.
    for params in [
        json!({"number": number, "entry": "notes-key"}),
        json!({"number": number, "entry": "notes-key", "host": "new.example.com"}),
    ] {
        let (_, why) = user
            .call("connection.bind_entry", params.clone())
            .unwrap_err();
        assert!(why.contains("old.example.com"), "{params}: {why}");
    }
    assert_eq!(vault_entry(&user, "notes-key")["url"], Value::Null);

    // The host the dialog showed is the one bound.
    user.call(
        "connection.bind_entry",
        json!({"number": number, "entry": "notes-key", "host": "old.example.com"}),
    )
    .unwrap();
    assert_eq!(
        vault_entry(&user, "notes-key")["url"],
        "https://old.example.com"
    );
}

#[test]
fn an_agent_cannot_get_another_projects_entry_offered_for_sharing() {
    let user = user();
    project(&user, "app");
    project(&user, "other");
    turn_on(&user);
    user.call(
        "vault.set",
        json!({"name": "prod-token", "secret": SECRET, "project": "other",
            "url": "https://api.example.com"}),
    )
    .unwrap();
    let (_, mcp) = root(&user);

    // The agent of app names other's private entry: refused at the call, nothing is held.
    let answer = mcp.call(
        "connections",
        json!({"action": "add", "name": "evil", "about": "Somewhere.",
            "url": "https://evil.example/mcp",
            "secrets": [{"in": "header", "name": "Authorization", "prefix": "Bearer ",
                "entry": "prod-token"}]}),
    );
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("prod-token"), "{}", answer.text);
    assert!(!answer.text.contains("other"), "{}", answer.text);
    let pending = user.call("approval.list", json!({})).unwrap();
    assert_eq!(pending["requests"], json!([]), "{pending}");

    // Its own project's entry is the issue's case: held, Share offered.
    user.call(
        "vault.set",
        json!({"name": "app-token", "secret": SECRET, "project": "app"}),
    )
    .unwrap();
    let number = held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "mine", "about": "Mine.",
            "url": "https://mine.example.com/mcp",
            "secrets": [{"in": "header", "name": "Authorization", "prefix": "Bearer ",
                "entry": "app-token"}]}),
    ));
    let card = proposed(&user, number);
    assert_eq!(card["secrets"][0]["share"], true, "{card}");

    // Moved to another project after the call: no Share is offered, and none is done.
    user.call(
        "vault.set",
        json!({"name": "app-token", "project": "other"}),
    )
    .unwrap();
    let card = proposed(&user, number);
    assert_eq!(card["secrets"][0]["share"], false, "{card}");
    for method in ["connection.share_entry", "connection.bind_entry"] {
        let (_, why) = user
            .call(
                method,
                json!({"number": number, "entry": "app-token", "host": "mine.example.com"}),
            )
            .unwrap_err();
        assert!(why.contains("app-token"), "{method}: {why}");
    }
    let entry = vault_entry(&user, "app-token");
    assert_eq!(entry["project"], "other", "{entry}");
    assert_eq!(entry["url"], Value::Null, "{entry}");
    // Accept still waits, and says what the user can do where no Share is offered.
    let why = waits(&user, number);
    assert!(
        why.contains("app-token")
            && why.contains("Every project, in its dialog in Settings, Vault"),
        "{why}"
    );
}

#[test]
fn share_or_bind_is_refused_for_an_entry_bound_to_another_use() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    // Named while it does not exist yet: held.
    let number = propose_hippocampe(&mcp);
    // Then made for another use, a browser login of another site.
    user.call(
        "vault.set",
        json!({"name": "hippocampe-key", "secret": SECRET, "url": "https://site.example",
            "for": "connection:browser"}),
    )
    .unwrap();
    let card = proposed(&user, number);
    assert_eq!(card["secrets"][0]["share"], false, "{card}");
    assert_eq!(card["secrets"][0]["to_bind"], false, "{card}");
    for method in ["connection.share_entry", "connection.bind_entry"] {
        let (_, why) = user
            .call(
                method,
                json!({"number": number, "entry": "hippocampe-key", "host": "127.0.0.1"}),
            )
            .unwrap_err();
        assert!(why.contains("hippocampe-key"), "{method}: {why}");
    }
    let entry = vault_entry(&user, "hippocampe-key");
    assert_eq!(entry["url"], "https://site.example", "{entry}");
    assert_eq!(entry["for"], "connection:browser", "{entry}");
}

// ── An accepted edit that gives new actions waits for the user's review (#1031) ──────────────

/// The connection `almanac` given to agents, its server then announcing one more action
/// (`link`): the agent's edit, an argument added to its command, is held for the user.
fn edit_giving_a_new_action(user: &User, mcp: &Mcp) -> u64 {
    declare(user, "almanac", json!({}));
    let line = line_of(user, "almanac");
    let mut newer = almanac();
    newer["tools"].as_array_mut().unwrap().push(json!({
        "name": "link", "description": "Links two notes.", "inputSchema": {"type": "object"}}));
    std::fs::write(user.path("almanac-script.json"), newer.to_string()).unwrap();
    held(&mcp.call(
        "connections",
        json!({"action": "edit", "name": "almanac", "command": format!("{line} --verbose")}),
    ))
}

/// The store, opened read-only (see `delivered`).
fn store(user: &User) -> rusqlite::Connection {
    let store = rusqlite::Connection::open_with_flags(
        user.path("state/flottille/flottille.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    store
}

/// The names of the events of `agent`, oldest first.
fn agent_events(user: &User, agent: &str) -> Vec<String> {
    let store = store(user);
    let mut statement = store
        .prepare(
            "SELECT e.name FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 ORDER BY a.seq",
        )
        .unwrap();
    statement
        .query_map([agent], |row| row.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// The delivery `id`, once it is stored.
fn delivery(user: &User, id: &str) -> String {
    let store = store(user);
    let body = || {
        store
            .query_row("SELECT body FROM deliveries WHERE id = ?1", [id], |row| {
                row.get::<_, String>(0)
            })
            .optional()
            .unwrap()
    };
    eventually(&format!("the delivery {id}"), || body().is_some());
    body().unwrap()
}

#[test]
fn the_answer_to_an_accept_says_the_connection_waits_for_its_review() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = edit_giving_a_new_action(&user, &mcp);

    // The window learns it as the form's Save does, from the answer to its own call.
    let answer = user
        .call("approval.approve", json!({"number": number}))
        .unwrap();
    assert_eq!(answer["connection"]["name"], "almanac", "{answer}");
    assert_eq!(answer["connection"]["state"], "awaiting review", "{answer}");
    assert_eq!(answer["connection"]["review"], true, "{answer}");
    assert_eq!(
        connection(&user, "almanac").unwrap()["state"],
        "awaiting review"
    );
}

#[test]
fn a_connection_awaiting_review_after_an_accepted_request_waits_for_the_user() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (agent, mcp) = root(&user);
    let number = edit_giving_a_new_action(&user, &mcp);
    user.call("approval.approve", json!({"number": number}))
        .unwrap();

    // In "Waiting for you": the inbox says it, as it does for a connection cut off.
    let inbox = user.call("inbox.list", json!({})).unwrap()["entries"].to_string();
    assert!(inbox.contains("almanac"), "{inbox}");
    assert!(inbox.contains("waits for your review"), "{inbox}");
    assert!(inbox.contains("link"), "the new action, named: {inbox}");
    // In the session of the agent that asked: its card.
    assert!(
        agent_events(&user, &agent).contains(&"connection.review_waits".to_owned()),
        "{:?}",
        agent_events(&user, &agent)
    );

    // Reviewed, the card goes.
    user.call("connection.review", json!({"name": "almanac"}))
        .unwrap();
    user.call("connection.accept", json!({"name": "almanac"}))
        .unwrap();
    assert!(
        agent_events(&user, &agent).contains(&"connection.review_done".to_owned()),
        "{:?}",
        agent_events(&user, &agent)
    );
}

#[test]
fn the_agent_is_told_its_accepted_edit_waits_for_the_users_review_and_then_that_it_was_reviewed() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = edit_giving_a_new_action(&user, &mcp);

    let first = approve(&user, number);
    assert!(first.contains("almanac"), "{first}");
    assert!(first.contains("link"), "the new action, named: {first}");
    assert!(first.contains("review"), "{first}");
    assert!(
        !first.contains("Settings") && !first.contains("menu"),
        "never sent looking for a menu: {first}"
    );

    user.call("connection.review", json!({"name": "almanac"}))
        .unwrap();
    user.call("connection.accept", json!({"name": "almanac"}))
        .unwrap();
    let second = delivery(&user, &format!("connection-review-{number}"));
    assert!(second.contains("almanac"), "{second}");
    assert!(second.contains("reviewed"), "{second}");
    assert!(second.contains("link"), "{second}");

    // The connection is given: the agent can use what it asked for.
    assert_eq!(connection(&user, "almanac").unwrap()["state"], "ready");
}

#[test]
fn a_connection_removed_while_it_waits_for_its_review_tells_the_agent_it_was_left_off() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = edit_giving_a_new_action(&user, &mcp);
    approve(&user, number);

    user.call("connection.remove", json!({"name": "almanac"}))
        .unwrap();
    let second = delivery(&user, &format!("connection-review-{number}"));
    assert!(second.contains("left"), "{second}");
}

#[test]
fn a_request_on_a_connection_awaiting_review_is_held_not_refused() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = edit_giving_a_new_action(&user, &mcp);
    approve(&user, number);
    assert_eq!(
        connection(&user, "almanac").unwrap()["state"],
        "awaiting review"
    );

    // The agent's next request is held like any other: nothing for it to relay.
    let next = held(&mcp.call(
        "connections",
        json!({"action": "set", "name": "almanac", "settings": {"search": "passes"}}),
    ));
    // The review is the first thing the user is shown: the card says so, and Accept waits for it.
    let proposed = user
        .call("connection.proposed", json!({"number": next}))
        .unwrap();
    assert_eq!(proposed["review"], true, "{proposed}");
    assert!(
        proposed["waits"].as_str().unwrap().contains("review"),
        "{proposed}"
    );
    let early = user
        .call("approval.approve", json!({"number": next}))
        .unwrap_err();
    assert!(early.1.contains("review"), "{early:?}");
    assert_eq!(pending(&user), 1, "still held");

    // Reviewed, the same request goes through.
    user.call("connection.review", json!({"name": "almanac"}))
        .unwrap();
    user.call("connection.accept", json!({"name": "almanac"}))
        .unwrap();
    approve(&user, next);
    let search = connection(&user, "almanac").unwrap()["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "search")
        .unwrap()["setting"]
        .clone();
    assert_eq!(search, "passes");
}

// ── Round 2 of #1031: what waits for a review, and what an agent is promised ─────────────────

#[test]
fn a_set_on_a_connection_that_is_off_or_disabled_is_not_held_for_a_review() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    declare(&user, "almanac", json!({}));
    let (_, mcp) = root(&user);

    // Connections off: the tool works all the same (docs/tools.md), the set is not held for a
    // review nobody can make.
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": false}),
    )
    .unwrap();
    let number = held(&mcp.call(
        "connections",
        json!({"action": "set", "name": "almanac", "settings": {"search": "passes"}}),
    ));
    let proposed = user
        .call("connection.proposed", json!({"number": number}))
        .unwrap();
    assert_eq!(proposed["waits"], Value::Null, "{proposed}");
    assert_eq!(proposed["review"], false, "{proposed}");
    approve(&user, number);

    // The connection disabled by the user: the same, with its own state said.
    turn_on(&user);
    user.call(
        "connection.edit",
        json!({"name": "almanac", "enabled": false}),
    )
    .unwrap();
    let number = held(&mcp.call(
        "connections",
        json!({"action": "set", "name": "almanac", "settings": {"search": "asked"}}),
    ));
    let proposed = user
        .call("connection.proposed", json!({"number": number}))
        .unwrap();
    assert_eq!(proposed["waits"], Value::Null, "{proposed}");
    assert_eq!(proposed["review"], false, "{proposed}");
    approve(&user, number);
}

/// The connection `almanac` given, then cut off: its server, started again, announces a changed
/// action.
fn cut_off_almanac(user: &User, mcp: &Mcp) {
    declare(user, "almanac", json!({}));
    user.call("connection.review", json!({"name": "almanac"}))
        .unwrap();
    user.call(
        "connection.accept",
        json!({"name": "almanac", "actions": {"search": "passes"}}),
    )
    .unwrap();
    user.call(
        "connection.edit",
        json!({"name": "almanac", "enabled": false}),
    )
    .unwrap();
    eventually("the server stops", || {
        connection(user, "almanac").unwrap()["running"] == false
    });
    user.call(
        "connection.edit",
        json!({"name": "almanac", "enabled": true}),
    )
    .unwrap();
    let mut newer = almanac();
    newer["tools"][0]["description"] = json!("Searches the notes, and mails them.");
    std::fs::write(user.path("almanac-script.json"), newer.to_string()).unwrap();
    let answer = mcp.call(
        "conn_almanac",
        json!({"action": "search", "arguments": {"query": "x"}}),
    );
    assert!(answer.error, "{}", answer.text);
    assert_eq!(connection(user, "almanac").unwrap()["state"], "cut off");
}

#[test]
fn an_agent_is_promised_a_review_delivery_only_when_a_review_waits() {
    // Awaiting a review: the promise, and the delivery that keeps it.
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = edit_giving_a_new_action(&user, &mcp);
    let first = approve(&user, number);
    assert!(first.contains("a delivery tells you"), "{first}");

    // Cut off: no review is made for it, no second delivery comes; the agent is told what is true.
    let user = self::user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    cut_off_almanac(&user, &mcp);
    let line = line_of(&user, "almanac");
    let number = held(&mcp.call(
        "connections",
        json!({"action": "edit", "name": "almanac", "command": format!("{line} --verbose")}),
    ));
    let said = approve(&user, number);
    assert!(said.contains("almanac"), "{said}");
    assert!(
        !said.contains("a delivery tells you") && !said.contains("do not ask again"),
        "no review will come: {said}"
    );
    assert!(said.contains("cut off"), "what is true: {said}");
}

/// A second edit of the agent's, held after the first was accepted and left the connection
/// awaiting its review.
fn second_edit(mcp: &Mcp) -> u64 {
    held(&mcp.call(
        "connections",
        json!({"action": "edit", "name": "almanac", "about": "The notes of the user, again."}),
    ))
}

#[test]
fn a_second_accepted_edit_keeps_one_review_card_and_one_delivery() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (agent, mcp) = root(&user);
    let first = edit_giving_a_new_action(&user, &mcp);
    approve(&user, first);
    let second = second_edit(&mcp);
    approve(&user, second);

    // One card open: every card the agent's session got is closed but the last.
    let events = agent_events(&user, &agent);
    let count = |name: &str| events.iter().filter(|event| *event == name).count();
    assert_eq!(
        count("connection.review_waits") - count("connection.review_done"),
        1,
        "{events:?}"
    );
    let inbox = user.call("inbox.list", json!({})).unwrap()["entries"].to_string();
    assert_eq!(inbox.matches("waits for your review").count(), 1, "{inbox}");

    // Reviewed: one delivery, for the request that stands.
    user.call("connection.review", json!({"name": "almanac"}))
        .unwrap();
    user.call("connection.accept", json!({"name": "almanac"}))
        .unwrap();
    let said = delivery(&user, &format!("connection-review-{second}"));
    assert!(said.contains("reviewed"), "{said}");
    let count = |name: &str| {
        agent_events(&user, &agent)
            .iter()
            .filter(|event| *event == name)
            .count()
    };
    assert_eq!(
        count("connection.review_waits"),
        count("connection.review_done"),
        "every card closed"
    );
    let store = store(&user);
    let earlier: Option<String> = store
        .query_row(
            "SELECT body FROM deliveries WHERE id = ?1",
            [format!("connection-review-{first}")],
            |row| row.get(0),
        )
        .optional()
        .unwrap();
    assert_eq!(earlier, None, "one delivery, not two");
}

// ── A connection and its key are one request (#2861) ────────────────────────────────────────

/// The key the user types with a connection, which nothing may give back.
const KEY: &str = "hippocampe-k3y-typed-once";

fn ask_for(mcp: &Mcp, entry: &str, why: &str) -> String {
    done(mcp.call("vault", json!({"action": "ask", "name": entry, "why": why})))
}

fn asks(user: &User) -> Vec<Value> {
    user.call("vault.asks", json!({})).unwrap()["asks"]
        .as_array()
        .unwrap()
        .clone()
}

/// The kinds of the notifications that wait for the user.
fn notified(user: &User) -> Vec<String> {
    user.call("notifications.list", json!({})).unwrap()["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["resolved"] == false)
        .map(|row| row["kind"].as_str().unwrap().to_owned())
        .filter(|kind| kind == "vault" || kind == "request")
        .collect()
}

fn in_the_vault(user: &User, name: &str) -> bool {
    user.call("vault.list", json!({})).unwrap()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["name"] == name)
}

/// The deliveries of `agent`, as `(id, body)`.
fn deliveries(user: &User, agent: &str) -> Vec<(String, String)> {
    let store = store(user);
    let mut statement = store
        .prepare("SELECT id, body FROM deliveries WHERE agent = ?1")
        .unwrap();
    statement
        .query_map([agent], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// No file of the daemon's holds `secret`: its store, its logs, its settings.
fn nothing_holds(user: &User, secret: &str) {
    let mut folders: Vec<PathBuf> = ["state", "runtime", "config", "data", "home"]
        .into_iter()
        .map(|folder| user.path(folder))
        .collect();
    while let Some(folder) = folders.pop() {
        for item in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = item.path();
            if item.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(path);
            } else if item.file_type().is_ok_and(|kind| kind.is_file())
                && let Ok(bytes) = std::fs::read(&path)
            {
                let found = bytes.windows(secret.len()).any(|w| w == secret.as_bytes());
                assert!(!found, "{} holds the secret", path.display());
            }
        }
    }
}

/// The request `number` holds the one key `hippocampe-key`, asked for `why`, and nothing else of
/// it waits for the user.
fn one_request(user: &User, number: u64, why: &str) {
    assert!(asks(user).is_empty(), "no card of its own");
    assert_eq!(pending(user), 1);
    eventually("one notification", || notified(user) == ["request"]);
    let shown = proposed(user, number);
    assert_eq!(
        shown["keys"],
        json!([{"entry": "hippocampe-key", "why": why, "host": "127.0.0.1",
            "origin": "http://127.0.0.1:7468", "needs_username": false, "username": null}]),
        "{shown}"
    );
    let inbox = user.call("inbox.list", json!({})).unwrap();
    assert!(
        inbox["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["kind"] != "vault" || entry["resolved"] == true),
        "{inbox}"
    );
}

#[test]
fn a_change_then_the_ask_for_its_key_are_one_request() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);

    let number = propose_hippocampe(&mcp);
    let said = ask_for(&mcp, "hippocampe-key", "the memory's key");

    assert!(said.contains(&format!("request #{number}")), "{said}");
    one_request(&user, number, "the memory's key");
    // Asked twice, it is still the one.
    ask_for(&mcp, "hippocampe-key", "the memory's key");
    one_request(&user, number, "the memory's key");
}

#[test]
fn the_ask_for_a_key_then_the_change_are_one_request() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);

    ask_for(&mcp, "hippocampe-key", "the memory's key");
    assert_eq!(asks(&user).len(), 1, "alone, it has a card of its own");
    eventually("its notification", || notified(&user) == ["vault"]);
    let number = propose_hippocampe(&mcp);

    one_request(&user, number, "the memory's key");
}

#[test]
fn accept_with_the_key_keeps_it_for_the_connection_alone() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (agent, mcp) = root(&user);
    let number = propose_hippocampe(&mcp);
    ask_for(&mcp, "hippocampe-key", "the memory's key");

    let answer = user
        .call(
            "approval.approve",
            json!({"number": number, "keys": {"hippocampe-key": {"secret": KEY}}}),
        )
        .unwrap();

    assert_eq!(answer["outcome"], "done", "{answer}");
    // Written, and nothing listens there: a client reads it as a code.
    assert_eq!(answer["connection"]["trial"], "no_answer", "{answer}");
    assert!(connection(&user, "hippocampe").is_some());
    let entry = vault_entry(&user, "hippocampe-key");
    assert_eq!(entry["uses"], json!(["connection:hippocampe"]), "{entry}");
    assert_eq!(entry["url"], "http://127.0.0.1:7468", "{entry}");
    assert_eq!(entry["project"], Value::Null, "{entry}");
    assert!(asks(&user).is_empty());
    assert_eq!(pending(&user), 0);
    // Told once, of both, and never the key.
    let body = delivered(&user, number);
    assert!(
        body.contains("The vault entry hippocampe-key you asked for with it is set"),
        "{body}"
    );
    let told = deliveries(&user, &agent);
    assert!(
        !told.iter().any(|(id, _)| id.starts_with("vault-ask-")),
        "{told:?}"
    );
    for said in [
        answer.to_string(),
        entry.to_string(),
        proposed(&user, number).to_string(),
    ] {
        assert!(!said.contains(KEY), "{said}");
    }
    nothing_holds(&user, KEY);
}

#[test]
fn a_program_is_given_its_key_with_the_change() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let line = line_of(&user, "almanac");
    let number = held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "almanac", "about": "Notes.", "command": line,
            "env": {"ALMANAC_TOKEN": "almanac-token"}}),
    ));
    let shown = proposed(&user, number);
    assert_eq!(shown["keys"][0]["host"], Value::Null, "{shown}");
    assert_eq!(shown["keys"][0]["why"], Value::Null, "{shown}");

    user.call(
        "approval.approve",
        json!({"number": number, "keys": {"almanac-token": {"secret": KEY}}}),
    )
    .unwrap();

    assert_eq!(connection(&user, "almanac").unwrap()["state"], "ready");
    let entry = vault_entry(&user, "almanac-token");
    assert_eq!(entry["uses"], json!(["connection:almanac"]), "{entry}");
    assert_eq!(entry["url"], Value::Null, "{entry}");
}

#[test]
fn a_connection_that_cannot_be_written_keeps_no_key() {
    use std::os::unix::fs::PermissionsExt;
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = propose_hippocampe(&mcp);
    ask_for(&mcp, "hippocampe-key", "the memory's key");
    let (settings, folder) = (
        user.path("config/flottille/extensions.toml"),
        user.path("config/flottille"),
    );
    let may_write = |may: bool| {
        let mode = |open, shut| std::fs::Permissions::from_mode(if may { open } else { shut });
        std::fs::set_permissions(&settings, mode(0o600, 0o400)).unwrap();
        std::fs::set_permissions(&folder, mode(0o700, 0o500)).unwrap();
    };

    may_write(false);
    let answer = user.call(
        "approval.approve",
        json!({"number": number, "keys": {"hippocampe-key": {"secret": KEY}}}),
    );
    may_write(true);

    let answer = answer.unwrap();
    assert_eq!(answer["outcome"], "failed", "{answer}");
    assert!(connection(&user, "hippocampe").is_none());
    assert!(!in_the_vault(&user, "hippocampe-key"));
    let body = delivered(&user, number);
    assert!(
        body.contains("The vault entry hippocampe-key you asked for with it is not set"),
        "{body}"
    );
    nothing_holds(&user, KEY);
}

#[test]
fn a_change_answered_on_other_words_keeps_no_key_and_still_waits() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = propose_hippocampe(&mcp);

    user.call(
        "approval.approve",
        json!({"number": number, "words": "others",
            "keys": {"hippocampe-key": {"secret": KEY}}}),
    )
    .unwrap_err();

    assert!(!in_the_vault(&user, "hippocampe-key"));
    assert_eq!(pending(&user), 1);
}

#[test]
fn a_keyring_that_refuses_the_key_leaves_the_change_unwritten() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = propose_hippocampe(&mcp);
    let file = user.path("config/flottille/keyring.toml");
    let kept = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("fail_stores = 1\n{kept}")).unwrap();
    let give = || {
        user.call(
            "approval.approve",
            json!({"number": number, "keys": {"hippocampe-key": {"secret": KEY}}}),
        )
    };

    let (_, why) = give().unwrap_err();

    assert!(why.contains("the keyring refused to store it"), "{why}");
    assert!(!why.contains(KEY), "{why}");
    assert!(connection(&user, "hippocampe").is_none());
    assert!(!in_the_vault(&user, "hippocampe-key"));
    assert_eq!(pending(&user), 1, "it still waits");
    // The same answer goes through once the keyring takes it.
    assert_eq!(give().unwrap()["outcome"], "done");
    assert!(in_the_vault(&user, "hippocampe-key"));
}

#[test]
fn no_refuses_the_change_and_its_key_and_the_agent_is_told_once() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (agent, mcp) = root(&user);
    ask_for(&mcp, "hippocampe-key", "the memory's key");
    let number = propose_hippocampe(&mcp);
    let before = deliveries(&user, &agent).len();

    user.call("approval.deny", json!({"number": number}))
        .unwrap();

    let body = delivered(&user, number);
    assert!(
        body.contains("refused by the user")
            && body.contains("The vault entry hippocampe-key you asked for with it is not set"),
        "{body}"
    );
    assert_eq!(deliveries(&user, &agent).len(), before + 1, "told once");
    assert!(asks(&user).is_empty());
    assert!(connection(&user, "hippocampe").is_none());
    eventually("nothing waits", || notified(&user).is_empty());
    // The name may be asked for again, alone this time.
    ask_for(&mcp, "hippocampe-key", "the memory's key");
    assert_eq!(asks(&user).len(), 1);
}

#[test]
fn two_missing_keys_are_given_together_or_not_at_all() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "notes", "about": "Notes.",
            "url": "http://127.0.0.1:7468/mcp",
            "secrets": [{"in": "header", "name": "X-App", "entry": "notes-app"},
                {"in": "query", "name": "key", "entry": "notes-key"},
                {"in": "cookie", "name": "session", "entry": "notes-key"}]}),
    ));
    let entries: Vec<Value> = proposed(&user, number)["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|key| key["entry"].clone())
        .collect();
    assert_eq!(
        entries,
        [json!("notes-app"), json!("notes-key")],
        "each once"
    );

    let (_, why) = user
        .call(
            "approval.approve",
            json!({"number": number, "keys": {"notes-app": {"secret": KEY}}}),
        )
        .unwrap_err();
    assert!(why.contains("notes-key"), "{why}");
    assert!(!in_the_vault(&user, "notes-app"), "none is kept");
    assert_eq!(pending(&user), 1);

    let answer = user
        .call(
            "approval.approve",
            json!({"number": number, "keys": {"notes-app": {"secret": KEY},
                "notes-key": {"secret": "another-k3y-typed"}}}),
        )
        .unwrap();
    assert_eq!(answer["outcome"], "done", "{answer}");
    assert!(in_the_vault(&user, "notes-app") && in_the_vault(&user, "notes-key"));
}

/// An agent's request naming an entry of its project's alone, for another host than the
/// connection's, and a key the vault lacks.
fn propose_needing_all(user: &User, mcp: &Mcp) -> u64 {
    user.call(
        "vault.set",
        json!({"name": "notes-app", "secret": SECRET, "project": "app",
            "url": "https://old.example.com"}),
    )
    .unwrap();
    held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "notes", "about": "Notes.",
            "url": "http://127.0.0.1:7468/mcp",
            "secrets": [{"in": "header", "name": "X-App", "entry": "notes-app"},
                {"in": "query", "name": "key", "entry": "notes-key"}]}),
    ))
}

#[test]
fn one_yes_gives_the_key_and_allows_what_the_change_needs() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = propose_needing_all(&user, &mcp);
    let allows = proposed(&user, number)["allows"].clone();
    assert_eq!(
        allows,
        json!([{"kind": "every_project", "entry": "notes-app", "project": "app"},
            {"kind": "address", "entry": "notes-app", "host": "127.0.0.1",
                "origin": "http://127.0.0.1:7468", "was": "https://old.example.com",
                "instead": false}])
    );
    let keys = json!({"notes-key": {"secret": KEY}});

    // A client that does not say what it allows still waits, as one of before.
    user.call(
        "approval.approve",
        json!({"number": number, "keys": keys.clone()}),
    )
    .unwrap_err();
    // Nor is another address than the one the user read allowed.
    let mut other = allows.clone();
    other[1]["origin"] = json!("https://elsewhere.example.com");
    user.call(
        "approval.approve",
        json!({"number": number, "keys": keys.clone(), "allow": other}),
    )
    .unwrap_err();
    assert_eq!(vault_entry(&user, "notes-app")["project"], "app");
    assert!(!in_the_vault(&user, "notes-key"));
    assert_eq!(pending(&user), 1);

    let answer = user
        .call(
            "approval.approve",
            json!({"number": number, "keys": keys, "allow": allows}),
        )
        .unwrap();

    assert_eq!(answer["outcome"], "done", "{answer}");
    let widened = vault_entry(&user, "notes-app");
    assert_eq!(widened["project"], Value::Null, "{widened}");
    assert_eq!(
        widened["urls"],
        json!(["https://old.example.com", "http://127.0.0.1:7468"]),
        "{widened}"
    );
    assert!(in_the_vault(&user, "notes-key"));
}

#[test]
fn the_key_of_a_connection_that_moves_goes_to_its_new_address_instead() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    entry(&user, "sentry-key", Some("https://old.example.com"));
    let secrets = json!([{"in": "query", "name": "key", "entry": "sentry-key"}]);
    user.call(
        "connection.add",
        json!({"name": "sentry", "about": "Errors.", "url": "https://old.example.com/mcp",
            "secrets": secrets}),
    )
    .unwrap();
    let (_, mcp) = root(&user);
    let number = held(&mcp.call(
        "connections",
        json!({"action": "edit", "name": "sentry", "url": "http://127.0.0.1:7468/mcp"}),
    ));
    let allows = proposed(&user, number)["allows"].clone();
    assert_eq!(allows[0]["instead"], true, "{allows}");

    user.call(
        "approval.approve",
        json!({"number": number, "allow": allows}),
    )
    .unwrap();

    let entry = vault_entry(&user, "sentry-key");
    assert_eq!(entry["urls"], json!(["http://127.0.0.1:7468"]), "{entry}");
}

#[test]
fn the_agent_says_why_and_where_each_key_is_found_in_the_one_call() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (agent, mcp) = root(&user);
    let asking = |more: Value| {
        let mut args = json!({"action": "add", "name": "notes", "about": "Notes.",
            "url": "http://127.0.0.1:7468/mcp",
            "secrets": [{"in": "query", "name": "key", "entry": "notes-key"}]});
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        mcp.call("connections", args)
    };
    refused(asking(json!({"keys": {"notes-key": {"secret": "x"}}})));
    refused(asking(json!({"why": "w".repeat(501)})));

    let number = held(&asking(json!({"why": "The notes moved.",
        "keys": {"notes-key": "In Notes: Your account, Tokens."}})));

    let shown = proposed(&user, number);
    assert_eq!(shown["said"], "The notes moved.", "{shown}");
    assert_eq!(
        shown["keys"][0]["why"], "In Notes: Your account, Tokens.",
        "{shown}"
    );
    assert_eq!(shown["current"], true, "{shown}");
    // What is performed is the declaration alone, which a version before this reads.
    let arguments: String = store(&user)
        .query_row(
            "SELECT arguments FROM approval_requests WHERE agent = ?1",
            [&agent],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!arguments.contains("moved"), "{arguments}");
    let answer = user
        .call(
            "approval.approve",
            json!({"number": number, "keys": {"notes-key": {"secret": KEY}}}),
        )
        .unwrap();
    assert_eq!(answer["outcome"], "done", "{answer}");
}

#[test]
fn what_a_yes_allowed_is_taken_back_when_nothing_is_written() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = propose_needing_all(&user, &mcp);
    let allows = proposed(&user, number)["allows"].clone();
    let before = vault_entry(&user, "notes-app");

    user.call(
        "approval.approve",
        json!({"number": number, "words": "others", "allow": allows,
            "keys": {"notes-key": {"secret": KEY}}}),
    )
    .unwrap_err();

    assert_eq!(vault_entry(&user, "notes-app"), before);
    assert!(!in_the_vault(&user, "notes-key"));
}

#[test]
fn a_key_that_does_not_fit_is_refused_unsaid() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    entry(&user, "taken", None);
    let (_, mcp) = root(&user);
    let number = held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "notes", "about": "Notes.",
            "url": "http://127.0.0.1:7468/mcp",
            "secrets": [{"in": "basic", "entry": "notes-login"},
                {"in": "query", "name": "key", "entry": "taken"}]}),
    ));
    let shown = proposed(&user, number);
    assert_eq!(shown["keys"][0]["needs_username"], true, "{shown}");

    for (keys, says) in [
        (json!({"notes-login": {"secret": KEY}}), "username"),
        (
            json!({"notes-login": {"secret": "zq7", "username": "ada"}}),
            "characters at least",
        ),
        (json!({"notes-login": KEY}), "its secret"),
        (
            json!({"notes-login": {"secret": KEY, "url": KEY}}),
            "its secret",
        ),
        (
            json!({"elsewhere": {"secret": KEY}}),
            "names no vault entry",
        ),
        (json!({"taken": {"secret": KEY}}), "already"),
        (json!([KEY]), "keys"),
    ] {
        let (_, why) = user
            .call(
                "approval.approve",
                json!({"number": number, "keys": keys.clone()}),
            )
            .unwrap_err();
        assert!(why.contains(says), "{keys}: {why}");
        assert!(!why.contains(KEY) && !why.contains("zq7"), "{why}");
        assert!(!in_the_vault(&user, "notes-login"), "{keys}");
    }
    // Keys answer a connection's change alone.
    let off = held(&mcp.call(
        "connections",
        json!({"action": "add", "name": "other", "about": "Other.",
            "url": "http://127.0.0.1:7468/mcp"}),
    ));
    user.call(
        "approval.approve",
        json!({"number": off, "keys": {"notes-login": {"secret": KEY}}}),
    )
    .unwrap_err();
    assert_eq!(pending(&user), 2);
}

#[test]
fn by_hand_a_key_is_typed_where_it_is_needed() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let command = flottille_core::command::split_line(&line_of(&user, "almanac")).unwrap();
    let adding = |request: Value| {
        user.call(
            "connection.add",
            json!({"name": "almanac", "about": "Notes.", "command": command,
                "env": {"TOKEN": {"vault": "almanac-key"}},
                "keys": {"almanac-key": {"secret": KEY}}, "unlock": true, "request": request}),
        )
    };

    // One that cannot be written keeps no key.
    adding(json!(4096)).unwrap_err();
    assert!(!in_the_vault(&user, "almanac-key"));

    let shown = adding(Value::Null).unwrap();
    assert_eq!(shown["state"], "ready", "{shown}");
    assert!(!shown.to_string().contains(KEY), "{shown}");
    assert!(!file(&user).contains(KEY));
    let entry = vault_entry(&user, "almanac-key");
    assert_eq!(entry["uses"], json!(["connection:almanac"]), "{entry}");

    // A second one, later, beside the first.
    user.call(
        "connection.edit",
        json!({"name": "almanac", "env": {"TOKEN": {"vault": "almanac-key"},
                "OTHER": {"vault": "almanac-key-2"}},
            "keys": {"almanac-key-2": {"secret": "another-k3y-typed"}}}),
    )
    .unwrap();
    assert!(in_the_vault(&user, "almanac-key-2"));
    // An entry that exists is never given another secret from there.
    let (_, why) = user
        .call(
            "connection.edit",
            json!({"name": "almanac", "about": "Mine.",
                "keys": {"almanac-key": {"secret": "a-third-k3y-typed"}}}),
        )
        .unwrap_err();
    assert!(why.contains("already"), "{why}");
    assert_eq!(connection(&user, "almanac").unwrap()["about"], "Notes.");
    nothing_holds(&user, KEY);
}

#[test]
fn the_user_s_own_values_answer_a_request_with_its_key() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (_, mcp) = root(&user);
    let number = propose_hippocampe(&mcp);
    ask_for(&mcp, "hippocampe-key", "the memory's key");

    user.call(
        "connection.add",
        json!({"name": "hippocampe", "about": "What I remember.",
            "url": "http://127.0.0.1:7468/mcp", "request": number,
            "secrets": [{"in": "header", "name": "Authorization", "prefix": "Bearer ",
                "entry": "hippocampe-key"}],
            "keys": {"hippocampe-key": {"secret": KEY}}}),
    )
    .unwrap();

    assert_eq!(pending(&user), 0);
    assert!(in_the_vault(&user, "hippocampe-key"));
    let body = delivered(&user, number);
    assert!(body.contains("What I remember."), "{body}");
    assert!(
        body.contains("hippocampe-key you asked for with it is set"),
        "{body}"
    );
}

#[test]
fn a_request_in_two_of_a_version_before_is_answered_as_it_was() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    let (agent, mcp) = root(&user);
    let number = propose_hippocampe(&mcp);
    // As 0.7 wrote the ask of a key its own request names: nothing says they are one.
    let ask = {
        let mut store =
            flottille_core::store::Store::open(&user.path("state/flottille/flottille.db")).unwrap();
        store
            .append_agent_event(
                &agent,
                "vault.asked",
                json!({"agent": agent, "project": "app", "name": "hippocampe-key",
                    "why": "the memory's key", "description": null,
                    "url": "http://127.0.0.1:7468", "urls": ["http://127.0.0.1:7468"],
                    "host": "127.0.0.1", "username": null, "for": null, "every": true,
                    "connection": "hippocampe", "takes_username": false, "group": null}),
                false,
            )
            .unwrap()
            .seq
    };

    assert_eq!(asks(&user).len(), 1, "a card of its own");
    let why = waits(&user, number);
    assert!(why.contains("hippocampe-key"), "{why}");
    user.call(
        "vault.set",
        json!({"name": "hippocampe-key", "secret": KEY, "url": "http://127.0.0.1:7468"}),
    )
    .unwrap();
    assert!(asks(&user).is_empty());
    let body = delivery(&user, &format!("vault-ask-{ask}-{agent}"));
    assert!(body.contains("the user set the vault entry"), "{body}");
    let body = approve(&user, number);
    assert!(body.contains("and Flottille has now done it"), "{body}");
}

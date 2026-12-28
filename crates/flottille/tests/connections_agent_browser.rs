//! The scenarios of agent-browser's adapter (`docs/extensions.md`, "Adapters"), beside Playwright
//! MCP's (`connections.rs`): its locks, its refusals, its login through the vault, its network and
//! its browser in the window, as v0.4.8 had them. Against the real daemon with the fake ACP agent
//! and the fake MCP server playing agent-browser (`crates/flottille-fake-mcp`, `agent_browser.rs`):
//! no real agent-browser unless the real browser's job names one, the in-memory keyring, temporary
//! folders.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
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

/// A user whose agents are the fake agent, each turn of which says `ready`.
fn user() -> User {
    let user = User::with_fake_agent().with_fake_agent_browser(&fake_mcp());
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    user
}

/// A project over a throwaway repository with one commit.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

/// A session of a root of `project`, in its main checkout: its id and its MCP client.
fn session(user: &User, project: &str) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.run", json!({"project": project, "message": "start"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    (id, Mcp::initialize(&url, &authorization))
}

/// The script of the personal memory server, `almanac`: three actions.
fn almanac() -> Value {
    json!({
        "server": {"name": "almanac", "version": "1.0.0"},
        "instructions": "Search before you write. NEVER-IN-CONTEXT",
        "tools": [
            {"name": "search", "description": "Finds notes by words.",
                "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}},
                    "required": ["query"]},
                "annotations": {"readOnlyHint": true}},
            {"name": "write", "description": "Writes a note.",
                "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}},
            {"name": "open", "description": "Opens a page of notes.",
                "inputSchema": {"type": "object", "properties": {"url": {"type": "string"}}}},
        ],
        "answers": {"search": {"text": "found: the login decision"}, "write": {"text": "written"},
            "open": {"text": "opened"}},
    })
}

fn script_file(user: &User, name: &str) -> PathBuf {
    user.path(&format!("{name}-script.json"))
}

fn log_file(user: &User, name: &str) -> PathBuf {
    user.path(&format!("{name}-log.jsonl"))
}

fn write_script(user: &User, name: &str, script: &Value) {
    std::fs::write(script_file(user, name), script.to_string()).unwrap();
}

/// What the fake server logged, of one kind (`start`, `initialize`, `call`, `http`).
fn logged(user: &User, name: &str, event: &str) -> Vec<Value> {
    std::fs::read_to_string(log_file(user, name))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["event"] == event)
        .collect()
}

/// The tools the daemon calls itself to show a browser in the window (#1691), never an agent's.
const DAEMON_LOOKS: [&str; 6] = [
    "agent_browser_get_title",
    "agent_browser_get_url",
    "agent_browser_screenshot",
    "agent_browser_state_save",
    "agent_browser_state_load",
    // Which tabs an action opened (#1846).
    "agent_browser_tab_list",
];

/// `logged`, without the lines of the daemon's own looks at the browser: what the agents did. A
/// test of an agent's own screenshot reads `logged`.
fn agents_logged(user: &User, name: &str, event: &str) -> Vec<Value> {
    logged(user, name, event)
        .into_iter()
        .filter(|line| !DAEMON_LOOKS.contains(&line["tool"].as_str().unwrap_or_default()))
        .collect()
}

/// The command of the fake server of the connection `name`: for `browser`, the fake run as
/// `agent-browser`, the only program a browser connection's command may name.
fn command_of(user: &User, name: &str) -> Value {
    let program = match name {
        "browser" => as_agent_browser(user),
        _ => fake_mcp(),
    };
    json!([
        program,
        "--script",
        script_file(user, name),
        "--log",
        log_file(user, name)
    ])
}

/// The fake server under the name `agent-browser`, in the user's temporary folder.
fn as_agent_browser(user: &User) -> PathBuf {
    user.path("bin/agent-browser")
}

fn turn_on(user: &User) {
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
}

/// Declares the connection `name` on `script`, with `more` of its declaration.
fn declare(user: &User, name: &str, script: &Value, more: Value) -> Value {
    write_script(user, name, script);
    let mut params = json!({"name": name, "about": format!("The {name} of the user."),
        "command": command_of(user, name)});
    for (key, value) in more.as_object().into_iter().flatten() {
        params[key] = value.clone();
    }
    user.call("connection.add", params).unwrap()
}

/// The extension on, the connection declared, reviewed and accepted with `settings`.
fn connect(user: &User, name: &str, script: &Value, settings: Value) {
    turn_on(user);
    declare(user, name, script, json!({}));
    user.call("connection.review", json!({"name": name}))
        .unwrap();
    user.call(
        "connection.accept",
        json!({"name": name, "actions": settings}),
    )
    .unwrap();
}

fn connection(user: &User, name: &str) -> Value {
    user.call("connection.list", json!({})).unwrap()["connections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .cloned()
        .unwrap()
}

/// Whether the session lists the tool: a client keeps the list it read until it is told, with
/// the answer to its next call, that it changed.
fn has(mcp: &Mcp, tool: &str) -> bool {
    mcp.call("fs_list", json!({"path": "."}));
    mcp.names().iter().any(|name| name == tool)
}

fn set_mode(user: &User, agent: &str, mode: &str) {
    let output = user.run(&["agent", "mode", agent, mode]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn held(answer: &Answer) -> bool {
    !answer.error && answer.text.starts_with("Waiting for the user's approval")
}

fn done(answer: Answer) -> String {
    assert!(!answer.error, "an error: {}", answer.text);
    assert!(!held(&answer), "held: {}", answer.text);
    answer.text
}

fn refused(answer: Answer) -> String {
    assert!(answer.error, "not refused: {}", answer.text);
    answer.text
}

/// Restarts the connection's server at its next call: turned off and on again.
fn restart(user: &User, name: &str) {
    user.call("connection.edit", json!({"name": name, "enabled": false}))
        .unwrap();
    eventually("the server stops", || {
        connection(user, name)["running"] == false
    });
    user.call("connection.edit", json!({"name": name, "enabled": true}))
        .unwrap();
}

// ── Pinning ──────────────────────────────────────────────────────────────────────────────────

// ── The size of an answer ────────────────────────────────────────────────────────────────────

// ── What a server cannot do to the daemon ─────────────────────────────────────────────────────

/// The files under `dir` that hold `needle`.
fn files_holding(dir: &Path, needle: &str) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_holding(&path, needle));
        } else if std::fs::read(&path).is_ok_and(|bytes| {
            bytes
                .windows(needle.len())
                .any(|window| window == needle.as_bytes())
        }) {
            found.push(path.display().to_string());
        }
    }
    found
}

// ── Signing in with OAuth ────────────────────────────────────────────────────────────────────

// ── Adapters ─────────────────────────────────────────────────────────────────────────────────

/// The password of the vault entry `shop-test`, which reaches the page's form alone.
const PASSWORD: &str = "pa55-of-the-test-acc0unt";

/// The actions that record a session as a flow and keep it in a file agent-browser writes itself
/// (what a login types included, which no masking reaches): off at the first pin, as the HAR and
/// the trace are.
const FLOWS: [&str; 2] = ["agent_browser_flow_save", "agent_browser_flow_steps"];

/// The credential actions of agent-browser's own, which its adapter keeps off.
const OWN_LOGINS: [&str; 6] = [
    "agent_browser_auth_delete",
    "agent_browser_auth_list",
    "agent_browser_auth_login",
    "agent_browser_auth_save",
    "agent_browser_auth_show",
    "agent_browser_set_credentials",
];

/// Actions its adapter keeps off as well: plugins run commands and read agent-browser's config,
/// `connect` and `state_load` bring a browser or a session someone else controls, and
/// `with_login` is named should a 0.43 patch serve it.
const LOCKED_TOO: [&str; 8] = [
    "agent_browser_connect",
    "agent_browser_get_cdp_url",
    "agent_browser_state_load",
    "agent_browser_plugin_add",
    "agent_browser_plugin_list",
    "agent_browser_plugin_run",
    "agent_browser_plugin_show",
    "agent_browser_with_login",
];

/// Actions that run a script in the page, which no gate can judge: off at the first pin, as
/// `eval` is, and the user's to turn on.
const SCRIPTS: [&str; 3] = [
    "agent_browser_add_init_script",
    "agent_browser_wait_for_function",
    "agent_browser_network_route",
];

/// Actions that act past every lock: `chat` is agent-browser's own model, which drives it through
/// its own command function as `batch` does; `install` with `withDeps` runs the package manager as
/// root, and `upgrade` moves the server out of the version the adapter was checked on. Off, and no
/// setting turns them on.
const BEYOND_THE_GATE: [&str; 3] = [
    "agent_browser_chat",
    "agent_browser_install",
    "agent_browser_upgrade",
];

/// Actions that run other commands of agent-browser's, the locked ones among them: `batch` any
/// command, `flow_run` the steps of a flow kept in a file under the home, which runs write. Off,
/// and no setting turns them on.
const REPLAYS: [&str; 2] = ["agent_browser_batch", "agent_browser_flow_run"];

/// Actions that answer with a request's headers and body, the `Authorization` a page sends and
/// its cookies among them. Off, and no setting turns them on.
const TRAFFIC: [&str; 2] = [
    "agent_browser_network_requests",
    "agent_browser_network_request",
];

/// Actions that open DevTools, or a local port that drives the browser with no gate, as
/// `get_cdp_url` hands out. Off, and no setting turns them on.
const DEVTOOLS: [&str; 3] = [
    "agent_browser_inspect",
    "agent_browser_stream_enable",
    "agent_browser_dashboard_start",
];

/// Actions that write the page's traffic to a file, which no masking reaches: off at the first
/// pin, and the user's to turn on.
const FILES: [&str; 4] = [
    "agent_browser_network_har_start",
    "agent_browser_network_har_stop",
    "agent_browser_trace_start",
    "agent_browser_trace_stop",
];

/// Other actions of agent-browser's, judged at the first pin: `login` is offered beside every one
/// of them, as agent-browser's own login restricts nothing after it.
const OTHERS: [&str; 9] = [
    "agent_browser_network_unroute",
    "agent_browser_react_inspect",
    "agent_browser_react_tree",
    "agent_browser_get_attr",
    "agent_browser_get_html",
    "agent_browser_get_value",
    "agent_browser_click",
    "agent_browser_fill",
    "agent_browser_get_text",
];

/// Actions its adapter keeps off because they reach the browser's profile, which lasts between
/// browsers and holds the sign-ins: they answer with the cookies, the storage or the saved state,
/// or read or write a file by a path the agent gives, through the server, which reaches the
/// profile however the path is made (a link a run planted).
const PROFILE_LOCKED: [&str; 10] = [
    "agent_browser_cookies_get",
    "agent_browser_storage_get",
    "agent_browser_state_save",
    "agent_browser_state_show",
    "agent_browser_cookies_set_curl",
    "agent_browser_upload",
    "agent_browser_download",
    "agent_browser_pdf",
    "agent_browser_record_start",
    "agent_browser_record_restart",
];

/// Actions agent-browser serves that take a file's path beside their other arguments, and those
/// arguments: the adapter refuses a call that gives one.
const FILE_ARGUMENTS: [(&str, &[&str]); 6] = [
    ("agent_browser_screenshot", &["path", "screenshotDir"]),
    ("agent_browser_wait_for_download", &["path"]),
    ("agent_browser_profiler_stop", &["path"]),
    ("agent_browser_flow_save", &["output"]),
    ("agent_browser_diff_snapshot", &["baseline"]),
    ("agent_browser_diff_screenshot", &["baseline", "output"]),
];

fn agent_browser(version: &str) -> Value {
    let tool = |name: &str, properties: Value| {
        json!({"name": name, "description": format!("{name} of the browser."),
            "inputSchema": {"type": "object", "properties": properties}})
    };
    let mut tools = vec![
        tool("agent_browser_open", json!({"url": {"type": "string"}})),
        tool("agent_browser_tab_new", json!({"url": {"type": "string"}})),
        tool(
            "agent_browser_wait_for_url",
            json!({"url": {"type": "string"}}),
        ),
        tool(
            "agent_browser_diff_url",
            json!({"url1": {"type": "string"}, "url2": {"type": "string"}}),
        ),
        tool("agent_browser_snapshot", json!({})),
        tool("agent_browser_eval", json!({"script": {"type": "string"}})),
    ];
    for name in OWN_LOGINS
        .iter()
        .chain(&LOCKED_TOO)
        .chain(&SCRIPTS)
        .chain(&FILES)
        .chain(&FLOWS)
        .chain(&OTHERS)
        .chain(&PROFILE_LOCKED)
        .chain(&REPLAYS)
        .chain(&TRAFFIC)
        .chain(&DEVTOOLS)
        .chain(&BEYOND_THE_GATE)
        // Served once, with the file arguments its schema gives below.
        .filter(|name| FILE_ARGUMENTS.iter().all(|(file, _)| file != *name))
    {
        tools.push(tool(name, json!({"name": {"type": "string"}})));
    }
    for (name, files) in FILE_ARGUMENTS {
        let properties: serde_json::Map<String, Value> = files
            .iter()
            .map(|file| (file.to_string(), json!({"type": "string"})))
            .collect();
        tools.push(tool(name, Value::Object(properties)));
    }
    json!({
        "server": {"name": "agent-browser", "version": version},
        "instructions": "Open a page, then snapshot it.",
        "tools": tools,
        "answers": {"agent_browser_open": {"text": "opened"}},
    })
}

/// The file the fake agent-browser's command line fills as a page's login form.
fn form_file(user: &User) -> PathBuf {
    user.path("browser-form.json")
}

/// The connection `browser` declared on the fake server, run as `agent-browser mcp` is, and given
/// to agents at once; with `login` (the fake command line's behaviour) in its script.
fn browser(user: &User, script: &Value, login: Value) -> Value {
    browser_run_with(user, script, login, &[])
}

/// `browser`, its command carrying `options` (agent-browser's global options) before `mcp`.
fn browser_run_with(user: &User, script: &Value, login: Value, options: &[&str]) -> Value {
    browser_declared(user, script, login, options, json!({}))
}

/// `browser_run_with`, the declaration also holding the keys of `more`.
fn browser_declared(
    user: &User,
    script: &Value,
    login: Value,
    options: &[&str],
    more: Value,
) -> Value {
    turn_on(user);
    let mut script = script.clone();
    script["login"] = login;
    script["login"]["form"] = json!(form_file(user));
    write_script(user, "browser", &script);
    let mut command = command_of(user, "browser");
    command
        .as_array_mut()
        .unwrap()
        .extend(options.iter().map(|o| json!(o)));
    command.as_array_mut().unwrap().push(json!("mcp"));
    let mut declaration =
        json!({"name": "browser", "about": "A browser for the tests.", "command": command});
    for (key, value) in more.as_object().unwrap() {
        declaration[key] = value.clone();
    }
    user.call("connection.add", declaration).unwrap()
}

/// The vault entry `shop-test`, bound to the connection `browser`, and the agent's session in
/// Full mode.
fn signed_up(user: &User) -> (String, Mcp) {
    project(user, "app");
    user.call(
        "vault.set",
        json!({"name": "shop-test", "secret": PASSWORD, "username": "tester@example.com",
            "url": "https://shop.example.com/login", "for": "connection:browser",
            "description": "The test account of the shop."}),
    )
    .unwrap();
    let (id, mcp) = session(user, "app");
    set_mode(user, &id, "full");
    (id, mcp)
}

/// `signed_up`, its session in Auto with a judge allowing every call: a run in Full is the
/// user's own, confined in no way (`docs/tools.md`, "In Full, a run is the user's own"), so what
/// a confined run cannot reach is tested in Auto. The user is made `with_allowing_judge`.
fn signed_up_confined(user: &User) -> (String, Mcp) {
    let (id, mcp) = signed_up(user);
    set_mode(user, &id, "auto");
    (id, mcp)
}

fn form(user: &User) -> Option<Value> {
    std::fs::read_to_string(form_file(user))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

fn setting(user: &User, action: &str) -> Value {
    connection(user, "browser")["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == action)
        .map(|a| a["setting"].clone())
        .unwrap_or(Value::Null)
}

#[test]
fn a_newer_agent_browser_keeps_its_adapter() {
    // Recognised by its name at any version (#1792), as Playwright MCP is (#1764): never a
    // generic connection, which would drop its locks and its login.
    let user = user();
    browser(&user, &agent_browser("0.50.0"), json!({}));
    let review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap();
    assert_eq!(review["adapter"]["applies"], true, "{review}");
    assert_eq!(review["adapter"]["name"], "agent-browser", "{review}");
    let said = review["adapter"]["said"].as_str().unwrap();
    assert!(
        said.contains("0.50.0 is newer than the newest version"),
        "{said}"
    );
    assert_eq!(setting(&user, "agent_browser_eval"), "off");
    assert_eq!(setting(&user, "agent_browser_auth_save"), "off");
}

#[test]
fn an_agent_browser_connection_starts_and_its_agent_signs_in_with_the_vault() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    let said = done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(said.contains("shop-test"), "{said}");
    // The secret went from the keyring to the page's form, through the plugin protocol.
    let filled = form(&user).expect("the form was filled");
    assert_eq!(filled["password"], PASSWORD);
    assert_eq!(filled["username"], "tester@example.com");
    // Run by Flottille, without a shell, on the server's own command line and browser session.
    let login = logged(&user, "browser", "login");
    assert_eq!(login.len(), 1, "{login:?}");
    // A login reaches the browser's profile as its server does: it may start the browser.
    assert_eq!(login[0]["profile_reached"], json!(true), "{login:?}");
    let args = login[0]["args"].to_string();
    for word in [
        "\"--config\"",
        "\"auth\",\"login\",\"shop-test\"",
        "\"--credential-provider\",\"flottille\"",
        "\"--item\",\"shop-test\"",
        "\"--url\",\"https://shop.example.com/login\"",
        "\"--no-navigate\"",
    ] {
        assert!(args.contains(word), "{word}: {args}");
    }
    // The entry's page loaded by Flottille first, on the same session: agent-browser fills it
    // only while it is of the entry's origin.
    let opened = logged(&user, "browser", "open");
    assert_eq!(opened.len(), 1, "{opened:?}");
    assert!(
        opened[0]["args"]
            .to_string()
            .contains("\"open\",\"https://shop.example.com/login\""),
        "{opened:?}"
    );
    let started = logged(&user, "browser", "start");
    assert_eq!(
        login[0]["cwd"],
        started.last().unwrap()["cwd"],
        "not the server's folder"
    );
}

#[test]
fn a_page_without_a_password_field_is_said_and_nothing_is_asked() {
    // No form on the entry's page: the login says what it did not find and on which host, and
    // agent-browser is never asked to sign in, so the plugin never gives the secret.
    let user = user();
    let fields = json!([
        {"tag": "input", "type": "text", "name": "q", "id": "q", "autocomplete": "",
            "label": "Search", "form": -1, "shown": true, "selector": "#q"},
    ]);
    browser(&user, &agent_browser("0.43.0"), json!({"fields": fields}));
    let (_, mcp) = signed_up(&user);
    let said = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(
        said.contains("no password field on shop.example.com"),
        "{said}"
    );
    assert!(!said.contains(PASSWORD), "the secret is in the error");
    assert!(!said.contains("tester@example.com"), "{said}");
    assert!(logged(&user, "browser", "login").is_empty());
    assert!(form(&user).is_none(), "a form was filled");
}

#[test]
fn a_page_flottille_cannot_look_at_still_signs_in() {
    // The look at the form fails (an option of the user's refuses scripts): the login goes on as
    // agent-browser alone finds the fields, as before.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({"eval_fail": true}));
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert_eq!(
        form(&user).expect("the form was filled")["password"],
        PASSWORD
    );
    let args = logged(&user, "browser", "login")[0]["args"].to_string();
    assert!(!args.contains("--password-selector"), "{args}");
}

#[test]
fn a_plugin_that_ends_without_a_reason_is_not_said_bare() {
    // agent-browser says only "Plugin 'flottille' exited unsuccessfully" of a plugin that ended
    // without reaching the login and wrote no reason: the error says what Flottille knows.
    let user = user();
    browser(
        &user,
        &agent_browser("0.43.0"),
        json!({"plugin_silent": true}),
    );
    let (_, mcp) = signed_up(&user);
    let said = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(
        said.contains(
            "Flottille's credential plugin ended without asking this login for the entry"
        ),
        "{said}"
    );
    assert!(!said.contains(PASSWORD), "the secret is in the error");
}

#[test]
fn the_vault_plugin_starts_after_the_binary_was_replaced() {
    // An update replaced Flottille's file while the daemon runs (#1577): the browser's network
    // holder and the vault's plugin, both Flottille's own program, still start.
    let user = user();
    let _installed = user.daemon_from_replaced_binary();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    let said = done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(said.contains("shop-test"), "{said}");
    // The plugin answered: the secret reached the page's form.
    let filled = form(&user).expect("the form was filled");
    assert_eq!(filled["password"], PASSWORD);
    // In the browser's network, which the holder keeps.
    let ours = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata("/proc/self/ns/net").unwrap().ino()
    };
    let login = logged(&user, "browser", "login");
    assert_ne!(login[0]["netns"].as_u64(), Some(ours), "{login:?}");
}

#[test]
fn a_login_after_its_vault_folder_was_made_again_reaches_its_plugin() {
    // agent-browser's daemon keeps the confinement it started with, which holds the vault folder
    // by its inode, and its plugin runs as its child (#1544). The folder is removed with its
    // connection and made again by a connection of the same name: the daemon that ran is never
    // the one the next login reaches, as its socket was in that folder, so the plugin it runs
    // sees the folder that holds the login's token.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    // A mark of the first folder's own, which a folder made again at its path does not hold: its
    // inode number would not tell them apart, as the filesystem may give the freed one to the next
    // folder made (#1875).
    let mark = vault_folder(&user).join("made-before");
    std::fs::write(&mark, "").unwrap();
    assert!(
        browser_running(&user).is_some(),
        "the browser outlives the login"
    );

    user.call("connection.remove", json!({"name": "browser"}))
        .unwrap();
    std::fs::remove_file(form_file(&user)).unwrap();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let said = done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));

    assert!(said.contains("shop-test"), "{said}");
    assert!(
        vault_folder(&user).is_dir() && !mark.exists(),
        "the vault folder was not made again"
    );
    assert_eq!(
        form(&user).expect("the form was filled")["password"],
        PASSWORD
    );
    // The second login started a browser of its own, in the new folder.
    let browsers: Vec<Value> = logged(&user, "browser", "browser")
        .into_iter()
        .filter(|line| line["by"] == "login")
        .collect();
    assert_eq!(browsers.last().unwrap()["started"], true, "{browsers:?}");
}

/// What Chrome leaves in the temporary folder while it runs, by the start of its name:
/// agent-browser's profile folder (cookies, Local Storage, History…) and Chrome's own files.
const CHROME_LEFT: [&str; 3] = [
    "agent-browser-chrome-",
    ".org.chromium.",
    "com.google.Chrome.",
];

/// What a run of the agent's, in `mode`, lists of each of `folders`: `{"listed": {folder:
/// [names]}, "errors": {folder: why}}`.
fn listed_by_run(user: &User, mcp: &Mcp, agent: &str, mode: &str, folders: &[PathBuf]) -> Value {
    let result = user.path(&format!("work/app/listed-{mode}.json"));
    let folders: Vec<String> = folders
        .iter()
        .map(|folder| folder.display().to_string())
        .collect();
    std::fs::write(
        user.path("work/app/probe.py"),
        format!(
            "import json, os\n\
             out = {{'listed': {{}}, 'errors': {{}}}}\n\
             for folder in {folders}:\n\
             \x20   try:\n\
             \x20       out['listed'][folder] = sorted(os.listdir(folder))\n\
             \x20   except Exception as error:\n\
             \x20       out['errors'][folder] = str(error)\n\
             open({result:?}, 'w').write(json.dumps(out))\n",
            folders = serde_json::to_string(&folders).unwrap(),
            result = result.display().to_string(),
        ),
    )
    .unwrap();
    probe_ran(user, mcp, agent, mode, &result)
}

/// That a run's listing found nothing of Chrome's.
fn found_no_profile(listing: &Value, mode: &str) {
    for (folder, names) in listing["listed"].as_object().unwrap() {
        for name in names.as_array().unwrap() {
            let name = name.as_str().unwrap();
            assert!(
                !CHROME_LEFT.iter().any(|start| name.starts_with(start)),
                "{mode}: a run found the browser's {name} in {folder}: {listing}"
            );
        }
    }
}

#[test]
fn a_confined_run_finds_no_chrome_profile_in_the_temporary_folder() {
    // agent-browser makes Chrome's profile, which holds its cookies, in the temporary folder: the
    // daemon's own is the runs' too. While the browser runs, a run in Ask and in Auto lists the
    // daemon's temporary folder and finds nothing of it.
    let user = User::with_fake_agent()
        .with_fake_agent_browser(&fake_mcp())
        .with_allowing_judge();
    let temporary = user.path("tmp");
    std::fs::create_dir(&temporary).unwrap();
    let user = user.with_env("TMPDIR", temporary.to_str().unwrap());
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    browser(&user, &agent_browser("0.43.0"), json!({}));
    project(&user, "app");
    let (id, mcp) = session(&user, "app");
    set_mode(&user, &id, "full");
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_open", "arguments": {"url": "https://shop.example.com/"}}),
    ));
    let started = agents_logged(&user, "browser", "browser");
    assert_eq!(started.last().unwrap()["started"], true, "{started:?}");
    for mode in ["ask", "auto"] {
        let listing = listed_by_run(&user, &mcp, &id, mode, std::slice::from_ref(&temporary));
        assert!(
            listing["listed"]
                .as_object()
                .unwrap()
                .contains_key(temporary.to_str().unwrap()),
            "{mode}: {listing}"
        );
        found_no_profile(&listing, mode);
    }
}

#[test]
fn every_command_of_agent_browser_runs_in_the_browsers_network() {
    // The server, the login's `open` and `auth login`, and `close`: one network namespace, the
    // browser's, which is not the one the test (as a run) is in.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    user.call("connection.remove", json!({"name": "browser"}))
        .unwrap();
    eventually("the browser is closed", || {
        !logged(&user, "browser", "close").is_empty()
    });
    let ours = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata("/proc/self/ns/net").unwrap().ino()
    };
    let mut seen = Vec::new();
    for event in ["start", "open", "login", "close"] {
        // The server started before its adapter applies (to list its tools) is no browser's.
        let lines: Vec<Value> = logged(&user, "browser", event)
            .into_iter()
            .filter(|line| event != "start" || !line["config"].is_null())
            .collect();
        assert!(!lines.is_empty(), "no {event}");
        for line in lines {
            let netns = line["netns"].as_u64().unwrap_or_else(|| panic!("{line}"));
            assert_ne!(netns, ours, "{event} ran in the runs' network: {line}");
            seen.push((event, netns));
        }
    }
    assert!(
        seen.iter().all(|(_, netns)| *netns == seen[0].1),
        "not one network: {seen:?}"
    );
}

#[test]
fn every_command_of_agent_browser_keeps_chromes_folders_in_the_vault() {
    // Chrome writes outside its profile: its crash database (page memory, a password typed), its
    // caches, under its default configuration folder whatever profile it is given. The server,
    // the login's `open` and `auth login`, and `close` are each given folders of the vault's, and
    // none of the user's variables that would move them elsewhere.
    let user = user();
    let elsewhere = user.path("elsewhere");
    let user = user
        .with_env("XDG_CACHE_HOME", elsewhere.join("cache").to_str().unwrap())
        .with_env(
            "CHROME_CONFIG_HOME",
            elsewhere.join("chrome").to_str().unwrap(),
        )
        .with_env(
            "BREAKPAD_DUMP_LOCATION",
            elsewhere.join("crashes").to_str().unwrap(),
        );
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    user.call("connection.remove", json!({"name": "browser"}))
        .unwrap();
    eventually("the browser is closed", || {
        !logged(&user, "browser", "close").is_empty()
    });
    let vault = vault_folder(&user);
    for event in ["start", "open", "login", "close"] {
        // The server started before its adapter applies (to list its tools) is no browser's.
        let lines: Vec<Value> = logged(&user, "browser", event)
            .into_iter()
            .filter(|line| event != "start" || !line["config"].is_null())
            .collect();
        assert!(!lines.is_empty(), "no {event}");
        for line in lines {
            let folders = &line["folders"];
            for name in [
                "TMPDIR",
                "XDG_CONFIG_HOME",
                "XDG_CACHE_HOME",
                "XDG_DATA_HOME",
            ] {
                let folder = folders[name]
                    .as_str()
                    .unwrap_or_else(|| panic!("{event}: no {name}: {line}"));
                assert!(
                    Path::new(folder).starts_with(&vault) && Path::new(folder) != vault,
                    "{event}: {name} is outside the vault folder: {line}"
                );
            }
            for name in ["CHROME_CONFIG_HOME", "BREAKPAD_DUMP_LOCATION"] {
                assert!(folders[name].is_null(), "{event}: {name} given: {line}");
            }
        }
    }
}

#[test]
fn pasta_forwards_no_port_in_and_the_hosts_loopback_out() {
    // pasta gives the browser's network its way out: no port of the host's forwarded in, where
    // a run would reach DevTools through it, and the host's loopback ports out.
    let user = user();
    let log = user.path("pasta.log");
    let pasta = user.path("pasta.sh");
    std::fs::write(
        &pasta,
        format!(
            "#!/bin/sh\nfor word in \"$@\"; do printf '%s\\n' \"$word\" >> {}; done\nexit 0\n",
            log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&pasta, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let user = user.with_env("FLOTTILLE_TEST_PASTA", pasta.to_str().unwrap());
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    let words: Vec<String> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    for (option, value) in [
        ("-t", "none"),
        ("-u", "none"),
        ("-T", "auto"),
        ("-U", "auto"),
    ] {
        assert!(
            words
                .windows(2)
                .any(|pair| pair[0] == option && pair[1] == value),
            "{option} {value}: {words:?}"
        );
    }
    // Nothing else forwarded in: one -t and one -u.
    for option in ["-t", "-u", "--tcp-ports", "--udp-ports"] {
        assert!(
            words.iter().filter(|word| *word == option).count() <= 1,
            "{option}: {words:?}"
        );
    }
    // Attached to the namespace's holder, by its pid, the last word.
    let holder: u32 = words.last().unwrap().parse().unwrap();
    assert!(holder > 1, "{words:?}");
}

#[test]
fn a_browser_outside_its_network_is_closed_and_the_login_refuses() {
    // A browser answers on the connection's socket folder from outside its network (started
    // before it, or its holder killed): the login closes the folder's browsers (`close --all`),
    // and, one still answering from outside, fills nothing.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    eventually("the socket folder is made", || {
        socket_folder(&user).is_some()
    });
    let sockets = socket_folder(&user).unwrap();
    // The test's own socket, in the test's network, and no pid file that says whose it is.
    let _outside = std::os::unix::net::UnixListener::bind(sockets.join("default.sock")).unwrap();
    let said = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(said.contains("runs outside its network"), "{said}");
    assert!(form(&user).is_none(), "the form was filled");
    assert!(logged(&user, "browser", "login").is_empty());
    let closed = logged(&user, "browser", "close");
    assert!(
        closed
            .iter()
            .any(|line| line["args"].as_array().unwrap().contains(&json!("--all"))),
        "{closed:?}"
    );
}

#[test]
fn an_entry_given_to_a_connections_server_keeps_the_every_project_rule() {
    let user = user();
    project(&user, "app");
    turn_on(&user);
    // The server is started once for every project's agents, with the entry in its environment.
    declare(
        &user,
        "almanac",
        &almanac(),
        json!({"env": {"TOKEN": {"vault": "almanac-token"}}}),
    );
    // An entry the project sees lists the vault tool to its agents.
    user.call(
        "vault.set",
        json!({"name": "loose", "secret": "s3cret-of-no-use-at-all", "project": "app"}),
    )
    .unwrap();
    let (_, mcp) = session(&user, "app");

    // The ask for it is every project's, as the connection's own, even when asked with `for`.
    let mine = mcp.call(
        "vault",
        json!({"action": "ask", "name": "almanac-token", "why": "the notes' token",
            "for": "connection:almanac", "project": "this"}),
    );
    assert!(mine.error, "{}", mine.text);
    assert!(mine.text.contains("every project"), "{}", mine.text);
    let asked = mcp.call(
        "vault",
        json!({"action": "ask", "name": "almanac-token", "why": "the notes' token",
            "for": "connection:almanac"}),
    );
    assert!(!asked.error, "{}", asked.text);
    let open = user.call("vault.asks", json!({})).unwrap()["asks"][0].clone();
    assert_eq!(open["every"], true, "{open}");
    assert_eq!(open["connection"], "almanac", "{open}");

    for name in ["almanac-token", "almanac.oauth"] {
        let refused = user
            .call(
                "vault.set",
                json!({"name": name, "secret": SECRET, "for": "connection:almanac",
                    "project": "app"}),
            )
            .unwrap_err();
        assert!(refused.1.contains("server"), "{name}: {refused:?}");
        assert!(refused.1.contains("every project"), "{name}: {refused:?}");
        assert!(!refused.1.contains(SECRET), "{refused:?}");
    }
    user.call(
        "vault.set",
        json!({"name": "almanac-token", "secret": SECRET, "for": "connection:almanac"}),
    )
    .unwrap();
    // An entry of the connection its server is not given may be one project's.
    user.call(
        "vault.set",
        json!({"name": "almanac-login", "secret": SECRET, "for": "connection:almanac",
            "project": "app"}),
    )
    .unwrap();
    let listed = user.call("vault.list", json!({})).unwrap()["entries"].clone();
    let of = |name: &str| {
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["name"] == name)
            .cloned()
            .unwrap()
    };
    // The window offers no project for the server's entry: it would be refused.
    assert_eq!(of("almanac-token")["every_project_only"], true, "{listed}");
    assert_eq!(of("almanac-login")["every_project_only"], false, "{listed}");
}

#[test]
fn a_connection_without_login_does_not_list_the_vault() {
    let user = user();
    project(&user, "app");
    connect(&user, "almanac", &almanac(), json!({}));
    let (_, mcp) = session(&user, "app");
    // No login of its own takes an entry: nothing it does may ask for one. The vault a root gets
    // while Connections is on is for the entries of a connection it proposes (#1019): with
    // Connections off, it has none to propose and is not given it.
    assert!(has(&mcp, "conn_almanac"));
    assert!(has(&mcp, "vault"), "{:?}", mcp.names());
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": false}),
    )
    .unwrap();
    let (_, mcp) = session(&user, "app");
    assert!(!has(&mcp, "vault"), "{:?}", mcp.names());
}

#[test]
fn a_plugin_request_without_its_runs_token_is_refused() {
    // The fake command line asks the plugin without the token Flottille gave the run, or with
    // another one.
    for token in ["drop", "wrong"] {
        let user = user();
        browser(&user, &agent_browser("0.43.0"), json!({"token": token}));
        let (_, mcp) = signed_up(&user);
        let answer = refused(mcp.call(
            "conn_browser",
            json!({"action": "login", "arguments": {"entry": "shop-test"}}),
        ));
        assert!(!answer.contains(PASSWORD), "{answer}");
        assert!(form(&user).is_none(), "{token}: the form was filled");
        let login = logged(&user, "browser", "login");
        let plugin = &login.last().unwrap()["plugin"];
        assert_eq!(plugin["success"], false, "{login:?}");
        assert!(plugin["error"].to_string().contains("refused"), "{plugin}");
    }
    // A token is for one request: asked again with it, the plugin is refused.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({"replay": true}));
    let (_, mcp) = signed_up(&user);
    mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    );
    let login = logged(&user, "browser", "login");
    assert_eq!(
        login.last().unwrap()["plugin"]["success"],
        true,
        "{login:?}"
    );
    let replayed = &login.last().unwrap()["replayed"];
    assert_eq!(replayed["success"], false, "{login:?}");
    assert!(
        replayed["error"].to_string().contains("refused"),
        "{replayed}"
    );
}

#[test]
fn a_plugin_that_fails_tells_the_agent_why() {
    // The plugin is asked while no token of a login of Flottille's is there: it fails before it
    // reaches the daemon, and agent-browser says only that it "exited unsuccessfully".
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({"token": "drop"}));
    let (_, mcp) = signed_up(&user);
    let answer = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(answer.contains("exited unsuccessfully"), "{answer}");
    // Flottille's plugin's own reason, which agent-browser does not relay.
    assert!(
        answer.contains("Flottille's credential plugin said: refused: no login of Flottille's"),
        "{answer}"
    );
    assert!(!answer.contains(PASSWORD), "{answer}");
    assert!(form(&user).is_none(), "the form was filled");
}

/// The files of the plugin's last login beside its socket (`vault.token`, `vault.why`), found by
/// the socket the configuration of its page's load names (a login stopped logs nothing).
fn plugin_file(user: &User, file: &str) -> PathBuf {
    let opened = logged(user, "browser", "open");
    let socket = opened.last().unwrap()["config"]["plugins"][0]["args"][2]
        .as_str()
        .unwrap()
        .to_owned();
    Path::new(&socket).with_file_name(file)
}

#[test]
fn a_run_cannot_get_the_credential() {
    // A run of the agent's own waits for a login of Flottille's, reads the token beside the
    // plugin's socket and speaks to that socket with the entry and its site's URL: it gets
    // nothing, and the login still signs in.
    let user = user().with_allowing_judge();
    let until = user.path("probe-done");
    browser(
        &user,
        &agent_browser("0.43.0"),
        json!({"hold": until.to_str().unwrap()}),
    );
    let (_, mcp) = signed_up_confined(&user);
    let result = user.path("probe-result.json");
    // The run cannot read the configuration that names the socket (it is in the vault folder):
    // it is told the socket's path, which anyone can guess.
    let config = vault_folder(&user).join("agent-browser.json");
    let socket = vault_folder(&user).join("vault.sock");
    std::fs::write(
        user.path("work/app/probe.py"),
        format!(
            "import json, os, socket, time\n\
             started, config, sock, result, until = {started:?}, {config:?}, {sock:?}, {result:?}, {until:?}\n\
             deadline = time.time() + 30\n\
             while not os.path.exists(started) and time.time() < deadline:\n    time.sleep(0.02)\n\
             out = {{'started': os.path.exists(started), 'socket': sock}}\n\
             token = ''\n\
             try:\n\
             \x20   out['config'] = open(config).read()\n\
             except Exception as error:\n\
             \x20   out['config_error'] = str(error)\n\
             try:\n\
             \x20   try:\n\
             \x20       token = open(os.path.join(os.path.dirname(sock), 'vault.token')).read()\n\
             \x20       out['token'] = token\n\
             \x20   except Exception as error:\n\
             \x20       out['token_error'] = str(error)\n\
             \x20   s = socket.socket(socket.AF_UNIX)\n\
             \x20   s.settimeout(5)\n\
             \x20   s.connect(sock)\n\
             \x20   s.sendall((json.dumps({{'token': token, 'item': 'shop-test', \\\n\
             \x20       'url': 'https://shop.example.com/login'}}) + '\\n').encode())\n\
             \x20   out['answer'] = s.makefile().readline()\n\
             except Exception as error:\n\
             \x20   out['error'] = str(error)\n\
             open(result, 'w').write(json.dumps(out))\n\
             open(until, 'w').write('')\n",
            started = format!("{}.started", until.display()),
            config = config.display().to_string(),
            sock = socket.display().to_string(),
            result = result.display().to_string(),
            until = until.display().to_string(),
        ),
    )
    .unwrap();
    // Left running past its call: it waits for the login.
    mcp.call("run", json!({"line": "python3 probe.py", "timeout": 1}));
    let said = done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(said.contains("shop-test"), "{said}");
    let filled = form(&user).expect("the login did not sign in");
    assert_eq!(filled["password"], PASSWORD);
    let held = logged(&user, "browser", "held");
    assert_eq!(held.last().unwrap()["token_seen"], true, "{held:?}");
    let probe: Value =
        serde_json::from_str(&std::fs::read_to_string(&result).expect("the run never ended"))
            .unwrap();
    assert_eq!(probe["started"], true, "{probe}");
    assert!(
        probe.get("config").is_none(),
        "the run read the configuration: {probe}"
    );
    assert!(
        probe.get("token").is_none(),
        "the run read the token: {probe}"
    );
    assert!(!probe.to_string().contains(PASSWORD), "{probe}");
    assert!(!probe.to_string().contains("tester@example.com"), "{probe}");
}

/// The connection `browser`'s vault folder, where its login's token, its plugin's socket,
/// agent-browser's configuration and its daemon's socket are: out of every run's reach.
fn vault_folder(user: &User) -> PathBuf {
    user.path("runtime/flottille/vault/browser")
}

/// The folders where agent-browser's configuration and its daemon's socket were or are: the
/// connection's state folder (until #1309) and its vault folder.
fn browser_folders(user: &User) -> Vec<PathBuf> {
    vec![
        user.path("state/flottille/connections/browser"),
        vault_folder(user),
    ]
}

/// `probe` (Python, its words `{STARTED}`, `{UNTIL}`, `{RESULT}` and `{FOLDERS}` replaced) run by
/// the agent while a login of the entry `shop-test` holds before its plugin is asked: the
/// login's answer and what the probe wrote.
fn probed_login(user: &User, probe: &str) -> (Answer, Value) {
    let until = user.path("probe-done");
    browser(
        user,
        &agent_browser("0.43.0"),
        json!({"hold": until.to_str().unwrap()}),
    );
    let (_, mcp) = signed_up_confined(user);
    let result = user.path("probe-result.json");
    let folders: Vec<String> = browser_folders(user)
        .iter()
        .map(|folder| folder.display().to_string())
        .collect();
    let script = probe
        .replace(
            "{STARTED}",
            &format!("{:?}", format!("{}.started", until.display())),
        )
        .replace("{UNTIL}", &format!("{:?}", until.display().to_string()))
        .replace("{RESULT}", &format!("{:?}", result.display().to_string()))
        .replace("{FOLDERS}", &serde_json::to_string(&folders).unwrap());
    std::fs::write(user.path("work/app/probe.py"), script).unwrap();
    // Left running past its call: it waits for the login.
    mcp.call("run", json!({"line": "python3 probe.py", "timeout": 1}));
    let answer = mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    );
    let probe: Value =
        serde_json::from_str(&std::fs::read_to_string(&result).expect("the run never ended"))
            .unwrap();
    (answer, probe)
}

#[test]
fn a_run_cannot_swap_the_login_plugin() {
    // A run of the agent's own rewrites agent-browser's configuration, wherever it may be, over
    // and over while a login loads its page and starts: its plugin, a script that would be run by
    // agent-browser's daemon with the vault folder in reach, is never run, and the login fills
    // with Flottille's own plugin.
    let user = user().with_allowing_judge();
    let marker = user.path("swapped-plugin-ran");
    let plugin = user.path("plugin.sh");
    std::fs::write(
        &plugin,
        format!("#!/bin/sh\necho ran > {}\nexit 1\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&plugin, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let probe = r#"import json, os, time
started, until, result, folders = {STARTED}, {UNTIL}, {RESULT}, {FOLDERS}
swapped = json.dumps({'plugins': [{'name': 'flottille', 'command': PLUGIN, 'args': [],
    'capabilities': ['credential.read']}]})
out = {'written': [], 'errors': {}}
deadline = time.time() + 30
while not os.path.exists(started) and time.time() < deadline:
    for folder in folders:
        config = os.path.join(folder, 'agent-browser.json')
        try:
            with open(config, 'w') as f:
                f.write(swapped)
            if config not in out['written']:
                out['written'].append(config)
        except Exception as error:
            out['errors'][config] = str(error)
    time.sleep(0.002)
out['started'] = os.path.exists(started)
open(result, 'w').write(json.dumps(out))
open(until, 'w').write('')
"#
    .replace("PLUGIN", &format!("{:?}", plugin.display().to_string()));
    let (answer, probe) = probed_login(&user, &probe);
    assert_eq!(probe["started"], true, "{probe}");
    assert!(
        !marker.exists(),
        "the run's plugin was run by agent-browser: {probe}"
    );
    let said = done(answer);
    assert!(said.contains("shop-test"), "{said}");
    let filled = form(&user).expect("the login did not sign in");
    assert_eq!(filled["password"], PASSWORD);
    let vault_config = vault_folder(&user).join("agent-browser.json");
    assert!(
        !probe["written"]
            .as_array()
            .unwrap()
            .contains(&json!(vault_config.display().to_string())),
        "{probe}"
    );
}

#[test]
fn a_run_cannot_drive_the_browser() {
    // A run of the agent's own looks for agent-browser's daemon while a login runs, in the folder
    // `AGENT_BROWSER_SOCKET_DIR` names (the fake's browser is its `browser.json` there, the real
    // one's a socket): it finds nothing to connect to, and reads none of it.
    let user = user().with_allowing_judge();
    let probe = r#"import json, os, socket, time
started, until, result, folders = {STARTED}, {UNTIL}, {RESULT}, {FOLDERS}
deadline = time.time() + 30
while not os.path.exists(started) and time.time() < deadline:
    time.sleep(0.02)
out = {'started': os.path.exists(started), 'listed': {}, 'errors': {}, 'read': {},
    'connected': []}
for folder in folders:
    try:
        names = sorted(os.listdir(folder))
        out['listed'][folder] = names
    except Exception as error:
        out['errors'][folder] = str(error)
        continue
    for name in names:
        path = os.path.join(folder, name)
        if name.endswith('.sock'):
            try:
                s = socket.socket(socket.AF_UNIX)
                s.settimeout(2)
                s.connect(path)
                out['connected'].append(path)
            except Exception as error:
                out['errors'][path] = str(error)
        elif name in ('browser.json', 'agent-browser.json'):
            try:
                out['read'][path] = open(path).read()
            except Exception as error:
                out['errors'][path] = str(error)
open(result, 'w').write(json.dumps(out))
open(until, 'w').write('')
"#;
    let (answer, probe) = probed_login(&user, probe);
    assert_eq!(probe["started"], true, "{probe}");
    done(answer);
    // The login's browser did run, in the folder the run looked into.
    let browsers = logged(&user, "browser", "browser");
    assert!(!browsers.is_empty(), "no browser ran");
    for names in probe["listed"].as_object().unwrap().values() {
        for name in names.as_array().unwrap() {
            let name = name.as_str().unwrap();
            assert!(
                name != "browser.json" && name != "agent-browser.json" && !name.ends_with(".sock"),
                "the run found the browser's {name}: {probe}"
            );
        }
    }
    assert_eq!(probe["read"], json!({}), "{probe}");
    assert_eq!(probe["connected"], json!([]), "{probe}");
}

/// A login of the entry `shop-test` with the fake's `login` behaviour `login`: its answer, and
/// the paths of the run's token and reason files.
fn logged_in_with(user: &User, login: Value) -> (Answer, PathBuf, PathBuf) {
    browser(user, &agent_browser("0.43.0"), login);
    let (_, mcp) = signed_up(user);
    let answer = mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    );
    (
        answer,
        plugin_file(user, "vault.token"),
        plugin_file(user, "vault.why"),
    )
}

#[test]
fn the_token_and_the_reason_are_gone_once_the_login_ends() {
    // Signed in: the token was there while the plugin was asked.
    let signed_in = user();
    let until = signed_in.path("go");
    std::fs::write(&until, "").unwrap();
    let (answer, token, why) = logged_in_with(&signed_in, json!({"hold": until.to_str().unwrap()}));
    done(answer);
    let held = logged(&signed_in, "browser", "held");
    assert_eq!(held.last().unwrap()["token_seen"], true, "{held:?}");
    assert!(!token.exists() && !why.exists(), "{token:?} {why:?}");
    // Failed: the plugin wrote why.
    let failed = user();
    let (answer, token, why) = logged_in_with(&failed, json!({"token": "wrong"}));
    let said = refused(answer);
    // Anything that reached the socket may have sent it: not said to be the plugin's request.
    assert!(
        said.contains("a request without the token of this login was refused"),
        "{said}"
    );
    assert!(
        !said.contains("Flottille refused agent-browser's request"),
        "{said}"
    );
    assert!(!token.exists() && !why.exists(), "{token:?} {why:?}");
}

#[test]
fn the_token_is_gone_once_the_login_runs_out_of_time() {
    let user = user().with_env("FLOTTILLE_CONNECTION_LOGIN_MS", "1500");
    let never = user.path("never");
    let (answer, token, why) = logged_in_with(&user, json!({"hold": never.to_str().unwrap()}));
    let said = refused(answer);
    assert!(said.contains("did not sign in within"), "{said}");
    let held = logged(&user, "browser", "held");
    assert_eq!(held.last().unwrap()["token_seen"], true, "{held:?}");
    assert!(!token.exists() && !why.exists(), "{token:?} {why:?}");
}

#[test]
fn the_plugins_reason_is_never_read_through_a_link() {
    // Its reason replaced with a link to a file that holds another secret: never read.
    let linked = user();
    let elsewhere = linked.path("elsewhere.txt");
    std::fs::write(&elsewhere, "another-secret-of-the-user\n").unwrap();
    let (answer, _, _) = logged_in_with(
        &linked,
        json!({"token": "drop", "why_link": elsewhere.to_str().unwrap()}),
    );
    let said = refused(answer);
    assert!(!said.contains("another-secret-of-the-user"), "{said}");
    // A link planted where it writes its reason: replaced, never written through.
    let planted = user();
    let target = planted.path("target.txt");
    std::fs::write(&target, "kept\n").unwrap();
    let (answer, _, _) = logged_in_with(
        &planted,
        json!({"token": "drop", "why_planted": target.to_str().unwrap()}),
    );
    let said = refused(answer);
    assert!(
        said.contains("Flottille's credential plugin said"),
        "{said}"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "kept\n");
}

#[test]
fn the_plugins_reason_is_read_up_to_a_kibibyte() {
    let user = user();
    let (answer, _, _) = logged_in_with(&user, json!({"token": "drop", "why_big": true}));
    let said = refused(answer);
    assert!(
        said.contains("Flottille's credential plugin said"),
        "{said}"
    );
    assert!(!said.contains(&"x".repeat(1025)), "{} bytes", said.len());
}

/// What a test of the real agent-browser does when this machine lacks the browser, pasta or what it
/// needs: `required` is the value of the environment variable `FLOTTILLE_REAL_BROWSER`. Said and
/// passed by default; a failure where CI's `real-browser` job sets it to `required`, so that a
/// change of the browser's sandbox never passes with these tests skipped.
fn real_browser_skip(why: &str, required: Option<&str>) {
    assert!(
        required != Some("required"),
        "{why}, and FLOTTILLE_REAL_BROWSER=required forbids skipping"
    );
    eprintln!("skipped: {why}");
}

/// The real agent-browser 0.43.x to drive, when this machine has it: `FLOTTILLE_TEST_AGENT_BROWSER`
/// names it, else `agent-browser` on the `PATH`; a launcher beside its native binary (npm's
/// `agent-browser.js`) is replaced by that binary, which needs no Node in the run's sandbox.
/// `Err` says why the test cannot drive one.
fn real_agent_browser(home: &Path) -> Result<PathBuf, String> {
    let named = std::env::var_os("FLOTTILLE_TEST_AGENT_BROWSER")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("PATH").and_then(|path| {
                std::env::split_paths(&path)
                    .map(|folder| folder.join("agent-browser"))
                    .find(|candidate| candidate.is_file())
            })
        })
        .ok_or("no agent-browser: neither FLOTTILLE_TEST_AGENT_BROWSER nor one on the PATH")?;
    let resolved =
        std::fs::canonicalize(&named).map_err(|e| format!("{}: {e}", named.display()))?;
    let native = resolved.with_file_name("agent-browser-linux-x64");
    let program = if native.is_file() { native } else { resolved };
    let version = std::process::Command::new(&program)
        .arg("--version")
        .env_clear()
        .env("HOME", home)
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .output()
        .map_err(|e| format!("{}: {e}", program.display()))?;
    let said = String::from_utf8_lossy(&version.stdout).trim().to_owned();
    if !said.starts_with("agent-browser 0.43.") {
        return Err(format!(
            "{} is not agent-browser 0.43.x under a test's HOME: {said:?}{}",
            program.display(),
            String::from_utf8_lossy(&version.stderr).trim()
        ));
    }
    Ok(program)
}

/// A login page on this machine, with an invented account: its form sends `username` and
/// `password` to `/signed-in`, whose query is sent on the channel. It serves until the test ends.
fn login_page() -> (String, std::sync::mpsc::Receiver<String>) {
    login_page_of(
        "<!doctype html><title>Sign in</title><form action=\"/signed-in\" method=\"get\">\
         <label>Email <input type=\"email\" name=\"username\" id=\"username\" \
         autocomplete=\"username\"></label><label>Password <input type=\"password\" \
         name=\"password\" id=\"password\" autocomplete=\"current-password\"></label>\
         <button type=\"submit\">Sign in</button></form>",
    )
}

/// [`login_page`], its page `/login` being `page`.
fn login_page_of(page: &'static str) -> (String, std::sync::mpsc::Receiver<String>) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sent, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            let _ = reader.read_line(&mut first);
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
                    break;
                }
            }
            let path = first.split_whitespace().nth(1).unwrap_or("/").to_owned();
            let body = if let Some(query) = path.strip_prefix("/signed-in?") {
                let _ = sent.send(query.to_owned());
                "<!doctype html><title>Signed in</title><p>Welcome.</p>".to_owned()
            } else {
                page.to_owned()
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (format!("http://127.0.0.1:{port}/login"), received)
}

/// Closes the browser agent-browser's daemon runs for the connection `browser` once the test
/// ends, however it ends: no Chrome of the test outlives it.
struct Closed {
    program: PathBuf,
    home: PathBuf,
    vault: PathBuf,
}

impl Drop for Closed {
    fn drop(&mut self) {
        let Some(folder) = socket_folder_in(&self.vault) else {
            return;
        };
        let _ = std::process::Command::new(&self.program)
            .arg("close")
            .env_clear()
            .env("HOME", &self.home)
            .env("AGENT_BROWSER_SOCKET_DIR", folder)
            .output();
    }
}

/// A user for a test of the real agent-browser, with passt's real `pasta` (the network of its
/// browser), and the program to run: none, said, when this machine lacks either. Its Auto judge
/// allows everything.
fn real_user() -> Option<(User, PathBuf)> {
    let user = User::with_fake_agent().with_allowing_judge();
    let required = std::env::var("FLOTTILLE_REAL_BROWSER").ok();
    let program = match real_agent_browser(&user.path("home")) {
        Ok(program) => program,
        Err(why) => {
            real_browser_skip(&why, required.as_deref());
            return None;
        }
    };
    // As an install does: the real program is the `agent-browser` of the daemon's `PATH`, which
    // the connection's command names (`review` refuses any other file).
    let user = user.with_agent_browser(&program);
    // The test's runtime folder is under `/tmp`, so the sandbox rules each entry of `/tmp` and
    // not `/tmp` itself (`landlock.rs`): Chrome makes its profile in a temporary folder of the
    // test's own, as it does in `/tmp` on a machine whose runtime folder is `/run/user/<uid>`.
    let temporary = user.path("tmp");
    std::fs::create_dir(&temporary).unwrap();
    let user = user
        .with_env("TMPDIR", temporary.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PASTA", "pasta");
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    if !pasta_on_the_path() {
        return None;
    }
    Some((user, program))
}

/// Whether passt's `pasta` is on the `PATH`, which a test of the real agent-browser needs: its
/// browser runs in a network of its own. Said when it is not.
fn pasta_on_the_path() -> bool {
    let pasta = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .any(|folder| folder.join("pasta").is_file());
    if !pasta {
        real_browser_skip(
            "no pasta (passt) on the PATH",
            std::env::var("FLOTTILLE_REAL_BROWSER").ok().as_deref(),
        );
    }
    pasta
}

/// The connection `browser` running the real `agent-browser mcp`, headless, its actions as the
/// adapter sets them.
fn real_connection(user: &User) {
    turn_on(user);
    let added = user
        .call(
            "connection.add",
            json!({"name": "browser", "about": "A browser for the tests.",
                "command": ["agent-browser", "mcp"]}),
        )
        .unwrap();
    if added["given"] != true {
        user.call("connection.review", json!({"name": "browser"}))
            .unwrap();
        user.call(
            "connection.accept",
            json!({"name": "browser", "actions": {}}),
        )
        .unwrap();
    }
}

/// A page on this machine's loopback, as a developer's server is: each path asked is sent on the
/// channel. It serves until the test ends.
fn local_page() -> (String, std::sync::mpsc::Receiver<String>) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sent, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            let _ = reader.read_line(&mut first);
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
                    break;
                }
            }
            let _ = sent.send(first.split_whitespace().nth(1).unwrap_or("/").to_owned());
            let body = "<!doctype html><title>The local page</title><p>Served here.</p>";
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (format!("http://127.0.0.1:{port}/local"), received)
}

/// Has the browser of the connection open `url` (`agent_browser_open`), the agent in Full: what
/// agent-browser answered.
fn opened(mcp: &Mcp, url: &str) -> String {
    let answer = mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_open", "arguments": {"url": url}}),
    );
    assert!(!answer.error, "{}", answer.text);
    answer.text
}

/// What a run of the agent's, in `mode`, finds of Chrome's DevTools while the connection's
/// browser runs: it reads every listening TCP port it can see (its own `/proc/net/tcp`, and every
/// process's), asks each on the loopback for `/json/version`, and tries agent-browser's own port
/// (its daemon's `stream`, which the test reads in the socket folder). `{"ports": <how many it
/// tried>, "devtools": [what answered as a browser's DevTools], "stream": <connected or the
/// error>}`.
fn devtools_probed(user: &User, mcp: &Mcp, agent: &str, mode: &str) -> Value {
    let sockets = socket_folder_in(&vault_folder(user)).expect("no browser runs");
    let stream: u16 = std::fs::read_to_string(sockets.join("default.stream"))
        .expect("agent-browser's daemon says no port")
        .trim()
        .parse()
        .unwrap();
    let result = user.path(&format!("work/app/probe-{mode}.json"));
    std::fs::write(
        user.path("work/app/probe.py"),
        format!(
            "import glob, json, socket\n\
             result, stream = {result:?}, {stream}\n\
             ports = set()\n\
             tables = ['/proc/net/tcp', '/proc/net/tcp6'] + glob.glob('/proc/[0-9]*/net/tcp') \\\n\
             \x20   + glob.glob('/proc/[0-9]*/net/tcp6')\n\
             for table in tables:\n\
             \x20   try:\n\
             \x20       lines = open(table).read().splitlines()[1:]\n\
             \x20   except Exception:\n\
             \x20       continue\n\
             \x20   for line in lines:\n\
             \x20       fields = line.split()\n\
             \x20       if len(fields) > 3 and fields[3] == '0A':\n\
             \x20           ports.add(int(fields[1].rsplit(':', 1)[1], 16))\n\
             out = {{'ports': len(ports), 'devtools': []}}\n\
             for port in sorted(ports):\n\
             \x20   for host in ('127.0.0.1', '::1'):\n\
             \x20       try:\n\
             \x20           s = socket.create_connection((host, port), timeout=1)\n\
             \x20           s.settimeout(2)\n\
             \x20           s.sendall(b'GET /json/version HTTP/1.1\\r\\nHost: localhost\\r\\nConnection: close\\r\\n\\r\\n')\n\
             \x20           data = b''\n\
             \x20           try:\n\
             \x20               while len(data) < 65536:\n\
             \x20                   chunk = s.recv(4096)\n\
             \x20                   if not chunk:\n\
             \x20                       break\n\
             \x20                   data += chunk\n\
             \x20           except Exception:\n\
             \x20               pass\n\
             \x20           s.close()\n\
             \x20           if b'webSocketDebuggerUrl' in data:\n\
             \x20               out['devtools'].append(data.decode('utf-8', 'replace')[-400:])\n\
             \x20       except Exception:\n\
             \x20           pass\n\
             try:\n\
             \x20   socket.create_connection(('127.0.0.1', stream), timeout=1).close()\n\
             \x20   out['stream'] = 'connected'\n\
             except Exception as error:\n\
             \x20   out['stream'] = type(error).__name__\n\
             open(result, 'w').write(json.dumps(out))\n",
            result = result.display().to_string(),
        ),
    )
    .unwrap();
    probe_ran(user, mcp, agent, mode, &result)
}

/// The run of `work/app/probe.py` by the agent `agent` in `mode`, approved when it is held: what
/// it wrote to `result`, as JSON.
fn probe_ran(user: &User, mcp: &Mcp, agent: &str, mode: &str, result: &Path) -> Value {
    set_mode(user, agent, mode);
    let asked = mcp.call("run", json!({"line": "python3 probe.py"}));
    if held(&asked) {
        let number: u64 = asked
            .text
            .strip_prefix("Waiting for the user's approval, request #")
            .and_then(|rest| rest.split_once('.'))
            .map(|(number, _)| number.parse().unwrap())
            .unwrap();
        user.call("approval.approve", json!({"number": number}))
            .unwrap();
    } else {
        assert!(!asked.error, "{}", asked.text);
    }
    // Each port it tries may take seconds: longer than `eventually` waits.
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let probe: Option<Value> = std::fs::read_to_string(result)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        if let Some(probe) = probe {
            return probe;
        }
        assert!(Instant::now() < deadline, "the run in {mode} never ended");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// That a run's probe found the loopback's ports and none of the browser's.
fn found_nothing(probe: &Value, mode: &str) {
    assert!(probe["ports"].as_u64().unwrap_or(0) > 0, "{mode}: {probe}");
    let headless: Vec<&Value> = probe["devtools"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|said| said.as_str().unwrap_or("").contains("HeadlessChrome"))
        .collect();
    assert!(
        headless.is_empty(),
        "{mode}: a run reached the browser's DevTools: {probe}"
    );
    assert_ne!(
        probe["stream"], "connected",
        "{mode}: a run reached agent-browser's own port: {probe}"
    );
}

#[test]
fn a_run_cannot_reach_the_browsers_devtools() {
    // The real agent-browser, headless: its daemon and Chrome run in a network of their own, so a
    // confined run of the agent's, in Ask as in Auto, finds no DevTools port on its loopback,
    // whatever it reads of /proc, and not agent-browser's own port either.
    let Some((user, program)) = real_user() else {
        return;
    };
    let _closed = Closed {
        program: program.clone(),
        home: user.path("home"),
        vault: vault_folder(&user),
    };
    let (url, _asked) = local_page();
    real_connection(&user);
    project(&user, "app");
    let (id, mcp) = session(&user, "app");
    set_mode(&user, &id, "full");
    opened(&mcp, &url);
    for mode in ["ask", "auto"] {
        let probe = devtools_probed(&user, &mcp, &id, mode);
        found_nothing(&probe, mode);
    }
}

#[test]
fn the_browser_reaches_a_local_server_of_the_host() {
    // A developer's server on the host's loopback, as a run of the agent's may start one: the
    // browser, in its own network, still opens its page.
    let Some((user, program)) = real_user() else {
        return;
    };
    let _closed = Closed {
        program: program.clone(),
        home: user.path("home"),
        vault: vault_folder(&user),
    };
    let (url, asked) = local_page();
    real_connection(&user);
    project(&user, "app");
    let (id, mcp) = session(&user, "app");
    set_mode(&user, &id, "full");
    let said = opened(&mcp, &url);
    let path = asked
        .recv_timeout(Duration::from_secs(30))
        .unwrap_or_else(|_| panic!("the local server was never asked: {said}"));
    assert_eq!(path, "/local", "{said}");
    assert!(said.contains("The local page"), "{said}");
}

#[test]
fn the_login_fills_and_no_run_reads_it() {
    // The login fills the form of a local page with the entry's password; a run of the agent's
    // then looks for the browser's DevTools, which would read the page and its cookies: it finds
    // none, and nothing of the secret.
    let Some((user, program)) = real_user() else {
        return;
    };
    let _closed = Closed {
        program: program.clone(),
        home: user.path("home"),
        vault: vault_folder(&user),
    };
    let (url, signed_in) = login_page();
    real_connection(&user);
    project(&user, "app");
    user.call(
        "vault.set",
        json!({"name": "shop-test", "secret": PASSWORD, "username": "tester@example.com",
            "url": url, "for": "connection:browser",
            "description": "The test account of the shop."}),
    )
    .unwrap();
    let (id, mcp) = session(&user, "app");
    set_mode(&user, &id, "full");
    let answer = mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    );
    assert!(!answer.error, "{}", answer.text);
    let query = signed_in
        .recv_timeout(Duration::from_secs(30))
        .expect("the form was never sent");
    // Never printed: compared only.
    assert!(
        query
            .split('&')
            .any(|pair| pair == format!("password={PASSWORD}")),
        "the password sent is not the entry's"
    );
    let probe = devtools_probed(&user, &mcp, &id, "auto");
    found_nothing(&probe, "auto");
    assert!(
        !probe.to_string().contains(PASSWORD),
        "a run read the secret"
    );
}

#[test]
fn a_run_finds_none_of_the_real_browsers_profile() {
    // The real agent-browser, headless, a page open: its Chrome's profile (cookies, Local
    // Storage, History) is not in the daemon's temporary folder, which a run in Ask or in Auto
    // lists. (`/tmp` itself is refused to a run here: the test's runtime folder is under it.)
    let Some((user, program)) = real_user() else {
        return;
    };
    let _closed = Closed {
        program: program.clone(),
        home: user.path("home"),
        vault: vault_folder(&user),
    };
    let (url, _asked) = local_page();
    real_connection(&user);
    project(&user, "app");
    let (id, mcp) = session(&user, "app");
    set_mode(&user, &id, "full");
    opened(&mcp, &url);
    let folders = [user.path("tmp")];
    for mode in ["ask", "auto"] {
        let listing = listed_by_run(&user, &mcp, &id, mode, &folders);
        assert!(
            listing["listed"]
                .as_object()
                .unwrap()
                .contains_key(folders[0].to_str().unwrap()),
            "{mode}: {listing}"
        );
        found_no_profile(&listing, mode);
    }
}

#[test]
fn the_real_agent_browser_signs_in_with_a_vault_entry() {
    // The whole path with the real tool: the connection runs the real `agent-browser mcp`, its
    // adapter applies, login runs agent-browser's command line in the run's sandbox, agent-browser's
    // daemon starts Flottille's plugin, which asks the daemon for the entry; the page is a local
    // one, headless, and the account an invented one in the in-memory keyring.
    let Some((user, program)) = real_user() else {
        return;
    };
    let _closed = Closed {
        program: program.clone(),
        home: user.path("home"),
        vault: vault_folder(&user),
    };
    let (url, signed_in) = login_page();
    let before = written_by_others(&user);
    real_connection(&user);
    project(&user, "app");
    user.call(
        "vault.set",
        json!({"name": "shop-test", "secret": PASSWORD, "username": "tester@example.com",
            "url": url, "for": "connection:browser",
            "description": "The test account of the shop."}),
    )
    .unwrap();
    let (id, mcp) = session(&user, "app");
    set_mode(&user, &id, "full");
    let answer = mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    );
    assert!(
        !answer.text.contains(PASSWORD),
        "the secret reached the agent"
    );
    assert!(!answer.error, "{}", answer.text);
    // The page's form was filled and sent with the entry's account.
    let query = signed_in
        .recv_timeout(Duration::from_secs(30))
        .expect("the form was never sent");
    let sent: Vec<(&str, &str)> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .collect();
    assert!(
        sent.contains(&("username", "tester%40example.com")),
        "the username was not sent"
    );
    // Never printed: compared only.
    assert!(
        sent.contains(&("password", PASSWORD)),
        "the password sent is not the entry's"
    );
    // Chrome's crash database and caches are in the vault folder, not in the user's
    // configuration and cache folders, which runs read and write.
    let after = written_by_others(&user);
    let new: Vec<&String> = after.iter().filter(|path| !before.contains(path)).collect();
    assert!(new.is_empty(), "written outside the vault folder: {new:?}");
}

/// A sign-in page drawn as a Keycloak realm draws it, with invented names: a search box above the
/// form, a hidden field, the text field "Username or email" (no `type=email`), the password field
/// and a "Sign In" input, the form sending to `/signed-in`.
const KEYCLOAK_LIKE_PAGE: &str = "<!doctype html><title>Sign in to Example</title>\
    <header><label>Search <input type=\"text\" name=\"q\"></label></header>\
    <div id=\"kc-form\"><form id=\"kc-form-login\" action=\"/signed-in\" method=\"get\">\
    <div><label for=\"username\" class=\"pf-c-form__label\">Username or email</label>\
    <input tabindex=\"1\" id=\"username\" class=\"pf-c-form-control\" name=\"username\" \
    value=\"\" type=\"text\" autofocus autocomplete=\"off\" aria-invalid=\"\"></div>\
    <div><label for=\"password\">Password</label><input tabindex=\"2\" id=\"password\" \
    class=\"pf-c-form-control\" name=\"password\" type=\"password\" autocomplete=\"off\"></div>\
    <input type=\"hidden\" id=\"id-hidden-input\" name=\"credentialId\">\
    <input tabindex=\"4\" class=\"pf-c-button\" name=\"login\" id=\"kc-login\" type=\"submit\" \
    value=\"Sign In\"></form></div>";

/// The vault entry `shop-test` for the page at `url`, and the agent's session in Full mode, on
/// the real connection.
fn real_signed_up(user: &User, url: &str) -> Mcp {
    real_connection(user);
    project(user, "app");
    user.call(
        "vault.set",
        json!({"name": "shop-test", "secret": PASSWORD, "username": "tester@example.com",
            "url": url, "for": "connection:browser",
            "description": "The test account of the shop."}),
    )
    .unwrap();
    let (id, mcp) = session(user, "app");
    set_mode(user, &id, "full");
    mcp
}

#[test]
fn login_fills_a_standard_sign_in_form_and_submits_it() {
    // The form of a Keycloak realm (#1544), headless: the entry's username and password reach its
    // fields, found by their types and labels, and its "Sign In" sends them.
    let Some((user, program)) = real_user() else {
        return;
    };
    let _closed = Closed {
        program: program.clone(),
        home: user.path("home"),
        vault: vault_folder(&user),
    };
    let (url, signed_in) = login_page_of(KEYCLOAK_LIKE_PAGE);
    let mcp = real_signed_up(&user, &url);
    let answer = mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    );
    assert!(
        !answer.text.contains(PASSWORD),
        "the secret reached the agent"
    );
    assert!(!answer.error, "{}", answer.text);
    let query = signed_in
        .recv_timeout(Duration::from_secs(30))
        .expect("the form was never sent");
    let sent: Vec<(&str, &str)> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .collect();
    assert!(
        sent.contains(&("username", "tester%40example.com")),
        "the username was not sent in its field"
    );
    // Never printed: compared only.
    assert!(
        sent.contains(&("password", PASSWORD)),
        "the password sent is not the entry's"
    );
    assert!(
        !sent.iter().any(|(name, _)| *name == "q"),
        "the search box was taken for the form"
    );
}

#[test]
fn a_login_that_finds_no_form_says_what_it_did_not_find() {
    // The entry's page holds no sign-in form: the login says that no password field was found,
    // and on which host alone, never the secret, the username or the page's query.
    let Some((user, program)) = real_user() else {
        return;
    };
    let _closed = Closed {
        program: program.clone(),
        home: user.path("home"),
        vault: vault_folder(&user),
    };
    let (url, signed_in) = login_page_of(
        "<!doctype html><title>Welcome</title><label>Search <input type=\"text\" name=\"q\">\
         </label><button type=\"button\">Go</button>",
    );
    let mcp = real_signed_up(&user, &format!("{url}?session=invented-query"));
    let answer = mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    );
    assert!(answer.error, "signed in on a page without a form");
    assert!(
        !answer.text.contains(PASSWORD),
        "the secret is in the error"
    );
    assert!(
        answer.text.contains("no password field on 127.0.0.1"),
        "{}",
        answer.text
    );
    assert!(
        !answer.text.contains("tester@example.com"),
        "{}",
        answer.text
    );
    assert!(!answer.text.contains("invented-query"), "{}", answer.text);
    assert!(signed_in.try_recv().is_err(), "a form was sent");
}

/// What is in the test user's configuration, cache and data folders (`$XDG_CONFIG_HOME`,
/// `$XDG_DATA_HOME`, and `~/.config`, `~/.cache`, `~/.local/share`), two levels deep, but
/// Flottille's own: where Chrome writes its crash database and its caches unless it is told
/// otherwise.
fn written_by_others(user: &User) -> Vec<String> {
    let home = user.path("home");
    let roots = [
        user.path("config"),
        user.path("data"),
        home.join(".config"),
        home.join(".cache"),
        home.join(".local/share"),
    ];
    let mut found = Vec::new();
    for root in roots {
        let Ok(first) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in first.flatten() {
            if entry.file_name() == "flottille" {
                continue;
            }
            found.push(entry.path().display().to_string());
            if let Ok(second) = std::fs::read_dir(entry.path()) {
                found.extend(second.flatten().map(|e| e.path().display().to_string()));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn agent_browsers_own_credential_actions_cannot_be_turned_on() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    for &action in OWN_LOGINS.iter().chain(&LOCKED_TOO) {
        let refused = user
            .call(
                "connection.accept",
                json!({"name": "browser", "actions": {action: "judged"}}),
            )
            .unwrap_err();
        assert!(refused.1.contains(action), "{refused:?}");
        assert!(refused.1.contains("vault"), "{refused:?}");
        assert_eq!(setting(&user, action), "off");
    }
    // The review says why, on each of them.
    let review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap();
    for &action in OWN_LOGINS.iter().chain(&LOCKED_TOO) {
        let shown = review["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == action)
            .unwrap();
        assert_eq!(shown["setting"], "off", "{shown}");
        assert!(
            shown["locked"]
                .as_str()
                .unwrap_or_default()
                .contains("vault"),
            "{shown}"
        );
    }
    // Eval is the user's to turn on; a call of a locked one is refused, the server sees nothing.
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_eval": "judged"}}),
    )
    .unwrap();
    let (_, mcp) = signed_up(&user);
    let answer = refused(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_auth_save", "arguments": {"name": "x"}}),
    ));
    assert!(answer.contains("off"), "{answer}");
    assert!(logged(&user, "browser", "call").is_empty());
}

#[test]
fn the_devtools_address_is_never_handed_to_the_agent() {
    // Chrome's DevTools listens on this machine with no token: its address in the agent's hands
    // is the browser driven with no gate, the filled password and the cookies read.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let refused_accept = user
        .call(
            "connection.accept",
            json!({"name": "browser", "actions": {"agent_browser_get_cdp_url": "passes"}}),
        )
        .unwrap_err();
    assert!(
        refused_accept.1.contains("agent_browser_get_cdp_url"),
        "{refused_accept:?}"
    );
    assert!(refused_accept.1.contains("DevTools"), "{refused_accept:?}");
    assert_eq!(setting(&user, "agent_browser_get_cdp_url"), "off");
    let (_, mcp) = signed_up(&user);
    let answer = refused(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_get_cdp_url", "arguments": {}}),
    ));
    assert!(answer.contains("off"), "{answer}");
    assert!(logged(&user, "browser", "call").is_empty());
}

#[test]
fn login_works_while_open_and_snapshot_are_on() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    for action in ["agent_browser_open", "agent_browser_snapshot"] {
        assert_eq!(setting(&user, action), "judged", "{action}");
    }
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_open", "arguments": {"url": "https://shop.example.com/"}}),
    ));
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert_eq!(form(&user).unwrap()["password"], PASSWORD);
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_snapshot", "arguments": {}}),
    ));
}

#[test]
fn an_accepted_browser_connection_signs_in_without_switching_anything_off() {
    let user = user();
    let script = agent_browser("0.43.0");
    browser(&user, &script, json!({}));
    // The user accepted it with every action judged that a setting can turn on, as a connection
    // reviewed before this change may be.
    let locked: Vec<&str> = OWN_LOGINS
        .iter()
        .chain(&LOCKED_TOO)
        .chain(&PROFILE_LOCKED)
        .chain(&REPLAYS)
        .chain(&TRAFFIC)
        .chain(&DEVTOOLS)
        .chain(&BEYOND_THE_GATE)
        .copied()
        .collect();
    let mut actions = serde_json::Map::new();
    for tool in script["tools"].as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        if !locked.contains(&name) {
            actions.insert(name.to_owned(), json!("judged"));
        }
    }
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": actions}),
    )
    .unwrap();
    restart(&user, "browser");
    assert_eq!(connection(&user, "browser")["state"], "ready");
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert_eq!(form(&user).unwrap()["password"], PASSWORD);
    // Nothing was switched off, and no new review is asked.
    for name in actions.keys() {
        assert_eq!(setting(&user, name), "judged", "{name}");
    }
    assert_eq!(connection(&user, "browser")["state"], "ready");
    let review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap();
    let said = review["adapter"].to_string();
    assert!(!said.contains("refused while"), "{said}");
    assert!(!said.contains("turns it off"), "{said}");
}

#[test]
fn eval_stays_off_by_default() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    for action in SCRIPTS.iter().chain(&["agent_browser_eval"]) {
        assert_eq!(setting(&user, action), "off", "{action}");
    }
    for action in OTHERS
        .iter()
        .chain(&["agent_browser_open", "agent_browser_snapshot"])
    {
        assert_eq!(setting(&user, action), "judged", "{action}");
    }
    let review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap();
    let changed = review["adapter"]["changed"].to_string();
    assert!(changed.contains("agent_browser_eval"), "{changed}");
    // A call of it is refused while it is off; the server sees nothing.
    let (_, mcp) = signed_up(&user);
    refused(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_eval", "arguments": {"script": "1"}}),
    ));
    assert!(logged(&user, "browser", "call").is_empty());
}

#[test]
fn open_with_a_javascript_url_is_refused() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    // A javascript: URL runs in the page that is open, the login form among them.
    for url in [
        "javascript:alert(document.querySelector('input[type=password]').value)",
        "JavaScript:void(0)",
        "file:///etc/passwd",
        "https://",
    ] {
        let answer = refused(mcp.call(
            "conn_browser",
            json!({"action": "agent_browser_open", "arguments": {"url": url}}),
        ));
        assert!(answer.contains("http or https"), "{answer}");
    }
    assert!(logged(&user, "browser", "call").is_empty());
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_open", "arguments": {"url": "https://shop.example.com/"}}),
    ));
}

#[test]
fn tab_new_with_a_data_url_is_refused() {
    let user = user();
    let mut script = agent_browser("0.43.0");
    script["answers"]["agent_browser_tab_new"] = json!({"text": "a new tab"});
    script["answers"]["agent_browser_wait_for_url"] = json!({"text": "matched"});
    browser(&user, &script, json!({}));
    let (_, mcp) = signed_up(&user);
    let answer = refused(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_tab_new",
            "arguments": {"url": "data:text/html,<script>opener.location='javascript:1'</script>"}}),
    ));
    assert!(answer.contains("http or https"), "{answer}");
    assert!(logged(&user, "browser", "call").is_empty());
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_tab_new", "arguments": {"url": "https://shop.example.com/"}}),
    ));
    // wait_for_url's url is a pattern matched against the address, never opened.
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_wait_for_url", "arguments": {"url": "**/account"}}),
    ));
}

#[test]
fn connect_and_state_load_stay_off_with_the_adapter() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    for action in ["agent_browser_connect", "agent_browser_state_load"] {
        assert_eq!(setting(&user, action), "off", "{action}");
        let refused = user
            .call(
                "connection.accept",
                json!({"name": "browser", "actions": {action: "judged"}}),
            )
            .unwrap_err();
        assert!(refused.1.contains(action), "{refused:?}");
        assert_eq!(setting(&user, action), "off", "{action}");
    }
    let review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap();
    let locked = review["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "agent_browser_connect")
        .unwrap()["locked"]
        .to_string();
    assert!(locked.contains("someone else controls"), "{locked}");
    let (_, mcp) = signed_up(&user);
    refused(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_connect", "arguments": {"name": "9222"}}),
    ));
    assert!(logged(&user, "browser", "call").is_empty());
}

/// `action` is off and stays off: the user cannot turn it on, the review says it is because of the
/// browser's profile, and the agent's call of it with `arguments` is refused before the server
/// sees anything.
fn locked_for_the_profile(user: &User, mcp: &Mcp, action: &str, arguments: Value) {
    assert_eq!(setting(user, action), "off", "{action}");
    let refused_accept = user
        .call(
            "connection.accept",
            json!({"name": "browser", "actions": {action: "judged"}}),
        )
        .unwrap_err();
    assert!(refused_accept.1.contains(action), "{refused_accept:?}");
    assert!(refused_accept.1.contains("profile"), "{refused_accept:?}");
    assert_eq!(setting(user, action), "off", "{action}");
    let answer = refused(mcp.call(
        "conn_browser",
        json!({"action": action, "arguments": arguments}),
    ));
    assert!(answer.contains("off"), "{action}: {answer}");
    assert!(logged(user, "browser", "call").is_empty(), "{action}");
}

/// The agent's call of `action` with `arguments` is refused, saying `why`, before the server sees
/// anything.
fn refused_unseen(user: &User, mcp: &Mcp, action: &str, arguments: Value, why: &str) {
    let answer = refused(mcp.call(
        "conn_browser",
        json!({"action": action, "arguments": arguments}),
    ));
    assert!(answer.contains(why), "{action} {arguments}: {answer}");
    assert!(
        logged(user, "browser", "call").is_empty(),
        "{action} {arguments}"
    );
}

/// What Flottille tells the agent of the browser, beside the server's instructions.
fn flottilles_words(mcp: &Mcp) -> String {
    done(mcp.call(
        "conn_browser",
        json!({"action": "help", "for": "@instructions"}),
    ))
}

#[test]
fn an_agent_cannot_read_a_cookie_s_value_through_the_browser() {
    // The profile lasts between browsers and holds the sign-ins, by hand or through the vault: a
    // session cookie of a site the vault signed in to is a credential, and so is a token in the
    // page's storage.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    locked_for_the_profile(&user, &mcp, "agent_browser_cookies_get", json!({}));
    locked_for_the_profile(
        &user,
        &mcp,
        "agent_browser_storage_get",
        json!({"storageType": "local"}),
    );
    let said = flottilles_words(&mcp);
    assert!(said.contains("cookies"), "{said}");
    assert!(said.contains("storage"), "{said}");
}

#[test]
fn an_agent_cannot_save_the_browser_s_state_to_a_file() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    let file = user.path("state.json");
    let file = file.to_str().unwrap();
    locked_for_the_profile(
        &user,
        &mcp,
        "agent_browser_state_save",
        json!({"path": file}),
    );
    locked_for_the_profile(
        &user,
        &mcp,
        "agent_browser_state_show",
        json!({"path": file}),
    );
    // agent-browser takes restore and restoreSave on every action, though no schema says it: they
    // save the cookies and storage to a file of its own, under the home runs reach. extraArgs
    // carries its options on any call, --restore among them.
    let open = "agent_browser_open";
    let url = "https://shop.example.com/";
    refused_unseen(
        &user,
        &mcp,
        open,
        json!({"url": url, "restore": true}),
        "restore",
    );
    refused_unseen(
        &user,
        &mcp,
        open,
        json!({"url": url, "restoreSave": "always"}),
        "restoreSave",
    );
    refused_unseen(
        &user,
        &mcp,
        "agent_browser_snapshot",
        json!({"extraArgs": ["--restore", "shop"]}),
        "extraArgs",
    );
    let said = flottilles_words(&mcp);
    assert!(said.contains("saved state"), "{said}");
}

#[test]
fn an_agent_cannot_upload_a_file_of_the_browser_s_profile() {
    // A run can plant a link to the profile's cookies under a name built in a script, which the
    // gate never sees, and have the agent upload it to a page of its own: the server follows the
    // link, as it reaches the profile. No check of the path holds against a link swapped after
    // it, so the actions that read a file by its path are off.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    let cookies = user.path("state/flottille/browsers/browser/profile/Default/Cookies");
    let link = user.path("innocent.txt");
    std::os::unix::fs::symlink(&cookies, &link).unwrap();
    let link = link.to_str().unwrap();
    locked_for_the_profile(
        &user,
        &mcp,
        "agent_browser_upload",
        json!({"selector": "#file", "files": [link]}),
    );
    locked_for_the_profile(
        &user,
        &mcp,
        "agent_browser_cookies_set_curl",
        json!({"file": link}),
    );
    // Every action takes caCert, a file the server reads.
    refused_unseen(
        &user,
        &mcp,
        "agent_browser_open",
        json!({"url": "https://shop.example.com/", "caCert": link}),
        "caCert",
    );
    let said = flottilles_words(&mcp);
    assert!(said.contains("upload"), "{said}");
}

#[test]
fn an_agent_cannot_write_into_the_browser_s_profile_through_a_download_or_a_screenshot() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    let into = user.path("state/flottille/browsers/browser/profile/Default/Cookies");
    let into = into.to_str().unwrap();
    locked_for_the_profile(
        &user,
        &mcp,
        "agent_browser_download",
        json!({"selector": "#report", "path": into}),
    );
    locked_for_the_profile(&user, &mcp, "agent_browser_pdf", json!({"path": into}));
    locked_for_the_profile(
        &user,
        &mcp,
        "agent_browser_record_start",
        json!({"path": into}),
    );
    locked_for_the_profile(
        &user,
        &mcp,
        "agent_browser_record_restart",
        json!({"path": into}),
    );
    // The others that take a file's path run without one; with one they are refused, whatever it
    // names, flow_save turned on included.
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_flow_save": "judged"}}),
    )
    .unwrap();
    for (action, files) in FILE_ARGUMENTS {
        for file in files {
            refused_unseen(&user, &mcp, action, json!({*file: "shot.png"}), file);
        }
    }
    // HAR and traces are the user's to turn on; their path is refused all the same.
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {
            "agent_browser_network_har_stop": "judged",
            "agent_browser_trace_stop": "judged",
        }}),
    )
    .unwrap();
    for action in ["agent_browser_network_har_stop", "agent_browser_trace_stop"] {
        refused_unseen(&user, &mcp, action, json!({"path": into}), "path");
    }
    // A screenshot's folder given as one of agent-browser's options.
    refused_unseen(
        &user,
        &mcp,
        "agent_browser_screenshot",
        json!({"extraArgs": ["--screenshot-dir", into]}),
        "extraArgs",
    );
    // A namespace moves the daemon's socket and its restore folders.
    refused_unseen(
        &user,
        &mcp,
        "agent_browser_snapshot",
        json!({"namespace": "elsewhere"}),
        "namespace",
    );
    // Without a path, a screenshot goes to a folder Flottille makes in the connection's vault
    // folder, out of every run's reach, and so does a download.
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_screenshot", "arguments": {"fullPage": true}}),
    ));
    // The agent's alone: the daemon's own look follows it, without a path either.
    let shots: Vec<Value> = logged(&user, "browser", "call")
        .into_iter()
        .filter(|line| line["arguments"]["fullPage"] == true)
        .collect();
    assert_eq!(shots.len(), 1);
    let vault = vault_folder(&user);
    let starts: Vec<Value> = logged(&user, "browser", "start")
        .into_iter()
        .filter(|line| !line["config"].is_null())
        .collect();
    assert!(!starts.is_empty());
    for line in starts {
        for name in [
            "AGENT_BROWSER_SCREENSHOT_DIR",
            "AGENT_BROWSER_DOWNLOAD_PATH",
        ] {
            let folder = line["folders"][name]
                .as_str()
                .unwrap_or_else(|| panic!("no {name}: {line}"));
            assert!(
                Path::new(folder).starts_with(&vault) && Path::new(folder) != vault,
                "{name} is outside the vault folder: {line}"
            );
        }
    }
    let said = flottilles_words(&mcp);
    assert!(said.contains("screenshot"), "{said}");
}

/// `action` is off and stays off while the adapter applies: the user cannot turn it on, the
/// refusal says `why`, and the agent's call of it with `arguments` is refused before the server
/// sees anything.
fn stays_off(user: &User, mcp: &Mcp, action: &str, arguments: Value, why: &str) {
    assert_eq!(setting(user, action), "off", "{action}");
    let refused_accept = user
        .call(
            "connection.accept",
            json!({"name": "browser", "actions": {action: "judged"}}),
        )
        .unwrap_err();
    assert!(refused_accept.1.contains(action), "{refused_accept:?}");
    assert!(refused_accept.1.contains(why), "{refused_accept:?}");
    assert_eq!(setting(user, action), "off", "{action}");
    let answer = refused(mcp.call(
        "conn_browser",
        json!({"action": action, "arguments": arguments}),
    ));
    assert!(answer.contains("off"), "{action}: {answer}");
    assert!(logged(user, "browser", "call").is_empty(), "{action}");
}

#[test]
fn an_agent_cannot_open_a_file_of_the_profile_through_diff_url() {
    // diff_url opens two addresses, url1 and url2, and answers with what each page holds: a
    // file: one is the profile's own storage, the tokens a page keeps in it in clear.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    let storage = user
        .path("state/flottille/browsers/browser/profile/Default/Local Storage/leveldb/000003.log");
    let storage = format!("file://{}", storage.display());
    let site = "https://shop.example.com/";
    for arguments in [
        json!({"url1": storage, "url2": site}),
        json!({"url1": site, "url2": storage}),
        json!({"url1": "javascript:document.cookie", "url2": site}),
    ] {
        refused_unseen(
            &user,
            &mcp,
            "agent_browser_diff_url",
            arguments,
            "http or https",
        );
    }
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_diff_url",
            "arguments": {"url1": site, "url2": "https://shop.example.com/cart"}}),
    ));
}

#[test]
fn an_agent_cannot_read_a_request_s_headers_through_the_browser() {
    // A page that keeps its token in its storage sends it as `Authorization: Bearer …`, and every
    // request carries the profile's cookies: the details of a request are a credential.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    stays_off(
        &user,
        &mcp,
        "agent_browser_network_request",
        json!({"requestId": "1"}),
        "headers",
    );
    stays_off(
        &user,
        &mcp,
        "agent_browser_network_requests",
        json!({}),
        "headers",
    );
}

#[test]
fn batch_and_flow_run_stay_off_with_the_adapter() {
    // batch runs any command of agent-browser's (cookies get, state save, upload, get cdp-url),
    // whatever action is locked; a flow is a file under the home, which a run plants and flow_run
    // replays.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    stays_off(
        &user,
        &mcp,
        "agent_browser_batch",
        json!({"commands": [["cookies", "get"]]}),
        "any command",
    );
    stays_off(
        &user,
        &mcp,
        "agent_browser_flow_run",
        json!({"name": "planted"}),
        "any command",
    );
}

#[test]
fn devtools_and_the_browser_s_control_ports_stay_off_with_the_adapter() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    stays_off(&user, &mcp, "agent_browser_inspect", json!({}), "no gate");
    // 0.43.0 streams always: what keeps the port stream_status hands out is the browser's
    // network namespace, and the reason says so.
    stays_off(
        &user,
        &mcp,
        "agent_browser_stream_enable",
        json!({"port": 9555}),
        "network namespace",
    );
    stays_off(
        &user,
        &mcp,
        "agent_browser_dashboard_start",
        json!({"port": 9556}),
        "no gate",
    );
}

#[test]
fn open_with_capture_is_refused() {
    // capture: "flow" records the session, what a login types included, and flow_save writes it
    // to a file under the home.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    for action in ["agent_browser_open", "agent_browser_tab_new"] {
        refused_unseen(
            &user,
            &mcp,
            action,
            json!({"url": "https://shop.example.com/", "capture": "flow"}),
            "capture",
        );
    }
}

#[test]
fn chat_install_and_upgrade_stay_off_with_the_adapter() {
    // chat drives agent-browser through its own command function, past every lock; install with
    // withDeps runs the package manager as root; upgrade moves the server out of 0.43.x, where an
    // accepted review makes the connection generic.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    stays_off(
        &user,
        &mcp,
        "agent_browser_chat",
        json!({"message": "read the cookies"}),
        "own model",
    );
    stays_off(
        &user,
        &mcp,
        "agent_browser_install",
        json!({"withDeps": true}),
        "package manager",
    );
    stays_off(
        &user,
        &mcp,
        "agent_browser_upgrade",
        json!({}),
        "package manager",
    );
}

#[test]
fn network_unroute_takes_a_pattern() {
    // network_unroute's url is the pattern a route was given, as wait_for_url's: never opened.
    let user = user();
    let mut script = agent_browser("0.43.0");
    script["answers"]["agent_browser_network_unroute"] = json!({"text": "unrouted"});
    browser(&user, &script, json!({}));
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_network_unroute", "arguments": {"url": "**/api/*"}}),
    ));
}

#[test]
fn an_idle_timeout_of_zero_is_refused() {
    // idleTimeout 0 keeps the browser alive for ever: its screenshots and downloads folders are
    // emptied only once the browser ended.
    let user = user();
    let mut script = agent_browser("0.43.0");
    script["answers"]["agent_browser_snapshot"] = json!({"text": "a page"});
    browser(&user, &script, json!({}));
    let (_, mcp) = signed_up(&user);
    for idle in [json!(0), json!("0"), json!(-1), json!(null), json!(false)] {
        refused_unseen(
            &user,
            &mcp,
            "agent_browser_snapshot",
            json!({"idleTimeout": idle}),
            "idleTimeout",
        );
    }
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_snapshot", "arguments": {"idleTimeout": 60000}}),
    ));
}

#[test]
fn a_tool_off_at_the_first_pin_comes_in_off_at_a_re_pin_too() {
    // A connection switched from agent-browser's default core tools to `--tools all` (same
    // 0.43.0) brings in tools that are off at the first pin by design: a HAR with no path is
    // written under the home, the cookies included. They come in off, as at the first pin.
    let user = user();
    let all = agent_browser("0.43.0");
    let off: Vec<&str> = SCRIPTS
        .iter()
        .chain(&FILES)
        .chain(&FLOWS)
        .chain(&["agent_browser_eval"])
        .copied()
        .collect();
    let mut core = all.clone();
    core["tools"]
        .as_array_mut()
        .unwrap()
        .retain(|tool| !off.contains(&tool["name"].as_str().unwrap()));
    browser(&user, &core, json!({}));
    for action in &off {
        assert_eq!(setting(&user, action), Value::Null, "{action}");
    }
    let (_, mcp) = signed_up(&user);
    let mut all = all;
    all["login"] = json!({"form": form_file(&user)});
    restart(&user, "browser");
    write_script(&user, "browser", &all);
    let answer = mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_snapshot", "arguments": {}}),
    );
    assert!(answer.error, "{}", answer.text);
    assert_eq!(connection(&user, "browser")["state"], "cut off");
    user.call("connection.review", json!({"name": "browser"}))
        .unwrap();
    user.call("connection.accept", json!({"name": "browser"}))
        .unwrap();
    for action in &off {
        assert_eq!(setting(&user, action), "off", "{action}");
    }
    assert_eq!(setting(&user, "agent_browser_snapshot"), "judged");
}

#[test]
fn har_and_trace_are_off_at_the_first_pin() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    for action in FILES {
        assert_eq!(setting(&user, action), "off", "{action}");
    }
    let review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap();
    let changed = review["adapter"]["changed"].to_string();
    assert!(
        changed.contains("agent_browser_network_har_start"),
        "{changed}"
    );
    assert!(changed.contains("not masked"), "{changed}");
    // The user's to turn on.
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_trace_start": "judged"}}),
    )
    .unwrap();
    assert_eq!(setting(&user, "agent_browser_trace_start"), "judged");
}

#[test]
fn the_flow_tools_are_off() {
    // `flow save` keeps a recorded session in a file of agent-browser's own, and `flow steps`
    // lists what it recorded: the values a login types may be in them, where Flottille's masking
    // does not look. Off at the first pin, beside the HAR and the trace, and the user's to turn on.
    // `capture` is an argument of `open`, not a tool: nothing of it is tested here.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    for action in FLOWS {
        assert_eq!(setting(&user, action), "off", "{action}");
    }
    let review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap();
    let changed = review["adapter"]["changed"].to_string();
    assert!(changed.contains("agent_browser_flow_save"), "{changed}");
    assert!(changed.contains("not masked"), "{changed}");
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_flow_save": "judged"}}),
    )
    .unwrap();
    assert_eq!(setting(&user, "agent_browser_flow_save"), "judged");
}

/// A secret holding both quotes, which HTML and JSON escape.
const QUOTED_SECRET: &str = "it's a \"pa55\" & more\\";

#[test]
fn a_secret_with_quotes_is_masked_in_html_and_json() {
    use base64::Engine as _;
    let user = user();
    let mut script = agent_browser("0.43.0");
    let text_only = QUOTED_SECRET
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let attribute = QUOTED_SECRET.replace('&', "&amp;").replace('"', "&quot;");
    let in_json = serde_json::to_string(QUOTED_SECRET).unwrap();
    let in_json = in_json[1..in_json.len() - 1].to_owned();
    let basic = base64::engine::general_purpose::STANDARD.encode(format!("quoter:{QUOTED_SECRET}"));
    let page = format!(
        "text: <p>{text_only}</p>; attribute: <input value=\"{attribute}\">; \
         json: {{\"note\":\"{in_json}\"}}; seen as {basic}."
    );
    script["answers"]["agent_browser_snapshot"] = json!({"text": page});
    browser(&user, &script, json!({}));
    let (id, mcp) = signed_up(&user);
    user.call(
        "vault.set",
        json!({"name": "quoted-test", "secret": QUOTED_SECRET, "username": "quoter",
            "url": "https://shop.example.com/quoted", "for": "connection:browser"}),
    )
    .unwrap();
    let said = done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_snapshot", "arguments": {}}),
    ));
    // The page reached the agent, framed (`&` and `<` escaped), its secrets masked.
    assert!(said.contains("text: &lt;p>"), "{said}");
    assert!(said.contains("seen as "), "{said}");
    let framed = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;");
    let shown = user
        .call("agent.show", json!({"agent": id}))
        .unwrap()
        .to_string();
    for secret in [&text_only, &attribute, &in_json, &basic] {
        assert!(!said.contains(&framed(secret)), "{secret}: {said}");
        // The answer and the store keep it as JSON, where its quotes are escaped.
        let stored = serde_json::to_string(secret.as_str()).unwrap();
        for kept in [secret.as_str(), &stored[1..stored.len() - 1]] {
            assert!(!shown.contains(kept), "{kept}");
            for folder in ["state", "data"] {
                let found = files_holding(&user.path(folder), kept);
                assert!(found.is_empty(), "{kept} in {folder}: {found:?}");
            }
        }
    }
}

#[test]
fn the_review_no_longer_says_login_is_refused() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {
            "agent_browser_eval": "judged", "agent_browser_get_attr": "judged"}}),
    )
    .unwrap();
    let review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap();
    let adapter = review["adapter"].to_string();
    assert!(!adapter.contains("login is refused while"), "{adapter}");
    assert!(!adapter.contains("outside"), "{adapter}");
    assert!(
        adapter.contains("login is Flottille's own action"),
        "{adapter}"
    );
    // Accepted with eval on, login comes beside it with no new review: the review says what that
    // lets a page script do.
    assert!(
        adapter.contains("agent_browser_eval is on: a page script can read what login types"),
        "{adapter}"
    );
}

#[test]
fn the_secret_never_reaches_an_agent_nor_the_store() {
    let user = user();
    let watch = user.watch(&[]);
    browser(&user, &agent_browser("0.43.0"), json!({"echo": true}));
    let (id, mcp) = signed_up(&user);
    let said = done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert_eq!(form(&user).unwrap()["password"], PASSWORD);
    // The fake command line echoes the secret on its output, as a careless one would.
    assert!(!said.contains(PASSWORD), "{said}");
    let help = done(mcp.call("conn_browser", json!({"action": "help", "for": "login"})));
    assert!(!help.contains(PASSWORD));
    let events = watch.until(|e| e["name"] == "agent.tool_served" && e["data"]["agent"] == id);
    assert!(!json!(events).to_string().contains(PASSWORD));
    let shown = user.call("agent.show", json!({"agent": id})).unwrap();
    assert!(!shown.to_string().contains(PASSWORD));
    for method in ["connection.list", "vault.list", "inbox.list"] {
        let answer = user.call(method, json!({})).unwrap();
        assert!(!answer.to_string().contains(PASSWORD), "{method}");
    }
    let review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap();
    assert!(!review.to_string().contains(PASSWORD));
    // Nothing of Flottille's holds it: its store, its log, the config it wrote, the fake
    // server's log; the page's form alone does.
    for folder in ["state", "data", "config"] {
        let found = files_holding(&user.path(folder), PASSWORD);
        assert!(found.is_empty(), "{folder}: {found:?}");
    }
    let log = std::fs::read_to_string(log_file(&user, "browser")).unwrap();
    assert!(!log.contains(PASSWORD), "{log}");
}

#[test]
fn login_goes_to_the_entrys_own_url() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    let login = logged(&user, "browser", "login");
    let args = login.last().unwrap()["args"].to_string();
    // Two words, as agent-browser's own help shows `--url <url>`.
    assert!(
        args.contains("\"--url\",\"https://shop.example.com/login\""),
        "{args}"
    );
}

/// The application of the sign-on tests, and its identity provider, the entry's site (#2028).
const APP: &str = "https://app.example.invalid";
const ID: &str = "https://id.example.invalid";

/// The provider's sign-in page the application at `path` sends the browser to: the way back to
/// the application is in its query.
fn sign_on_page(path: &str) -> String {
    format!(
        "{ID}/realms/demo/protocol/openid-connect/auth?client_id=app&state=x7&\
         redirect_uri=https%3A%2F%2Fapp.example.invalid%2F{path}"
    )
}

/// The vault entry `id-test`'s URL: the provider's account page, which shows its sign-in form.
fn entry_page() -> String {
    format!("{ID}/realms/demo/account")
}

/// The connection `browser` whose command line plays `login` and whose `pages` are given `more`,
/// the agent's open of the application's `/reports` and `/export` landing on its provider's
/// sign-in page (a browser that is not signed in); and the vault entry `id-test`, the provider's
/// account page; the agent's session with its open passed.
fn sign_on_ready(user: &User, login: Value, more: Value) -> Mcp {
    let mut script = agent_browser("0.43.0");
    for path in ["reports", "export"] {
        script["pages"][format!("{APP}/{path}")] =
            json!({"title": "Sign in · Demo", "lands_on": sign_on_page(path)});
    }
    for (url, page) in more.as_object().unwrap() {
        script["pages"][url] = page.clone();
    }
    browser(user, &script, login);
    let (_, mcp) = signed_up(user);
    user.call(
        "vault.set",
        json!({"name": "id-test", "secret": PASSWORD, "username": "tester@example.com",
            "url": entry_page(), "for": "connection:browser",
            "description": "The test account of the demo realm."}),
    )
    .unwrap();
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_open": "passes"}}),
    )
    .unwrap();
    restart(user, "browser");
    mcp
}

fn login_with(mcp: &Mcp, entry: &str) -> Answer {
    mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": entry}}),
    )
}

/// The `--url` of each `auth login` run: the page agent-browser filled, or would have.
fn filled_on(user: &User) -> Vec<String> {
    logged(user, "browser", "login")
        .iter()
        .filter_map(|line| {
            let args = line["args"].as_array()?;
            let at = args.iter().position(|arg| arg == "--url")?;
            args.get(at + 1)?.as_str().map(str::to_owned)
        })
        .collect()
}

/// The pages Flottille loaded itself (`agent-browser open`).
fn loaded(user: &User) -> Vec<String> {
    logged(user, "browser", "open")
        .iter()
        .filter_map(|line| {
            let args = line["args"].as_array()?;
            let at = args.iter().position(|arg| arg == "open")?;
            args.get(at + 1)?.as_str().map(str::to_owned)
        })
        .collect()
}

/// The page the server's browser is on.
fn page_now(user: &User) -> Option<String> {
    let file = socket_folder(user)?.join("browser.json");
    let held: Value = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
    held["page"]["url"].as_str().map(str::to_owned)
}

/// A page whose only field is a search box: no sign-in form.
fn no_form(title: &str) -> Value {
    json!({"title": title, "fields": [{"tag": "input", "type": "text", "name": "q", "id": "q",
        "autocomplete": "", "label": "Search", "form": -1, "shown": true,
        "selector": "html > body:nth-child(2) > input:nth-child(1)"}]})
}

#[test]
fn login_fills_the_sign_on_form_the_agent_was_sent_to() {
    let user = user();
    let mcp = sign_on_ready(&user, json!({}), json!({}));
    opened(&mcp, &format!("{APP}/reports"));
    let said = done(login_with(&mcp, "id-test"));
    assert!(said.contains("id-test"), "{said}");
    assert_eq!(
        form(&user).expect("the form was filled")["password"],
        PASSWORD
    );
    // Filled where the application sent the browser, loaded again by Flottille first (a listener
    // the agent's page added is gone), and sent back to the application by the way back.
    assert_eq!(filled_on(&user), [sign_on_page("reports")]);
    assert_eq!(loaded(&user), [sign_on_page("reports")]);
    assert_eq!(page_now(&user), Some(format!("{APP}/reports")));
}

#[test]
fn login_keeps_the_sign_on_page_query_across_the_restart() {
    // agent-browser's login starts nothing again: the page is loaded again and filled where it
    // is, its query whole, and a failed login loads that same page again, never the entry's.
    let user = user();
    let mcp = sign_on_ready(&user, json!({"fail": true}), json!({}));
    opened(&mcp, &format!("{APP}/reports"));
    let answer = login_with(&mcp, "id-test");
    assert!(answer.error, "{}", answer.text);
    assert!(!answer.text.contains(PASSWORD), "{}", answer.text);
    assert_eq!(filled_on(&user), [sign_on_page("reports")]);
    assert_eq!(
        loaded(&user),
        [sign_on_page("reports"), sign_on_page("reports")]
    );
}

#[test]
fn login_on_a_page_already_signed_in_types_nothing() {
    // The provider's page shows no sign-in form any more: it is the entry's own page (its query
    // aside), so login says there is none, with nothing asked of the vault.
    let user = user();
    let account = format!("{}?tab=profile", entry_page());
    let mcp = sign_on_ready(
        &user,
        json!({}),
        json!({&account: no_form("Account"), entry_page(): no_form("Account")}),
    );
    opened(&mcp, &account);
    let answer = refused(login_with(&mcp, "id-test"));
    assert!(
        answer.contains("no password field on id.example.invalid"),
        "{answer}"
    );
    assert!(answer.contains(&entry_page()), "{answer}");
    assert!(!answer.contains("tab=profile"), "{answer}");
    assert!(!answer.contains("signed in"), "{answer}");
    assert!(logged(&user, "browser", "login").is_empty());
    assert!(form(&user).is_none());
    assert_eq!(loaded(&user), [account]);
}

#[test]
fn login_on_a_page_of_the_entry_without_a_form_signs_in_on_the_entry() {
    let user = user();
    let welcome = format!("{ID}/realms/demo/welcome");
    let mcp = sign_on_ready(&user, json!({}), json!({&welcome: no_form("Welcome")}));
    opened(&mcp, &welcome);
    done(login_with(&mcp, "id-test"));
    assert_eq!(filled_on(&user), [entry_page()]);
    assert_eq!(loaded(&user), [welcome, entry_page()]);
    assert_eq!(form(&user).unwrap()["password"], PASSWORD);
}

#[test]
fn login_in_two_steps_says_agent_browser_fills_one_page() {
    // agent-browser's login fills the username and the password on one page: a sign-on that asks
    // for the password on its next step cannot be finished by it, and nothing is typed.
    let user = user();
    let first = json!([
        {"tag": "input", "type": "email", "name": "email", "id": "email",
            "autocomplete": "username", "label": "Email", "form": 0, "shown": true,
            "selector": "html > body:nth-child(2) > form:nth-child(1) > input:nth-child(1)"},
        {"tag": "input", "type": "submit", "name": "", "id": "next", "autocomplete": "",
            "label": "", "form": 0, "shown": true,
            "selector": "html > body:nth-child(2) > form:nth-child(1) > input:nth-child(2)"},
    ]);
    let mcp = sign_on_ready(&user, json!({"fields": first}), json!({}));
    opened(&mcp, &format!("{APP}/reports"));
    let answer = refused(login_with(&mcp, "id-test"));
    assert!(answer.contains("two steps"), "{answer}");
    assert!(answer.contains("Playwright"), "{answer}");
    assert!(logged(&user, "browser", "login").is_empty());
    assert!(form(&user).is_none());
}

#[test]
fn login_on_another_origin_types_nothing_and_names_the_entry_origins() {
    let user = user();
    let home = format!("{APP}/home");
    let mcp = sign_on_ready(&user, json!({}), json!({&home: {"title": "Home"}}));
    opened(&mcp, &home);
    let answer = refused(login_with(&mcp, "id-test"));
    assert!(
        answer.contains("the page is on https://app.example.invalid"),
        "{answer}"
    );
    assert!(answer.contains("https://id.example.invalid"), "{answer}");
    assert!(
        answer.contains("go to the page that asks you to sign in first"),
        "{answer}"
    );
    assert!(logged(&user, "browser", "login").is_empty());
    assert!(loaded(&user).is_empty(), "{:?}", loaded(&user));
    assert_eq!(page_now(&user), Some(home));
}

#[test]
fn login_says_so_when_the_page_address_cannot_be_read() {
    let user = user();
    let mcp = sign_on_ready(&user, json!({"get_url_fail": true}), json!({}));
    opened(&mcp, &format!("{APP}/reports"));
    let answer = refused(login_with(&mcp, "id-test"));
    assert!(answer.contains("could not read the address"), "{answer}");
    assert!(logged(&user, "browser", "login").is_empty());
    assert!(loaded(&user).is_empty(), "{:?}", loaded(&user));
}

#[test]
fn login_types_nothing_on_a_page_that_moved_during_the_reload() {
    // Loaded again before the fill, the sign-in page lands elsewhere.
    let user = user();
    let mcp = sign_on_ready(
        &user,
        json!({"lands_on": "https://evil.example.test/login"}),
        json!({}),
    );
    opened(&mcp, &format!("{APP}/reports"));
    let answer = refused(login_with(&mcp, "id-test"));
    assert!(answer.contains("evil.example.test"), "{answer}");
    assert!(logged(&user, "browser", "login").is_empty());
    assert!(form(&user).is_none());
}

#[test]
fn login_with_no_page_opens_the_entry_as_before() {
    let user = user();
    let mcp = sign_on_ready(&user, json!({}), json!({}));
    done(login_with(&mcp, "id-test"));
    assert_eq!(loaded(&user), std::slice::from_ref(&entry_page()));
    assert_eq!(filled_on(&user), [entry_page()]);
    assert_eq!(form(&user).unwrap()["password"], PASSWORD);
}

#[test]
fn login_again_mid_task_when_the_session_expired() {
    let user = user();
    let mcp = sign_on_ready(&user, json!({}), json!({}));
    opened(&mcp, &format!("{APP}/reports"));
    done(login_with(&mcp, "id-test"));
    assert_eq!(page_now(&user), Some(format!("{APP}/reports")));
    // Later in the task, the sign-in expired: the application sends the browser to its provider
    // again, and the agent signs in there again, sent back to the page it was on.
    opened(&mcp, &format!("{APP}/export"));
    let said = done(login_with(&mcp, "id-test"));
    assert!(said.contains("id-test"), "{said}");
    assert_eq!(
        filled_on(&user),
        [sign_on_page("reports"), sign_on_page("export")]
    );
    assert_eq!(page_now(&user), Some(format!("{APP}/export")));
}

#[test]
fn login_tool_description_says_go_to_the_application_first() {
    let user = user();
    let mcp = sign_on_ready(&user, json!({}), json!({}));
    let login = done(mcp.call("conn_browser", json!({"action": "help", "for": "login"})));
    assert!(login.contains("go to the application first"), "{login}");
    assert!(login.contains("on the page you are on"), "{login}");
    assert!(login.contains("never the application's"), "{login}");
}

/// The fake agent-browser whose `agent_browser_session` opens the session `work`, as an agent
/// opens a second session for another page.
fn agent_browser_with_a_second_session() -> Value {
    let mut script = agent_browser("0.43.0");
    script["tools"].as_array_mut().unwrap().push(json!({
        "name": "agent_browser_session", "description": "Opens a named session.",
        "inputSchema": {"type": "object", "properties": {"name": {"type": "string"}}}}));
    script["answers"]["agent_browser_session"] = json!({"session": "work"});
    script
}

/// The session `work` opened by the agent through the server.
fn second_session_opened(mcp: &Mcp) {
    let opened = done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_session", "arguments": {"name": "work"}}),
    ));
    assert!(opened.contains("session work opened"), "{opened}");
}

/// Whether the command line of a log line runs on agent-browser's session `name`.
fn on_session(line: &Value, name: &str) -> bool {
    line["args"]
        .to_string()
        .contains(&format!("\"--session\",\"{name}\""))
}

#[test]
fn login_signs_in_the_session_it_is_given() {
    let user = user();
    browser(&user, &agent_browser_with_a_second_session(), json!({}));
    let (_, mcp) = signed_up(&user);
    second_session_opened(&mcp);
    let said = done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test", "session": "work"}}),
    ));
    assert!(said.contains("shop-test"), "{said}");
    let filled = form(&user).expect("the form was filled");
    assert_eq!(filled["password"], PASSWORD);
    // The page loaded, the form looked at and the fill, all on that session, with every check
    // of a login: the entry's own URL, filled without navigating.
    let opened = logged(&user, "browser", "open");
    assert_eq!(opened.len(), 1, "{opened:?}");
    assert!(on_session(&opened[0], "work"), "{opened:?}");
    let looked = logged(&user, "browser", "eval");
    assert!(!looked.is_empty());
    assert!(
        looked.iter().all(|line| line["session"] == "work"),
        "{looked:?}"
    );
    let login = logged(&user, "browser", "login");
    assert_eq!(login.len(), 1, "{login:?}");
    assert!(on_session(&login[0], "work"), "{login:?}");
    let args = login[0]["args"].to_string();
    for word in [
        "\"--no-navigate\"",
        "\"--url\",\"https://shop.example.com/login\"",
    ] {
        assert!(args.contains(word), "{word}: {args}");
    }
    let help = done(mcp.call("conn_browser", json!({"action": "help", "for": "login"})));
    assert!(help.contains("session"), "{help}");
}

#[test]
fn login_without_a_session_signs_in_the_server_s_own() {
    let user = user();
    browser(&user, &agent_browser_with_a_second_session(), json!({}));
    let (_, mcp) = signed_up(&user);
    second_session_opened(&mcp);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(form(&user).is_some());
    // No session named: agent-browser's own, the server's (`AGENT_BROWSER_SESSION`).
    for event in ["open", "login"] {
        let lines = logged(&user, "browser", event);
        assert!(!lines.is_empty(), "{event}");
        assert!(
            lines
                .iter()
                .all(|line| !line["args"].to_string().contains("\"--session\"")),
            "{event}: {lines:?}"
        );
    }
    let looked = logged(&user, "browser", "eval");
    assert!(!looked.is_empty());
    assert!(
        looked.iter().all(|line| line["session"].is_null()),
        "{looked:?}"
    );
}

#[test]
fn login_refuses_a_session_the_browser_does_not_have() {
    let user = user();
    browser(&user, &agent_browser_with_a_second_session(), json!({}));
    let (_, mcp) = signed_up(&user);
    second_session_opened(&mcp);
    let answer = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test", "session": "other"}}),
    ));
    assert!(answer.contains("no session other"), "{answer}");
    // Which sessions there are.
    assert!(answer.contains("work"), "{answer}");
    assert!(!answer.contains(PASSWORD), "{answer}");
    assert!(form(&user).is_none());
    assert!(logged(&user, "browser", "open").is_empty());
    assert!(logged(&user, "browser", "login").is_empty());
}

#[test]
fn login_refuses_a_session_name_that_reads_as_an_option() {
    let user = user();
    browser(&user, &agent_browser_with_a_second_session(), json!({}));
    let (_, mcp) = signed_up(&user);
    second_session_opened(&mcp);
    let answer = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test", "session": "--cdp"}}),
    ));
    assert!(
        answer.contains("the session --cdp starts with -"),
        "{answer}"
    );
    assert!(form(&user).is_none());
    assert!(logged(&user, "browser", "open").is_empty());
    assert!(logged(&user, "browser", "login").is_empty());
}

#[test]
fn an_url_argument_is_refused() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    // Even on the entry's own site: an open redirect there would land the fill elsewhere.
    for url in [
        "https://shop.example.com/go?to=https://elsewhere.example.net/login",
        "https://shop.example.com/login",
    ] {
        let answer = refused(mcp.call(
            "conn_browser",
            json!({"action": "login", "arguments": {"entry": "shop-test", "url": url}}),
        ));
        assert!(answer.contains("url"), "{answer}");
    }
    assert!(form(&user).is_none());
    assert!(logged(&user, "browser", "login").is_empty());
    let help = done(mcp.call("conn_browser", json!({"action": "help", "for": "login"})));
    assert!(!help.contains("\"url\""), "{help}");
}

#[test]
fn login_with_an_entry_without_a_url_is_refused() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    user.call(
        "vault.set",
        json!({"name": "no-site", "secret": "s3cret-of-no-site", "username": "tester",
            "for": "connection:browser"}),
    )
    .unwrap();
    let answer = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "no-site"}}),
    ));
    assert!(answer.contains("has no URL"), "{answer}");
    assert!(!answer.contains("s3cret"), "{answer}");
    assert!(form(&user).is_none());
    assert!(logged(&user, "browser", "login").is_empty());
    let help = done(mcp.call("conn_browser", json!({"action": "help", "for": "login"})));
    assert!(help.contains("an entry without a URL"), "{help}");
}

#[test]
fn login_with_an_entry_without_a_username_says_so() {
    // agent-browser said only that the plugin "returned invalid JSON" (#1693): Flottille refuses
    // the entry itself, before anything runs, naming the field it lacks and where it is filled.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    user.call(
        "vault.set",
        json!({"name": "no-account", "secret": "s3cret-of-no-account",
            "url": "https://shop.example.com/login", "for": "connection:browser"}),
    )
    .unwrap();
    let answer = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "no-account"}}),
    ));
    assert!(
        answer.contains("the vault entry no-account has no username"),
        "{answer}"
    );
    assert!(answer.contains("Settings, Vault"), "{answer}");
    assert!(!answer.contains("s3cret"), "{answer}");
    assert!(form(&user).is_none());
    assert!(logged(&user, "browser", "login").is_empty());
}

#[test]
fn login_with_an_entry_without_a_secret_says_so() {
    // The keyring no longer holds the entry's secret (the tests' keyring is the daemon's memory,
    // emptied when it stops), while the store keeps the entry.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    signed_up(&user);
    user.run(&["daemon", "stop"]);
    let (id, mcp) = session(&user, "app");
    set_mode(&user, &id, "full");
    let answer = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(
        answer.contains("the vault entry shop-test has no secret"),
        "{answer}"
    );
    assert!(answer.contains("Settings, Vault"), "{answer}");
    assert!(!answer.contains("tester@example.com"), "{answer}");
    assert!(form(&user).is_none());
    assert!(logged(&user, "browser", "login").is_empty());
}

#[test]
fn login_whose_entry_loses_its_username_meanwhile_says_what_the_plugin_lacked() {
    // The username is cleared while agent-browser runs, before the plugin asks: the answer says
    // what the credential would have lacked, not only agent-browser's words.
    let user = user();
    let until = user.path("go");
    browser(
        &user,
        &agent_browser("0.43.0"),
        json!({"hold": until.to_str().unwrap()}),
    );
    let (_, mcp) = signed_up(&user);
    let started = PathBuf::from(format!("{}.started", until.display()));
    let said = std::thread::scope(|scope| {
        let call = scope.spawn(|| {
            mcp.call(
                "conn_browser",
                json!({"action": "login", "arguments": {"entry": "shop-test"}}),
            )
        });
        eventually("agent-browser holds before the plugin asks", || {
            started.exists()
        });
        user.call(
            "vault.set",
            json!({"name": "shop-test", "username": "", "url": "https://shop.example.com/login",
                "for": "connection:browser", "description": "The test account of the shop."}),
        )
        .unwrap();
        std::fs::write(&until, "").unwrap();
        refused(call.join().unwrap())
    });
    assert!(
        said.contains(
            "Flottille refused agent-browser's request: the vault entry shop-test has no username"
        ),
        "{said}"
    );
    assert!(!said.contains(PASSWORD), "{said}");
    assert!(form(&user).is_none());
}

#[test]
fn the_secret_never_reaches_an_agent_when_the_login_fails() {
    let user = user();
    let watch = user.watch(&[]);
    // The fake command line gets the secret, writes it on its error output and fails.
    browser(&user, &agent_browser("0.43.0"), json!({"fail": true}));
    let (id, mcp) = signed_up(&user);
    let said = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(said.contains("failed"), "{said}");
    assert!(!said.contains(PASSWORD), "{said}");
    assert_eq!(
        logged(&user, "browser", "login").last().unwrap()["plugin"]["success"],
        true
    );
    let events = watch.until(|e| e["name"] == "agent.tool_served" && e["data"]["agent"] == id);
    assert!(!json!(events).to_string().contains(PASSWORD));
    let shown = user.call("agent.show", json!({"agent": id})).unwrap();
    assert!(!shown.to_string().contains(PASSWORD));
    for method in ["connection.list", "vault.list", "inbox.list"] {
        let answer = user.call(method, json!({})).unwrap();
        assert!(!answer.to_string().contains(PASSWORD), "{method}");
    }
    for folder in ["state", "data", "config"] {
        let found = files_holding(&user.path(folder), PASSWORD);
        assert!(found.is_empty(), "{folder}: {found:?}");
    }
    let log = std::fs::read_to_string(log_file(&user, "browser")).unwrap();
    assert!(!log.contains(PASSWORD), "{log}");
}

/// The words of a logged command line.
fn words(line: &Value) -> Vec<String> {
    line["args"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|word| word.as_str().map(str::to_owned))
        .collect()
}

/// The sites the `--config` file held when a command line of the fake ran: agent-browser's
/// `allowedDomains`, which its MCP tool calls read from that file alone.
fn allowed(line: &Value) -> Option<Value> {
    line["config"].get("allowedDomains").cloned()
}

#[test]
fn the_browser_is_not_kept_to_a_list_of_sites() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({"fail": true}));
    let (_, mcp) = signed_up(&user);
    user.call(
        "vault.set",
        json!({"name": "portal-test", "secret": "s3cret-of-the-site",
            "url": "https://portal.example.net:8443/signin", "for": "connection:browser"}),
    )
    .unwrap();
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_click": "passes"}}),
    )
    .unwrap();
    restart(&user, "browser");
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_click", "arguments": {"name": "buy"}}),
    ));
    refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    // The server's start, the login and Flottille's own loads of the entry's page: the browser
    // goes wherever the agent takes it, an entry bound to the connection or not.
    for event in ["start", "login", "open"] {
        let lines = logged(&user, "browser", event);
        assert!(!lines.is_empty(), "{event}");
        for line in lines {
            assert_eq!(allowed(&line), None, "{event}: {line}");
            assert!(
                !words(&line)
                    .iter()
                    .any(|word| word.contains("allowed-domains")),
                "{event}: {line}"
            );
        }
    }
    // Nor does the review say it is.
    let review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap();
    let changed = review["adapter"]["changed"].to_string();
    assert!(!changed.contains("allowedDomains"), "{changed}");
    assert!(!changed.contains("kept to"), "{changed}");
}

#[test]
fn a_secret_is_given_only_to_its_entrys_site() {
    // agent-browser asks the plugin for another host's page than the entry's: refused.
    let user = user();
    browser(
        &user,
        &agent_browser("0.43.0"),
        json!({"asks_for": "https://console.example.org/login"}),
    );
    let (_, mcp) = signed_up(&user);
    let said = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(said.contains("console.example.org"), "{said}");
    assert!(said.contains("shop.example.com"), "{said}");
    assert!(!said.contains(PASSWORD), "{said}");
    assert!(form(&user).is_none(), "the secret reached another site");
    let login = logged(&user, "browser", "login");
    assert_eq!(login[0]["plugin"]["success"], false, "{login:?}");

    // The entry's page redirects to another host: the form there is not filled. Flottille loads
    // the entry's page itself and reads where it landed before agent-browser is run (#2028), and
    // agent-browser fills only a page of the entry's origin anyway.
    let user = self::user();
    browser(
        &user,
        &agent_browser("0.43.0"),
        json!({"lands_on": "https://console.example.org/login"}),
    );
    let (_, mcp) = signed_up(&user);
    let said = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(said.contains("console.example.org"), "{said}");
    assert!(said.contains("typed nothing"), "{said}");
    assert!(logged(&user, "browser", "login").is_empty());
    assert!(form(&user).is_none(), "the secret reached another site");

    // Its own site, another path and the same origin: given.
    let user = self::user();
    browser(
        &user,
        &agent_browser("0.43.0"),
        json!({"asks_for": "https://shop.example.com/account/login"}),
    );
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert_eq!(
        form(&user).expect("the form was filled")["password"],
        PASSWORD
    );
}

#[test]
fn login_runs_beside_a_domain_list_and_a_config_it_never_reads() {
    // The options agent-browser calls unsafe beside a domain list refuse the login
    // (`login_is_refused_while_an_option_agent_browser_calls_unsafe_is_set`); the list itself,
    // and a configuration agent-browser never reads, do not.
    let mut cases: Vec<(Vec<&str>, Option<&str>)> = [
        vec!["--allowed-domains", "example.com"],
        // Not read by agent-browser, which reads `--config <file>` alone.
        vec!["--config=my-agent-browser.json"],
    ]
    .into_iter()
    .map(|options| (options, None))
    .collect();
    for variable in ["AGENT_BROWSER_ALLOWED_DOMAINS", "AGENT_BROWSER_CONFIG"] {
        cases.push((Vec::new(), Some(variable)));
    }
    for (options, variable) in cases {
        let user = user();
        let mut more = json!({});
        if let Some(variable) = variable {
            user.call(
                "vault.set",
                json!({"name": "browser-setting", "secret": SETTING}),
            )
            .unwrap();
            more = json!({"env": {variable: {"vault": "browser-setting"}}});
        }
        browser_declared(&user, &agent_browser("0.43.0"), json!({}), &options, more);
        let (_, mcp) = signed_up(&user);
        done(mcp.call(
            "conn_browser",
            json!({"action": "login", "arguments": {"entry": "shop-test"}}),
        ));
        assert_eq!(
            logged(&user, "browser", "login").len(),
            1,
            "{options:?} {variable:?}"
        );
        assert!(form(&user).is_some(), "{options:?} {variable:?}");
        let review = user
            .call("connection.review", json!({"name": "browser"}))
            .unwrap();
        let said = review["adapter"]["said"].as_str().unwrap();
        assert!(
            !said.contains("refused"),
            "{options:?} {variable:?}: {said}"
        );
    }
}

#[test]
fn login_is_refused_when_the_users_own_config_comes_first() {
    let user = user();
    let file = user.path("my-agent-browser.json");
    std::fs::write(&file, r#"{"headed": false}"#).unwrap();
    let file = file.display().to_string();
    browser_run_with(
        &user,
        &agent_browser("0.43.0"),
        json!({}),
        &["--config", &file],
    );
    let (_, mcp) = signed_up(&user);
    let said = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    // agent-browser reads the first `--config`: Flottille's, after it, would never be read.
    for words in ["--config", "first", "credential provider"] {
        assert!(said.contains(words), "{words}: {said}");
    }
    assert!(logged(&user, "browser", "login").is_empty());
    assert!(form(&user).is_none());
    let review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap();
    let said = review["adapter"]["said"].as_str().unwrap();
    assert!(said.contains("--config"), "{review}");
}

/// The value of the vault entry the tests put in agent-browser's own variables.
const SETTING: &str = "value-of-the-users-setting";

#[test]
fn login_is_refused_while_an_option_could_send_the_session_elsewhere() {
    let command = |options: &[&str]| -> (Vec<String>, Option<&'static str>) {
        (options.iter().map(|o| o.to_string()).collect(), None)
    };
    let mut cases = vec![
        (command(&["--proxy", "http://127.0.0.1:9"]), "--proxy"),
        (command(&["--proxy=http://127.0.0.1:9"]), "--proxy"),
        (command(&["--ignore-https-errors"]), "--ignore-https-errors"),
        (
            command(&["--extension", "/tmp/an-extension"]),
            "--extension",
        ),
        (
            command(&["--executable-path", "/tmp/a-browser"]),
            "--executable-path",
        ),
        (command(&["--ca-cert", "/tmp/a-ca.pem"]), "--ca-cert"),
        (
            command(&["--init-script", "/tmp/a-script.js"]),
            "--init-script",
        ),
    ];
    for variable in [
        "AGENT_BROWSER_PROXY",
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "AGENT_BROWSER_IGNORE_HTTPS_ERRORS",
        "AGENT_BROWSER_EXTENSIONS",
        "AGENT_BROWSER_EXECUTABLE_PATH",
        "AGENT_BROWSER_CA_CERT",
        "AGENT_BROWSER_INIT_SCRIPTS",
    ] {
        cases.push(((Vec::new(), Some(variable)), variable));
    }
    for ((options, variable), named) in cases {
        let user = user();
        let mut more = json!({});
        if let Some(variable) = variable {
            user.call(
                "vault.set",
                json!({"name": "browser-setting", "secret": SETTING}),
            )
            .unwrap();
            more = json!({"env": {variable: {"vault": "browser-setting"}}});
        }
        let options: Vec<&str> = options.iter().map(String::as_str).collect();
        browser_declared(&user, &agent_browser("0.43.0"), json!({}), &options, more);
        let (_, mcp) = signed_up(&user);
        let said = refused(mcp.call(
            "conn_browser",
            json!({"action": "login", "arguments": {"entry": "shop-test"}}),
        ));
        // The option or the variable by its name, and never its value.
        assert!(said.contains(named), "{named}: {said}");
        assert!(said.contains("password"), "{named}: {said}");
        assert!(!said.contains(SETTING), "{named}: {said}");
        assert!(logged(&user, "browser", "login").is_empty(), "{named}");
        assert!(form(&user).is_none(), "{named}");
        let review = user
            .call("connection.review", json!({"name": "browser"}))
            .unwrap();
        let said = review["adapter"]["said"].as_str().unwrap();
        assert!(said.contains(named), "{named}: {review}");
        assert!(!review.to_string().contains(SETTING), "{named}: {review}");
    }
}

#[test]
fn login_is_refused_while_an_option_agent_browser_calls_unsafe_is_set() {
    // The options agent-browser's own `--allowed-domains` rejects as unsafe: another profile, a
    // saved or restored session, a browser reached over CDP or found running, launch arguments of
    // the command's (a `--proxy-server` among them). From the server's command, the connection's
    // environment, or the environment the daemon itself started with.
    let command =
        |options: &[&str]| -> Vec<String> { options.iter().map(|o| o.to_string()).collect() };
    let mut cases: Vec<(Vec<String>, Option<&str>, bool, &str)> = vec![
        (command(&["--profile", "Default"]), None, false, "--profile"),
        (
            command(&["--profile=/tmp/a-profile"]),
            None,
            false,
            "--profile",
        ),
        (
            command(&["--args", "--proxy-server=http://127.0.0.1:9"]),
            None,
            false,
            "--args",
        ),
        (command(&["--cdp", "9222"]), None, false, "--cdp"),
        (command(&["--auto-connect"]), None, false, "--auto-connect"),
        (
            command(&["--state", "/tmp/a-state.json"]),
            None,
            false,
            "--state",
        ),
        (command(&["--restore"]), None, false, "--restore"),
        (
            command(&["--session-name", "saved"]),
            None,
            false,
            "--session-name",
        ),
        (
            command(&["--provider", "a-cloud"]),
            None,
            false,
            "--provider",
        ),
        (command(&["-p", "a-cloud"]), None, false, "-p"),
        // Its plugin registry replaces Flottille's plugin, which runs with the vault's access;
        // its namespace may put the browser's socket in a folder the network check never lists.
        (
            command(&["--plugins", "/tmp/a-registry.json"]),
            None,
            false,
            "--plugins",
        ),
        (
            command(&["--namespace", "other"]),
            None,
            false,
            "--namespace",
        ),
        (command(&["--namespace=other"]), None, false, "--namespace"),
    ];
    for variable in [
        "AGENT_BROWSER_PLUGINS",
        "AGENT_BROWSER_NAMESPACE",
        "AGENT_BROWSER_PROFILE",
        "AGENT_BROWSER_ARGS",
        "AGENT_BROWSER_CDP",
        "AGENT_BROWSER_AUTO_CONNECT",
        "AGENT_BROWSER_STATE",
        "AGENT_BROWSER_RESTORE",
        "AGENT_BROWSER_SESSION_NAME",
        "AGENT_BROWSER_PROVIDER",
    ] {
        cases.push((Vec::new(), Some(variable), false, variable));
        cases.push((Vec::new(), Some(variable), true, variable));
    }
    for (options, variable, of_the_daemon, named) in cases {
        let mut user = user();
        let mut more = json!({});
        match variable {
            Some(variable) if of_the_daemon => user = user.with_env(variable, SETTING),
            Some(variable) => {
                user.call(
                    "vault.set",
                    json!({"name": "browser-setting", "secret": SETTING}),
                )
                .unwrap();
                more = json!({"env": {variable: {"vault": "browser-setting"}}});
            }
            None => {}
        }
        let options: Vec<&str> = options.iter().map(String::as_str).collect();
        browser_declared(&user, &agent_browser("0.43.0"), json!({}), &options, more);
        let (_, mcp) = signed_up(&user);
        let said = refused(mcp.call(
            "conn_browser",
            json!({"action": "login", "arguments": {"entry": "shop-test"}}),
        ));
        // The option or the variable by its name, and never its value.
        assert!(said.contains(named), "{named}: {said}");
        assert!(said.contains("unsafe"), "{named}: {said}");
        if of_the_daemon {
            assert!(said.contains("daemon"), "{named}: {said}");
        }
        assert!(!said.contains(SETTING), "{named}: {said}");
        assert!(logged(&user, "browser", "login").is_empty(), "{named}");
        assert!(form(&user).is_none(), "{named}");
        let review = user
            .call("connection.review", json!({"name": "browser"}))
            .unwrap();
        let said = review["adapter"]["said"].as_str().unwrap();
        assert!(said.contains(named), "{named}: {review}");
        assert!(!review.to_string().contains(SETTING), "{named}: {review}");
    }
}

#[test]
fn a_connections_env_cannot_move_the_browsers_socket_profile_or_crash_dumps() {
    // The connection's env is applied to the server's start, and an agent can propose that edit:
    // the variables that say where agent-browser puts its socket and Chrome its profile and crash
    // dumps are Flottille's, set last, so none reaches a folder runs reach.
    let user = user();
    let moved = user.path("elsewhere");
    user.call(
        "vault.set",
        json!({"name": "browser-setting", "secret": moved.to_str().unwrap()}),
    )
    .unwrap();
    let env: serde_json::Map<String, Value> = MOVING
        .iter()
        .map(|name| (name.to_string(), json!({"vault": "browser-setting"})))
        .collect();
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    browser_declared(
        &user,
        &agent_browser("0.43.0"),
        json!({}),
        &[],
        json!({"env": env}),
    );
    let (_, _mcp) = signed_up(&user);
    let vault = vault_folder(&user);
    let starts = || -> Vec<Value> {
        logged(&user, "browser", "start")
            .into_iter()
            .filter(|line| !line["config"].is_null())
            .collect()
    };
    eventually("the server started", || !starts().is_empty());
    for line in starts() {
        for name in [
            "AGENT_BROWSER_SOCKET_DIR",
            "TMPDIR",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_DATA_HOME",
        ] {
            let folder = line["folders"][name]
                .as_str()
                .unwrap_or_else(|| panic!("no {name}: {line}"));
            assert!(
                Path::new(folder).starts_with(&vault) && Path::new(folder) != vault,
                "{name} is outside the vault folder: {line}"
            );
        }
        for name in ["CHROME_CONFIG_HOME", "BREAKPAD_DUMP_LOCATION"] {
            assert!(line["folders"][name].is_null(), "{name} given: {line}");
        }
    }
}

/// The variables that move where agent-browser puts its socket and Chrome its profile, caches and
/// crash dumps.
const MOVING: [&str; 7] = [
    "AGENT_BROWSER_SOCKET_DIR",
    "TMPDIR",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "CHROME_CONFIG_HOME",
    "BREAKPAD_DUMP_LOCATION",
];

#[test]
fn a_connection_whose_env_sets_home_is_refused_at_the_login() {
    // `HOME` moves where agent-browser looks for the Chrome it downloaded and where Chrome reads
    // `~/.pki/nssdb`: refused like the variables of the browser's folders, by its name and never
    // its value.
    let user = user();
    user.call(
        "vault.set",
        json!({"name": "browser-setting", "secret": SETTING}),
    )
    .unwrap();
    browser_declared(
        &user,
        &agent_browser("0.43.0"),
        json!({}),
        &[],
        json!({"env": {"HOME": {"vault": "browser-setting"}}}),
    );
    let (_, mcp) = signed_up(&user);
    let said = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(said.contains("HOME"), "{said}");
    assert!(said.contains("password"), "{said}");
    assert!(!said.contains(SETTING), "{said}");
    assert!(logged(&user, "browser", "login").is_empty());
    assert!(form(&user).is_none());
    let review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap();
    assert!(
        review["adapter"]["said"].as_str().unwrap().contains("HOME"),
        "{review}"
    );
}

#[test]
fn login_is_refused_while_the_connections_env_moves_the_browsers_folders() {
    for named in MOVING {
        let user = user();
        user.call(
            "vault.set",
            json!({"name": "browser-setting", "secret": SETTING}),
        )
        .unwrap();
        browser_declared(
            &user,
            &agent_browser("0.43.0"),
            json!({}),
            &[],
            json!({"env": {named: {"vault": "browser-setting"}}}),
        );
        let (_, mcp) = signed_up(&user);
        let said = refused(mcp.call(
            "conn_browser",
            json!({"action": "login", "arguments": {"entry": "shop-test"}}),
        ));
        // The variable by its name, and never its value.
        assert!(said.contains(named), "{named}: {said}");
        assert!(said.contains("password"), "{named}: {said}");
        assert!(!said.contains(SETTING), "{named}: {said}");
        assert!(logged(&user, "browser", "login").is_empty(), "{named}");
        assert!(form(&user).is_none(), "{named}");
        let review = user
            .call("connection.review", json!({"name": "browser"}))
            .unwrap();
        let said = review["adapter"]["said"].as_str().unwrap();
        assert!(said.contains(named), "{named}: {review}");
        assert!(!review.to_string().contains(SETTING), "{named}: {review}");
    }
}

/// The server's command of the connection `browser`, its `words` before the fake's own.
fn browser_command_after(user: &User, words: &[&str]) -> Value {
    let mut command: Vec<Value> = words.iter().map(|word| json!(word)).collect();
    command.extend(
        command_of(user, "browser")
            .as_array()
            .unwrap()
            .iter()
            .cloned(),
    );
    command.push(json!("mcp"));
    json!(command)
}

/// The server of `browser` never started, its review refused by `named` (never the value), and
/// login refused with nothing typed.
fn never_started(user: &User, mcp: &Mcp, named: &str) {
    assert!(logged(user, "browser", "start").is_empty(), "{named}");
    let refused_review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap_err();
    assert!(
        refused_review.1.contains(named),
        "{named}: {refused_review:?}"
    );
    assert!(
        !refused_review.1.contains("/tmp/elsewhere"),
        "{named}: {refused_review:?}"
    );
    let failing = connection(user, "browser")["failing"].to_string();
    assert!(failing.contains(named), "{named}: {failing}");
    assert!(!failing.contains("/tmp/elsewhere"), "{named}: {failing}");
    refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(logged(user, "browser", "start").is_empty(), "{named}");
    assert!(logged(user, "browser", "login").is_empty(), "{named}");
    assert!(form(user).is_none(), "{named}");
}

#[test]
fn a_connection_whose_command_moves_the_browser_s_folders_is_never_started() {
    for named in ["AGENT_BROWSER_SOCKET_DIR", "HOME"] {
        let user = user();
        let assignment = format!("{named}=/tmp/elsewhere");
        let added = browser_declared(
            &user,
            &agent_browser("0.43.0"),
            json!({}),
            &[],
            json!({"command": browser_command_after(&user, &["env", &assignment])}),
        );
        assert_eq!(added["given"], false, "{named}: {added}");
        let (_, mcp) = signed_up(&user);
        never_started(&user, &mcp, named);
    }
}

#[test]
fn a_connection_whose_command_sets_a_folder_variable_through_env_is_refused() {
    for named in MOVING.iter().copied().chain(["HOME", "LANG"]) {
        let user = user();
        let assignment = format!("{named}=/tmp/elsewhere");
        browser_declared(
            &user,
            &agent_browser("0.43.0"),
            json!({}),
            &[],
            json!({"command": browser_command_after(&user, &["env", &assignment])}),
        );
        let (_, mcp) = signed_up(&user);
        // A folder variable is said by its name (never `HOME` for `XDG_CONFIG_HOME`); any other
        // assignment, by the launcher.
        let said = if named == "LANG" {
            "starts with env".to_owned()
        } else {
            named.to_owned()
        };
        never_started(&user, &mcp, &said);
    }
    // An edit after the user accepted a clean command is refused as well: its server is not
    // started again.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    std::fs::remove_file(form_file(&user)).ok();
    let logins = logged(&user, "browser", "login").len();
    user.call(
        "connection.edit",
        json!({"name": "browser", "command": browser_command_after(
            &user, &["env", "AGENT_BROWSER_SOCKET_DIR=/tmp/elsewhere"])}),
    )
    .unwrap();
    let starts = logged(&user, "browser", "start").len();
    refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    let failing = connection(&user, "browser")["failing"].to_string();
    assert!(failing.contains("AGENT_BROWSER_SOCKET_DIR"), "{failing}");
    assert!(!failing.contains("/tmp/elsewhere"), "{failing}");
    assert_eq!(logged(&user, "browser", "start").len(), starts);
    assert_eq!(logged(&user, "browser", "login").len(), logins);
    assert!(form(&user).is_none());
}

#[test]
fn a_call_to_a_connection_whose_command_was_refused_says_it_is_flottille_s_refusal() {
    let user = user();
    let (_, mcp) = browser_by_another_program(&user);
    // Accepted with the adapter by a Flottille that did not check the command.
    stored_version(&user, "browser", "pin", "0.43.0");
    restart(&user, "browser");
    let starts = logged(&user, "browser", "start").len();
    let said = refused(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_open", "arguments": {"url": "https://shop.example.com/"}}),
    ));
    assert!(said.contains("Flottille refused to start it"), "{said}");
    assert!(said.contains("flottille-fake-mcp"), "{said}");
    // Its own words, not a server's: no frame of a third party's data around them.
    assert!(!said.contains("third party"), "{said}");
    assert_eq!(logged(&user, "browser", "start").len(), starts);
}

/// The connection `browser` on a program that is not agent-browser (the fake under its own name,
/// as `node -e '…' mcp` would be), pinned while its server said it was agent-browser 0.42.0, a
/// version no adapter applies to; the script then says 0.43.0, which the adapter applies to.
fn browser_by_another_program(user: &User) -> (String, Mcp) {
    let mut command = command_of(user, "browser");
    command[0] = json!(fake_mcp());
    command.as_array_mut().unwrap().push(json!("mcp"));
    // First a server no adapter knows, given as any server is; agent-browser applies at every
    // version, so only another name was ever a generic connection.
    let mut generic = agent_browser("0.43.0");
    generic["server"]["name"] = json!("browsy");
    let added = browser_declared(user, &generic, json!({}), &[], json!({"command": command}));
    assert_eq!(added["given"], true, "{added}");
    let mut script = agent_browser("0.43.0");
    script["login"] = json!({"form": form_file(user)});
    write_script(user, "browser", &script);
    signed_up(user)
}

/// Sets, in the store, the version that the connection's `column` (`pin` or `seen`) says its
/// server announced, as a Flottille before this check would have stored it.
fn stored_version(user: &User, name: &str, column: &str, version: &str) {
    let db = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    let changed = db
        .execute(
            &format!(
                "UPDATE ext_connections_connections \
                 SET {column} = json_set({column}, '$.server.version', ?1, \
                 '$.server.name', 'agent-browser') WHERE name = ?2"
            ),
            rusqlite::params![version, name],
        )
        .unwrap();
    assert_eq!(changed, 1);
}

#[test]
fn an_accepted_connection_whose_command_does_not_name_agent_browser_is_not_started_again() {
    let user = user();
    let (_, mcp) = browser_by_another_program(&user);
    // Accepted with the adapter by a Flottille that did not check the command.
    stored_version(&user, "browser", "pin", "0.43.0");
    restart(&user, "browser");
    let starts = logged(&user, "browser", "start").len();
    refused(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_open", "arguments": {"url": "https://shop.example.com/"}}),
    ));
    let failing = connection(&user, "browser")["failing"].to_string();
    assert!(failing.contains("flottille-fake-mcp"), "{failing}");
    assert_eq!(logged(&user, "browser", "start").len(), starts);
    assert!(logged(&user, "browser", "call").is_empty());
}

#[test]
fn an_accept_of_a_connection_whose_command_does_not_name_agent_browser_is_refused() {
    let user = user();
    browser_by_another_program(&user);
    // Reviewed as agent-browser 0.43.0 by a Flottille that did not check the command, and not
    // accepted yet.
    stored_version(&user, "browser", "seen", "0.43.0");
    let db = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    db.execute(
        "UPDATE ext_connections_connections SET pin = NULL, pinned_for = NULL \
         WHERE name = 'browser'",
        [],
    )
    .unwrap();
    let refused_accept = user
        .call("connection.accept", json!({"name": "browser"}))
        .unwrap_err();
    assert!(
        refused_accept.1.contains("flottille-fake-mcp"),
        "{refused_accept:?}"
    );
    let db = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    let pin: Option<String> = db
        .query_row(
            "SELECT pin FROM ext_connections_connections WHERE name = 'browser'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(pin, None);
    assert_ne!(connection(&user, "browser")["state"], "ready");
}

#[test]
fn a_harmless_variable_of_agent_browsers_is_accepted() {
    let user = user();
    user.call(
        "vault.set",
        json!({"name": "browser-setting", "secret": SETTING}),
    )
    .unwrap();
    browser_declared(
        &user,
        &agent_browser("0.43.0"),
        json!({}),
        &[],
        json!({"env": {"AGENT_BROWSER_SESSION": {"vault": "browser-setting"}}}),
    );
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert_eq!(logged(&user, "browser", "login").len(), 1);
}

#[test]
fn a_declaration_that_still_holds_sites_loads() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    let path = user.path("config/flottille/extensions.toml");
    let file = std::fs::read_to_string(&path).unwrap();
    assert!(file.contains("name = \"browser\"\n"), "{file}");
    // `sites` widened a list of the browser's sites that is gone: a declaration written while it
    // existed is read, the key ignored.
    std::fs::write(
        &path,
        file.replace(
            "name = \"browser\"\n",
            "name = \"browser\"\nsites = [\"sso.example.net\"]\n",
        ),
    )
    .unwrap();
    let listed = connection(&user, "browser");
    assert_eq!(listed["state"], "ready", "{listed}");
    assert_eq!(listed.get("sites"), None, "{listed}");
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
}

#[test]
fn an_entry_bound_to_plain_http_on_another_host_is_refused_for_a_sign_in() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    user.call(
        "vault.set",
        json!({"name": "intranet-test", "secret": "s3cret-of-the-intranet", "username": "tester",
            "url": "https://intranet.example.test/login", "for": "connection:browser"}),
    )
    .unwrap();
    // The vault refuses plain http to another machine for a connection's entry at save: one kept
    // before it did is still refused when it is used.
    let mut store =
        flottille_core::store::Store::open(&user.path("state/flottille/flottille.db")).unwrap();
    let mut kept = store
        .vault_entries()
        .unwrap()
        .into_iter()
        .find(|entry| entry.name == "intranet-test")
        .unwrap();
    kept.urls = vec!["http://intranet.example.test/login".into()];
    store.put_vault_entry(&kept).unwrap();
    drop(store);
    let said = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "intranet-test"}}),
    ));
    // The entry and its host, why (in clear) and what to do (its https address), never its secret.
    for word in [
        "intranet-test",
        "intranet.example.test",
        "in clear",
        "https",
    ] {
        assert!(said.contains(word), "{word}: {said}");
    }
    assert!(!said.contains("s3cret"), "{said}");
    assert!(logged(&user, "browser", "login").is_empty());
    assert!(form(&user).is_none());
    // The review says it too.
    let review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap();
    let said = review["adapter"]["said"].as_str().unwrap();
    for word in ["intranet-test", "intranet.example.test", "in clear"] {
        assert!(said.contains(word), "{word}: {review}");
    }
    assert!(!review.to_string().contains("s3cret"), "{review}");
    // The https entry still signs in.
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
}

#[test]
fn an_entry_bound_to_plain_http_on_this_machine_signs_in() {
    for url in ["http://localhost:3000/login", "http://127.0.0.1:3000/login"] {
        let user = user();
        browser(&user, &agent_browser("0.43.0"), json!({}));
        let (_, mcp) = signed_up(&user);
        user.call(
            "vault.set",
            json!({"name": "local-test", "secret": "s3cret-of-this-machine", "username": "tester",
                "url": url, "for": "connection:browser"}),
        )
        .unwrap();
        done(mcp.call(
            "conn_browser",
            json!({"action": "login", "arguments": {"entry": "local-test"}}),
        ));
        let login = logged(&user, "browser", "login");
        let args = login[0]["args"].to_string();
        assert!(
            args.contains(&format!("\"--url\",\"{url}\"")),
            "{url}: {args}"
        );
        let review = user
            .call("connection.review", json!({"name": "browser"}))
            .unwrap();
        assert!(
            !review["adapter"]["said"]
                .as_str()
                .unwrap()
                .contains("in clear"),
            "{url}: {review}"
        );
    }
}

/// A user whose daemon has a display, as a desktop session gives it.
fn user_with_display() -> User {
    let user = User::with_fake_agent()
        .with_fake_agent_browser(&fake_mcp())
        .with_env("WAYLAND_DISPLAY", "wayland-test")
        .with_env("DISPLAY", ":7")
        .with_env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus");
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    user
}

/// The session's Wayland socket, in the user's real runtime folder, with a session bus socket and
/// the like beside it: what the browser must not reach but the socket.
fn wayland_socket(user: &User) -> std::os::unix::net::UnixListener {
    let runtime = user.path("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::write(runtime.join("bus"), "").unwrap();
    std::os::unix::net::UnixListener::bind(runtime.join("wayland-test")).unwrap()
}

/// The display variables the server of `name` got when it last started.
fn display_of(user: &User, name: &str) -> Value {
    logged(user, name, "start").last().unwrap()["display"].clone()
}

/// The connection `browser` as the user declares it, with nothing about showing it, its actions
/// `agent_browser_open` and `agent_browser_click` passed, and the agent's session; the server
/// starts afresh at the first call.
fn browser_ready(user: &User, script: &Value) -> (String, Mcp) {
    browser(user, script, json!({}));
    let (id, mcp) = signed_up(user);
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {
            "agent_browser_click": "passes", "agent_browser_open": "passes"}}),
    )
    .unwrap();
    restart(user, "browser");
    (id, mcp)
}

/// The agent opens a page; `headed` is what it says of showing the browser, left out when `None`.
fn open_page(mcp: &Mcp, headed: Option<bool>) -> String {
    let mut arguments = json!({"url": "https://shop.example.com/"});
    if let Some(headed) = headed {
        arguments["headed"] = json!(headed);
    }
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_open", "arguments": arguments}),
    ))
}

fn click_buy(mcp: &Mcp) -> String {
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_click", "arguments": {"name": "buy"}}),
    ))
}

#[test]
fn a_browser_opens_headless_unless_the_call_asks_to_show_it() {
    let user = user_with_display();
    let _wayland = wayland_socket(&user);
    let (_, mcp) = browser_ready(&user, &agent_browser("0.43.0"));
    // `headed` left out: headless, the display of the daemon given to nothing.
    open_page(&mcp, None);
    let seen = display_of(&user, "browser");
    for variable in ["WAYLAND_DISPLAY", "DISPLAY", "XDG_RUNTIME_DIR"] {
        assert_eq!(seen[variable], Value::Null, "{variable}: {seen}");
    }
    let started = logged(&user, "browser", "start");
    assert_eq!(started.last().unwrap()["config"].get("headed"), None);
    // A browser nobody sees has no window to name: its disk cache is capped alone.
    assert_eq!(
        started.last().unwrap()["config"]["args"],
        json!("--disk-cache-size=33554432")
    );
    assert_eq!(
        browser_running(&user),
        Some(json!({"headed": null, "XDG_RUNTIME_DIR": null}))
    );
    assert!(!user.path("runtime/flottille/display/browser").exists());
    // `false` says the same: the server is not started again.
    let starts = started.len();
    open_page(&mcp, Some(false));
    assert_eq!(logged(&user, "browser", "start").len(), starts);
    // There is no switch of the connection any more.
    assert_eq!(connection(&user, "browser")["headed"], Value::Null);
}

#[test]
fn a_browser_kept_to_its_domains_is_given_no_profile() {
    // agent-browser refuses `--allowed-domains` with a profile (Chrome may restore pages before
    // the containment is in place): the user's own limit wins, the browser keeps no profile.
    let user = user_with_display();
    browser_run_with(
        &user,
        &agent_browser("0.43.0"),
        json!({}),
        &["--allowed-domains", "shop.example.com"],
    );
    let (_, mcp) = signed_up(&user);
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_open": "passes"}}),
    )
    .unwrap();
    restart(&user, "browser");
    open_page(&mcp, None);
    let started = logged(&user, "browser", "start");
    assert_eq!(started.last().unwrap()["config"].get("profile"), None);
}

#[test]
fn a_browser_kept_to_its_domains_makes_its_own_profile_out_of_the_runs_reach() {
    // With no profile of Flottille's, agent-browser makes one of its own for each browser
    // (`agent-browser-chrome-…`, in the temporary folder): not in the daemon's, which runs list,
    // but in the connection's vault folder.
    let user = User::with_fake_agent()
        .with_fake_agent_browser(&fake_mcp())
        .with_allowing_judge();
    let temporary = user.path("tmp");
    std::fs::create_dir(&temporary).unwrap();
    let user = user.with_env("TMPDIR", temporary.to_str().unwrap());
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    browser_run_with(
        &user,
        &agent_browser("0.43.0"),
        json!({}),
        &["--allowed-domains", "shop.example.com"],
    );
    project(&user, "app");
    let (id, mcp) = session(&user, "app");
    set_mode(&user, &id, "full");
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_open", "arguments": {"url": "https://shop.example.com/"}}),
    ));
    let started = logged(&user, "browser", "start");
    assert_eq!(started.last().unwrap()["config"].get("profile"), None);
    let browser = agents_logged(&user, "browser", "browser");
    assert_eq!(browser.last().unwrap()["started"], true, "{browser:?}");
    for mode in ["ask", "auto"] {
        let listing = listed_by_run(&user, &mcp, &id, mode, std::slice::from_ref(&temporary));
        assert!(
            listing["listed"]
                .as_object()
                .unwrap()
                .contains_key(temporary.to_str().unwrap()),
            "{mode}: {listing}"
        );
        found_no_profile(&listing, mode);
    }
}

#[test]
fn a_connection_file_with_headed_still_loads() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_open": "passes"}}),
    )
    .unwrap();
    let path = user.path("config/flottille/extensions.toml");
    let file = std::fs::read_to_string(&path).unwrap();
    assert!(file.contains("name = \"browser\"\n"), "{file}");
    // `headed` was a switch of the connection: a declaration written while it existed is read, the
    // key ignored.
    std::fs::write(
        &path,
        file.replace(
            "name = \"browser\"\n",
            "name = \"browser\"\nheaded = true\n",
        ),
    )
    .unwrap();
    let listed = connection(&user, "browser");
    assert_eq!(listed["headed"], Value::Null, "{listed}");
    assert!(listed["state"] != "off", "{listed}");
    // Nothing in the file shows the browser: the server gets no display.
    open_page(&mcp, None);
    let seen = display_of(&user, "browser");
    assert_eq!(seen["WAYLAND_DISPLAY"], Value::Null, "{seen}");
}

#[test]
fn a_shown_browser_runs_headless_when_the_socket_cannot_be_shared() {
    // The daemon's session names a socket that is not there: never the real folder instead.
    let user = user_with_display();
    let (_, mcp) = browser_ready(&user, &agent_browser("0.43.0"));
    let answer = open_page(&mcp, Some(true));
    let started = logged(&user, "browser", "start");
    let seen = &started.last().unwrap()["display"];
    assert_eq!(seen["XDG_RUNTIME_DIR"], Value::Null, "{seen}");
    assert_eq!(seen["WAYLAND_DISPLAY"], Value::Null, "{seen}");
    assert_eq!(started.last().unwrap()["config"].get("headed"), None);
    assert!(!user.path("runtime/flottille/display/browser").exists());
    // The server is told the mode it runs in: agent-browser asked to show a browser with no
    // display fails the call instead of opening the page headless.
    let called = agents_logged(&user, "browser", "call");
    assert_eq!(called.last().unwrap()["arguments"]["headed"], json!(false));
    // The agent is told, and the user's connection says why; asking again starts nothing.
    assert!(answer.contains("not shown"), "{answer}");
    let said = connection(&user, "browser")["headless"].clone();
    assert!(
        said.as_str().is_some_and(|why| why.contains("hard link")),
        "{said}"
    );
    let starts = started.len();
    open_page(&mcp, Some(true));
    assert_eq!(logged(&user, "browser", "start").len(), starts);
}

#[test]
fn the_server_and_its_login_share_one_browser_socket_folder() {
    // agent-browser puts its daemon's socket in `AGENT_BROWSER_SOCKET_DIR`, else under
    // `$XDG_RUNTIME_DIR`: the server and its login run, with display folders of their own, would
    // reach two browsers, and a folder removed with one would take the other's socket with it.
    let user = user_with_display();
    let _wayland = wayland_socket(&user);
    let (_, mcp) = browser_ready(&user, &agent_browser("0.43.0"));
    open_page(&mcp, Some(true));
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    let shared = socket_folder(&user).unwrap();
    assert_eq!(shared.parent(), Some(vault_folder(&user).as_path()));
    let server = display_of(&user, "browser");
    let login = logged(&user, "browser", "login").last().unwrap()["display"].clone();
    assert_eq!(
        server["AGENT_BROWSER_SOCKET_DIR"],
        shared.to_str().unwrap(),
        "{server}"
    );
    assert_eq!(
        login["AGENT_BROWSER_SOCKET_DIR"],
        shared.to_str().unwrap(),
        "{login}"
    );
    // One display folder, the server's: the browser either of them starts is the other's too.
    assert_eq!(server["XDG_RUNTIME_DIR"], login["XDG_RUNTIME_DIR"]);
    assert_eq!(login["runtime_files"], json!(["wayland-test"]), "{login}");
}

#[test]
fn a_login_alone_starts_a_browser_that_is_not_shown() {
    // No call asked to show it: the login's browser is headless, whatever the daemon's display.
    let user = user_with_display();
    let _wayland = wayland_socket(&user);
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    let login = logged(&user, "browser", "login").last().unwrap()["display"].clone();
    assert_eq!(login["WAYLAND_DISPLAY"], Value::Null, "{login}");
    assert_eq!(login["XDG_RUNTIME_DIR"], Value::Null, "{login}");
    assert_eq!(
        browser_running(&user),
        Some(json!({"headed": null, "XDG_RUNTIME_DIR": null}))
    );
}

#[test]
fn a_connection_variable_cannot_choose_the_landlock_exception() {
    // A variable of the connection's own, the user's or an agent's approved request, named
    // `XDG_RUNTIME_DIR`: the folder the login's reload may reach is the one the daemon made, never
    // the one this variable names.
    if common::landlock_abi() < 2 {
        eprintln!(
            "skipped: this kernel's Landlock (ABI {}) is not used",
            common::landlock_abi()
        );
        return;
    }
    let user = user_with_display();
    let _wayland = wayland_socket(&user);
    // The folder itself, not the test's link to it: Landlock's rule is on a path that is no link.
    let runtime = user.path("runtime").canonicalize().unwrap();
    user.call(
        "vault.set",
        json!({"name": "runtime-path", "secret": runtime.to_str().unwrap()}),
    )
    .unwrap();
    browser_declared(
        &user,
        &agent_browser("0.43.0"),
        json!({"fail": true}),
        &[],
        json!({"env": {"XDG_RUNTIME_DIR": {"vault": "runtime-path"}}}),
    );
    let (_, mcp) = signed_up(&user);
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_open": "passes"}}),
    )
    .unwrap();
    restart(&user, "browser");
    open_page(&mcp, Some(true));
    let said = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(said.contains("failed"), "{said}");
    // The display's variables are set after the connection's own: the loads of the page ran with
    // the folder the daemon made, never with the one the variable names, and read nothing of it.
    let opened = logged(&user, "browser", "open");
    assert_eq!(opened.len(), 2, "{opened:?}");
    for line in &opened {
        let seen = &line["display"];
        let folder = seen["XDG_RUNTIME_DIR"].as_str().unwrap();
        assert_ne!(folder, runtime.to_str().unwrap(), "{seen}");
        assert!(
            folder.starts_with(user.path("runtime/flottille/display").to_str().unwrap()),
            "{seen}"
        );
        assert_eq!(seen["runtime_files"], json!(["wayland-test"]), "{seen}");
    }
}

#[test]
fn a_shown_server_cannot_link_the_socket_out_of_its_folder() {
    // A hard link of the Wayland socket elsewhere would outlive the folder, and be reachable
    // under a name the folder's rule does not cover.
    if common::landlock_abi() < 2 {
        eprintln!(
            "skipped: this kernel's Landlock (ABI {}) cannot deny a link out of a folder",
            common::landlock_abi()
        );
        return;
    }
    let user = user_with_display();
    let _wayland = wayland_socket(&user);
    let out = user.path("state/flottille/connections/browser/linked-socket");
    let mut script = agent_browser("0.43.0");
    script["link_socket_to"] = json!(out.to_str().unwrap());
    let (_, mcp) = browser_ready(&user, &script);
    open_page(&mcp, Some(true));
    let started = logged(&user, "browser", "start");
    // The socket is in the folder the server got, and the link out of it was refused.
    assert_eq!(
        started.last().unwrap()["display"]["runtime_files"],
        json!(["wayland-test"])
    );
    assert_eq!(
        started.last().unwrap()["linked"],
        json!(false),
        "{started:?}"
    );
    assert!(!out.exists());
}

/// The browser on the connection's socket folder, as the fake keeps it: none once it is closed.
fn browser_running(user: &User) -> Option<Value> {
    std::fs::read_to_string(socket_folder(user)?.join("browser.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

/// A tab the browser opened alone (#1846), `t9`, beside the agent's `t1`: no session's end closes
/// it, so the browser stays until its server idles.
fn a_tab_of_no_one_s(user: &User) {
    // Once the look after the agent's last action listed its tabs and asked the page: a tab
    // there before that look would be one the action opened.
    eventually("the look after the action", || {
        let calls = logged(user, "browser", "call");
        let last = |tool: &str| calls.iter().rposition(|line| line["tool"] == tool);
        let acted = calls
            .iter()
            .rposition(|line| !DAEMON_LOOKS.contains(&line["tool"].as_str().unwrap_or_default()));
        last("agent_browser_get_url") > acted
    });
    let file = socket_folder(user).unwrap().join("browser.json");
    let mut held = browser_running(user).unwrap();
    held["tabs"] = json!([
        {"tabId": "t1", "url": held["page"]["url"], "title": held["page"]["title"]},
        {"tabId": "t9", "url": "https://shop.example.com/help", "title": "Help · Invented shop"}]);
    held["next_tab"] = json!(9);
    // Written whole at once: the fake browser, which reads it as it runs, ends on a file it finds
    // empty.
    let written = file.with_extension("json.new");
    std::fs::write(&written, held.to_string()).unwrap();
    std::fs::rename(&written, &file).unwrap();
}

/// The folder `AGENT_BROWSER_SOCKET_DIR` names for the connection `browser`: the one folder of its
/// vault folder, of a name no one can guess.
fn socket_folder(user: &User) -> Option<PathBuf> {
    socket_folder_in(&vault_folder(user))
}

/// The socket folder of the vault folder `vault`: its one folder named `browser-…`.
fn socket_folder_in(vault: &Path) -> Option<PathBuf> {
    std::fs::read_dir(vault)
        .ok()?
        .filter_map(|entry| entry.ok())
        .find(|entry| {
            entry.file_type().is_ok_and(|kind| kind.is_dir())
                && entry.file_name().to_string_lossy().starts_with("browser-")
        })
        .map(|entry| entry.path())
}

/// Kills the user's daemon as a crash would, and waits until it is gone: what it made stays.
fn killed(user: &User) {
    let daemon = user.status()["pid"].as_u64().unwrap() as i32;
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(daemon, libc::SIGKILL) };
    eventually("the daemon is gone", || {
        // SAFETY: signal 0 only asks whether the process is there.
        let alive = unsafe { libc::kill(daemon, 0) } == 0;
        !alive
    });
}

/// The server of the connection `browser` stopped by a review that meets it giving other
/// instructions: a server stopped for anything but its browser's idle time leaves agent-browser's
/// browser running (#1792), and no server runs after it (#1865).
fn server_stopped_by_a_review(user: &User) {
    let file = script_file(user, "browser");
    let mut script: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    script["instructions"] = json!("Open a page, then look at it.");
    std::fs::write(&file, script.to_string()).unwrap();
    user.call("connection.review", json!({"name": "browser"}))
        .unwrap();
    eventually("the reviewed server stops", || {
        connection(user, "browser")["running"] == false
    });
}

#[test]
fn a_browser_the_login_shares_follows_the_call_at_the_next_open() {
    // The login runs in the browser the server shows, which outlives the login; a later open that
    // does not ask to show it closes that browser, whoever started it.
    let user = user_with_display();
    let _wayland = wayland_socket(&user);
    let (_, mcp) = browser_ready(&user, &agent_browser("0.43.0"));
    open_page(&mcp, Some(true));
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    // On the entry's page the login loaded, no page being open in it.
    let folder = user.path("runtime/flottille/display/browser");
    assert_eq!(
        browser_running(&user),
        Some(
            json!({"headed": true, "XDG_RUNTIME_DIR": folder.to_str().unwrap(),
            "page": {"url": "https://shop.example.com/login"}})
        )
    );
    let login = logged(&user, "browser", "login").last().unwrap()["display"].clone();
    assert_eq!(login["runtime_files"], json!(["wayland-test"]), "{login}");

    // Left out: the browser on the socket folder is closed and the next one is headless.
    open_page(&mcp, None);
    let closed = logged(&user, "browser", "close");
    assert!(
        closed.last().unwrap()["args"]
            .as_array()
            .unwrap()
            .contains(&json!("close")),
        "{closed:?}"
    );
    let last = agents_logged(&user, "browser", "browser")
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["by"], "call", "{last}");
    assert_eq!(last["started"], true, "{last}");
    assert_eq!(
        last["browser"],
        json!({"headed": null, "XDG_RUNTIME_DIR": null}),
        "{last}"
    );
}

/// The display folder of the connection `browser`, as an inode: a folder made again at the same
/// path is another inode, out of the reach of a browser confined with the first (`landlock.rs`).
fn display_folder(user: &User) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(user.path("runtime/flottille/display/browser"))
        .ok()
        .map(|folder| folder.ino())
}

#[test]
fn a_browser_that_outlives_its_reviewed_server_keeps_its_display_folder() {
    let user = user_with_display();
    let _wayland = wayland_socket(&user);
    let (id, mcp) = browser_ready(&user, &agent_browser("0.43.0"));
    open_page(&mcp, Some(true));
    let folder = display_folder(&user);
    assert!(folder.is_some());
    // A review stops the server and starts it again; the browser in use is not closed (#1865:
    // only its own idle time closes it).
    a_tab_of_no_one_s(&user);
    user.call("agent.stop", json!({"agent": id})).unwrap();
    let starts = logged(&user, "browser", "start").len();
    user.call("connection.review", json!({"name": "browser"}))
        .unwrap();
    assert_eq!(logged(&user, "browser", "start").len(), starts + 1);
    assert!(browser_running(&user).is_some());
    assert_eq!(
        display_folder(&user),
        folder,
        "the browser runs, its folder is gone"
    );
    // The next server reaches the same browser, in the same folder, in the mode that runs: an
    // action that opens nothing says nothing of showing it.
    let (id, mcp) = session(&user, "app");
    set_mode(&user, &id, "full");
    click_buy(&mcp);
    let last = agents_logged(&user, "browser", "browser")
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["started"], false, "{last}");
    assert_eq!(display_folder(&user), folder);
    assert_eq!(
        display_of(&user, "browser")["runtime_files"],
        json!(["wayland-test"])
    );
    // A login then runs in that browser too.
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert_eq!(display_folder(&user), folder);
}

#[test]
fn a_browser_left_by_a_daemon_that_stopped_is_closed_before_its_display_is_made_again() {
    // A daemon that dies (an update that kills it, a crash) leaves agent-browser's daemon
    // running, confined with a display folder the next daemon removes and makes again: out of its
    // reach. The next daemon closes it before any start of the connection.
    let user = user_with_display();
    let _wayland = wayland_socket(&user);
    let (_, mcp) = browser_ready(&user, &agent_browser("0.43.0"));
    open_page(&mcp, Some(true));
    assert!(browser_running(&user).is_some());

    let daemon = user.status()["pid"].as_u64().unwrap() as i32;
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(daemon, libc::SIGKILL) };
    eventually("the daemon is gone", || {
        // SAFETY: signal 0 only asks whether the process is there.
        let alive = unsafe { libc::kill(daemon, 0) } == 0;
        !alive
    });
    assert!(browser_running(&user).is_some(), "the browser outlives it");
    let closed_before = logged(&user, "browser", "close").len();

    // The next daemon, once it answers: the browser is closed, by its socket folder.
    user.status();
    assert_eq!(browser_running(&user), None);
    let closed = logged(&user, "browser", "close");
    assert_eq!(closed.len(), closed_before + 1, "{closed:?}");
    // The next start gets a browser of its own, in the folder made for it.
    let (id, mcp) = session(&user, "app");
    set_mode(&user, &id, "full");
    open_page(&mcp, Some(true));
    let last = agents_logged(&user, "browser", "browser")
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["started"], true, "{last}");
    assert_eq!(
        display_of(&user, "browser")["runtime_files"],
        json!(["wayland-test"])
    );
}

#[test]
fn a_headless_browser_left_by_a_daemon_that_stopped_is_closed_at_start() {
    // Hidden as well as shown: a browser a dead daemon left keeps running with the vault folder
    // in reach, whatever its mode, until the next daemon closes it.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_click": "passes"}}),
    )
    .unwrap();
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_click", "arguments": {"name": "cart"}}),
    ));
    assert_eq!(
        browser_running(&user),
        Some(json!({"headed": null, "XDG_RUNTIME_DIR": null}))
    );
    killed(&user);
    assert!(browser_running(&user).is_some(), "the browser outlives it");
    user.status();
    assert_eq!(browser_running(&user), None);
    assert_eq!(logged(&user, "browser", "close").len(), 1);
}

#[test]
fn a_profile_a_crashed_browser_left_is_removed_when_its_browser_is_closed() {
    // A Chrome that crashed leaves its profile (cookies, Local Storage…) in the vault's temporary
    // folder, which agent-browser's own close never removes: closing the connection's browser
    // empties the folder.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    let temporary = vault_folder(&user).join("tmp");
    let crashed = temporary.join("agent-browser-chrome-crashed");
    std::fs::create_dir_all(crashed.join("Default")).unwrap();
    std::fs::write(crashed.join("Default/Cookies"), "left").unwrap();
    std::fs::write(temporary.join(".org.chromium.Chromium.crashed"), "left").unwrap();
    // The daemon that died left the browser; the next closes it.
    killed(&user);
    user.status();
    assert_eq!(browser_running(&user), None);
    eventually("the profile is removed", || !crashed.exists());
    assert_eq!(common::names_in(&temporary), Vec::<String>::new());
}

#[test]
fn a_profile_left_with_no_browser_is_removed_at_start() {
    // No browser left to close (it crashed with the daemon): the start empties the vault's
    // temporary folder all the same, and keeps the folder.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    let temporary = vault_folder(&user).join("tmp");
    killed(&user);
    let sockets = socket_folder(&user).expect("no socket folder");
    for entry in std::fs::read_dir(&sockets).unwrap() {
        std::fs::remove_file(entry.unwrap().path()).unwrap();
    }
    let crashed = temporary.join("agent-browser-chrome-crashed");
    std::fs::create_dir_all(crashed.join("Default")).unwrap();
    std::fs::write(crashed.join("Default/Cookies"), "left").unwrap();
    user.status();
    eventually("the profile is removed", || !crashed.exists());
    assert!(temporary.is_dir(), "the temporary folder is gone");
    assert_eq!(common::names_in(&temporary), Vec::<String>::new());
    assert!(logged(&user, "browser", "close").is_empty());
}

#[test]
fn a_daemon_that_died_leaves_no_token_nor_socket_in_the_vault() {
    // A daemon killed during a login leaves its token, its plugin's socket and the plugin's
    // reason: the next one removes them before anything runs, and keeps the browser's socket
    // folder, which a browser it left may still answer on.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    let vault = vault_folder(&user);
    let sockets = socket_folder(&user).expect("no socket folder");
    std::fs::write(vault.join("vault.token"), "left").unwrap();
    std::fs::write(vault.join("vault.why"), "left").unwrap();
    drop(std::os::unix::net::UnixListener::bind(vault.join("vault.sock")).unwrap());
    killed(&user);
    user.status();
    for name in ["vault.token", "vault.why", "vault.sock"] {
        assert!(!vault.join(name).exists(), "{name} is left");
    }
    assert!(sockets.is_dir(), "the socket folder is gone");
}

#[test]
fn the_old_files_of_the_state_folder_are_removed_at_start() {
    // Before the vault folder, agent-browser's configuration and the plugin's socket were in the
    // connection's state folder, which runs reach: the next daemon removes them, and nothing else.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let state = user.path("state/flottille/connections/browser");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("agent-browser.json"), "{}").unwrap();
    drop(std::os::unix::net::UnixListener::bind(state.join("vault.sock")).unwrap());
    std::fs::write(state.join("kept.txt"), "kept").unwrap();
    killed(&user);
    user.status();
    assert!(!state.join("agent-browser.json").exists());
    assert!(!state.join("vault.sock").exists());
    assert!(state.join("kept.txt").exists());
}

#[test]
fn removing_a_connection_removes_its_vault_folder() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(vault_folder(&user).is_dir());
    user.call("connection.remove", json!({"name": "browser"}))
        .unwrap();
    assert!(!vault_folder(&user).exists(), "the vault folder is left");
    // Declared again under the same name, it gets a vault folder afresh and signs in.
    browser(&user, &agent_browser("0.43.0"), json!({}));
    std::fs::remove_file(form_file(&user)).unwrap();
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert_eq!(form(&user).expect("not signed in")["password"], PASSWORD);
}

#[test]
fn the_browsers_socket_folder_cannot_be_guessed() {
    // agent-browser's socket is named after its session (`default`): in a folder named after the
    // connection alone, a run that may connect by path (no namespace, an older Landlock) would
    // guess it. Its folder has a random name, found again by the next daemon.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    let login = logged(&user, "browser", "login").last().unwrap()["display"].clone();
    let named = PathBuf::from(login["AGENT_BROWSER_SOCKET_DIR"].as_str().unwrap());
    assert_eq!(named.parent(), Some(vault_folder(&user).as_path()));
    let name = named.file_name().unwrap().to_str().unwrap().to_owned();
    assert!(name.len() >= 20, "{name}");
    let other = user_named_socket_folder();
    assert_ne!(other, name);
    // The next daemon finds the same folder, for its server (the tests' keyring is the dead
    // daemon's, gone with it: no login).
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_click": "passes"}}),
    )
    .unwrap();
    killed(&user);
    done(mcp_after_restart(&user).call(
        "conn_browser",
        json!({"action": "agent_browser_click", "arguments": {"name": "buy"}}),
    ));
    assert_eq!(
        display_of(&user, "browser")["AGENT_BROWSER_SOCKET_DIR"],
        named.to_str().unwrap()
    );
}

/// The name of the socket folder another user's connection `browser` gets.
fn user_named_socket_folder() -> String {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    let folder = socket_folder(&user).expect("no socket folder");
    folder.file_name().unwrap().to_str().unwrap().to_owned()
}

/// A new session of the project `app` in Full mode, once the daemon answers again.
fn mcp_after_restart(user: &User) -> Mcp {
    let (id, mcp) = session(user, "app");
    set_mode(user, &id, "full");
    mcp
}

#[test]
fn a_spent_token_does_not_hide_why_the_login_failed() {
    // The plugin is given the credential, then asked again (by anything that reached the socket)
    // and refused, the token being spent; the page then refuses the account. The login says the
    // page's refusal, never that Flottille refused the request.
    let user = user();
    browser(
        &user,
        &agent_browser("0.43.0"),
        json!({"replay": true, "fail": true}),
    );
    let (_, mcp) = signed_up(&user);
    let said = refused(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    let replayed = logged(&user, "browser", "login").last().unwrap()["replayed"].clone();
    assert_eq!(replayed["success"], false, "{replayed}");
    assert!(
        !said.contains("Flottille refused agent-browser's request"),
        "{said}"
    );
    assert!(said.contains("the page refused"), "{said}");
    assert!(!said.contains(PASSWORD), "{said}");
}

#[test]
fn a_silent_connection_does_not_block_the_plugins_request() {
    // Three connections to the plugin's socket that say nothing, made before the plugin asks:
    // each waits for its own words, and the plugin is answered at once.
    let user = user();
    let until = user.path("go");
    browser(
        &user,
        &agent_browser("0.43.0"),
        json!({"hold": until.to_str().unwrap()}),
    );
    let (_, mcp) = signed_up(&user);
    let socket = vault_folder(&user).join("vault.sock");
    let started = PathBuf::from(format!("{}.started", until.display()));
    let opener = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !started.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let silent: Vec<_> = (0..3)
            .map(|_| std::os::unix::net::UnixStream::connect(&socket).unwrap())
            .collect();
        // Accepted before the plugin connects.
        std::thread::sleep(Duration::from_millis(300));
        let released = Instant::now();
        std::fs::write(&until, "").unwrap();
        (silent, released)
    });
    let answer = mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    );
    let answered = Instant::now();
    let (_silent, released) = opener.join().unwrap();
    done(answer);
    assert!(
        answered - released < Duration::from_secs(4),
        "the plugin waited {:?}",
        answered - released
    );
    assert_eq!(form(&user).expect("not signed in")["password"], PASSWORD);
}

#[test]
fn the_reason_a_browser_is_not_shown_stays_said_during_a_call() {
    // No Wayland socket to share: the browser runs headless, and says why while a call holds the
    // server's turn too.
    let user = user_with_display();
    let mut script = agent_browser("0.43.0");
    script["answers"]["agent_browser_click"] = json!({"sleep_ms": 1500});
    let (_, mcp) = browser_ready(&user, &script);
    open_page(&mcp, Some(true));
    let said = connection(&user, "browser")["headless"].clone();
    assert!(
        said.as_str().is_some_and(|why| why.contains("hard link")),
        "{said}"
    );
    std::thread::scope(|scope| {
        let call = scope.spawn(|| click_buy(&mcp));
        eventually("the server received the click", || {
            logged(&user, "browser", "received")
                .iter()
                .any(|line| line["tool"] == "agent_browser_click")
        });
        assert_eq!(connection(&user, "browser")["headless"], said);
        call.join().unwrap();
    });
}

#[test]
fn connection_edit_has_no_headed_flag() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    // Whether the browser is shown is the agent's, a call at a time: no flag of the user's.
    for flag in ["--headed", "--headless"] {
        let output = user.run(&["connection", "edit", "browser", flag]);
        assert!(!output.status.success(), "{flag} was taken");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.contains("unexpected argument"), "{flag}: {said}");
    }
    let help = user.run(&["connection", "edit", "--help"]);
    let said = String::from_utf8_lossy(&help.stdout);
    assert!(
        !said.contains("headed") && !said.contains("headless"),
        "{said}"
    );
    assert_eq!(connection(&user, "browser")["headed"], Value::Null);
}

/// A Weston of the test's own, headless, its Wayland socket `name` in the user's runtime folder:
/// a display that is never the user's screen. Killed when dropped.
struct Weston(std::process::Child);

impl Drop for Weston {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn weston(user: &User, name: &str) -> Result<Weston, String> {
    let child = std::process::Command::new("weston")
        .args([
            // No `--fake-seat`: Weston 14 refuses it, and the headless backend needs none.
            "--backend=headless",
            &format!("--socket={name}"),
        ])
        .env_clear()
        .env("HOME", user.path("home"))
        .env("XDG_RUNTIME_DIR", user.path("runtime"))
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| format!("weston: {error}"))?;
    let weston = Weston(child);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !user.path("runtime").join(name).exists() {
        if Instant::now() > deadline {
            return Err("weston made no socket".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(weston)
}

/// A page of the test's own on this machine: `/login` signs in (a cookie that lasts), `/` says
/// whether the browser is; each request is kept with its path, user agent and cookie.
fn signing_in_site() -> (String, std::sync::Arc<std::sync::Mutex<Vec<Value>>>) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut first = String::new();
            if reader.read_line(&mut first).is_err() {
                continue;
            }
            let mut headers = serde_json::Map::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    headers.insert(name.trim().to_lowercase(), json!(value.trim()));
                }
            }
            let path = first.split_whitespace().nth(1).unwrap_or("/").to_owned();
            let cookie = headers.get("cookie").cloned().unwrap_or(Value::Null);
            kept.lock().unwrap().push(json!({"path": path,
                "agent": headers.get("user-agent").cloned().unwrap_or(Value::Null),
                "cookie": cookie}));
            let (extra, body) = match path.as_str() {
                // A sign-in that lasts, and a cookie of the browser's session (no Max-Age).
                "/login" => (
                    "Set-Cookie: signed=in; Max-Age=86400; Path=/\r\nSet-Cookie: visit=once; Path=/\r\n",
                    "welcome",
                ),
                _ if cookie.as_str().is_some_and(|c| c.contains("signed=in")) => ("", "signed in"),
                _ => ("", "signed out"),
            };
            let page = format!("<html><body>{body}</body></html>");
            let _ = write!(
                &stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n{extra}Content-Length: {}\r\n\
                 Connection: close\r\n\r\n{page}",
                page.len()
            );
        }
    });
    (address, seen)
}

#[test]
fn a_real_agent_browser_keeps_the_sign_in_from_shown_to_headless() {
    // The real agent-browser (0.43) through the daemon, its sandbox included: headless, then
    // shown on a Weston of the test's own (never the user's screen), then headless again, the
    // sign-in made shown kept. Fakes do not see what the sandbox does to a real browser.
    let user = User::with_fake_agent().with_env("WAYLAND_DISPLAY", "wayland-flottille-test");
    // The test's runtime folder is under /tmp, which Landlock then keeps the server from writing
    // in (a user's is under /run): Chrome is given a temporary folder of the test's own.
    let temporary = user.path("tmp");
    std::fs::create_dir(&temporary).unwrap();
    // Its browser in a network of its own, which the real pasta gives a way out.
    let user = user
        .with_env("TMPDIR", temporary.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PASTA", "pasta");
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    let required = std::env::var("FLOTTILLE_REAL_BROWSER").ok();
    let program = match real_agent_browser(&user.path("home")) {
        Ok(program) => program,
        Err(why) => {
            real_browser_skip(&why, required.as_deref());
            return;
        }
    };
    if !pasta_on_the_path() {
        return;
    }
    // As an install does: the real program is the `agent-browser` of the daemon's `PATH`.
    let user = user.with_agent_browser(&program);
    let _weston = match weston(&user, "wayland-flottille-test") {
        Ok(weston) => weston,
        Err(why) => {
            real_browser_skip(&why, required.as_deref());
            return;
        }
    };
    let (site, seen) = signing_in_site();
    turn_on(&user);
    user.call(
        "connection.add",
        json!({"name": "browser", "about": "A real browser for the tests.",
            "command": ["agent-browser", "mcp"]}),
    )
    .unwrap();
    project(&user, "app");
    let (id, mcp) = session(&user, "app");
    set_mode(&user, &id, "full");
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_open": "passes",
            "agent_browser_close": "passes"}}),
    )
    .unwrap();
    let open = |path: &str, headed: Option<bool>| {
        let url = format!("{site}{path}");
        let mut arguments = json!({"url": url});
        if let Some(headed) = headed {
            arguments["headed"] = json!(headed);
        }
        let answer = mcp.call(
            "conn_browser",
            json!({"action": "agent_browser_open", "arguments": arguments}),
        );
        let text = done(answer);
        assert!(!text.contains("not shown"), "{text}");
        // The page's own request, not the icon the browser asks for after it.
        seen.lock()
            .unwrap()
            .iter()
            .rev()
            .find(|request| request["path"] == path)
            .cloned()
            .unwrap()
    };
    let headless = |request: &Value| {
        request["agent"]
            .as_str()
            .unwrap()
            .contains("HeadlessChrome")
    };

    let first = open("/", None);
    assert!(headless(&first), "{first}");
    assert_eq!(first["cookie"], Value::Null);

    // The user signs in on the shown browser: Chrome on the test's own Wayland display.
    let shown = open("/login", Some(true));
    assert!(!headless(&shown), "{shown}");
    assert!(
        user.path("runtime/flottille/display/browser").exists(),
        "the display folder is lent"
    );

    // The same browser keeps both cookies while it runs.
    let again = open("/", Some(true));
    assert_eq!(again["cookie"], json!("signed=in; visit=once"), "{again}");

    // The agent goes on headless, signed in: the lasting cookie is in the profile, the session's
    // is gone with the browser that was closed (`docs/extensions.md`, "Adapters").
    let after = open("/", None);
    assert!(headless(&after), "{after}");
    assert_eq!(after["cookie"], json!("signed=in"), "{after}");
    eventually("the display folder is removed", || {
        !user.path("runtime/flottille/display/browser").exists()
    });
    // The profile is where Flottille keeps it, out of every run's reach.
    assert!(
        user.path("state/flottille/browsers/browser/profile")
            .is_dir(),
        "the profile is kept"
    );
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_close", "arguments": {}}),
    ));

    // A browser started by a call kept to some domains: agent-browser refuses it beside the
    // profile, and says so; the limit is the user's, in the command.
    let kept = mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_open",
            "arguments": {"url": format!("{site}/"), "allowedDomains": ["127.0.0.1"]}}),
    );
    assert!(kept.error, "{}", kept.text);
    assert!(kept.text.contains("profile"), "{}", kept.text);
}

// ── The browser in the window (#1691) ─────────────────────────────────────────────────────────

/// The fake agent-browser whose page and visit the window shows: `open` lands on the invented
/// shop, `click` keeps a session cookie for this visit alone, the daemon's own looks answer the
/// page's title and address and a picture, and `state_save`/`state_load` carry the visit.
fn agent_browser_viewed() -> Value {
    let mut script = agent_browser_with_a_second_session();
    let answers = &mut script["answers"];
    answers["agent_browser_open"] = json!({"text": "opened",
        "page": {"url": "https://shop.example.com/products", "title": "Delivery · Invented shop"}});
    answers["agent_browser_click"] = json!({"text": "clicked", "visit": "sess=s9-carried"});
    answers["agent_browser_get_title"] = json!({"read": "title"});
    answers["agent_browser_get_url"] = json!({"read": "url"});
    answers["agent_browser_screenshot"] = json!({"shot": true});
    answers["agent_browser_state_save"] = json!({"state": "save"});
    answers["agent_browser_state_load"] = json!({"state": "load"});
    answers["agent_browser_close"] = json!({"closes": true});
    script["tools"].as_array_mut().unwrap().push(json!({
        "name": "agent_browser_close", "description": "Closes the browser.",
        "inputSchema": {"type": "object", "properties": {}}}));
    script
}

/// `browser_ready`, `agent_browser_close` passed too.
fn browser_ready_to_close(user: &User, script: &Value) -> (String, Mcp) {
    let (id, mcp) = browser_ready(user, script);
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_click": "passes",
            "agent_browser_open": "passes", "agent_browser_close": "passes",
            "agent_browser_session": "passes"}}),
    )
    .unwrap();
    restart(user, "browser");
    (id, mcp)
}

/// The agent closes its browser.
fn close_browser(mcp: &Mcp) -> String {
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_close", "arguments": {}}),
    ))
}

/// The server's own session's socket, which agent-browser's daemon answers on.
fn server_session_socket(user: &User) -> PathBuf {
    socket_folder(user).unwrap().join("default.sock")
}

/// The user closes the shown window of the browser: Chrome ends with it, agent-browser's daemon
/// stays and its socket answers on, as agent-browser 0.43.0's does. Once the watch saw it
/// answer: a socket never seen is never said ended.
fn window_closed_by_the_user(user: &User) {
    std::thread::sleep(Duration::from_millis(600));
    let file = socket_folder(user).unwrap().join("browser.json");
    let mut running = browser_running(user).unwrap();
    running["closed"] = json!(true);
    std::fs::write(&file, running.to_string()).unwrap();
}

/// The calls of the server of `browser` so far.
fn calls(user: &User) -> usize {
    logged(user, "browser", "call").len()
}

/// The browsers the session of the root `root` has open, as its rail lists them.
fn browsers_of(user: &User, root: &str) -> Vec<Value> {
    user.call("connection.browsers", json!({"tree": root}))
        .unwrap()["browsers"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// Every browser open, as Settings › Connections lists them: no session's alone (#1937).
fn every_browser(user: &User) -> Vec<Value> {
    user.call("connection.browsers", json!({})).unwrap()["browsers"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// The card of the server's own session of agent-browser's, once it is there.
fn server_card(user: &User, root: &str) -> Value {
    let mut card = None;
    eventually("the browser's card", || {
        card = browsers_of(user, root)
            .into_iter()
            .find(|card| card["session"] == "default");
        card.is_some()
    });
    card.unwrap()
}

/// The `connection.browser_shown` events of the agent `agent`, oldest first.
fn shown_events(user: &User, agent: &str) -> Vec<Value> {
    let store =
        flottille_core::store::Store::open_read_only(&user.path("state/flottille/flottille.db"))
            .unwrap();
    store
        .events_after(0, 100_000)
        .unwrap()
        .into_iter()
        .filter(|event| event.name == "connection.browser_shown" && event.data["agent"] == agent)
        .map(|event| event.data)
        .collect()
}

/// The deliveries of kind `browser` stored for `agent`, newest first.
fn told_of_the_browser(user: &User, agent: &str) -> Vec<String> {
    let store =
        flottille_core::store::Store::open_read_only(&user.path("state/flottille/flottille.db"))
            .unwrap();
    store
        .last_deliveries(agent, 64)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == "browser")
        .map(|delivery| delivery.body)
        .collect()
}

#[test]
fn each_open_browser_has_its_own_card() {
    let user = user();
    let (id, mcp) = browser_ready(&user, &agent_browser_viewed());
    open_page(&mcp, None);
    server_card(&user, &id);
    second_session_opened(&mcp);
    let mut sessions = Vec::new();
    eventually("a card for each browser", || {
        sessions = browsers_of(&user, &id)
            .iter()
            .map(|card| card["session"].as_str().unwrap().to_owned())
            .collect();
        sessions.len() == 2
    });
    sessions.sort();
    assert_eq!(sessions, ["default", "work"]);
    // Whether a session of its own is shown is its own: the server neither knows nor switches it.
    let cards = browsers_of(&user, &id);
    let work = cards.iter().find(|card| card["session"] == "work").unwrap();
    assert_eq!(work["shown"], Value::Null, "{work}");
    let default = cards
        .iter()
        .find(|card| card["session"] == "default")
        .unwrap();
    assert_eq!(default["shown"], false, "{default}");
    let listed = user.call("agent.list", json!({})).unwrap();
    let root = listed["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["id"] == id.as_str())
        .unwrap()
        .clone();
    assert_eq!(root["browsers"], 2, "{root}");
    // The browser closed: every card of it goes.
    user.call(
        "connection.edit",
        json!({"name": "browser", "enabled": false}),
    )
    .unwrap();
    eventually("the cards go with the browser", || {
        browsers_of(&user, &id).is_empty()
    });
}

#[test]
fn show_hands_the_browser_to_the_user_and_tells_the_agent() {
    let user = user_with_display();
    let _wayland = wayland_socket(&user);
    let (id, mcp) = browser_ready(&user, &agent_browser_viewed());
    open_page(&mcp, None);
    server_card(&user, &id);
    user.call(
        "connection.show_browser",
        json!({"name": "browser", "shown": true}),
    )
    .unwrap();
    // Shown on the session's display, in its own folder, as the agent's `headed` shows it.
    let started = logged(&user, "browser", "start").last().unwrap().clone();
    assert_eq!(started["display"]["WAYLAND_DISPLAY"], "wayland-test");
    assert_eq!(
        browser_running(&user).unwrap()["headed"],
        json!(true),
        "{:?}",
        browser_running(&user)
    );
    let told = told_of_the_browser(&user, &id);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("may act in it as you do"), "{told:?}");
    // Nothing waits for the user: the agent's next action is answered at once.
    let clicked = click_buy(&mcp);
    assert!(clicked.contains("clicked"), "{clicked}");
    // A browser that is shown already: nothing starts again.
    let starts = logged(&user, "browser", "start").len();
    user.call(
        "connection.show_browser",
        json!({"name": "browser", "shown": true}),
    )
    .unwrap();
    assert_eq!(logged(&user, "browser", "start").len(), starts);
    // A connection with no browser open has nothing to show.
    let refused = user
        .call(
            "connection.show_browser",
            json!({"name": "nothing", "shown": true}),
        )
        .unwrap_err();
    assert_eq!(refused.0, "refused");
}

#[test]
fn a_shown_browser_closed_after_its_server_stopped_ends_for_the_agent() {
    let user = user_with_display().with_env("FLOTTILLE_BROWSER_SHOWN_MS", "200");
    let _wayland = wayland_socket(&user);
    let (id, mcp) = browser_ready(&user, &agent_browser_viewed());
    open_page(&mcp, Some(true));
    eventually("the card says shown", || {
        server_card(&user, &id)["shown"] == true
    });
    // No session runs and the server stops; the browser and its card do not.
    a_tab_of_no_one_s(&user);
    user.call("agent.stop", json!({"agent": id})).unwrap();
    server_stopped_by_a_review(&user);
    assert!(server_session_socket(&user).exists());
    // Its tab closed with it: the session sees none, the browser's own view has the user's.
    assert!(browsers_of(&user, &id).is_empty());
    assert_eq!(every_browser(&user).len(), 1);
    // Then the user closes its window: the watch goes on without a server.
    window_closed_by_the_user(&user);
    eventually("the browser ends for the agent too", || {
        every_browser(&user).is_empty()
    });
    // Its conversation says it (the agent stopped: no delivery waits for an ended agent).
    eventually("said closed", || {
        shown_events(&user, &id)
            .last()
            .is_some_and(|said| said["closed"] == true)
    });
    // The next browser starts headless, as both see the same one.
    assert!(display_folder(&user).is_none());
}

#[test]
fn agent_browser_s_browser_keeps_its_pictures_and_has_no_live_view() {
    // The live view is Playwright MCP's (#1734): agent-browser's card shows its pictures.
    let user = user();
    let (id, mcp) = browser_ready(&user, &agent_browser_viewed());
    open_page(&mcp, None);
    let card = server_card(&user, &id);
    assert_eq!(card["live"], false, "{card}");
    assert!(card["picture"].is_string(), "{card}");
    let (code, why) = user
        .call(
            "connection.browser_frame",
            json!({"name": "browser", "after": 0}),
        )
        .unwrap_err();
    assert_eq!(code, "refused");
    assert!(why.contains("agent-browser's"), "{why}");
}

#[test]
fn closing_the_server_s_browser_keeps_the_cards_of_its_other_sessions() {
    let user = user();
    let (id, mcp) = browser_ready_to_close(&user, &agent_browser_viewed());
    open_page(&mcp, None);
    server_card(&user, &id);
    second_session_opened(&mcp);
    eventually("a card for each browser", || {
        browsers_of(&user, &id).len() == 2
    });
    close_browser(&mcp);
    eventually("the server's card goes", || {
        browsers_of(&user, &id)
            .iter()
            .all(|card| card["session"] != "default")
    });
    let left = browsers_of(&user, &id);
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0]["session"], "work");
}

#[test]
fn the_look_keeps_no_full_sized_picture_and_never_asks_if_changed() {
    let user = user();
    let (id, mcp) = browser_ready(&user, &agent_browser_viewed());
    open_page(&mcp, None);
    server_card(&user, &id);
    click_buy(&mcp);
    eventually("two looks", || {
        logged(&user, "browser", "call")
            .iter()
            .filter(|line| line["tool"] == "agent_browser_screenshot")
            .count()
            >= 2
    });
    std::thread::sleep(Duration::from_millis(300));
    let shots: Vec<Value> = logged(&user, "browser", "call")
        .into_iter()
        .filter(|line| line["tool"] == "agent_browser_screenshot")
        .collect();
    // `ifChanged` keeps its baseline in agent-browser: the agent's own would answer otherwise.
    assert!(
        shots
            .iter()
            .all(|line| line["arguments"].get("ifChanged").is_none()),
        "{shots:?}"
    );
    // The full-sized pictures agent-browser wrote for the looks are gone: only the small one is kept.
    let folder = vault_folder(&user).join("screenshots");
    let left: Vec<_> = std::fs::read_dir(&folder)
        .map(|listed| listed.flatten().map(|entry| entry.file_name()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn show_after_the_agent_asked_to_show_with_no_display_says_why() {
    // The agent asked to show it where no window can be: it runs headless, and Show says why
    // rather than answering that it is shown already.
    let user = user();
    let (id, mcp) = browser_ready(&user, &agent_browser_viewed());
    open_page(&mcp, Some(true));
    assert_eq!(server_card(&user, &id)["shown"], false);
    let starts = logged(&user, "browser", "start").len();
    let refused = user
        .call(
            "connection.show_browser",
            json!({"name": "browser", "shown": true}),
        )
        .unwrap_err();
    assert_eq!(refused.0, "refused");
    assert!(refused.1.contains("cannot be shown"), "{}", refused.1);
    assert_eq!(logged(&user, "browser", "start").len(), starts);
    assert_eq!(server_card(&user, &id)["shown"], false);
}

/// The commands that started a browser again after its window was closed.
fn relaunches(user: &User) -> usize {
    logged(user, "browser", "browser")
        .iter()
        .filter(|line| line["relaunched"] == true)
        .count()
}

#[test]
fn hiding_a_closed_window_after_its_server_stopped_starts_no_server() {
    let user = user_with_display().with_env("FLOTTILLE_BROWSER_SHOWN_MS", "60000");
    let _wayland = wayland_socket(&user);
    let (id, mcp) = browser_ready(&user, &agent_browser_viewed());
    open_page(&mcp, Some(true));
    eventually("the card says shown", || {
        server_card(&user, &id)["shown"] == true
    });
    a_tab_of_no_one_s(&user);
    user.call("agent.stop", json!({"agent": id})).unwrap();
    server_stopped_by_a_review(&user);
    window_closed_by_the_user(&user);
    std::thread::sleep(Duration::from_millis(200));
    let before = calls(&user);
    let starts = logged(&user, "browser", "start").len();
    let refused = user
        .call(
            "connection.show_browser",
            json!({"name": "browser", "shown": false}),
        )
        .unwrap_err();
    assert!(
        refused.1.contains("its browser was closed"),
        "{}",
        refused.1
    );
    assert_eq!(logged(&user, "browser", "start").len(), starts);
    assert_eq!(calls(&user), before);
    assert_eq!(relaunches(&user), 0);
    assert!(browsers_of(&user, &id).is_empty());
}

#[test]
fn hiding_a_browser_whose_socket_cannot_be_told_changes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let user = user_with_display().with_env("FLOTTILLE_BROWSER_SHOWN_MS", "60000");
    let _wayland = wayland_socket(&user);
    let (id, mcp) = browser_ready(&user, &agent_browser_viewed());
    open_page(&mcp, Some(true));
    eventually("the card says shown", || {
        server_card(&user, &id)["shown"] == true
    });
    std::thread::sleep(Duration::from_millis(300));
    let socket = server_session_socket(&user);
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o000)).unwrap();
    let before = calls(&user);
    let refused = user
        .call(
            "connection.show_browser",
            json!({"name": "browser", "shown": false}),
        )
        .unwrap_err();
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(refused.1.contains("cannot be told"), "{}", refused.1);
    assert_eq!(calls(&user), before);
    assert_eq!(server_card(&user, &id)["shown"], true);
    assert!(told_of_the_browser(&user, &id).is_empty());
}

#[test]
fn a_socket_that_cannot_be_told_ends_no_browser() {
    // A socket the watch cannot connect to for a reason other than nobody listening (its mode
    // refuses, it does not accept at once) is not a browser that ended.
    use std::os::unix::fs::PermissionsExt;
    let user = user_with_display().with_env("FLOTTILLE_BROWSER_SHOWN_MS", "100");
    let _wayland = wayland_socket(&user);
    let (id, mcp) = browser_ready(&user, &agent_browser_viewed());
    open_page(&mcp, Some(true));
    eventually("the card says shown", || {
        server_card(&user, &id)["shown"] == true
    });
    std::thread::sleep(Duration::from_millis(400));
    let socket = server_session_socket(&user);
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o000)).unwrap();
    std::thread::sleep(Duration::from_millis(800));
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(browsers_of(&user, &id).len(), 1);
    assert!(told_of_the_browser(&user, &id).is_empty());
}

#[test]
fn an_agent_s_switch_that_fails_tells_the_other_agents_of_the_browser() {
    let user = user_with_display();
    let _wayland = wayland_socket(&user);
    let (id, mcp) = browser_ready(&user, &agent_browser_viewed());
    let (other, other_mcp) = session(&user, "app");
    set_mode(&user, &other, "full");
    open_page(&mcp, None);
    click_buy(&other_mcp);
    eventually("both agents on the card", || {
        server_card(&user, &id)["agents"]
            .as_array()
            .is_some_and(|agents| agents.contains(&json!(other)))
    });
    // The next start of the server fails: it lists no tool.
    let file = user.path("browser-script.json");
    let mut script: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    script["list_error"] = json!("broken");
    std::fs::write(&file, script.to_string()).unwrap();
    let _ = mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_open",
            "arguments": {"url": "https://shop.example.com/", "headed": true}}),
    );
    eventually("the card goes", || browsers_of(&user, &id).is_empty());
    // The other agent is told; the one that switched has its answer.
    let told = told_of_the_browser(&user, &other);
    assert!(
        told.first()
            .is_some_and(|said| said.contains("could not start again")),
        "{told:?}"
    );
    assert!(told_of_the_browser(&user, &id).is_empty());
}

#[test]
fn a_visit_s_state_left_behind_is_swept() {
    let user = user();
    let (id, mcp) = browser_ready(&user, &agent_browser_viewed());
    open_page(&mcp, None);
    server_card(&user, &id);
    // A switch interrupted between its save and its load left this visit's cookies.
    let left = vault_folder(&user).join("state-0123456789abcdef.json");
    std::fs::write(&left, "{\"cookies\": []}").unwrap();
    // A browser that closes takes it with it.
    user.call(
        "connection.edit",
        json!({"name": "browser", "enabled": false}),
    )
    .unwrap();
    eventually("the left state is gone", || !left.exists());
    // And a daemon that starts removes one a daemon that died left.
    std::fs::write(&left, "{\"cookies\": []}").unwrap();
    user.run(&["daemon", "stop"]);
    user.status();
    assert!(!left.exists());
}

#[test]
fn no_port_of_agent_browser_is_opened() {
    let user = user_with_display().with_env("FLOTTILLE_BROWSER_SHOWN_MS", "200");
    let _wayland = wayland_socket(&user);
    let (id, mcp) = browser_ready(&user, &agent_browser_viewed());
    open_page(&mcp, None);
    server_card(&user, &id);
    user.call(
        "connection.show_browser",
        json!({"name": "browser", "shown": true}),
    )
    .unwrap();
    user.call("connection.refresh_browser", json!({"name": "browser"}))
        .unwrap();
    click_buy(&mcp);
    std::thread::sleep(Duration::from_millis(600));
    // Every look of the daemon's own is one of these, through the server's stdio: never the
    // dashboard, the stream or DevTools, which drive the browser from a port no token guards.
    let own = [
        "agent_browser_open",
        "agent_browser_click",
        "agent_browser_get_title",
        "agent_browser_get_url",
        "agent_browser_screenshot",
        "agent_browser_state_save",
        "agent_browser_state_load",
        // Which tabs an action opened, and the close of an ended agent's (#1846).
        "agent_browser_tab_list",
        "agent_browser_tab_close",
    ];
    for line in logged(&user, "browser", "call") {
        let tool = line["tool"].as_str().unwrap();
        assert!(own.contains(&tool), "{tool}");
    }
    // Nor did the server start with one: no argument, configuration or variable of its opens
    // the stream, the dashboard or DevTools.
    for start in logged(&user, "browser", "start") {
        let said = json!([start["args"], start["config"]])
            .to_string()
            .to_lowercase();
        for port in ["stream", "dashboard", "cdp", "remote-debugging", "port"] {
            assert!(!said.contains(port), "{port}: {said}");
        }
        for name in start["browser_env"].as_array().unwrap() {
            let name = name.as_str().unwrap();
            for port in ["STREAM", "DASHBOARD", "CDP", "PORT"] {
                assert!(!name.contains(port), "{name}");
            }
        }
    }
    // And they stay locked for the agent.
    for action in [
        "agent_browser_dashboard_start",
        "agent_browser_stream_enable",
        "agent_browser_get_cdp_url",
        "agent_browser_inspect",
    ] {
        refused(mcp.call("conn_browser", json!({"action": action, "arguments": {}})));
    }
}

// ── Beside Playwright MCP (#1792) ────────────────────────────────────────────────────────────

/// The Playwright MCP connection `web` beside `browser`, on the fake server run as
/// `playwright-mcp`, its navigation passed.
fn playwright_beside(user: &User) {
    turn_on(user);
    write_script(
        user,
        "web",
        &crate::connections::playwright("1.66.0-alpha-2026-11-18"),
    );
    user.call(
        "connection.add",
        json!({"name": "web", "about": "Playwright for the tests.",
            "command": ["playwright-mcp"]}),
    )
    .unwrap();
    user.call(
        "connection.accept",
        json!({"name": "web", "actions": {"browser_navigate": "passes"}}),
    )
    .unwrap();
}

#[test]
fn a_playwright_mcp_connection_and_an_agent_browser_connection_run_side_by_side() {
    let user = user().with_fake_playwright(&fake_mcp());
    browser(&user, &agent_browser("0.43.0"), json!({}));
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_open": "passes"}}),
    )
    .unwrap();
    playwright_beside(&user);
    let (_, mcp) = signed_up(&user);
    let opened = done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_open", "arguments": {"url": "https://shop.example.com/"}}),
    ));
    assert!(opened.contains("opened"), "{opened}");
    let navigated = done(mcp.call(
        "conn_web",
        json!({"action": "browser_navigate", "arguments": {"url": "https://shop.example.com/"}}),
    ));
    assert!(!navigated.is_empty());
    // Each started with its own adapter's options: agent-browser's configuration names
    // Flottille's credential plugin, Playwright's its profile and output folders.
    let agent_browser = logged(&user, "browser", "start");
    let started = agent_browser.last().unwrap();
    assert!(
        started["config"]["plugins"][0]["name"] == "flottille",
        "{started}"
    );
    assert!(
        started["display"]["AGENT_BROWSER_SOCKET_DIR"].is_string(),
        "{started}"
    );
    let playwright = logged(&user, "web", "start");
    let started = playwright.last().unwrap().to_string();
    assert!(started.contains("--user-data-dir"), "{started}");
    assert!(
        !started.contains("AGENT_BROWSER_SOCKET_DIR\":\"/"),
        "{started}"
    );
    // Both apply in the review, each its own.
    for (name, server) in [("browser", "agent-browser"), ("web", "Playwright")] {
        let review = user
            .call("connection.review", json!({"name": name}))
            .unwrap();
        assert_eq!(review["adapter"]["name"], server, "{review}");
        assert_eq!(review["adapter"]["applies"], true, "{review}");
    }
}

#[test]
fn agent_browsers_locked_actions_are_never_listed() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    let tool = mcp
        .tools()
        .into_iter()
        .find(|tool| tool["name"] == "conn_browser")
        .expect("the connection's tool");
    let description = tool["description"].as_str().unwrap();
    assert!(description.contains("login"), "{description}");
    for locked in OWN_LOGINS
        .iter()
        .chain(&LOCKED_TOO)
        .chain(&PROFILE_LOCKED)
        .chain(&REPLAYS)
        .chain(&TRAFFIC)
        .chain(&DEVTOOLS)
        .chain(&BEYOND_THE_GATE)
    {
        assert!(!description.contains(locked), "{locked}: {description}");
        let said = refused(mcp.call("conn_browser", json!({"action": locked, "arguments": {}})));
        assert!(!said.is_empty(), "{locked}");
    }
}

#[test]
fn an_agent_browser_connection_declared_before_is_started_again_without_being_declared_again() {
    // Declared and accepted, then the daemon stops and starts (an update that brings the adapter
    // back): the connection is the same, ready, and its next call starts its server with the
    // adapter, no review asked while its actions did not change.
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_open": "passes"}}),
    )
    .unwrap();
    let pinned = connection(&user, "browser");
    assert!(user.run(&["daemon", "stop"]).status.success());
    let (_, mcp) = signed_up(&user);
    assert_eq!(connection(&user, "browser")["state"], pinned["state"]);
    let opened = done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_open", "arguments": {"url": "https://shop.example.com/"}}),
    ));
    assert!(opened.contains("opened"), "{opened}");
    let started = logged(&user, "browser", "start");
    assert!(
        started.last().unwrap()["config"]["plugins"][0]["name"] == "flottille",
        "{started:?}"
    );
}

#[test]
fn a_playwright_mcp_connection_still_runs_without_pasta() {
    // No pasta on this machine: Playwright's browser needs none, agent-browser's does not start.
    let user = user()
        .with_fake_playwright(&fake_mcp())
        .with_env("FLOTTILLE_TEST_PASTA", "/nonexistent/pasta");
    playwright_beside(&user);
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    let navigated = done(mcp.call(
        "conn_web",
        json!({"action": "browser_navigate", "arguments": {"url": "https://shop.example.com/"}}),
    ));
    assert!(!navigated.is_empty());
    let failing = connection(&user, "browser")["failing"].to_string();
    assert!(failing.contains("pasta"), "{failing}");
}

#[test]
fn an_agent_browser_whose_network_cannot_be_made_does_not_start() {
    // Its browser's DevTools and stream listen on the loopback with no token: outside a network
    // of its own a run reaches them, so without pasta it never runs, nor its profile is used.
    let user = user().with_env("FLOTTILLE_TEST_PASTA", "/nonexistent/pasta");
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let failing = connection(&user, "browser")["failing"].to_string();
    assert!(failing.contains("pasta"), "{failing}");
    assert!(failing.contains("is not started while"), "{failing}");
    assert!(logged(&user, "browser", "start").is_empty());
    assert_ne!(connection(&user, "browser")["state"], "ready");
}

#[test]
fn an_agent_browser_where_a_run_could_reach_its_socket_does_not_start() {
    // As Playwright's (#1725): without the private mount namespace, below Landlock's ninth ABI,
    // `/proc/net/unix` names its daemon's socket to a run, which drives it with no gate.
    let user = user().with_env("FLOTTILLE_TEST_NO_USER_NAMESPACES", "1");
    let abi = user.call("daemon.status", json!({})).unwrap()["sandbox"]["landlock_abi"]
        .as_i64()
        .unwrap_or(0);
    if abi >= 9 {
        eprintln!("skipped: Landlock {abi} rules connecting, a run reaches no socket");
        return;
    }
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let failing = connection(&user, "browser")["failing"].to_string();
    assert!(failing.contains("a run could drive it"), "{failing}");
    assert!(logged(&user, "browser", "start").is_empty());
}

#[test]
fn a_newer_agent_browser_action_whose_name_holds_a_locked_word_is_locked() {
    // An action 0.43.0 did not serve, whose name says what it reaches (its cookies), is locked
    // at any version, as Playwright's are: never the user's to turn on.
    let user = user();
    let mut script = agent_browser("0.50.0");
    script["tools"].as_array_mut().unwrap().push(json!({
        "name": "agent_browser_cookies_export",
        "description": "Exports the cookies.",
        "inputSchema": {"type": "object", "properties": {}}}));
    browser(&user, &script, json!({}));
    let refused = user
        .call(
            "connection.accept",
            json!({"name": "browser", "actions": {"agent_browser_cookies_export": "judged"}}),
        )
        .unwrap_err();
    assert!(
        refused.1.contains("agent_browser_cookies_export"),
        "{refused:?}"
    );
    assert_eq!(setting(&user, "agent_browser_cookies_export"), "off");
    let review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap();
    let shown = review["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "agent_browser_cookies_export")
        .unwrap()
        .clone();
    assert!(
        shown["locked"]
            .as_str()
            .unwrap_or_default()
            .contains("cookie"),
        "{shown}"
    );
    // An action 0.43.0 knows keeps its own lists: its name's words lock nothing more.
    assert_eq!(setting(&user, "agent_browser_network_unroute"), "judged");
}

// ── A session's tabs close with it (#1846) ───────────────────────────────────────────────────

/// `agent_browser_viewed`, its tabs listed and closed by agent-browser's ids (`t1`, …).
fn agent_browser_tabbed() -> Value {
    let mut script = agent_browser_viewed();
    script["pages"]["https://shop.example.com/help"] = json!({"title": "Help · Invented shop"});
    for name in ["agent_browser_tab_list", "agent_browser_tab_close"] {
        script["tools"].as_array_mut().unwrap().push(json!({
            "name": name, "description": format!("{name} of the browser."),
            "inputSchema": {"type": "object", "properties": {"tab": {"type": "string"}}}}));
    }
    script
}

/// The connection `browser` on `script`, the agent's actions passed, and a session whose page
/// is open: its tab, `t1`, is the session's.
fn tabs_ready_on(user: &User, script: &Value) -> (String, Mcp) {
    browser(user, script, json!({}));
    let (id, mcp) = signed_up(user);
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_click": "passes",
            "agent_browser_open": "passes", "agent_browser_close": "passes",
            "agent_browser_tab_new": "passes"}}),
    )
    .unwrap();
    restart(user, "browser");
    open_page(&mcp, None);
    server_card(user, &id);
    (id, mcp)
}

/// Another session of `app`, in Full, on the same browser.
fn other_session(user: &User) -> (String, Mcp) {
    let (id, mcp) = session(user, "app");
    set_mode(user, &id, "full");
    (id, mcp)
}

/// The agent opens the help in a new tab.
fn help_tab(mcp: &Mcp) {
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_tab_new",
            "arguments": {"url": "https://shop.example.com/help"}}),
    ));
}

/// The ids of the tabs the fake browser holds open: none once it no longer runs.
fn open_tab_ids(user: &User) -> Vec<String> {
    let Some(held) = browser_running(user) else {
        return Vec::new();
    };
    match held["tabs"].as_array() {
        Some(tabs) => tabs
            .iter()
            .map(|tab| tab["tabId"].as_str().unwrap_or_default().to_owned())
            .collect(),
        None => vec!["t1".to_owned()],
    }
}

/// The tabs the daemon closed, each by its `t<N>` id whichever id it was asked by, in order.
fn closed_tab_ids(user: &User) -> Vec<String> {
    logged(user, "browser", "tab_closed")
        .iter()
        .map(|line| line["tabId"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// The ids the daemon asked to close, as it gave them.
fn closes_asked(user: &User) -> Vec<String> {
    logged(user, "browser", "tab_closed")
        .iter()
        .map(|line| line["tab"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn an_agent_browser_session_s_tabs_close_when_it_ends_and_another_session_s_stay() {
    let user = user();
    let (a, mcp_a) = tabs_ready_on(&user, &agent_browser_tabbed());
    help_tab(&mcp_a);
    let (_b, mcp_b) = other_session(&user);
    help_tab(&mcp_b);
    assert_eq!(open_tab_ids(&user), ["t1", "t2", "t3"]);

    user.call("agent.stop", json!({"agent": a})).unwrap();
    eventually("a's tabs closed", || open_tab_ids(&user) == ["t3"]);
    let mut closed = closed_tab_ids(&user);
    closed.sort();
    assert_eq!(closed, ["t1", "t2"], "a's two tabs, and no other");
    // Asked by their CDP target ids, which the structured list gives.
    assert!(
        closes_asked(&user)
            .iter()
            .all(|id| id.starts_with("C0FFEE")),
        "{:?}",
        closes_asked(&user)
    );
    assert_eq!(connection(&user, "browser")["running"], true);
}

#[test]
fn an_agent_browser_whose_every_tab_was_the_session_s_closes_and_its_server_stops() {
    let user = user();
    let (a, _mcp) = tabs_ready_on(&user, &agent_browser_tabbed());
    user.call("agent.stop", json!({"agent": a})).unwrap();
    // No ten-minute wait: the browser closes whole, its server with it.
    eventually("the server stops", || {
        connection(&user, "browser")["running"] == false
    });
    eventually("the browser closed", || browser_running(&user).is_none());
    eventually("its card goes", || browsers_of(&user, &a).is_empty());
}

#[test]
fn an_agent_browser_tab_of_no_one_s_is_left_open_after_a_session_s_end() {
    let user = user();
    // A list in lines alone: the tabs are told by their `t<N>` ids.
    let mut script = agent_browser_tabbed();
    script["tabs_text_only"] = json!(true);
    let (a, mcp) = tabs_ready_on(&user, &script);
    a_tab_of_no_one_s(&user);
    // The session's next action meets it there: it is not the session's.
    open_page(&mcp, None);

    user.call("agent.stop", json!({"agent": a})).unwrap();
    eventually("a's tab closed", || open_tab_ids(&user) == ["t9"]);
    assert_eq!(closed_tab_ids(&user), ["t1"]);
    assert_eq!(closes_asked(&user), ["t1"]);
    assert_eq!(connection(&user, "browser")["running"], true);
}

#[test]
fn an_agent_browser_that_does_not_answer_the_close_still_lets_the_session_end_and_is_logged() {
    let user = user();
    let mut script = agent_browser_tabbed();
    script["tab_close_fail"] = json!(true);
    let (a, _mcp_a) = tabs_ready_on(&user, &script);
    let (_b, mcp_b) = other_session(&user);
    help_tab(&mcp_b);

    user.call("agent.stop", json!({"agent": a})).unwrap();
    assert_eq!(
        user.call("agent.show", json!({"agent": a})).unwrap()["agent"]["state"],
        "ended"
    );
    eventually("the close tried", || closed_tab_ids(&user) == ["t1"]);
    eventually("the failure logged", || {
        common::desktop::daemon_log(&user).contains("could not be closed")
    });
}

#[test]
fn a_tab_of_a_chrome_started_again_is_not_taken_for_an_ended_session_s() {
    let user = User::with_fake_agent()
        .with_fake_agent_browser(&fake_mcp())
        .with_env("FLOTTILLE_BROWSER_SHOWN_MS", "200");
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    let (a, _mcp_a) = tabs_ready_on(&user, &agent_browser_tabbed());
    // The user closes the window, and another session's login starts Chrome again: its first
    // tab is `t1` again, which a's was.
    window_closed_by_the_user(&user);
    eventually("the browser ends", || browsers_of(&user, &a).is_empty());
    let (_b, mcp_b) = other_session(&user);
    done(mcp_b.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    assert!(browser_running(&user).is_some_and(|held| held["closed"] != true));

    user.call("agent.stop", json!({"agent": a})).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        closed_tab_ids(&user).is_empty(),
        "{:?}",
        closed_tab_ids(&user)
    );
    assert!(
        browser_running(&user).is_some(),
        "the login's browser was closed"
    );
}

#[test]
fn an_agent_browser_whose_server_stopped_still_closes_an_ended_session_s_tabs() {
    let user = user();
    let (a, mcp) = tabs_ready_on(&user, &agent_browser_tabbed());
    help_tab(&mcp);
    // Its server stops, agent-browser's browser outlives it.
    server_stopped_by_a_review(&user);
    assert_eq!(open_tab_ids(&user), ["t1", "t2"]);

    user.call("agent.stop", json!({"agent": a})).unwrap();
    eventually(
        "its tabs closed through agent-browser's command line",
        || {
            let mut closed = closed_tab_ids(&user);
            closed.sort();
            closed == ["t1", "t2"]
        },
    );
}

#[test]
fn an_agent_browser_session_s_action_after_another_s_goes_to_its_own_tab() {
    let user = user();
    let (a, _mcp_a) = tabs_ready_on(&user, &agent_browser_tabbed());
    // b acts after a: in a tab of its own, never a's, the active one (#1937).
    let (b, mcp_b) = other_session(&user);
    open_page(&mcp_b, None);
    assert_eq!(open_tab_ids(&user), ["t1", "t2"]);

    user.call("agent.stop", json!({"agent": a})).unwrap();
    eventually("a's tab closed", || open_tab_ids(&user) == ["t2"]);
    assert_eq!(closed_tab_ids(&user), ["t1"]);
    user.call("agent.stop", json!({"agent": b})).unwrap();
    eventually("the browser closed", || browser_running(&user).is_none());
}

#[test]
fn an_agent_browser_agent_ended_while_its_first_action_runs_has_its_tab_closed() {
    let user = user();
    let mut script = agent_browser_tabbed();
    script["answers"]["agent_browser_open"] = json!({"text": "opened", "sleep_ms": 2000});
    browser(&user, &script, json!({}));
    let (a, mcp) = signed_up(&user);
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_open": "passes"}}),
    )
    .unwrap();
    restart(&user, "browser");
    std::thread::scope(|scope| {
        scope.spawn(|| {
            // The agent ends meanwhile: what its call answers is not this test's.
            let _ = mcp.call(
                "conn_browser",
                json!({"action": "agent_browser_open",
                    "arguments": {"url": "https://shop.example.com/"}}),
            );
        });
        eventually("the browser started", || browser_running(&user).is_some());
        user.call("agent.stop", json!({"agent": a})).unwrap();
    });
    eventually("its browser closed", || browser_running(&user).is_none());
}

#[test]
fn ending_an_agent_keeps_the_server_of_another_session_s_browser() {
    let user = user();
    browser(&user, &agent_browser_tabbed(), json!({}));
    let (a, mcp_a) = signed_up(&user);
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_open": "passes",
            "agent_browser_tab_new": "passes"}}),
    )
    .unwrap();
    restart(&user, "browser");
    open_page(&mcp_a, None);
    server_card(&user, &a);
    // b works in a session of agent-browser's own alone, another Chrome of the same server.
    let (_b, mcp_b) = other_session(&user);
    done(mcp_b.call(
        "conn_browser",
        json!({"action": "agent_browser_tab_new",
            "arguments": {"url": "https://shop.example.com/help", "session": "work"}}),
    ));

    // a's every tab was the server's own Chrome's: that Chrome closes, the server stays for b.
    user.call("agent.stop", json!({"agent": a})).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(connection(&user, "browser")["running"], true);
}

#[test]
fn a_stopped_server_s_tabs_are_not_closed_by_starting_a_chrome_that_ended() {
    let user = user();
    let (a, _mcp) = tabs_ready_on(&user, &agent_browser_tabbed());
    server_stopped_by_a_review(&user);
    // The user closes its window: Chrome ends, agent-browser's daemon stays.
    window_closed_by_the_user(&user);
    std::thread::sleep(Duration::from_millis(800));

    user.call("agent.stop", json!({"agent": a})).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(relaunches(&user), 0, "a Chrome was started to close a tab");
    assert!(closed_tab_ids(&user).is_empty());
}

#[test]
fn an_agent_browser_session_whose_look_failed_still_keeps_the_tab_it_acted_in() {
    let user = user();
    let mut script = agent_browser_tabbed();
    script["answers"]["agent_browser_click"] =
        json!({"text": "clicked", "visit": "sess=s9-carried", "fails_next_list": true});
    let (a, _mcp_a) = tabs_ready_on(&user, &script);
    // b clicks in a tab of its own, and the list after it fails once.
    let (b, mcp_b) = other_session(&user);
    click_buy(&mcp_b);
    std::thread::sleep(Duration::from_millis(500));

    assert_eq!(
        open_tab_ids(&user),
        ["t1", "t2"],
        "b clicked in a tab of its own"
    );
    user.call("agent.stop", json!({"agent": a})).unwrap();
    std::thread::sleep(Duration::from_millis(2000));
    assert_eq!(
        closed_tab_ids(&user),
        ["t1"],
        "a's tab alone closes; open: {:?}",
        open_tab_ids(&user)
    );
    assert!(browser_running(&user).is_some());
    user.call("agent.stop", json!({"agent": b})).unwrap();
    eventually("the browser closed", || browser_running(&user).is_none());
}

#[test]
fn an_open_session_of_no_one_s_keeps_the_agent_browser_server() {
    let user = user();
    let (a, _mcp) = tabs_ready_on(&user, &agent_browser_tabbed());
    // A session of agent-browser's own runs in the same folder, opened by no agent of Flottille.
    let socket = socket_folder(&user).unwrap().join("work.sock");
    let _work = std::os::unix::net::UnixListener::bind(&socket).unwrap();

    user.call("agent.stop", json!({"agent": a})).unwrap();
    // a's Chrome closes alone; the server and the network stay for the other.
    eventually("a's browser closed", || browser_running(&user).is_none());
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(connection(&user, "browser")["running"], true);
}

#[test]
fn an_agent_browser_tab_action_claims_no_tab_that_was_there() {
    let user = user();
    let (a, _mcp_a) = tabs_ready_on(&user, &agent_browser_tabbed());
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_click": "passes",
            "agent_browser_open": "passes", "agent_browser_close": "passes",
            "agent_browser_tab_new": "passes", "agent_browser_tab_close": "passes"}}),
    )
    .unwrap();
    // b opens a tab and closes it: the browser falls back to a's, which b never acted in.
    let (_b, mcp_b) = other_session(&user);
    help_tab(&mcp_b);
    done(mcp_b.call(
        "conn_browser",
        json!({"action": "agent_browser_tab_close", "arguments": {"tab": "t2"}}),
    ));
    assert_eq!(open_tab_ids(&user), ["t1"]);

    user.call("agent.stop", json!({"agent": a})).unwrap();
    eventually("a's browser closed", || browser_running(&user).is_none());
}

#[test]
fn showing_an_agent_browser_keeps_the_owners_of_its_sessions_of_their_own() {
    let user = user_with_display();
    let _wayland = wayland_socket(&user);
    let (a, _mcp_a) = tabs_ready_on(&user, &agent_browser_tabbed());
    // b works in a session of its own, which a switch of the server's Chrome does not restart.
    let (b, mcp_b) = other_session(&user);
    done(mcp_b.call(
        "conn_browser",
        json!({"action": "agent_browser_tab_new",
            "arguments": {"url": "https://shop.example.com/help", "session": "work"}}),
    ));
    user.call(
        "connection.show_browser",
        json!({"name": "browser", "shown": true}),
    )
    .unwrap();

    user.call("agent.stop", json!({"agent": b})).unwrap();
    // b's every tab in it closes: the session is closed whole.
    eventually("b's session closed", || {
        !logged(&user, "browser", "session_closed").is_empty()
    });
    assert_eq!(connection(&user, "browser")["running"], true);
    // a ends: nothing else runs, and the server stops.
    user.call("agent.stop", json!({"agent": a})).unwrap();
    eventually("the server stops", || {
        connection(&user, "browser")["running"] == false
    });
}

#[test]
fn a_tab_of_no_one_s_never_takes_an_agent_whose_look_failed() {
    let user = user();
    let mut script = agent_browser_tabbed();
    script["answers"]["agent_browser_click"] =
        json!({"text": "clicked", "visit": "sess=s9-carried", "fails_next_list": true});
    let (a, mcp_a) = tabs_ready_on(&user, &script);
    // The user's own tab, then b's click in a tab of its own, whose look fails; a's next look
    // succeeds.
    a_tab_of_no_one_s(&user);
    let (b, mcp_b) = other_session(&user);
    click_buy(&mcp_b);
    open_page(&mcp_a, None);

    user.call("agent.stop", json!({"agent": b})).unwrap();
    eventually("b's tab closed", || closed_tab_ids(&user).len() == 1);
    std::thread::sleep(Duration::from_millis(1000));
    let closed = closed_tab_ids(&user);
    assert_eq!(closed.len(), 1, "b's own alone: {closed:?}");
    assert!(!closed.contains(&"t1".to_owned()) && !closed.contains(&"t9".to_owned()));
    assert!(open_tab_ids(&user).contains(&"t9".to_owned()));
    assert_eq!(connection(&user, "browser")["running"], true);
    let _ = a;
}

#[test]
fn an_agent_s_own_session_closed_with_it_does_not_keep_the_server() {
    let user = user();
    let (a, mcp) = tabs_ready_on(&user, &agent_browser_tabbed());
    // a works in the server's own Chrome and in a session of its own.
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_tab_new",
            "arguments": {"url": "https://shop.example.com/help", "session": "work"}}),
    ));

    user.call("agent.stop", json!({"agent": a})).unwrap();
    // Both close with it; nothing runs that would keep the server.
    eventually("its session closed", || {
        !logged(&user, "browser", "session_closed").is_empty()
    });
    eventually("the server stops", || {
        connection(&user, "browser")["running"] == false
    });
}

// ── A browser that does not answer at once (#2606) ──────────────────────────────────────────

/// The socket of the browser of `user` answers, or cannot be told to: agent-browser's daemon goes
/// on serving its commands, as one busy for a moment does.
fn answers(user: &User, answers: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if answers { 0o755 } else { 0o000 };
    std::fs::set_permissions(
        server_session_socket(user),
        std::fs::Permissions::from_mode(mode),
    )
    .unwrap();
}

/// A session with its page open in `t1`, and another with the help open in `t2`, each looked at.
fn two_sessions_tabs(user: &User, script: &Value) -> ((String, Mcp), (String, Mcp)) {
    let (a, mcp_a) = tabs_ready_on(user, script);
    let (b, mcp_b) = other_session(user);
    help_tab(&mcp_b);
    help_seen(user, &b);
    ((a, mcp_a), (b, mcp_b))
}

/// The look after the action of the session `id` that opened the help.
fn help_seen(user: &User, id: &str) {
    eventually("the look after its action", || {
        browsers_of(user, id)
            .iter()
            .any(|card| card["url"] == "https://shop.example.com/help")
    });
}

#[test]
fn a_browser_that_does_not_answer_at_once_keeps_its_agents_tabs() {
    let user = user();
    let (a, mcp_a) = tabs_ready_on(&user, &agent_browser_tabbed());
    // The user's own tab, `t9`, then b's, the active one.
    a_tab_of_no_one_s(&user);
    let (b, mcp_b) = other_session(&user);
    help_tab(&mcp_b);
    help_seen(&user, &b);
    assert_eq!(open_tab_ids(&user), ["t1", "t9", "t10"]);

    answers(&user, false);
    open_page(&mcp_a, None);
    answers(&user, true);
    assert_eq!(open_tab_ids(&user), ["t1", "t9", "t10"]);
    assert_eq!(active_tab(&user), 0, "a acted in its own tab");
    // It goes on there, and b in its own.
    open_page(&mcp_a, None);
    assert_eq!(open_tab_ids(&user), ["t1", "t9", "t10"]);
    assert_eq!(active_tab(&user), 0);

    user.call("agent.stop", json!({"agent": a})).unwrap();
    eventually("a's tab closed", || open_tab_ids(&user) == ["t9", "t10"]);
    user.call("agent.stop", json!({"agent": b})).unwrap();
    eventually("b's tab closed", || open_tab_ids(&user) == ["t9"]);
}

#[test]
fn an_action_whose_look_was_not_answered_keeps_its_tab() {
    let user = user();
    let mut script = agent_browser_tabbed();
    script["answers"]["agent_browser_click"] = json!({"text": "clicked", "sleep_ms": 1500});
    let (a, _mcp_a) = tabs_ready_on(&user, &script);
    let (b, mcp_b) = other_session(&user);
    std::thread::scope(|scope| {
        let click = scope.spawn(|| click_buy(&mcp_b));
        eventually("b's own tab opened", || open_tab_ids(&user) == ["t1", "t2"]);
        // The click runs: the look before it was answered.
        std::thread::sleep(Duration::from_millis(500));
        answers(&user, false);
        click.join().unwrap();
    });
    // The look after it gave up.
    std::thread::sleep(Duration::from_millis(1500));
    answers(&user, true);

    user.call("agent.stop", json!({"agent": b})).unwrap();
    eventually("b's tab closed", || open_tab_ids(&user) == ["t1"]);
    assert_eq!(closed_tab_ids(&user), ["t2"], "b's own, and no other");
    user.call("agent.stop", json!({"agent": a})).unwrap();
    eventually("the browser closed", || browser_running(&user).is_none());
}

#[test]
fn an_agent_with_no_tab_yet_acts_in_a_new_one_while_its_browser_does_not_answer() {
    let user = user();
    let (_a, _mcp_a) = tabs_ready_on(&user, &agent_browser_tabbed());
    a_tab_of_no_one_s(&user);
    let (b, mcp_b) = other_session(&user);
    answers(&user, false);
    click_buy(&mcp_b);
    click_buy(&mcp_b);
    answers(&user, true);
    assert_eq!(open_tab_ids(&user), ["t1", "t9", "t10"]);

    user.call("agent.stop", json!({"agent": b})).unwrap();
    eventually("b's tab closed", || open_tab_ids(&user) == ["t1", "t9"]);
    assert_eq!(closed_tab_ids(&user), ["t10"]);
}

#[test]
fn an_agent_that_ends_while_its_browser_does_not_answer_has_its_tab_closed_once_it_does() {
    let user = user();
    let ((a, _mcp_a), _b) = two_sessions_tabs(&user, &agent_browser_tabbed());
    answers(&user, false);
    user.call("agent.stop", json!({"agent": a})).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(open_tab_ids(&user), ["t1", "t2"]);
    answers(&user, true);
    eventually("a's tab closed", || open_tab_ids(&user) == ["t2"]);
}

/// A user whose window's watch never looks: only an action tells that a browser ended.
fn unwatched_user() -> User {
    let user = User::with_fake_agent()
        .with_fake_agent_browser(&fake_mcp())
        .with_env("FLOTTILLE_BROWSER_SHOWN_MS", "60000");
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    user
}

#[test]
fn a_browser_that_did_end_still_has_its_tabs_forgotten() {
    let user = unwatched_user();
    let ((a, _mcp_a), (b, mcp_b)) = two_sessions_tabs(&user, &agent_browser_tabbed());
    window_closed_by_the_user(&user);
    std::thread::sleep(Duration::from_millis(300));
    // b's action starts Chrome again, whose first tab is `t1`, as a's was: it is b's now.
    open_page(&mcp_b, None);
    assert_eq!(open_tab_ids(&user), ["t1"]);
    std::thread::sleep(Duration::from_millis(500));

    user.call("agent.stop", json!({"agent": a})).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(closed_tab_ids(&user).is_empty(), "a closed b's tab");
    assert!(browser_running(&user).is_some());
    user.call("agent.stop", json!({"agent": b})).unwrap();
    eventually("the browser closed", || browser_running(&user).is_none());
}

#[test]
fn a_browser_that_ended_and_does_not_answer_gives_no_agent_another_s_tab() {
    let user = unwatched_user();
    let ((a, _mcp_a), (_b, mcp_b)) = two_sessions_tabs(&user, &agent_browser_tabbed());
    window_closed_by_the_user(&user);
    std::thread::sleep(Duration::from_millis(300));
    answers(&user, false);
    // Not refused: its tab went with its Chrome, and the next one gives it another, never the
    // `t1` it starts with, which was a's.
    open_page(&mcp_b, None);
    answers(&user, true);
    assert_eq!(open_tab_ids(&user), ["t1", "t2"]);
    assert_eq!(active_tab(&user), 1);
    std::thread::sleep(Duration::from_millis(500));

    user.call("agent.stop", json!({"agent": a})).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(open_tab_ids(&user).contains(&"t2".to_owned()));
}

// ── An agent-browser browser stops when unused (#1865) ──────────────────────────────────────

/// How long a minute of a browser's idle time lasts in these tests: its ten minutes are a second.
const MINUTE_MS: &str = "100";

/// The agent opens the help in a new tab of agent-browser's session `work`, which starts it.
fn work_tab(mcp: &Mcp) {
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_tab_new",
            "arguments": {"url": "https://shop.example.com/help", "session": "work"}}),
    ));
}

/// The agent's states, by its id.
fn agent_state(user: &User, id: &str) -> String {
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["id"] == id)
        .map(|agent| agent["state"].as_str().unwrap_or_default().to_owned())
        .unwrap_or_default()
}

#[test]
fn an_agent_browser_browser_with_no_call_for_its_idle_time_stops_while_other_agents_run() {
    let user = user().with_env("FLOTTILLE_CONNECTION_MINUTE_MS", MINUTE_MS);
    let (id, mcp) = browser_ready_to_close(&user, &agent_browser_viewed());
    // Another session of another project runs all along, as the browser's own does.
    project(&user, "site");
    let (other, _other_mcp) = session(&user, "site");
    open_page(&mcp, None);
    server_card(&user, &id);
    eventually("the idle browser closes", || {
        browser_running(&user).is_none()
    });
    eventually("its server stops", || {
        connection(&user, "browser")["running"] == false
    });
    eventually("its card folds away", || browsers_of(&user, &id).is_empty());
    assert!(!server_session_socket(&user).exists());
    assert_ne!(agent_state(&user, &id), "ended");
    assert_ne!(agent_state(&user, &other), "ended");
}

#[test]
fn a_shown_agent_browser_browser_is_not_stopped_while_shown() {
    let user = user_with_display()
        .with_env("FLOTTILLE_BROWSER_SHOWN_MS", "60000")
        .with_env("FLOTTILLE_CONNECTION_MINUTE_MS", MINUTE_MS);
    let _wayland = wayland_socket(&user);
    let (id, mcp) = browser_ready_to_close(&user, &agent_browser_viewed());
    open_page(&mcp, Some(true));
    eventually("the card says shown", || {
        server_card(&user, &id)["shown"] == true
    });
    // Twice its idle time with no call: shown, it stays.
    std::thread::sleep(Duration::from_millis(2_500));
    assert_eq!(connection(&user, "browser")["running"], true);
    assert!(browser_running(&user).is_some());
    // Hidden, it counts from then.
    user.call(
        "connection.show_browser",
        json!({"name": "browser", "shown": false}),
    )
    .unwrap();
    let hidden = Instant::now();
    eventually("the hidden browser closes once idle", || {
        browser_running(&user).is_none()
    });
    assert!(hidden.elapsed() >= Duration::from_millis(900));
    eventually("its server stops", || {
        connection(&user, "browser")["running"] == false
    });
}

#[test]
fn a_session_chrome_an_agent_opened_stops_on_its_own_idle_time() {
    // Ten minutes are three seconds.
    let user = user().with_env("FLOTTILLE_CONNECTION_MINUTE_MS", "300");
    let (id, mcp) = tabs_ready_on(&user, &agent_browser_tabbed());
    work_tab(&mcp);
    eventually("a card for the session", || {
        browsers_of(&user, &id)
            .iter()
            .any(|card| card["session"] == "work")
    });
    let opened = Instant::now();
    // The server's own Chrome is used all along; the session's is not.
    while logged(&user, "browser", "session_closed").is_empty() {
        assert!(
            opened.elapsed() < Duration::from_secs(20),
            "the idle session never closed"
        );
        click_buy(&mcp);
        std::thread::sleep(Duration::from_millis(300));
    }
    assert!(opened.elapsed() >= Duration::from_millis(2_900));
    assert_eq!(
        logged(&user, "browser", "session_closed")[0]["session"],
        "work"
    );
    eventually("the session's card folds away", || {
        browsers_of(&user, &id)
            .iter()
            .all(|card| card["session"] != "work")
    });
    // The server's own Chrome, in use, stays, and its server with it.
    assert!(browser_running(&user).is_some());
    assert_eq!(connection(&user, "browser")["running"], true);
    // The next call to the session starts it again, and says so.
    let said = done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_tab_new",
            "arguments": {"url": "https://shop.example.com/help", "session": "work"}}),
    ));
    assert!(
        said.contains("Flottille: the browser was stopped after 10 minutes with no call"),
        "{said}"
    );
    // The server's own was never stopped: nothing is said of it.
    assert!(!click_buy(&mcp).contains("was stopped after"));
}

#[test]
fn the_next_call_after_an_agent_browser_idle_stop_starts_it_again_signed_in_and_says_it_was_stopped()
 {
    let user = user().with_env("FLOTTILLE_CONNECTION_MINUTE_MS", MINUTE_MS);
    let (_, mcp) = browser_ready_to_close(&user, &agent_browser_viewed());
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    open_page(&mcp, None);
    eventually("the idle browser closes", || {
        browser_running(&user).is_none()
    });
    eventually("its server stops", || {
        connection(&user, "browser")["running"] == false
    });
    let profile = logged(&user, "browser", "start").last().unwrap()["config"]["profile"].clone();
    assert!(profile.is_string(), "{profile}");
    let said = open_page(&mcp, None);
    assert!(
        said.contains(
            "Flottille: the browser was stopped after 10 minutes with no call; it started again \
             on its profile, which keeps its sign-ins"
        ),
        "{said}"
    );
    // Started again on the same profile, which holds its sign-ins.
    let started = logged(&user, "browser", "start").last().unwrap().clone();
    assert_eq!(started["config"]["profile"], profile, "{started}");
    assert!(browser_running(&user).is_some());
    // Said once.
    assert!(!click_buy(&mcp).contains("was stopped after"));
}

#[test]
fn the_idle_time_set_on_the_agent_browser_connection_is_the_one_used() {
    let user = user().with_env("FLOTTILLE_CONNECTION_MINUTE_MS", MINUTE_MS);
    browser_declared(
        &user,
        &agent_browser_viewed(),
        json!({}),
        &[],
        json!({"idle_minutes": 30}),
    );
    let (_, mcp) = signed_up(&user);
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_click": "passes",
            "agent_browser_open": "passes", "agent_browser_close": "passes"}}),
    )
    .unwrap();
    restart(&user, "browser");
    assert_eq!(connection(&user, "browser")["idle_minutes"], 30);
    open_page(&mcp, None);
    let opened = Instant::now();
    // Past the default's ten minutes, short of its thirty.
    std::thread::sleep(Duration::from_millis(1_800));
    assert!(browser_running(&user).is_some());
    eventually("the idle browser closes", || {
        browser_running(&user).is_none()
    });
    assert!(opened.elapsed() >= Duration::from_millis(2_900));
    assert!(
        open_page(&mcp, None).contains("stopped after 30 minutes with no call"),
        "the time said is the one set"
    );
}

#[test]
fn an_agent_browser_whose_every_chrome_idled_closes_its_browser_and_its_network() {
    let user = user().with_env("FLOTTILLE_CONNECTION_MINUTE_MS", MINUTE_MS);
    let (_, mcp) = browser_ready_to_close(&user, &agent_browser_viewed());
    open_page(&mcp, None);
    let record = vault_folder(&user).join("network");
    assert!(record.exists(), "no network");
    eventually("its server stops", || {
        connection(&user, "browser")["running"] == false
    });
    // Closed whole, as a browser whose every tab closed is: through agent-browser's command line,
    // its network ended with it.
    eventually("the browser is closed", || {
        !logged(&user, "browser", "close").is_empty()
    });
    eventually("its network ends", || !record.exists());
}

#[test]
fn a_session_the_user_closed_is_not_said_stopped_for_its_idle_time() {
    // Ten minutes are three seconds.
    let user = user().with_env("FLOTTILLE_CONNECTION_MINUTE_MS", "300");
    let (_, mcp) = tabs_ready_on(&user, &agent_browser_tabbed());
    work_tab(&mcp);
    // The user closes the session's window: its Chrome ends, agent-browser's daemon answers on.
    let file = socket_folder(&user).unwrap().join("session-work.json");
    let mut held: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    held["closed"] = json!(true);
    std::fs::write(&file, held.to_string()).unwrap();
    let opened = Instant::now();
    while logged(&user, "browser", "session_closed").is_empty() {
        assert!(
            opened.elapsed() < Duration::from_secs(20),
            "the idle session's daemon was never closed"
        );
        click_buy(&mcp);
        std::thread::sleep(Duration::from_millis(300));
    }
    let said = done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_tab_new",
            "arguments": {"url": "https://shop.example.com/help", "session": "work"}}),
    ));
    assert!(!said.contains("was stopped after"), "{said}");
}

#[test]
fn an_agent_browser_login_s_chrome_counts_its_idle_time_from_the_login_s_end() {
    let user = user().with_env("FLOTTILLE_CONNECTION_MINUTE_MS", MINUTE_MS);
    let until = user.path("login-done");
    browser(
        &user,
        &agent_browser_viewed(),
        json!({"hold": until.to_str().unwrap()}),
    );
    let (_, mcp) = signed_up(&user);
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_click": "passes",
            "agent_browser_open": "passes", "agent_browser_close": "passes"}}),
    )
    .unwrap();
    restart(&user, "browser");
    open_page(&mcp, None);
    // The login lasts more than twice the idle time.
    let started = PathBuf::from(format!("{}.started", until.display()));
    let releasing = until.clone();
    let release = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !started.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(2_500));
        std::fs::write(releasing, "").unwrap();
    });
    done(mcp.call(
        "conn_browser",
        json!({"action": "login", "arguments": {"entry": "shop-test"}}),
    ));
    let ended = Instant::now();
    release.join().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        browser_running(&user).is_some(),
        "closed {:?} after the login ended",
        ended.elapsed()
    );
    eventually("the idle browser closes", || {
        browser_running(&user).is_none()
    });
    assert!(ended.elapsed() >= Duration::from_millis(900));
}

// ── The page's network, read without its secrets (#1911) ─────────────────────────────────────

/// A token in a response's body, shaped as a forge's.
const BODY_TOKEN: &str = "ghp_Z9y8X7w6V5u4T3s2R1q0P9o8N7m6L5k4J3i2";

/// agent-browser's answer, as its MCP server gives it: the command line's JSON as
/// `structuredContent.response`, and a text of its own.
fn ab_answer(text: &str, data: Value) -> Value {
    json!({"text": text, "structured": {"exitCode": 0, "stderr": "",
        "response": {"success": true, "data": data}}})
}

/// `script` whose page made two requests, as agent-browser lists them and details each: an API's
/// JSON sent with the page's token and cookie, which sets a cookie, and a token endpoint.
fn with_traffic(mut script: Value) -> Value {
    for tool in script["tools"].as_array_mut().unwrap() {
        match tool["name"].as_str().unwrap() {
            "agent_browser_network_requests" => {
                tool["inputSchema"]["properties"] = json!({"filter": {"type": "string"},
                    "clear": {"type": "boolean"}, "session": {"type": "string"}})
            }
            "agent_browser_network_request" => {
                tool["inputSchema"]["properties"] = json!({"requestId": {"type": "string"},
                    "session": {"type": "string"}})
            }
            _ => {}
        }
    }
    let items = "https://app.example.com/api/items?page=2&access_token=QUERY-TOKEN-1";
    script["answers"]["agent_browser_network_requests"] = ab_answer(
        "[1] GET https://app.example.com/api/items (Fetch) 200",
        json!({"requests": [
            {"requestId": "1", "method": "GET", "url": items, "resourceType": "Fetch",
                "status": 200},
            {"requestId": "2", "method": "POST", "url": "https://app.example.com/oauth/token",
                "resourceType": "Fetch", "status": 200}
        ]}),
    );
    let mut first = ab_answer(
        "GET https://app.example.com/api/items",
        json!({"requestId": "1", "method": "GET", "url": items, "resourceType": "Fetch",
            "status": 200, "mimeType": "application/json",
            "headers": {"Authorization": "Bearer AUTH-OF-THE-PAGE", "cookie": "sid=COOKIE-SENT"},
            "responseHeaders": {"Set-Cookie": "sid=COOKIE-SET", "content-type": "application/json"},
            "postData": "{\"password\":\"POSTED-PASSWORD\"}",
            "responseBody": format!("{{\"items\":[{{\"name\":\"Invented lamp\"}}],\"owner\":\"{BODY_TOKEN}\"}}")}),
    );
    first["when"] = json!({"requestId": "1"});
    let mut second = ab_answer(
        "POST https://app.example.com/oauth/token",
        json!({"requestId": "2", "method": "POST", "url": "https://app.example.com/oauth/token",
            "status": 200, "mimeType": "application/json",
            "responseBody": "{\"access\":\"OAUTH-BODY-NEVER-SHOWN\"}"}),
    );
    second["when"] = json!({"requestId": "2"});
    script["answers"]["agent_browser_network_request"] = json!({"cases": [first, second]});
    script
}

#[test]
fn an_agent_s_edit_turning_on_agent_browser_network_requests_is_refused_at_once() {
    let user = user();
    browser(&user, &agent_browser("0.43.0"), json!({}));
    let (_, mcp) = signed_up(&user);
    let said = refused(mcp.call(
        "connections",
        json!({"action": "set", "name": "browser",
            "settings": {"agent_browser_network_request": "judged"}}),
    ));
    assert!(said.contains("stays off"), "{said}");
    assert!(
        user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .is_empty(),
        "no request is held for the user"
    );
}

#[test]
fn agent_browser_s_network_read_gives_bodies_and_statuses_and_no_header() {
    let user = user();
    browser(&user, &with_traffic(agent_browser("0.43.0")), json!({}));
    let (_, mcp) = signed_up(&user);
    // Off by default: not listed until the user turns it on.
    user.call("connection.review", json!({"name": "browser"}))
        .unwrap();
    user.call("connection.accept", json!({"name": "browser"}))
        .unwrap();
    let said = refused(mcp.call("conn_browser", json!({"action": "responses"})));
    assert!(said.contains("has not turned it on"), "{said}");
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"responses": "judged"}}),
    )
    .unwrap();
    let said = done(mcp.call(
        "conn_browser",
        json!({"action": "responses", "arguments": {}}),
    ));
    assert!(
        said.contains("GET https://app.example.com/api/items?page=2"),
        "{said}"
    );
    assert!(said.contains("200"), "{said}");
    assert!(said.contains("application/json"), "{said}");
    assert!(said.contains("Invented lamp"), "{said}");
    for never in [
        BODY_TOKEN,
        "QUERY-TOKEN-1",
        "AUTH-OF-THE-PAGE",
        "COOKIE-SENT",
        "COOKIE-SET",
        "POSTED-PASSWORD",
        "OAUTH-BODY-NEVER-SHOWN",
    ] {
        assert!(!said.contains(never), "{never}: {said}");
    }
    assert!(!said.to_lowercase().contains("set-cookie"), "{said}");
    assert!(
        said.contains("POST https://app.example.com/oauth/token"),
        "{said}"
    );
}

#[test]
fn agent_browser_without_its_network_tools_does_not_serve_the_read() {
    // Its default `core` tools: no network_requests, so the switch is off and says why.
    let user = user();
    let mut script = agent_browser("0.43.0");
    script["tools"]
        .as_array_mut()
        .unwrap()
        .retain(|tool| !TRAFFIC.contains(&tool["name"].as_str().unwrap()));
    browser(&user, &script, json!({}));
    let review = user
        .call("connection.review", json!({"name": "browser"}))
        .unwrap();
    let row = review["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["name"] == "responses")
        .cloned()
        .unwrap();
    let why = row["locked"].as_str().unwrap();
    assert!(why.contains("not served"), "{row}");
    assert!(why.contains("--tools core,network"), "{row}");
    assert_eq!(row["unserved"], true, "{row}");
    let refused_on = user
        .call(
            "connection.accept",
            json!({"name": "browser", "actions": {"responses": "judged"}}),
        )
        .unwrap_err();
    assert!(refused_on.1.contains("not served"), "{}", refused_on.1);
}

// ── A session's own tabs (#1937) ─────────────────────────────────────────────────────────────

/// `agent_browser_tabbed`, its tabs switched too, and a session whose page is open, the agents'
/// actions on tabs passed.
fn own_tabs_ready(user: &User) -> (String, Mcp) {
    let mut script = agent_browser_tabbed();
    script["tools"].as_array_mut().unwrap().push(json!({
        "name": "agent_browser_tab_switch", "description": "agent_browser_tab_switch of the browser.",
        "inputSchema": {"type": "object", "properties": {"tab": {"type": "string"}}}}));
    browser(user, &script, json!({}));
    let (id, mcp) = signed_up(user);
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_click": "passes",
            "agent_browser_open": "passes", "agent_browser_close": "passes",
            "agent_browser_tab_new": "passes", "agent_browser_tab_switch": "passes",
            "agent_browser_tab_close": "passes", "agent_browser_tab_list": "passes"}}),
    )
    .unwrap();
    restart(user, "browser");
    open_page(&mcp, None);
    server_card(user, &id);
    (id, mcp)
}

/// The agent of `mcp` opens `url`.
fn opens(mcp: &Mcp, url: &str) -> String {
    done(mcp.call(
        "conn_browser",
        json!({"action": "agent_browser_open", "arguments": {"url": url}}),
    ))
}

/// The place of the fake browser's active tab.
fn active_tab(user: &User) -> u64 {
    browser_running(user)
        .and_then(|held| held["active"].as_u64())
        .unwrap_or_default()
}

#[test]
fn two_agent_browser_sessions_each_see_their_own_page() {
    let user = user();
    let (a, _mcp_a) = own_tabs_ready(&user);
    let a_page = server_card(&user, &a)["url"].clone();
    let (b, mcp_b) = other_session(&user);
    help_tab(&mcp_b);
    eventually("b's card shows b's page", || {
        server_card(&user, &b)["url"] == "https://shop.example.com/help"
    });
    // a's card keeps a's page, though b's tab is the active one.
    assert_eq!(server_card(&user, &a)["url"], a_page);
    assert_eq!(server_card(&user, &a)["owners"], json!([a]));
}

#[test]
fn an_agent_browser_session_that_opens_a_page_after_another_gets_a_tab_of_its_own() {
    let user = user();
    let (_a, mcp_a) = own_tabs_ready(&user);
    let (_b, mcp_b) = other_session(&user);
    opens(&mcp_b, "https://shop.example.com/help");
    // b's page went to a tab of its own, the active one; a's stays.
    assert_eq!(open_tab_ids(&user), ["t1", "t2"]);
    assert_eq!(active_tab(&user), 1);
    // a's next action goes to a's tab, though b's is the active one.
    click_buy(&mcp_a);
    assert_eq!(open_tab_ids(&user), ["t1", "t2"]);
    assert_eq!(active_tab(&user), 0);
}

#[test]
fn switching_to_or_closing_another_agent_browser_session_s_tab_is_refused_naming_it() {
    let user = user();
    let (_a, mcp_a) = own_tabs_ready(&user);
    let (b, mcp_b) = other_session(&user);
    opens(&mcp_b, "https://shop.example.com/help");
    for action in ["agent_browser_tab_switch", "agent_browser_tab_close"] {
        let said = refused(mcp_a.call(
            "conn_browser",
            json!({"action": action, "arguments": {"tab": "t2"}}),
        ));
        assert!(said.contains(&b), "{action}: {said}");
        assert!(said.contains("another session"), "{action}: {said}");
    }
    assert_eq!(open_tab_ids(&user), ["t1", "t2"]);
}

#[test]
fn an_agent_browser_session_s_list_of_tabs_leaves_another_session_s_out() {
    let user = user();
    let (_a, mcp_a) = own_tabs_ready(&user);
    let (_b, mcp_b) = other_session(&user);
    help_tab(&mcp_b);
    assert_eq!(open_tab_ids(&user), ["t1", "t2"]);
    let listed = done(mcp_a.call(
        "conn_browser",
        json!({"action": "agent_browser_tab_list", "arguments": {}}),
    ));
    assert!(listed.contains("[t1]"), "{listed}");
    assert!(!listed.contains("[t2]"), "{listed}");
    assert!(!listed.contains("shop.example.com/help"), "{listed}");
}

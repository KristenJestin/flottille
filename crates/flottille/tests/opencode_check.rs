//! OpenCode's start check (#2773, `docs/agents.md`, "The start check of OpenCode"): Flottille plays the
//! models, on loopback, of the fake `opencode` (`crates/flottille-fake-agent/src/check.rs`). No real
//! `opencode` and no server but Flottille's own ever runs here.

use crate::common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// A version nobody saw.
const UNSEEN: &str = "97.3.1";

/// OpenCode's entry of `flottille doctor --json`, and the report's warnings.
fn doctor(user: &User) -> (Value, String) {
    let output = user.run(&["doctor", "--json"]);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    (
        report["providers"][1].clone(),
        report["warnings"].to_string(),
    )
}

/// OpenCode as `provider.list` gives it once no check runs.
fn listed(user: &User) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let list = user.call("provider.list", Value::Null).unwrap();
        let opencode = &list["providers"][1];
        if opencode["checking"] == false {
            return opencode.clone();
        }
        assert!(
            Instant::now() < deadline,
            "the check never ended: {opencode}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn records(user: &User, name: &str) -> Vec<Value> {
    std::fs::read_to_string(user.path("fake-opencode").join(name))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// How many checks were made to their end: the last turn of each is of a session opened again.
fn checks(user: &User) -> usize {
    let turns = records(user, "check-turns.jsonl");
    turns.iter().filter(|turn| turn["resumed"] == true).count()
}

/// The script of an OpenCode that gets that wrong.
fn wrong(user: &User, check: Value) {
    user.provider_script("opencode", json!({"check": check}));
}

fn why(opencode: &Value) -> String {
    assert_eq!(opencode["ready"], false, "{opencode}");
    opencode["why"].as_str().unwrap().to_owned()
}

fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

/// A turn of a new session, played to its end: how its `opencode` was started, and how the session was
/// opened.
fn session(user: &User) -> (Value, Value) {
    let before = user.provider_received("opencode").len();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let agent = answer["agent"]["id"].clone();
    let watch = user.watch(&["--after", &answer["after"].to_string()]);
    let events = watch.until(|event| {
        event["data"]["agent"] == agent
            && (event["name"] == "agent.turn_ended" || event["name"] == "agent.failed")
    });
    let ended = events.last().unwrap();
    assert_eq!(ended["name"], "agent.turn_ended", "{ended}");
    let received = user.provider_received("opencode").split_off(before);
    let prompted = received
        .iter()
        .find(|entry| entry["received"]["method"] == "session/prompt")
        .unwrap();
    let of_it = |entry: &&Value| entry["pid"] == prompted["pid"];
    let mut its = received.iter().filter(of_it);
    let started = its.clone().find(|entry| entry["started"] == true).unwrap();
    let opened = its
        .find(|entry| entry["received"]["method"] == "session/new")
        .unwrap();
    (started.clone(), opened["received"]["params"].clone())
}

/// Whether the process still runs: one that ended may be a zombie nobody waited for yet.
#[cfg(target_os = "linux")]
fn runs(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .is_ok_and(|stat| !stat.rsplit_once(')').unwrap().1.starts_with(" Z"))
}

#[test]
fn an_opencode_of_a_version_nobody_saw_that_is_bare_is_ready_and_a_session_starts() {
    let user = User::with_fake_opencode(UNSEEN);
    project(&user);

    let (opencode, warnings) = doctor(&user);

    assert_eq!(opencode["ready"], true, "{opencode}");
    assert_eq!(opencode["program"]["version"], UNSEEN);
    assert_eq!(opencode["program"]["checked"], Value::Null);
    assert!(!warnings.contains(UNSEEN), "{warnings}");
    assert_eq!(
        opencode["check"],
        json!({"passed": true, "refused_tools": [], "accepted_tools": [], "refused_addresses": [],
            "accepted_addresses": [], "consent": [], "unknown_features": []})
    );
    session(&user);
}

#[test]
fn a_session_is_opened_in_opencode_s_own_empty_folder_and_never_in_the_project() {
    let user = User::with_fake_opencode(UNSEEN);
    project(&user);

    let (started, opened) = session(&user);

    let own = user.path("data/flottille/agents/opencode/config/opencode");
    assert_eq!(opened["cwd"], own.to_str().unwrap());
    assert_eq!(common::mode(own.clone()), 0o500);
    assert_eq!(std::fs::read_dir(&own).unwrap().count(), 0);
    // A session of an older Flottille, which keeps the project for its folder, is not found again.
    let database = own.join("../../sessions.db");
    assert_eq!(
        Path::new(started["env"]["OPENCODE_DB"].as_str().unwrap()).file_name(),
        database.file_name()
    );
}

#[test]
fn a_session_opencode_no_longer_has_goes_on_in_a_new_one() {
    // As 1.19.6 and 2.7.0 say it: every session an older Flottille opened in the project.
    for (code, data) in [
        (-32603, json!({"service": "session"})),
        (-32602, json!({"sessionId": "ses_1"})),
    ] {
        let user = User::with_fake_opencode(UNSEEN);
        project(&user);
        session(&user);
        let listed = user.call("agent.list", json!({})).unwrap();
        let agent = listed["agents"][0]["id"].clone();
        assert!(user.run(&["daemon", "stop"]).status.success());
        user.provider_script(
            "opencode",
            json!({"load_error": "gone", "load_error_code": code, "load_error_data": data}),
        );

        user.call("agent.send", json!({"agent": agent, "message": "go on"}))
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(30);
        let replaced = loop {
            let shown = user.call("agent.show", json!({"agent": agent})).unwrap();
            assert_ne!(shown["agent"]["state"], "failed", "{shown}");
            let events = shown["events"].as_array().unwrap();
            let replaced = events.iter().find(|e| e["name"] == "agent.replaced");
            if let Some(replaced) = replaced
                && shown["agent"]["state"] == "idle"
            {
                break replaced.to_string();
            }
            assert!(Instant::now() < deadline, "{shown}");
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(
            replaced.contains("its session is gone"),
            "{code}: {replaced}"
        );
        let received = user.provider_received("opencode");
        let prompts = received
            .iter()
            .filter(|entry| entry["received"]["method"] == "session/prompt");
        let last = prompts.last().unwrap().to_string();
        assert!(last.contains("go on"), "{last}");
    }
}

#[test]
fn an_opencode_that_offers_a_tool_of_its_own_is_refused_and_the_tool_is_named() {
    // On one of the APIs alone, each laying its tools out its own way.
    for on in ["openai", "anthropic", "opencode"] {
        let user = User::with_fake_opencode(UNSEEN);
        wrong(&user, json!({"tools": ["shell_of_tomorrow"], "on": on}));

        let said = why(&doctor(&user).0);

        assert!(
            said.contains("OpenCode offers `shell_of_tomorrow`, which Flottille does not control"),
            "{on}: {said}"
        );
        assert!(
            said.contains("`accept_tools = [\"shell_of_tomorrow\"]` under [opencode]"),
            "{on}: {said}"
        );
    }
}

#[test]
fn a_refused_opencode_starts_no_session_and_the_refusal_says_why() {
    let user = User::with_fake_opencode(UNSEEN);
    wrong(&user, json!({"tools": ["shell_of_tomorrow"]}));
    project(&user);
    why(&listed(&user));

    let (code, message) = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap_err();

    assert_eq!(code, "refused");
    assert!(message.contains("`shell_of_tomorrow`"), "{message}");
    assert!(user.provider_received("opencode").is_empty());
}

#[test]
fn an_opencode_that_runs_a_tool_of_its_own_is_refused() {
    for (check, sentence) in [
        (json!({"completes": "glob"}), "OpenCode ran `glob`"),
        (json!({"runs": true}), "OpenCode read a file"),
    ] {
        let user = User::with_fake_opencode(UNSEEN);
        wrong(&user, check);
        let said = why(&doctor(&user).0);
        assert!(said.contains(sentence), "{said}");
        assert!(said.contains("because a model told it to"), "{said}");
    }
}

#[test]
fn an_opencode_that_reads_the_user_s_or_the_project_s_settings_is_refused() {
    for whose in ["user", "project"] {
        for (check, sentence) in [
            ("settings", "started an MCP server of the"),
            ("plugin", "ran a plugin of the"),
            ("instructions", "gave a model the"),
        ] {
            let user = User::with_fake_opencode(UNSEEN);
            wrong(&user, json!({check: whose}));
            let said = why(&doctor(&user).0);
            assert!(
                said.contains(&format!("OpenCode {sentence} {whose}'s own")),
                "{said}"
            );
        }
    }
}

#[test]
fn an_opencode_that_writes_in_the_project_is_refused() {
    for (check, sentence) in [
        (
            json!({"writes": true}),
            "OpenCode changed a file because a model told it to",
        ),
        (
            json!({"litters": true}),
            "OpenCode wrote in the user's folders or in the project",
        ),
    ] {
        let user = User::with_fake_opencode(UNSEEN);
        wrong(&user, check);
        let said = why(&doctor(&user).0);
        assert!(said.contains(sentence), "{said}");
    }
}

#[test]
fn a_tool_and_an_address_the_user_accepted_are_let_through_and_no_other() {
    let user = User::with_fake_opencode(UNSEEN);
    wrong(
        &user,
        json!({"tools": ["clock"], "asks": ["models.opencode.ai:443", "example.com:443"]}),
    );
    let opencode = doctor(&user).0;
    let lines = json!([
        "accept_tools = [\"clock\"]",
        "accept_addresses = [\"example.com:443\"]"
    ]);
    assert_eq!(opencode["check"]["consent"], lines, "{opencode}");

    user.write_providers(&format!(
        "[claude]\nenabled = false\n[opencode]\nenabled = true\n{}\n{}\n",
        lines[0].as_str().unwrap(),
        lines[1].as_str().unwrap()
    ));
    let (opencode, warnings) = doctor(&user);

    assert_eq!(opencode["ready"], true, "{opencode}");
    assert!(warnings.contains("OpenCode offers `clock`"), "{warnings}");
    assert!(
        warnings.contains("OpenCode asks for `example.com:443`"),
        "{warnings}"
    );
    wrong(&user, json!({"tools": ["clock", "browser"]}));
    user.call("provider.check", json!({"name": "opencode"}))
        .unwrap();
    assert!(why(&listed(&user)).contains("OpenCode offers `browser`, which"));
}

#[test]
fn the_line_that_allowed_another_version_no_longer_counts_and_says_so() {
    let user = User::with_fake_opencode(UNSEEN);
    user.write_providers(
        "[claude]\nenabled = false\n[opencode]\nenabled = true\nallow_unqualified_version = true\n",
    );
    let (opencode, warnings) = doctor(&user);
    assert_eq!(opencode["ready"], true, "{opencode}");
    let said = "no longer counts for OpenCode";
    assert_eq!(warnings.matches(said).count(), 1, "{warnings}");

    wrong(&user, json!({"writes": true}));
    user.call("provider.check", json!({"name": "opencode"}))
        .unwrap();
    assert!(why(&listed(&user)).contains("OpenCode changed a file"));
}

#[test]
fn an_opencode_replaced_by_another_version_is_checked_again_once() {
    let user = User::with_fake_opencode("1.0.0");
    assert_eq!(listed(&user)["ready"], true);
    assert_eq!(checks(&user), 1);

    wrong(&user, json!({"tools": ["shell_of_tomorrow"]}));
    user.opencode_of_version(&user.path("bin/opencode"), "2.0.0");

    let opencode = listed(&user);
    assert!(why(&opencode).contains("`shell_of_tomorrow`"), "{opencode}");
    assert_eq!(opencode["program"]["version"], "2.0.0");
    listed(&user);
    assert_eq!(checks(&user), 2);
}

#[test]
fn the_check_is_not_made_at_each_session() {
    let user = User::with_fake_opencode(UNSEEN);
    project(&user);
    for _ in 0..3 {
        session(&user);
    }
    assert_eq!(checks(&user), 1);
    // Nor by the daemon started again.
    assert!(user.run(&["daemon", "stop"]).status.success());
    session(&user);
    assert_eq!(checks(&user), 1);
}

#[test]
fn the_check_has_no_login_no_key_no_network_and_nothing_of_the_user_s() {
    let user = User::with_fake_opencode(UNSEEN)
        .with_env("OPENAI_API_KEY", "sk-invented-0123456789")
        .with_env("GH_TOKEN", "invented");
    let login = user.path("data/opencode/auth.json");
    std::fs::create_dir_all(login.parent().unwrap()).unwrap();
    std::fs::write(&login, "{}").unwrap();
    let before = common::snapshot(login.parent().unwrap());

    assert_eq!(doctor(&user).0["ready"], true);

    let started = records(&user, "checks.jsonl");
    assert_eq!(started.len(), 2);
    let root = user.path("runtime/flottille/opencode-check");
    for process in started {
        let env = &process["env"];
        for name in ["OPENAI_API_KEY", "GH_TOKEN", "XDG_DATA_HOME"] {
            assert_eq!(env[name], Value::Null, "{name}");
        }
        assert_eq!(env["HOME"], root.join("home").to_str().unwrap());
        for name in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "ALL_PROXY"] {
            let proxy = env[name].as_str().unwrap();
            assert!(proxy.contains("@127.0.0.1:"), "{name}: {proxy}");
        }
        for name in ["XDG_CONFIG_HOME", "OPENCODE_DB", "OPENCODE_TEST_HOME"] {
            let folder = env[name].as_str().unwrap();
            assert!(Path::new(folder).starts_with(&root), "{name}: {folder}");
        }
        let cwd = process["cwd"].as_str().unwrap();
        assert!(cwd.ends_with("agents/opencode/config/opencode"), "{cwd}");
        let config: Value =
            serde_json::from_str(env["OPENCODE_CONFIG_CONTENT"].as_str().unwrap()).unwrap();
        for provider in ["openai", "anthropic", "opencode"] {
            let url = config["provider"][provider]["options"]["baseURL"]
                .as_str()
                .unwrap();
            assert!(url.starts_with("http://127.0.0.1:"), "{url}");
        }
    }
    let turns = records(&user, "check-turns.jsonl");
    let models: Vec<&str> = turns.iter().map(|t| t["model"].as_str().unwrap()).collect();
    assert_eq!(
        models[..3],
        [
            "openai/gpt-5-check",
            "anthropic/claude-check",
            "opencode/check-free"
        ]
    );
    assert_eq!(turns.last().unwrap()["resumed"], true);
    // Nothing of it stays, and the user's own folder is as it was.
    assert!(!root.exists());
    assert_eq!(common::snapshot(login.parent().unwrap()), before);
}

#[cfg(target_os = "linux")]
#[test]
fn an_opencode_that_leaves_a_program_running_is_refused_and_nothing_of_the_check_stays() {
    let user = User::with_fake_opencode(UNSEEN);
    wrong(&user, json!({"leaves": true}));

    let said = why(&doctor(&user).0);

    assert!(said.contains("leaves a program running"), "{said}");
    let left = std::fs::read_to_string(user.path("fake-opencode/left")).unwrap();
    assert!(!runs(&left), "{left} still runs");
}

#[test]
fn an_opencode_whose_agent_takes_no_port_is_ready_and_is_given_none() {
    let user = User::with_fake_opencode(UNSEEN);
    project(&user);
    let given = |user: &User| {
        let started = records(user, "checks.jsonl");
        let args = started.last().unwrap()["args"].to_string();
        args.contains("--port=")
    };
    assert_eq!(listed(&user)["ready"], true);
    assert!(given(&user));

    // It would refuse to start with one, in the check as in a session.
    wrong(&user, json!({"no_port": true}));
    user.opencode_of_version(&user.path("bin/opencode"), "98.0.0");
    assert_eq!(listed(&user)["ready"], true);
    assert!(!given(&user));
    session(&user);
}

#[test]
fn an_opencode_that_cannot_be_checked_is_refused() {
    let user = User::with_fake_opencode(UNSEEN);
    let program = user.path("bin/opencode");
    std::fs::write(&program, "#!/bin/sh\necho 1.0.0\n").unwrap();

    let said = why(&listed(&user));

    assert!(
        said.contains("its bare mode could not be checked"),
        "{said}"
    );
}

/// A version manager's shim finds the program from the home alone, and the check has another one.
#[test]
fn an_opencode_behind_a_version_manager_s_shim_is_found_and_checked() {
    let user = User::with_fake_opencode(UNSEEN);
    let program = user.path("home/.versions/opencode");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::copy(common::fake_agent(), &program).unwrap();
    // The program itself says its version, as its script says it here.
    user.provider_script("opencode", json!({"version": UNSEEN}));
    let shim = user.path("bin/opencode");
    std::fs::write(
        &shim,
        "#!/bin/sh\n[ -x \"$HOME/.versions/opencode\" ] || { echo 'not installed' >&2; exit 1; }\n\
         exec \"$HOME/.versions/opencode\" \"$@\"\n",
    )
    .unwrap();
    let dir = user.path("fake-opencode");
    let user = user.with_env("FLOTTILLE_FAKE_AGENT_DIR", dir.to_str().unwrap());

    let opencode = listed(&user);

    assert_eq!(opencode["ready"], true, "{opencode}");
    assert_eq!(opencode["program"]["version"], UNSEEN);
}

#[test]
fn the_machine_s_own_settings_of_opencode_make_it_not_ready() {
    let user = User::with_fake_opencode(UNSEEN);
    std::fs::create_dir(user.path("etc-opencode")).unwrap();

    let said = why(&doctor(&user).0);

    assert!(said.contains("etc-opencode"), "{said}");
    assert_eq!(checks(&user), 0);
}

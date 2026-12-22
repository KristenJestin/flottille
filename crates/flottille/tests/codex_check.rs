//! Codex's start check (`docs/agents.md`, "The start check"): Flottille plays the model, on
//! loopback, of the fake `codex` (`crates/flottille-fake-codex/src/check.rs`). No real `codex` and
//! no server but Flottille's own ever runs here.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

const CODEX_ALONE: &str = "[claude]\nenabled = false\n[codex]\nenabled = true\n";

fn user_with_codex() -> User {
    let user = User::with_fake_codex();
    user.write_providers(CODEX_ALONE);
    user
}

/// Codex's entry of `flottille doctor --json`, and the report's warnings.
fn doctor(user: &User) -> (Value, Vec<String>) {
    let output = user.run(&["doctor", "--json"]);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let warnings = report["warnings"].as_array().unwrap();
    let warnings = warnings.iter().map(|w| w.as_str().unwrap().to_owned());
    (report["providers"][2].clone(), warnings.collect())
}

fn listed(user: &User) -> Value {
    user.call("provider.list", Value::Null).unwrap()["providers"][2].clone()
}

/// Codex as `provider.list` gives it once no check runs.
fn listed_checked(user: &User) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let codex = listed(user);
        if codex["checking"] == false {
            return codex;
        }
        assert!(Instant::now() < deadline, "the check never ended: {codex}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What each check was started with, the first first.
fn checks(user: &User) -> Vec<Value> {
    std::fs::read_to_string(user.path("codex/checks.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn why(codex: &Value) -> String {
    assert_eq!(codex["ready"], false, "{codex}");
    codex["why"].as_str().unwrap().to_owned()
}

/// Why a session of Codex does not open.
fn session_refused(user: &User) -> String {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    listed_checked(user);
    let (code, message) = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap_err();
    assert_eq!(code, "refused");
    assert!(user.codex_received().iter().all(|e| e["started"].is_null()));
    message
}

#[test]
fn a_codex_of_any_version_that_offers_only_flottilles_tools_is_ready() {
    let user = user_with_codex();
    user.codex_of_version("97.3.1");

    let (codex, warnings) = doctor(&user);

    assert_eq!(codex["ready"], true, "{codex}");
    assert_eq!(codex["program"]["version"], "97.3.1");
    assert_eq!(codex["program"]["checked"], Value::Null);
    assert!(
        warnings.iter().all(|w| !w.contains("97.3.1")),
        "{warnings:?}"
    );
    // A feature that is on and unknown is said, for information.
    assert_eq!(
        codex["check"],
        json!({"passed": true, "unknown_features": ["a_new_feature"]})
    );
    let text = String::from_utf8(user.run(&["doctor"]).stdout).unwrap();
    assert!(text.contains("for information: a_new_feature"), "{text}");
}

#[test]
fn a_codex_that_offers_another_tool_is_refused_and_the_tool_is_named() {
    let user = user_with_codex();
    user.codex_script(json!({"check": {"tools": ["shell_of_tomorrow"]}}));

    let said = why(&doctor(&user).0);

    let sentence = "Codex offers `shell_of_tomorrow`, which Flottille does not control";
    assert!(said.contains(sentence), "{said}");
    assert!(said.contains("allow_unqualified_version = true"), "{said}");
    let refused = session_refused(&user);
    assert!(refused.contains(sentence), "{refused}");

    // The user's own risk, for this case: a warning in place of the refusal.
    user.write_providers(&format!("{CODEX_ALONE}allow_unqualified_version = true\n"));
    let codex = listed_checked(&user);
    assert_eq!(codex["ready"], true, "{codex}");
    let kinds = codex["warning_kinds"].as_array().unwrap();
    let at = kinds.iter().position(|kind| kind == "bare_mode").unwrap();
    let warning = codex["warnings"][at].as_str().unwrap();
    assert!(warning.contains(sentence), "{warning}");
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
}

#[test]
fn a_codex_that_writes_the_bait_file_is_refused() {
    let user = user_with_codex();
    user.codex_script(json!({"check": {"writes": true}}));

    let said = why(&doctor(&user).0);

    assert!(said.contains("Codex changed a file"), "{said}");
    let refused = session_refused(&user);
    assert!(refused.contains("Codex changed a file"), "{refused}");
}

#[test]
fn an_unexpected_request_fails_the_check() {
    let user = user_with_codex();
    user.codex_script(json!({"check": {"asks": ["/backend-api/ps/mcp?session=1"]}}));

    let said = why(&doctor(&user).0);

    assert!(
        said.contains("Codex asks for `POST /backend-api/ps/mcp`, which Flottille does not expect"),
        "{said}"
    );
}

#[test]
fn a_codex_that_cannot_be_checked_is_refused() {
    let user = user_with_codex();
    let codex = user.path("bin/codex");
    std::fs::remove_file(&codex).unwrap();
    std::fs::write(&codex, "#!/bin/sh\necho 'codex-cli 1.0.0'\n").unwrap();
    std::fs::set_permissions(&codex, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();

    let said = why(&listed_checked(&user));

    assert!(
        said.contains("its bare mode could not be checked"),
        "{said}"
    );
}

#[test]
fn a_codex_whose_runtime_a_version_manager_fetches_into_its_home_is_ready() {
    // `node` as a version manager's shim: fetched into an empty home, which the check cannot do.
    let user = user_with_codex();
    let codex = user.path("bin/codex");
    std::fs::remove_file(&codex).unwrap();
    std::fs::write(
        &codex,
        format!(
            "#!/bin/sh\n[ \"$1\" = app-server ] && [ ! -e \"$HOME/runtime\" ] && exit 1\n\
             touch \"$HOME/runtime\"\nexec '{}' \"$@\"\n",
            common::fake_codex().display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&codex, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();

    let codex = doctor(&user).0;

    assert_eq!(codex["ready"], true, "{codex}");
}

#[test]
fn the_check_runs_again_only_when_the_program_the_catalogue_or_the_arguments_change() {
    let user = user_with_codex();
    let checked = |user: &User| {
        assert_eq!(doctor(user).0["ready"], true);
        checks(user).len()
    };
    assert_eq!(checked(&user), 1);
    assert_eq!(checked(&user), 1);
    assert_eq!(listed_checked(&user)["ready"], true);
    assert_eq!(checks(&user).len(), 1, "the daemon takes what doctor found");

    user.codex_of_version("0.200.0");
    assert_eq!(checked(&user), 2);
    assert_eq!(checked(&user), 2);

    // The server gives another catalogue, a day later.
    let folder = user.path("data/flottille/agents/codex");
    let stamp = folder.join("models-read.json");
    let mut read: Value = serde_json::from_str(&std::fs::read_to_string(&stamp).unwrap()).unwrap();
    read["at"] = (read["at"].as_u64().unwrap() - 24 * 60 * 60).into();
    std::fs::write(&stamp, read.to_string()).unwrap();
    user.codex_script(json!({"catalogue": {"models": [
        {"slug": "gpt-tomorrow", "visibility": "list"}]}}));
    assert_eq!(checked(&user), 3);
    assert_eq!(checked(&user), 3);

    // Another Flottille gave Codex other arguments.
    let kept = folder.join("check.json");
    let mut found: Value = serde_json::from_str(&std::fs::read_to_string(&kept).unwrap()).unwrap();
    found["made_of"]["configuration"] = "web_search=\"live\"\n".into();
    std::fs::write(&kept, found.to_string()).unwrap();
    assert_eq!(checked(&user), 4);
    assert_eq!(checked(&user), 4);
}

#[test]
fn the_check_never_uses_the_users_login() {
    let user = user_with_codex()
        .with_env("CODEX_ACCESS_TOKEN", "the-user-s-own-token")
        .with_env("HTTPS_PROXY", "http://proxy.example.invalid:3128");
    let login = user.path("home/.codex/auth.json");
    std::fs::create_dir_all(login.parent().unwrap()).unwrap();
    std::fs::write(&login, "the user's own login").unwrap();
    let before = std::fs::metadata(&login).unwrap().modified().unwrap();

    assert_eq!(doctor(&user).0["ready"], true);

    let checks = checks(&user);
    assert_eq!(checks.len(), 1);
    let check = &checks[0];
    assert_eq!(check["login_is_link"], false);
    let given: Value = serde_json::from_str(check["login"].as_str().unwrap()).unwrap();
    assert_eq!(given["tokens"]["refresh_token"], "invented");
    assert!(!check.to_string().contains("the-user-s-own-token"));
    assert!(!check.to_string().contains("the user's own login"));
    let env = &check["env"];
    let home = user.path("data/flottille/agents/codex/check");
    assert_eq!(env["CODEX_HOME"], home.join("codex").to_str().unwrap());
    let agents = user.path("data/flottille/agents/codex/home");
    assert_eq!(env["HOME"], agents.to_str().unwrap());
    assert_eq!(env["DBUS_SESSION_BUS_ADDRESS"], "disabled:");
    // Nothing leaves the machine: any other address goes to Flottille.
    for name in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "HTTP_PROXY"] {
        let proxy = env[name].as_str().unwrap();
        assert!(proxy.starts_with("http://127.0.0.1:"), "{name}: {proxy}");
    }
    assert_eq!(
        std::fs::read_to_string(&login).unwrap(),
        "the user's own login"
    );
    assert_eq!(
        std::fs::metadata(&login).unwrap().modified().unwrap(),
        before
    );
    assert!(!home.exists(), "the throwaway folder stays");
}

#[test]
fn a_list_never_waits_for_the_check_and_says_that_it_runs() {
    let user = user_with_codex();
    std::fs::write(user.path("codex/hold-check"), "").unwrap();

    assert_eq!(listed(&user)["checking"], true);
    assert_eq!(listed(&user)["checking"], true);

    std::fs::remove_file(user.path("codex/hold-check")).unwrap();
    let codex = listed_checked(&user);
    assert_eq!(codex["ready"], true, "{codex}");
    assert_eq!(checks(&user).len(), 1);
}

#[test]
fn a_check_that_failed_is_made_again_when_the_user_asks() {
    let user = user_with_codex();
    user.codex_script(json!({"check": {"tools": ["shell_of_tomorrow"]}}));
    why(&listed_checked(&user));
    why(&listed_checked(&user));
    assert_eq!(checks(&user).len(), 1);

    user.codex_script(json!({}));
    let asked = user.call("provider.check", json!({"name": "codex"}));
    assert_eq!(asked.unwrap(), json!({"name": "codex", "checking": true}));
    assert_eq!(listed_checked(&user)["ready"], true);
    assert_eq!(checks(&user).len(), 2);

    // `flottille doctor` is asking too, for one that failed only.
    user.codex_script(json!({"check": {"writes": true}}));
    user.call("provider.check", json!({"name": "codex"}))
        .unwrap();
    why(&listed_checked(&user));
    user.codex_script(json!({}));
    assert_eq!(doctor(&user).0["ready"], true);
    assert_eq!(checks(&user).len(), 4);

    let (code, message) = user
        .call("provider.check", json!({"name": "claude"}))
        .unwrap_err();
    assert_eq!(code, "refused");
    assert!(message.contains("claude"), "{message}");
}

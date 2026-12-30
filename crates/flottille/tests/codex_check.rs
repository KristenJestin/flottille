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

fn records(user: &User, name: &str) -> Vec<Value> {
    std::fs::read_to_string(user.path(name))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// What each process of a check was started with, the first first.
fn processes(user: &User) -> Vec<Value> {
    records(user, "codex/checks.jsonl")
}

/// How many checks were made to their end: the last process of one has an API key.
fn checks(user: &User) -> usize {
    let processes = processes(user);
    let last = processes
        .iter()
        .filter(|process| process["login"].as_str().unwrap().contains("apikey"));
    last.count()
}

/// The script of a Codex that gets that wrong.
fn wrong(user: &User, check: Value) {
    user.codex_script(json!({"check": check}));
}

fn write_program(file: &std::path::Path, text: &str) {
    let _ = std::fs::remove_file(file);
    std::fs::write(file, text).unwrap();
    std::fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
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
        json!({"passed": true, "refused_tools": [], "accepted_tools": [], "refused_addresses": [],
            "accepted_addresses": [], "consent": [], "unknown_features": ["a_new_feature"]})
    );
    let text = String::from_utf8(user.run(&["doctor"]).stdout).unwrap();
    assert!(text.contains("for information: a_new_feature"), "{text}");
}

#[test]
fn a_codex_that_offers_another_tool_is_refused_and_the_tool_is_named() {
    let user = user_with_codex();
    wrong(&user, json!({"tools": ["shell_of_tomorrow"]}));

    let said = why(&doctor(&user).0);

    let sentence = "Codex offers `shell_of_tomorrow`, which Flottille does not control";
    assert!(said.contains(sentence), "{said}");
    assert!(
        said.contains("`accept_tools = [\"shell_of_tomorrow\"]` under [codex]"),
        "{said}"
    );
    let refused = session_refused(&user);
    assert!(refused.contains(sentence), "{refused}");
}

#[test]
fn a_tool_the_user_accepted_by_name_is_let_through_and_no_other() {
    let user = user_with_codex();
    wrong(&user, json!({"tools": ["exec_command"]}));
    user.write_providers(&format!("{CODEX_ALONE}accept_tools = [\"exec_command\"]\n"));

    let (codex, warnings) = doctor(&user);

    assert_eq!(codex["ready"], true, "{codex}");
    assert_eq!(codex["check"]["accepted_tools"], json!(["exec_command"]));
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("Codex offers `exec_command`") && w.contains("you accepted")),
        "{warnings:?}"
    );
    let listed = listed_checked(&user);
    let kinds = listed["warning_kinds"].as_array().unwrap();
    assert!(kinds.contains(&"bare_mode".into()), "{listed}");

    // Another one found later is refused again.
    wrong(&user, json!({"tools": ["exec_command", "clock"]}));
    user.call("provider.check", json!({"name": "codex"}))
        .unwrap();
    let said = why(&listed_checked(&user));
    assert!(said.contains("Codex offers `clock`, which"), "{said}");
    assert!(
        said.contains("`accept_tools = [\"exec_command\", \"clock\"]`"),
        "{said}"
    );
}

#[test]
fn the_old_override_no_longer_silences_the_check_and_says_so_once() {
    let user = user_with_codex();
    wrong(&user, json!({"tools": ["shell_of_tomorrow"]}));
    user.write_providers(&format!("{CODEX_ALONE}allow_unqualified_version = true\n"));

    let (codex, warnings) = doctor(&user);

    assert!(why(&codex).contains("shell_of_tomorrow"), "{codex}");
    let said = warnings
        .iter()
        .filter(|w| w.contains("no longer counts for Codex"));
    assert_eq!(said.count(), 1, "{warnings:?}");
    let refused = session_refused(&user);
    assert!(refused.contains("shell_of_tomorrow"), "{refused}");
}

/// What `codex --version` just said no longer serves.
fn some_seconds_later(user: &User) {
    let file = user.path("data/flottille/agents/codex/version.json");
    let mut said: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    said["at"] = (said["at"].as_u64().unwrap() - 10).into();
    std::fs::write(file, said.to_string()).unwrap();
}

#[test]
fn an_address_the_user_accepted_is_let_through_and_no_other() {
    let user = user_with_codex();
    wrong(&user, json!({"asks": ["/backend-api/new/one"]}));
    let codex = doctor(&user).0;
    let line = "accept_addresses = [\"chatgpt.com/backend-api/new/one\"]";
    assert_eq!(codex["check"]["consent"], json!([line]));
    assert!(
        why(&codex).contains(&format!("`{line}` under [codex]")),
        "{codex}"
    );

    user.write_providers(&format!("{CODEX_ALONE}{line}\n"));
    let (codex, warnings) = doctor(&user);
    assert_eq!(codex["ready"], true, "{codex}");
    let said = "Codex asks for `chatgpt.com/backend-api/new/one`";
    assert!(
        warnings
            .iter()
            .any(|w| w.contains(said) && w.contains("you accepted")),
        "{warnings:?}"
    );

    wrong(
        &user,
        json!({"asks": ["/backend-api/new/one", "/backend-api/new/two"]}),
    );
    user.call("provider.check", json!({"name": "codex"}))
        .unwrap();
    let said = why(&listed_checked(&user));
    assert!(
        said.contains("asks for `chatgpt.com/backend-api/new/two`, which"),
        "{said}"
    );
}

#[test]
fn a_version_that_cannot_be_read_is_said_and_takes_no_pass_away() {
    let user = user_with_codex();
    write_program(
        &user.path("bin/codex"),
        &format!(
            "#!/bin/sh\n[ \"$1\" = --version ] || exec '{}' \"$@\"\n\
             echo asked >> '{asked}'\n[ ! -e '{broken}' ] && echo 'codex-cli 1.0.0'\n",
            common::fake_codex().display(),
            asked = user.path("asked").display(),
            broken = user.path("broken").display(),
        ),
    );
    assert_eq!(listed_checked(&user)["ready"], true);
    // What it just said serves the processes that ask one after another.
    for _ in 0..4 {
        listed(&user);
    }
    let asked = std::fs::read_to_string(user.path("asked")).unwrap();
    assert!(asked.lines().count() < 5, "{asked}");

    std::fs::write(user.path("broken"), "").unwrap();
    some_seconds_later(&user);
    let codex = listed(&user);
    assert!(why(&codex).contains("did not say its version"), "{codex}");
    assert_eq!(codex["checking"], false);

    std::fs::remove_file(user.path("broken")).unwrap();
    let codex = listed(&user);
    assert_eq!(
        (&codex["ready"], &codex["checking"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(checks(&user), 1);
}

#[test]
fn a_codex_upgraded_behind_the_same_command_is_checked_again() {
    let user = user_with_codex();
    // A version manager's shim: the command never changes, what it starts does.
    let (one, two) = (user.path("codex-one"), user.path("codex-two"));
    std::fs::copy(common::fake_codex(), user.path("real-codex")).unwrap();
    for (program, version) in [(&one, "1.0.0"), (&two, "2.0.0")] {
        write_program(
            program,
            &format!(
                "#!/bin/sh\n[ \"$1\" = --version ] && {{ echo 'codex-cli {version}'; exit 0; }}\n\
                 exec '{}' \"$@\"\n",
                user.path("real-codex").display()
            ),
        );
    }
    let chosen = user.path("chosen");
    std::fs::write(&chosen, one.to_str().unwrap()).unwrap();
    write_program(
        &user.path("bin/codex"),
        &format!(
            "#!/bin/sh\nread -r at < '{}' || :\nexec \"$at\" \"$@\"\n",
            chosen.display()
        ),
    );
    let codex = listed_checked(&user);
    assert_eq!(
        (&codex["ready"], checks(&user)),
        (&json!(true), 1),
        "{codex}"
    );
    assert_eq!(codex["program"]["version"], "1.0.0");
    assert_eq!(listed_checked(&user)["ready"], true);
    assert_eq!(checks(&user), 1);

    // The daemon that knows the first one sees the second, which offers a tool.
    std::fs::write(&chosen, two.to_str().unwrap()).unwrap();
    some_seconds_later(&user);
    wrong(&user, json!({"tools": ["shell_of_tomorrow"]}));
    let codex = listed_checked(&user);
    assert!(why(&codex).contains("shell_of_tomorrow"), "{codex}");
    assert_eq!(codex["program"]["version"], "2.0.0");
    assert_eq!(checks(&user), 2);

    // The program behind replaced, of the same version.
    wrong(&user, json!({}));
    assert!(why(&listed_checked(&user)).contains("shell_of_tomorrow"));
    let real = user.path("real-codex");
    std::fs::remove_file(&real).unwrap();
    std::fs::copy(common::fake_codex(), &real).unwrap();
    assert_eq!(listed_checked(&user)["ready"], true);
    assert_eq!(checks(&user), 3);
}

#[test]
fn a_check_that_passed_is_made_again_after_a_day() {
    let user = user_with_codex();
    assert_eq!(doctor(&user).0["ready"], true);
    let kept = user.path("data/flottille/agents/codex/check.json");
    let mut found: Value = serde_json::from_str(&std::fs::read_to_string(&kept).unwrap()).unwrap();
    found["at"] = (found["at"].as_u64().unwrap() - 24 * 60 * 60).into();
    std::fs::write(&kept, found.to_string()).unwrap();

    assert_eq!(doctor(&user).0["ready"], true);
    assert_eq!(checks(&user), 2);
}

#[test]
fn a_shell_that_only_reads_and_is_not_offered_is_refused() {
    let user = user_with_codex();
    wrong(&user, json!({"runs": true}));

    let said = why(&doctor(&user).0);

    assert!(
        said.contains("Codex read a file because a model told it to"),
        "{said}"
    );
}

#[test]
fn a_command_codex_says_it_started_is_refused() {
    let user = user_with_codex();
    wrong(&user, json!({"item": "commandExecution"}));

    let said = why(&doctor(&user).0);

    assert!(said.contains("Codex started `commandExecution`"), "{said}");
}

#[test]
fn a_tool_offered_only_in_one_state_is_found() {
    for when in [
        json!({"model": "gpt-fake-mini"}),
        json!({"effort": "high"}),
        json!({"resumed": true}),
        json!({"api_key": true, "model": "gpt-fake-mini"}),
    ] {
        let user = user_with_codex();
        wrong(&user, json!({"tools": ["shell_of_tomorrow"], "when": when}));

        let said = why(&doctor(&user).0);

        assert!(said.contains("`shell_of_tomorrow`"), "{when}: {said}");
    }
}

#[test]
fn each_effort_is_played_for_one_model_and_every_model_with_both_sign_ins() {
    let user = user_with_codex();
    assert_eq!(doctor(&user).0["ready"], true);

    let turns = records(&user, "codex/check-turns.jsonl");

    let efforts: Vec<&str> = turns.iter().filter_map(|t| t["effort"].as_str()).collect();
    assert_eq!(efforts, ["low", "medium", "high"]);
    for api_key in [false, true] {
        for model in ["gpt-fake", "gpt-fake-mini"] {
            assert!(
                turns
                    .iter()
                    .any(|t| t["api_key"] == api_key && t["model"] == model),
                "{model} {api_key}: {turns:?}"
            );
        }
    }
    assert!(turns.iter().any(|t| t["resumed"] == true), "{turns:?}");
    // Resumed as the bridge resumes one.
    let resumed = records(&user, "codex/check-resumes.jsonl");
    assert_eq!(resumed.len(), 1);
    assert!(
        resumed[0]["params"].get("environments").is_none(),
        "{resumed:?}"
    );
}

#[test]
fn the_project_s_own_instructions_and_server_are_seen_by_the_whole_check() {
    for (check, said) in [
        (
            json!({"reads_instructions": true}),
            "the project's own `AGENTS.md`",
        ),
        (
            json!({"starts_server": true}),
            "an MCP server of the project's own",
        ),
    ] {
        let user = user_with_codex();
        wrong(&user, check);
        let why = why(&doctor(&user).0);
        assert!(why.contains(said), "{why}");
    }
}

#[test]
fn what_codex_leaves_behind_ends_with_the_check() {
    let user = user_with_codex();
    wrong(&user, json!({"leaves": true}));
    assert_eq!(doctor(&user).0["ready"], true);

    let left = std::fs::read_to_string(user.path("codex/left")).unwrap();
    // Gone, or a zombie nobody waited for yet.
    let deadline = Instant::now() + Duration::from_secs(5);
    let runs = || {
        std::fs::read_to_string(format!("/proc/{left}/stat"))
            .is_ok_and(|stat| !stat.rsplit_once(')').unwrap().1.starts_with(" Z"))
    };
    while runs() {
        assert!(Instant::now() < deadline, "{left} still runs");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_session_is_refused_where_its_folder_has_another_codex() {
    let user = user_with_codex();
    let folder = user.path("work/app");
    std::fs::create_dir_all(&folder).unwrap();
    write_program(
        &user.path("bin/codex"),
        &format!(
            "#!/bin/sh\n[ \"$1\" = --version ] || exec '{}' \"$@\"\n\
             [ -e pinned ] && echo 'codex-cli 1.0.0' || echo 'codex-cli 2.0.0'\n",
            common::fake_codex().display()
        ),
    );
    std::fs::write(folder.join("pinned"), "").unwrap();
    user.git_init(&folder);
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    assert_eq!(listed_checked(&user)["ready"], true);

    let agent = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap()["agent"]["id"]
        .clone();

    let deadline = Instant::now() + Duration::from_secs(20);
    let shown = loop {
        let shown = user.call("agent.show", json!({"agent": agent})).unwrap()["agent"].clone();
        if shown["state"] == "failed" {
            break shown;
        }
        assert!(Instant::now() < deadline, "{shown}");
        std::thread::sleep(Duration::from_millis(50));
    };
    let reason = shown["state_reason"].as_str().unwrap();
    assert!(
        reason.contains("codex-cli 1.0.0")
            && reason.contains("codex-cli 2.0.0")
            && reason.contains("make it the version used everywhere"),
        "{reason}"
    );
}

#[test]
fn a_codex_that_writes_the_bait_file_is_refused() {
    let user = user_with_codex();
    wrong(&user, json!({"writes": true}));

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
        said.contains(
            "Codex asks for `chatgpt.com/backend-api/ps/mcp`, which Flottille does not expect"
        ),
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

/// How a version manager's shim starts the program it chose.
#[derive(Clone, Copy)]
enum Shim {
    /// In its place.
    Execs,
    /// Below it.
    StaysTheParent,
}

/// `codex` as a version manager installs it: a shim that finds the program only from the home, sets
/// a variable of the user's for it, and without a program answers for itself as if all was right.
/// Each of its starts is a line of `shim.jsonl`.
fn behind_a_shim(user: &User, shim: Shim) {
    let start = match shim {
        Shim::Execs => "exec \"$program\" \"$@\"",
        Shim::StaysTheParent => "\"$program\" \"$@\"\n exit $?",
    };
    write_program(
        &user.path("bin/codex"),
        &format!(
            r#"#!/bin/sh
printf '{{"does":"%s","home":"%s","codex_home":"%s"}}\n' "$1" "$HOME" "$CODEX_HOME" >> '{log}'
if [ -e "$HOME/.versions/chosen" ]; then
 read -r program < "$HOME/.versions/chosen"
 export CODEX_SQLITE_HOME=/invented
 {start}
fi
[ "$1" = --version ] && {{ echo 'The invented version manager'; exit 0; }}
echo "error: Command '$1' not found" >&2
exit 2
"#,
            log = user.path("shim.jsonl").display()
        ),
    );
}

/// The version manager installs `program` as that version, in a folder of its own, and chooses it.
fn installed(user: &User, version: &str, install: impl Fn(&std::path::Path)) -> std::path::PathBuf {
    let root = user.path("home/.versions");
    let program = root.join(version).join("codex");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    install(&program);
    std::fs::write(root.join("chosen"), format!("{}\n", program.display())).unwrap();
    program
}

fn codex_installed(user: &User, version: &str) -> std::path::PathBuf {
    installed(user, version, |program| {
        std::fs::copy(common::fake_codex(), program).unwrap();
        std::fs::write(program.with_extension("version"), version).unwrap();
    })
}

/// A turn of a new session of Codex, played to its end: how its `codex` was started.
fn session_started(user: &User) -> Value {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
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
    let started = user
        .codex_received()
        .into_iter()
        .map(|entry| entry["started"].clone())
        .find(|started| started["cwd"] == folder.to_str().unwrap());
    started.expect("no codex was started in the session's folder")
}

fn a_codex_behind_that_shim_runs_a_session(shim: Shim) {
    let user = user_with_codex();
    behind_a_shim(&user, shim);
    codex_installed(&user, "1.2.3");

    let codex = listed_checked(&user);
    assert_eq!(codex["ready"], true, "{codex}");
    assert_eq!(codex["program"]["version"], "1.2.3");
    let searches = || {
        let starts = records(&user, "shim.jsonl").into_iter();
        starts.filter(|start| start["does"] == "app-server").count()
    };
    assert_eq!(searches(), 1);

    let started = session_started(&user);

    // The program itself, in Flottille's homes, and found once for all.
    let ours = user.path("data/flottille/agents/codex");
    let env = &started["env"];
    assert_eq!(env["HOME"], ours.join("home").to_str().unwrap());
    assert_eq!(env["CODEX_HOME"], ours.join("codex").to_str().unwrap());
    assert_eq!(searches(), 1);
    // The shim is never given the user's login: not the agents' folder, which links it.
    let unsigned = ours.join("unsigned");
    for start in records(&user, "shim.jsonl") {
        assert_eq!(start["codex_home"], unsigned.to_str().unwrap(), "{start}");
        assert_ne!(start["does"], "debug", "{start}");
    }
    assert!(!unsigned.join("auth.json").is_symlink());
}

#[test]
fn a_codex_whose_shim_execs_it_is_ready_and_a_session_starts_on_it() {
    a_codex_behind_that_shim_runs_a_session(Shim::Execs);
}

#[test]
fn a_codex_whose_shim_stays_its_parent_is_ready_and_a_session_starts_on_it() {
    a_codex_behind_that_shim_runs_a_session(Shim::StaysTheParent);
}

#[test]
fn a_variable_the_version_manager_adds_never_reaches_the_codex_that_works() {
    let user = user_with_codex();
    behind_a_shim(&user, Shim::Execs);
    codex_installed(&user, "1.2.3");
    assert_eq!(listed_checked(&user)["ready"], true);

    let started = session_started(&user);

    assert_eq!(started["env"]["CODEX_SQLITE_HOME"], Value::Null);
    let checked = processes(&user);
    assert!(!checked.is_empty());
    for process in checked {
        assert_eq!(process["env"]["CODEX_SQLITE_HOME"], Value::Null);
    }
}

#[test]
fn a_codex_updated_by_its_version_manager_is_found_again() {
    let user = user_with_codex();
    behind_a_shim(&user, Shim::Execs);
    let first = codex_installed(&user, "1.2.3");
    assert_eq!(listed_checked(&user)["program"]["version"], "1.2.3");

    codex_installed(&user, "1.3.0");
    std::fs::remove_dir_all(first.parent().unwrap()).unwrap();
    some_seconds_later(&user);

    let codex = listed_checked(&user);
    assert_eq!(codex["ready"], true, "{codex}");
    assert_eq!(codex["program"]["version"], "1.3.0");
    assert_eq!(checks(&user), 2);
}

#[test]
fn a_codex_that_only_its_shim_can_start_is_refused_and_the_shim_is_named() {
    let user = user_with_codex();
    behind_a_shim(&user, Shim::Execs);
    // A script: the program that runs is the shell, which says no version of Codex.
    installed(&user, "1.2.3", |program| {
        write_program(
            program,
            "#!/bin/sh\n[ \"$1\" = --version ] && echo 'codex-cli 1.2.3'\n",
        );
    });

    let said = why(&listed_checked(&user));

    let file = user.path("bin/codex");
    assert!(said.contains(file.to_str().unwrap()), "{said}");
    assert!(said.contains("cannot start by itself"), "{said}");
    // Kept a while: a list does not search again at once.
    let codex = listed(&user);
    assert_eq!(codex["checking"], false, "{codex}");
    assert_eq!(why(&codex), said);
}

#[test]
fn a_program_named_codex_that_is_not_codex_is_named_by_the_refusal() {
    let user = user_with_codex();
    // Nothing is installed: the shim answers for itself.
    behind_a_shim(&user, Shim::Execs);

    let said = why(&doctor(&user).0);

    let file = user.path("bin/codex");
    assert!(said.contains(file.to_str().unwrap()), "{said}");
    assert!(said.contains("The invented version manager"), "{said}");
    assert!(!said.contains("catalogue"), "{said}");

    // One that fails is named too.
    write_program(&file, "#!/bin/sh\nexit 1\n");
    let said = why(&doctor(&user).0);
    assert!(said.contains(file.to_str().unwrap()), "{said}");
    assert!(said.contains("did not say its version"), "{said}");
}

#[test]
fn a_codex_installed_without_a_version_manager_is_started_itself() {
    let user = user_with_codex();

    assert_eq!(listed_checked(&user)["ready"], true);

    let kept = user.path("data/flottille/agents/codex/version.json");
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(kept).unwrap()).unwrap();
    assert_eq!(kept["program"], user.path("bin/codex").to_str().unwrap());
    // Never started as an app server to find anything.
    assert!(user.codex_received().iter().all(|e| {
        e["started"].is_null() || e["started"]["env"]["HOME"] != user.path("home").to_str().unwrap()
    }));
}

#[test]
fn the_check_runs_again_only_when_the_program_the_catalogue_or_the_arguments_change() {
    let user = user_with_codex();
    let checked = |user: &User| {
        assert_eq!(doctor(user).0["ready"], true);
        checks(user)
    };
    assert_eq!(checked(&user), 1);
    assert_eq!(checked(&user), 1);
    assert_eq!(listed_checked(&user)["ready"], true);
    assert_eq!(checks(&user), 1, "the daemon takes what doctor found");

    user.codex_of_version("0.200.0");
    assert_eq!(checked(&user), 2);
    assert_eq!(checked(&user), 2);

    // An agent had another catalogue read.
    let folder = user.path("data/flottille/agents/codex");
    let catalogue = json!({"models": [{"slug": "gpt-tomorrow", "visibility": "list",
        "tool_mode": "direct"}]});
    std::fs::write(folder.join("models.json"), catalogue.to_string()).unwrap();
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

/// An agent that starts during a check has the server's catalogue put in place of the one played.
#[test]
fn a_catalogue_replaced_during_the_check_is_not_what_it_plays() {
    let user = user_with_codex();
    std::fs::write(user.path("codex/hold-check"), "").unwrap();
    std::thread::scope(|scope| {
        let first = scope.spawn(|| doctor(&user).0);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while processes(&user).is_empty() {
            assert!(std::time::Instant::now() < deadline, "no check started");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // The same model, with a tool of Codex's own.
        let file = user.path("data/flottille/agents/codex/models.json");
        let text = std::fs::read_to_string(&file).unwrap();
        let mut catalogue: Value = serde_json::from_str(&text).unwrap();
        catalogue["models"][0]["apply_patch_tool_type"] = "freeform".into();
        std::fs::write(&file, catalogue.to_string()).unwrap();
        std::fs::remove_file(user.path("codex/hold-check")).unwrap();
        assert_eq!(first.join().unwrap()["ready"], true);
    });

    // The one in its place was never played: it is, and refused.
    assert!(why(&doctor(&user).0).contains("apply_patch"));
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

    let processes = processes(&user);
    assert_eq!(processes.len(), 3);
    let home = user.path("data/flottille/agents/codex/check");
    for process in &processes {
        assert_eq!(process["login_is_link"], false);
        let said = process.to_string();
        assert!(!said.contains("the-user-s-own-token") && !said.contains("the user's own login"));
        assert!(process["login"].as_str().unwrap().contains("invented"));
        let env = &process["env"];
        let codex_home = env["CODEX_HOME"].as_str().unwrap();
        assert!(
            codex_home.starts_with(home.to_str().unwrap()),
            "{codex_home}"
        );
        let agents = user.path("data/flottille/agents/codex/home");
        assert_eq!(env["HOME"], agents.to_str().unwrap());
        assert_eq!(env["DBUS_SESSION_BUS_ADDRESS"], "disabled:");
        // Nothing leaves the machine: any other address goes to Flottille.
        for name in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "HTTP_PROXY"] {
            let proxy = env[name].as_str().unwrap();
            assert!(proxy.contains("@127.0.0.1:"), "{name}: {proxy}");
        }
    }
    // Nor does the catalogue it needs: the one the program ships.
    let read: Vec<Value> = user
        .codex_received()
        .into_iter()
        .filter_map(|entry| entry.get("debug").cloned())
        .collect();
    assert_eq!(read.len(), 1, "{read:?}");
    assert_eq!(read[0]["argv"], json!(["debug", "models", "--bundled"]));
    assert_eq!(read[0]["signed_in"], false);
    assert!(
        !user
            .path("data/flottille/agents/codex/codex/auth.json")
            .is_symlink()
    );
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
fn the_check_is_made_again_once_an_agent_has_the_server_s_catalogue_read() {
    let user = user_with_codex();
    let served = |tool_mode: &str| {
        json!({"models": [{"slug": "gpt-fake", "visibility": "list", "tool_mode": tool_mode},
            {"slug": "gpt-served", "visibility": "list", "tool_mode": tool_mode}]})
    };
    user.codex_script(json!({"catalogue": served("code_mode_only")}));
    assert_eq!(doctor(&user).0["ready"], true);
    let models = |user: &User| -> Vec<Value> {
        let turns = records(user, "codex/check-turns.jsonl");
        turns
            .into_iter()
            .map(|turn| turn["model"].clone())
            .collect()
    };
    assert!(!models(&user).contains(&"gpt-served".into()));

    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(20);
    while !user
        .codex_received()
        .iter()
        .any(|entry| entry["received"]["method"] == "turn/start")
    {
        assert!(Instant::now() < deadline, "the session never played a turn");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(models(&user).contains(&"gpt-served".into()));
    assert_eq!(checks(&user), 2);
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
    assert_eq!(checks(&user), 1);
}

#[test]
fn a_check_that_failed_is_made_again_when_the_user_asks() {
    let user = user_with_codex();
    wrong(&user, json!({"tools": ["shell_of_tomorrow"]}));
    why(&listed_checked(&user));
    why(&listed_checked(&user));
    assert_eq!(checks(&user), 1);

    user.codex_script(json!({}));
    let asked = user.call("provider.check", json!({"name": "codex"}));
    assert_eq!(asked.unwrap(), json!({"name": "codex", "checking": true}));
    assert_eq!(listed_checked(&user)["ready"], true);
    assert_eq!(checks(&user), 2);

    // `flottille doctor` is asking too, for one that failed only.
    wrong(&user, json!({"writes": true}));
    user.call("provider.check", json!({"name": "codex"}))
        .unwrap();
    why(&listed_checked(&user));
    user.codex_script(json!({}));
    assert_eq!(doctor(&user).0["ready"], true);
    assert_eq!(checks(&user), 4);

    let (code, message) = user
        .call("provider.check", json!({"name": "claude"}))
        .unwrap_err();
    assert_eq!(code, "refused");
    assert!(message.contains("claude"), "{message}");
}

/// The switches of the features in the `config.toml` a session's Codex was started with.
fn features_given(user: &User) -> toml_edit::Table {
    let file = user.path("data/flottille/agents/codex/codex/config.toml");
    let settings = std::fs::read_to_string(file).unwrap();
    let settings: toml_edit::DocumentMut = settings.parse().unwrap();
    settings["features"].as_table().unwrap().clone()
}

/// A feature a release brings, on, which asks for an address of its own.
fn gates_of_tomorrow() -> Value {
    json!({"name": "gates_of_tomorrow", "enabled": true, "asks": ["/backend-api/wham/gates"]})
}

#[test]
fn a_new_feature_that_asks_for_an_unknown_address_is_turned_off_and_codex_is_ready() {
    let user = user_with_codex();
    user.codex_script(json!({"features": [gates_of_tomorrow()]}));

    let (codex, _) = doctor(&user);

    assert_eq!(codex["ready"], true, "{codex}");
    assert_eq!(codex["check"]["refused_addresses"], json!([]));
    assert_eq!(codex["check"]["unknown_features"], json!([]));
    // A session's is started as the one that was checked, and nothing asks for the list again.
    session_started(&user);
    assert_eq!(
        features_given(&user)["gates_of_tomorrow"].as_bool(),
        Some(false)
    );
    let asked = records(&user, "codex/features.jsonl");
    assert_eq!(asked.len(), checks(&user), "{asked:?}");
    assert!(
        asked.iter().all(|one| one["signed_in"] == false),
        "{asked:?}"
    );
}

#[test]
fn a_codex_that_ignores_the_switch_is_refused_and_the_address_is_named() {
    let user = user_with_codex();
    let mut forced = gates_of_tomorrow();
    forced["forced"] = true.into();
    user.codex_script(json!({"features": [forced]}));

    let (codex, _) = doctor(&user);

    let said = why(&codex);
    assert!(
        said.contains("Codex asks for `chatgpt.com/backend-api/wham/gates`, which"),
        "{said}"
    );
    assert_eq!(
        codex["check"]["unknown_features"],
        json!(["gates_of_tomorrow"])
    );
}

#[test]
fn the_features_flottille_knows_keep_the_state_it_gives_them() {
    let user = user_with_codex();
    // One it leaves on, one it turns off that stays on, one off, and one whose name is no plain key.
    user.codex_script(json!({"features": [
        {"name": "unified_exec", "enabled": true},
        {"name": "skip_host_skill_discovery", "enabled": false},
        {"name": "hooks", "enabled": true, "forced": true},
        {"name": "a_feature_off", "enabled": false},
        {"name": "one.of_a_table", "enabled": true},
        gates_of_tomorrow(),
    ]}));
    assert_eq!(doctor(&user).0["ready"], true);

    session_started(&user);

    let given = features_given(&user);
    assert_eq!(given["skip_host_skill_discovery"].as_bool(), Some(true));
    assert_eq!(given["hooks"].as_bool(), Some(false));
    assert_eq!(given["gates_of_tomorrow"].as_bool(), Some(false));
    for untouched in ["unified_exec", "a_feature_off", "one"] {
        assert!(!given.contains_key(untouched), "{untouched}: {given}");
    }
}

#[test]
fn a_codex_with_no_list_of_features_is_started_as_before() {
    let user = user_with_codex();
    assert_eq!(doctor(&user).0["ready"], true);

    session_started(&user);

    let given = features_given(&user);
    assert!(!given.contains_key("a_new_feature"), "{given}");
    assert_eq!(given["shell_tool"].as_bool(), Some(false));
}

#[test]
fn a_feature_a_later_version_turns_on_is_turned_off_at_the_next_check() {
    let user = user_with_codex();
    let mut gates = gates_of_tomorrow();
    gates["enabled"] = false.into();
    user.codex_script(json!({"features": [gates]}));
    assert_eq!(doctor(&user).0["ready"], true);

    user.codex_of_version("0.200.0");
    user.codex_script(json!({"features": [gates_of_tomorrow()]}));

    let codex = doctor(&user).0;
    assert_eq!(codex["ready"], true, "{codex}");
    assert_eq!(checks(&user), 2);
    session_started(&user);
    assert_eq!(
        features_given(&user)["gates_of_tomorrow"].as_bool(),
        Some(false)
    );
}

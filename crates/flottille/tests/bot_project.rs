//! The project a bot's `review`, `vault` and `run` act in (#2220, `docs/bots.md`, "Its scope"): a
//! bot has none of its own, so each takes the one the call names, else the one its path is in, else
//! the only one of the bot's scope. Against the real daemon with the fake ACP agent, throwaway
//! repositories and temporary XDG folders.

use crate::common;
use crate::review::{
    finding, forge_user, pilot, prompted, pulled, report, reviews, switch as review_switch,
};

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use serde_json::{Value, json};

const NAME_IT: &str = "refused: name the project: one of app, kit";

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// A project `name` over a throwaway repository with one commit: its folder.
fn project(user: &User, name: &str) -> PathBuf {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
    folder
}

/// A user with the projects `app` and `kit`.
fn user() -> User {
    let user = User::with_fake_agent();
    for name in ["app", "kit"] {
        project(&user, name);
    }
    user
}

/// The bot Ada in Full, its scope `scope`, at rest after its first message: its id and its MCP
/// session.
fn bot(user: &User, scope: Value) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full", "scope": scope}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization))
}

fn passed(answer: &Answer) -> &str {
    assert!(!answer.error, "{}", answer.text);
    assert!(!answer.text.starts_with("Waiting for"), "{}", answer.text);
    &answer.text
}

fn refused(answer: &Answer) -> &str {
    assert!(answer.error, "not refused: {}", answer.text);
    &answer.text
}

/// The ready workspace `w` of `project`: its folder.
fn workspace(user: &User, project: &str) -> PathBuf {
    let made = user
        .call(
            "workspace.create",
            json!({"project": project, "name": "w", "offline": true}),
        )
        .unwrap();
    eventually("the workspace", || {
        user.call("workspace.show", json!({"project": project, "name": "w"}))
            .unwrap()["state"]
            == "ready"
    });
    PathBuf::from(made["folder"].as_str().unwrap())
}

/// `project` checks its messages: one that says `bad` is refused with `<project> says no`. The
/// folder each check ran in is a line of the file this gives.
fn checked(user: &User, project: &str) -> PathBuf {
    let script = user.path(&format!("checks/{project}.sh"));
    let ran = user.path(&format!("checks/{project}.ran"));
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\npwd >> '{}'\nif grep -q bad \"$1\"; then echo \"{project} says no\"; exit 1; fi\n",
            ran.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    user.call(
        "project.set_message_checks",
        json!({"name": project, "checks": [format!("{} {{message}}", script.display())]}),
    )
    .unwrap();
    ran
}

fn git_in(mcp: &Mcp, folder: &Path, line: &str) -> Answer {
    mcp.call(
        "run",
        json!({"line": format!("git -C {} {line}", folder.display()), "timeout": 30}),
    )
}

/// The subject of the last commit of `folder`.
fn last(user: &User, folder: &Path) -> String {
    user.git_output(folder, &["log", "-1", "--format=%s"])
        .trim()
        .to_owned()
}

// The review of a pull request.

#[test]
fn review_start_takes_the_only_project_of_the_scope() {
    let user = forge_user();
    pulled(&user);
    let (ada, mcp) = bot(&user, json!(["app"]));

    let text = mcp.call("review", json!({"action": "start", "pull_request": 7}));

    assert!(passed(&text).contains("pull request #7"), "{}", text.text);
    let all = reviews(&user, &ada);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0]["project"], "app", "{all:?}");
    // Its findings come to the bot.
    let reported = report(
        &pilot(&user),
        json!([finding(
            "high",
            "confirmed",
            "login() accepts an empty password."
        )]),
    );
    // The finding is on a file the pull request does not touch: refused by the review's own check.
    assert!(refused(&reported).contains("login.rs"), "{}", reported.text);
    let mut on_the_diff = finding("high", "confirmed", "one() accepts an empty password.");
    on_the_diff["file"] = json!("one.rs");
    let reported = report(&pilot(&user), json!([on_the_diff]));
    passed(&reported);
    let told = prompted(&user, &["[flottille:review]", "#7"]);
    assert!(told.contains("empty password"), "{told}");
}

#[test]
fn review_start_with_two_projects_takes_the_one_named_or_the_repository_s() {
    let user = forge_user();
    pulled(&user);
    project(&user, "kit");
    let (ada, mcp) = bot(&user, json!(["app", "kit"]));
    let start = |more: Value| {
        let mut args = json!({"action": "start", "pull_request": 7});
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        mcp.call("review", args)
    };

    assert_eq!(refused(&start(json!({}))), NAME_IT);
    assert!(reviews(&user, &ada).is_empty());
    // `kit` has no forge: it is the one looked at.
    let kit = start(json!({"project": "kit"}));
    assert!(refused(&kit).contains("forge"), "{}", kit.text);
    passed(&start(json!({"repository": user.path("work/app")})));
    assert_eq!(reviews(&user, &ada)[0]["project"], "app");
    // By its name it is the same: it runs already.
    let again = start(json!({"project": "app"}));
    assert!(refused(&again).contains("runs already"), "{}", again.text);
}

#[test]
fn a_bot_starts_no_review_in_a_project_whose_agents_start_none() {
    let user = forge_user();
    pulled(&user);
    review_switch(&user, Some("app"), "agents_start", false);
    let (ada, mcp) = bot(&user, json!(["app"]));

    let answer = mcp.call("review", json!({"action": "start", "pull_request": 7}));

    assert!(
        refused(&answer).contains("agents start no review in project app"),
        "{}",
        answer.text
    );
    assert!(reviews(&user, &ada).is_empty());
}

#[test]
fn a_pull_request_of_the_same_number_of_two_projects_is_reviewed_in_each() {
    let user = forge_user();
    pulled(&user);
    // `kit` is another project on the same forge, with its own #7.
    let kit = user.path("work/kit");
    user.git(
        &user.path("work"),
        &[
            "clone",
            "--quiet",
            user.path("remotes/app.git").to_str().unwrap(),
            "kit",
        ],
    );
    user.git(
        &kit,
        &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
    );
    user.call("project.add", json!({"folder": kit, "name": "kit"}))
        .unwrap();
    user.call(
        "project.set_settings",
        json!({"name": "kit",
            "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}]}),
    )
    .unwrap();
    let (ada, mcp) = bot(&user, json!(["app", "kit"]));

    for project in ["app", "kit"] {
        passed(&mcp.call(
            "review",
            json!({"action": "start", "pull_request": 7, "project": project}),
        ));
    }

    let mut projects: Vec<String> = reviews(&user, &ada)
        .iter()
        .map(|review| review["project"].as_str().unwrap().to_owned())
        .collect();
    projects.sort();
    assert_eq!(projects, ["app", "kit"]);
}

// The vault.

fn entry(user: &User, name: &str, project: Option<&str>) {
    let mut entry = json!({"name": name, "secret": "an-invented-secret"});
    if let Some(project) = project {
        entry["project"] = json!(project);
    }
    user.call("vault.set", entry).unwrap();
}

fn asks(user: &User) -> Vec<Value> {
    user.call("vault.asks", json!({})).unwrap()["asks"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn vault_takes_the_only_project_of_the_scope() {
    let user = user();
    entry(&user, "app-login", Some("app"));
    entry(&user, "kit-login", Some("kit"));
    // An entry of its scope alone gives it the tool.
    let (ada, mcp) = bot(&user, json!(["app"]));

    let listed = mcp.call("vault", json!({"action": "list"}));
    assert!(passed(&listed).contains("app-login"), "{}", listed.text);
    assert!(!listed.text.contains("kit-login"), "{}", listed.text);
    let asked = mcp.call(
        "vault",
        json!({"action": "ask", "name": "staging-login", "why": "to sign in to staging"}),
    );
    passed(&asked);

    let asks = asks(&user);
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0]["project"], "app");
    assert_eq!(asks[0]["agent"], ada.as_str());
}

#[test]
fn vault_with_two_projects_takes_the_one_named() {
    let user = user();
    entry(&user, "app-login", Some("app"));
    entry(&user, "kit-login", Some("kit"));
    entry(&user, "shared-login", None);
    let (_, mcp) = bot(&user, json!(["app", "kit"]));
    let ask = json!({"action": "ask", "name": "staging-login", "why": "to sign in to staging"});

    for args in [json!({"action": "list"}), ask.clone()] {
        assert_eq!(refused(&mcp.call("vault", args)), NAME_IT);
    }
    let listed = mcp.call("vault", json!({"action": "list", "in_project": "kit"}));
    assert!(passed(&listed).contains("kit-login"), "{}", listed.text);
    assert!(listed.text.contains("shared-login"), "{}", listed.text);
    assert!(!listed.text.contains("app-login"), "{}", listed.text);
    let mut ask = ask;
    ask["in_project"] = json!("kit");
    passed(&mcp.call("vault", ask));
    assert_eq!(asks(&user)[0]["project"], "kit");
    // Whose the entry becomes stays `project`'s to say.
    let proposed = mcp.call(
        "vault",
        json!({"action": "propose", "in_project": "kit", "name": "shared-login",
            "why": "only kit signs in with it", "project": "this"}),
    );
    passed(&proposed);
}

// A git line.

/// A bot whose scope is `scope` reads and commits in a workspace of `app`, whose own checks run.
fn commits_with(scope: Value) {
    let user = user();
    let folder = workspace(&user, "app");
    let ran = checked(&user, "app");
    checked(&user, "kit");
    std::fs::write(folder.join("README.md"), "app, changed\n").unwrap();
    let (_, mcp) = bot(&user, scope);

    let diff = git_in(&mcp, &folder, "diff");
    assert!(passed(&diff).contains("app, changed"), "{}", diff.text);
    assert!(!ran.exists(), "a diff ran a check");
    let bad = git_in(&mcp, &folder, "commit -am 'a bad change'");
    assert!(refused(&bad).contains("app says no"), "{}", bad.text);
    assert_eq!(last(&user, &folder), "start");
    passed(&git_in(&mcp, &folder, "commit -am 'a good change'"));
    assert_eq!(last(&user, &folder), "a good change");
    // They run where the commit is made, as a session's there.
    let ran = std::fs::read_to_string(ran).unwrap();
    let folder = std::fs::canonicalize(&folder).unwrap();
    assert!(
        ran.lines().all(|line| Path::new(line) == folder),
        "{ran} is not {folder:?}"
    );
}

#[test]
fn a_git_line_in_a_workspace_of_the_only_project_of_the_scope_is_checked_as_its_project_s() {
    commits_with(json!(["app"]));
}

#[test]
fn a_git_line_in_a_workspace_of_one_of_two_projects_is_checked_as_its_project_s() {
    commits_with(json!(["app", "kit"]));
}

#[test]
fn a_commit_of_a_bot_in_a_worktree_made_outside_the_project_is_checked_as_its_project_s() {
    let user = user();
    checked(&user, "app");
    let outside = user.path("elsewhere");
    user.git(
        &user.path("work/app"),
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "aside",
            outside.to_str().unwrap(),
        ],
    );
    let (_, mcp) = bot(&user, json!(["app", "kit"]));

    let bad = git_in(&mcp, &outside, "commit --allow-empty -m 'a bad change'");

    assert!(refused(&bad).contains("app says no"), "{}", bad.text);
}

#[test]
fn a_commit_of_a_bot_in_a_folder_that_cannot_be_told_asks_for_its_project() {
    let user = user();
    checked(&user, "app");
    let (_, mcp) = bot(&user, json!(["app", "kit"]));
    let git_dir = user.path("work/app/.git");
    let line = format!(
        "git --git-dir={} commit --allow-empty -m 'a bad change'",
        git_dir.display()
    );

    let answer = mcp.call("run", json!({"line": line}));

    assert!(
        refused(&answer).contains("give run its project, one of app, kit"),
        "{}",
        answer.text
    );
    assert_eq!(last(&user, &user.path("work/app")), "start");
}

#[test]
fn run_with_a_project_runs_in_its_main_checkout() {
    let user = user();
    let (_, mcp) = bot(&user, json!(["app", "kit"]));

    let there = mcp.call("run", json!({"line": "git ls-files", "project": "kit"}));
    assert!(passed(&there).contains("README.md"), "{}", there.text);
    let top = mcp.call(
        "run",
        json!({"line": "git rev-parse --show-toplevel", "project": "kit"}),
    );
    assert!(passed(&top).contains("work/kit"), "{}", top.text);
    let task = mcp.call("run", json!({"task": "test"}));
    assert_eq!(refused(&task), NAME_IT);
    let outside = mcp.call("run", json!({"line": "git status", "project": "site"}));
    assert!(
        refused(&outside).contains("site is not in this bot's scope"),
        "{}",
        outside.text
    );
}

#[test]
fn a_git_line_that_makes_no_commit_loads_no_commit_check() {
    let user = user();
    let opened = user.received_requests("session/new").len();
    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(&user, opened);
    eventually("the session's turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    user.call("agent.mode", json!({"agent": id, "mode": "full"}))
        .unwrap();
    let mcp = Mcp::initialize(&url, &authorization);
    // The checks of a file that cannot be read cannot be loaded.
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("not a project's file\n{text}")).unwrap();

    let diff = mcp.call("run", json!({"line": "git diff"}));
    passed(&diff);
    let commit = mcp.call("run", json!({"line": "git commit --allow-empty -m more"}));
    assert!(
        refused(&commit).contains("the project's file cannot be read"),
        "{}",
        commit.text
    );
}

#[test]
fn a_push_of_a_bot_that_names_its_git_dir_is_checked_or_asks_for_its_project() {
    for (scope, refusal) in [
        (json!(["app"]), "app says no"),
        (
            json!(["app", "kit"]),
            "give run its project, one of app, kit",
        ),
    ] {
        let user = user();
        checked(&user, "app");
        let folder = user.path("work/app");
        let remote = user.path("remotes/app.git");
        user.git(
            &user.path(""),
            &["init", "--quiet", "--bare", remote.to_str().unwrap()],
        );
        user.git(
            &folder,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        user.git(
            &folder,
            &["commit", "--quiet", "--allow-empty", "-m", "a bad change"],
        );
        let (_, mcp) = bot(&user, scope);
        let push = |more: Value| {
            let mut args = json!({"line": format!(
                "git --git-dir={} push origin HEAD:refs/heads/main", folder.join(".git").display()
            )});
            args.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            mcp.call("run", args)
        };

        let pushed = push(json!({}));
        assert!(refused(&pushed).contains(refusal), "{}", pushed.text);
        // Its project named, it is checked as that project's.
        let named = push(json!({"project": "app"}));
        assert!(refused(&named).contains("app says no"), "{}", named.text);
        assert!(user.git_output(&remote, &["for-each-ref"]).is_empty());
    }
}

#[test]
fn a_variable_of_git_s_before_a_line_that_makes_no_commit_is_not_refused() {
    let user = user();
    let folder = workspace(&user, "app");
    checked(&user, "app");
    let (_, mcp) = bot(&user, json!(["app", "kit"]));

    // Neither is among the commands known to commit nothing.
    for command in ["count-objects", "diff"] {
        let answer = mcp.call(
            "run",
            json!({"line": format!("env GIT_OPTIONAL_LOCKS=0 git -C {} {command}", folder.display())}),
        );
        passed(&answer);
    }
}

#[test]
fn a_project_out_of_the_scope_whose_file_cannot_be_read_blocks_no_commit() {
    let user = user();
    project(&user, "site");
    let file = user.project_file("site");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("not a project's file\n{text}")).unwrap();
    // A repository of no project.
    let notes = user.path("notes");
    user.git_init(&notes);
    let (_, mcp) = bot(&user, json!(["app", "kit"]));

    passed(&git_in(&mcp, &notes, "commit --allow-empty -m first"));

    assert_eq!(last(&user, &notes), "first");
}

// A task's run in a project.

/// The task `dev`, a server, and `build`, which restarts it, in the project `name`.
fn tasks(user: &User, name: &str) {
    let file = user.project_file(name);
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(
        "\n[tasks.dev]\nline = \"sleep 300\"\nserve = true\n\n[tasks.build]\n\
         line = \"git status\"\nthen = { restart = [\"dev\"] }\n",
    );
    std::fs::write(&file, text).unwrap();
}

/// The runs of `dev` that go on: each one's project and id.
fn servers(user: &User) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = ["app", "kit"]
        .iter()
        .flat_map(|name| {
            user.call("run.list", json!({"project": name})).unwrap()["commands"]
                .as_array()
                .unwrap()
                .clone()
        })
        .filter(|run| run["name"] == "dev" && run["state"] == "running")
        .map(|run| {
            (
                run["project"].as_str().unwrap().to_owned(),
                run["run"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    found.sort();
    found
}

#[test]
fn a_served_task_of_two_projects_is_one_server_in_each() {
    let user = user();
    tasks(&user, "app");
    tasks(&user, "kit");
    let (_, mcp) = bot(&user, json!(["app", "kit"]));

    for project in ["app", "kit", "kit"] {
        passed(&mcp.call("run", json!({"task": "dev", "project": project})));
    }

    let projects: Vec<String> = servers(&user).into_iter().map(|(of, _)| of).collect();
    assert_eq!(projects, ["app", "kit"]);
}

#[test]
fn a_run_of_a_bot_in_a_project_is_started_again_there() {
    let user = user();
    tasks(&user, "kit");
    let (_, mcp) = bot(&user, json!(["app", "kit"]));
    passed(&mcp.call("run", json!({"task": "dev", "project": "kit"})));
    let first = servers(&user);

    // The user's "run again".
    let again = user
        .call("run.restart", json!({"run": first[0].1}))
        .unwrap()["run"]
        .clone();
    assert_eq!(again["project"], "kit");
    let second = servers(&user);
    assert_eq!(second.len(), 1, "{second:?}");
    assert_eq!(second[0].1, again["run"].as_str().unwrap());
    // A task that restarts it.
    let built = mcp.call("run", json!({"task": "build", "project": "kit"}));
    assert!(passed(&built).contains("Restarted dev"), "{}", built.text);
    let third = servers(&user);
    assert_eq!(third.len(), 1, "{third:?}");
    assert_ne!(third[0].1, second[0].1);
}

// Every tool of a bot.

/// The least a call of `tool` needs, its `action` being `action`: what its schema requires.
fn least(schema: &Value, action: Option<&str>) -> Value {
    let mut args = json!({});
    for name in schema["required"].as_array().into_iter().flatten() {
        let name = name.as_str().unwrap();
        let said = &schema["properties"][name];
        args[name] = match (said["type"].as_str(), said["enum"][0].as_str()) {
            (_, Some(first)) => json!(first),
            (Some("integer"), _) => json!(1),
            (Some("array"), _) => json!([]),
            (Some("object"), _) => json!({}),
            (Some("boolean"), _) => json!(false),
            _ => json!("x"),
        };
    }
    if let Some(action) = action {
        args["action"] = json!(action);
    }
    args
}

#[test]
fn no_tool_of_a_bot_says_no_project_named() {
    for scope in [json!(["app"]), json!(["app", "kit"])] {
        let user = user();
        for extension in ["review", "specs"] {
            user.call("extension.set", json!({"name": extension, "enabled": true}))
                .unwrap();
        }
        entry(&user, "shared-login", None);
        let folder = workspace(&user, "app");
        let (_, mcp) = bot(&user, scope.clone());
        let mut calls: Vec<(String, Value)> = Vec::new();
        for tool in mcp.tools() {
            let name = tool["name"].as_str().unwrap().to_owned();
            let schema = &tool["inputSchema"];
            match schema["properties"]["action"]["enum"].as_array() {
                Some(actions) => calls.extend(
                    actions
                        .iter()
                        .map(|action| (name.clone(), least(schema, action.as_str()))),
                ),
                None => calls.push((name, least(schema, None))),
            }
        }
        for name in ["review", "vault", "run"] {
            assert!(calls.iter().any(|(tool, _)| tool == name), "no {name}");
        }
        for (tool, args) in [
            ("review", json!({"action": "start"})),
            ("review", json!({"action": "start", "pull_request": 7})),
            (
                "vault",
                json!({"action": "ask", "name": "a-login", "why": "to sign in"}),
            ),
            (
                "vault",
                json!({"action": "propose", "name": "shared-login", "why": "it moved", "username": "ada"}),
            ),
            (
                "vault",
                json!({"action": "propose_remove", "name": "shared-login", "why": "it is gone"}),
            ),
            (
                "vault",
                json!({"action": "propose_merge", "keep": "shared-login", "remove": "a-login", "why": "one account"}),
            ),
            ("run", json!({"task": "test"})),
            ("run", json!({"line": "git status"})),
            (
                "run",
                json!({"line": format!("git -C {} diff", folder.display())}),
            ),
            (
                "run",
                json!({"line": format!("git -C {} commit --allow-empty -m more", folder.display())}),
            ),
            (
                "run",
                json!({"line": format!("git -C {} push origin HEAD", folder.display())}),
            ),
        ] {
            calls.push((tool.to_owned(), args));
        }
        for (tool, args) in calls {
            let answer = mcp.call(&tool, args.clone());
            assert!(
                !answer.text.contains("no project named"),
                "{tool} {args} with the scope {scope}: {}",
                answer.text
            );
        }
    }
}

#[test]
fn a_commit_of_a_bot_that_may_be_in_a_project_that_never_answers_is_refused() {
    let user = User::with_fake_agent();
    // The project's folder is a link, which alone never answers: what it leads to does.
    let linked = user.path("work/linked");
    let user = user
        .with_env("FLOTTILLE_TEST_HUNG_FOLDER", linked.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PINS_MS", "3000");
    project(&user, "app");
    let folder = project(&user, "kit");
    std::os::unix::fs::symlink(&folder, &linked).unwrap();
    let file = user.project_file("kit");
    let text = std::fs::read_to_string(&file).unwrap();
    let text = text.replace(folder.to_str().unwrap(), linked.to_str().unwrap());
    assert!(text.contains("work/linked"), "{text}");
    std::fs::write(&file, text).unwrap();
    checked(&user, "kit");
    let (_, mcp) = bot(&user, json!(["app", "kit"]));
    let bad = "commit --allow-empty -m 'a bad change'";
    let checked = git_in(&mcp, &folder, bad);
    assert!(
        refused(&checked).contains("kit says no"),
        "{}",
        checked.text
    );
    let hangs = folder.join(".hangs");
    let made = std::process::Command::new("mkfifo").arg(&hangs).status();
    assert!(made.unwrap().success());

    let answer = git_in(&mcp, &folder, bad);

    let why = refused(&answer);
    assert!(why.contains("does not answer"), "{why}");
    assert_eq!(last(&user, &folder), "start");
    let mut open = std::fs::OpenOptions::new();
    drop(open.read(true).write(true).open(&hangs).unwrap());
}

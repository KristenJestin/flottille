//! The rules of the projects a bot acts in (#2350, `docs/bots.md`, "The rules of its projects"):
//! they come with its first call in each, before its first write there, again when they changed and
//! in the new process of a compaction; `project` `rules` reads them, for a session too. Against the
//! real daemon with the fake ACP agent and the fake `gh`, throwaway projects and temporary XDG
//! folders.

use crate::bot_compaction;
use crate::common;
use crate::rules::root;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use serde_json::{Value, json};

const HEADING: &str = "# The rules of app";
const RULE: &str = "Name every pull request after its ticket.";

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// A project `name` over a throwaway repository with one commit, an `AGENTS.md` in it when `file`:
/// its folder.
fn project(user: &User, name: &str, file: bool) -> PathBuf {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    if file {
        std::fs::write(folder.join("AGENTS.md"), "Run the checks.\n").unwrap();
    }
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
    folder
}

fn set_rules(user: &User, name: &str, rules: Value) {
    let mut params = rules;
    params["project"] = name.into();
    user.call("rules.set", params).unwrap();
}

/// A user with the projects `app`, which has a rule and an `AGENTS.md`, and `site`, which has
/// neither.
fn user() -> User {
    let user = User::with_fake_agent().with_fake_gh();
    project(&user, "app", true);
    project(&user, "site", false);
    set_rules(&user, "app", json!({"text": RULE}));
    user
}

/// The bot `name`, in `mode`, its scope `scope`, once it answered its first message.
fn bot(user: &User, name: &str, mode: &str, scope: Value) -> Mcp {
    let made = user
        .call(
            "bot.create",
            json!({"name": name, "look": {"colour": "#3b82f6"}, "mode": mode, "scope": scope}),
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
    Mcp::initialize(&url, &authorization)
}

fn requests(user: &User) -> usize {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .len()
}

fn passed(answer: &Answer) -> &str {
    assert!(!answer.error, "{}", answer.text);
    assert!(!answer.text.starts_with("Waiting for"), "{}", answer.text);
    &answer.text
}

fn read(mcp: &Mcp, project: &str) -> String {
    let read = mcp.call("fs_read", json!({"project": project, "path": "README.md"}));
    passed(&read).to_owned()
}

#[test]
fn a_bot_s_first_call_in_a_project_brings_its_rules_once() {
    let user = user();
    let mcp = bot(&user, "Ada", "full", json!("all"));

    let first = read(&mcp, "app");

    let (result, rules) = first
        .split_once(HEADING)
        .unwrap_or_else(|| panic!("no rules: {first}"));
    assert!(result.contains("app"), "{first}");
    assert!(rules.contains("They add to the global rules"), "{first}");
    assert!(rules.contains(RULE), "{first}");
    // Its rule file by its name, and how to read it; not its text, nor the global rules.
    let how = "- AGENTS.md: fs_read {\"project\": \"app\", \"path\": \"AGENTS.md\"}";
    assert!(rules.trim_end().ends_with(how), "{first}");
    assert!(!rules.contains("Run the checks."), "{first}");
    assert!(!rules.contains("Commit only when"), "{first}");

    assert!(!read(&mcp, "app").contains(HEADING));
    // A project with no rules of its own brings nothing.
    let none = read(&mcp, "site");
    assert!(!none.contains("The rules of site"), "{none}");
}

#[test]
fn they_come_again_when_they_changed_and_after_a_compaction() {
    let user = bot_compaction::user();
    set_rules(&user, "app", json!({"text": RULE}));
    let id = bot_compaction::bot(&user);
    let mcp = bot_compaction::talked_to(&user, &id);
    assert!(read(&mcp, "app").contains(RULE));
    assert!(!read(&mcp, "app").contains(HEADING));

    set_rules(&user, "app", json!({"text": "Squash every merge."}));

    let changed = read(&mcp, "app");
    assert!(
        changed.contains("The rules of app changed since you were given them"),
        "{changed}"
    );
    assert!(changed.contains("Squash every merge."), "{changed}");
    assert!(!changed.contains(RULE), "{changed}");
    assert!(!read(&mcp, "app").contains(HEADING));

    bot_compaction::send(&user, &id, "FULL");
    bot_compaction::compacted(&user, &id);
    let (url, authorization) = server_of(&user, 1);
    let mcp = Mcp::initialize(&url, &authorization);
    let after = read(&mcp, "app");
    assert!(after.contains("Squash every merge."), "{after}");
    assert!(!after.contains("changed since"), "{after}");
    assert!(!read(&mcp, "app").contains(HEADING));
}

/// `app` on GitHub, its forge and its tracker declared, with the issue #1 and the ready workspace
/// `login`, its branch pushed.
fn on_github(user: &User) {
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
    user.git(&folder, &["push", "--quiet", "origin", "main"]);
    user.git(
        &folder,
        &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
    );
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}],
            "tracker": {"kind": "github", "repository": "."}}),
    )
    .unwrap();
    let made = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login", "offline": true}),
        )
        .unwrap();
    assert_eq!(made["state"], "ready", "{made}");
    let worktree = PathBuf::from(made["folder"].as_str().unwrap());
    let branch = user
        .git_output(&worktree, &["rev-parse", "--abbrev-ref", "HEAD"])
        .trim()
        .to_owned();
    user.git(
        &worktree,
        &[
            "update-ref",
            &format!("refs/remotes/origin/{branch}"),
            "HEAD",
        ],
    );
    user.gh_script(json!({"created_issue": 7, "issues": {"acme/app": {
        "1": {"number": 1, "title": "The login fails", "state": "OPEN", "body": "About it",
            "url": "https://github.com/acme/app/issues/1",
            "labels": [], "assignees": [], "comments": []}}}}));
}

#[test]
fn a_bot_s_first_write_in_a_project_waits_for_its_rules_and_goes_the_second_time() {
    let user = user();
    on_github(&user);
    let writes = [
        (
            "Ada",
            "forge",
            json!({"action": "create", "project": "app", "workspace": "login",
                "repository": ".", "title": "Fix the login"}),
        ),
        (
            "Iris",
            "tickets",
            json!({"action": "create", "in_project": "app", "title": "The login is slow",
                "body": "It takes a minute."}),
        ),
        (
            "Noor",
            "tickets",
            json!({"action": "comment", "in_project": "app", "ticket": "#1", "body": "Seen."}),
        ),
        (
            "Remy",
            "agent_launch",
            json!({"kind": "led", "project": "app", "title": "Fix login", "workspace": "main",
                "brief": "Fix the login."}),
        ),
    ];
    for (nth, (name, tool, mut args)) in writes.into_iter().enumerate() {
        let mcp = bot(&user, name, "ask", json!("all"));
        if tool == "agent_launch" {
            let added = mcp.call("bot_task", json!({"action": "add", "title": "Fix login"}));
            args["task"] = passed(&added)["Task ".len()..]
                .split_whitespace()
                .next()
                .and_then(|id| id.parse::<u64>().ok())
                .unwrap()
                .into();
        }

        let first = mcp.call(tool, args.clone());

        assert!(first.error, "{tool}: {}", first.text);
        assert!(
            first
                .text
                .starts_with("not done yet: this is your first write in app"),
            "{tool}: {}",
            first.text
        );
        assert!(first.text.contains(RULE), "{tool}: {}", first.text);
        // Nothing was asked of the user.
        assert_eq!(requests(&user), nth, "{tool}");

        // Made again, it is judged as any write: a card in Ask.
        let second = mcp.call(tool, args);
        assert!(
            second.text.starts_with("Waiting for the user's approval"),
            "{tool}: {}",
            second.text
        );
        assert!(!second.text.contains(HEADING), "{tool}: {}", second.text);
        assert_eq!(requests(&user), nth + 1, "{tool}");
    }
}

#[test]
fn a_write_after_a_read_that_brought_the_rules_goes_at_once_and_so_does_one_with_no_rules() {
    let user = user();
    on_github(&user);
    let mcp = bot(&user, "Ada", "full", json!("all"));
    assert!(read(&mcp, "app").contains(RULE));

    let made = mcp.call(
        "tickets",
        json!({"action": "create", "in_project": "app", "title": "The login is slow",
            "body": "It takes a minute."}),
    );
    assert!(passed(&made).contains("issues/7"), "{}", made.text);

    let run = mcp.call(
        "run",
        json!({"project": "site", "line": "git commit --allow-empty -m start-again"}),
    );
    assert!(!run.text.contains("not done yet"), "{}", run.text);
}

#[test]
fn a_bot_reads_the_rules_of_a_project_of_its_scope() {
    let user = user();
    let mcp = bot(&user, "Ada", "ask", json!(["app"]));

    let rules = mcp.call("project", json!({"action": "rules", "project": "app"}));

    let text = passed(&rules);
    assert!(text.starts_with(HEADING), "{text}");
    assert!(text.contains("They add to the global rules"), "{text}");
    assert!(text.contains(RULE), "{text}");
    assert!(text.contains("- AGENTS.md: fs_read"), "{text}");
    assert_eq!(text.matches(HEADING).count(), 1, "{text}");
    // Read, they are not given again.
    assert!(!read(&mcp, "app").contains(HEADING));

    let outside = mcp.call("project", json!({"action": "rules", "project": "site"}));
    assert!(outside.error, "{}", outside.text);
    assert_eq!(
        outside.text,
        "refused: site is not in this bot's scope (app): the user changes it in the bot's settings"
    );
    assert_eq!(requests(&user), 0);
}

#[test]
fn a_session_reads_the_rules_of_another_project() {
    let user = user();
    project(&user, "wiki", true);
    set_rules(&user, "wiki", json!({"text": "One page per subject."}));
    let (_, mcp) = root(&user, None);

    let own = mcp.call("project", json!({"action": "rules"}));
    assert!(
        passed(&own).starts_with("The rules agents of project app get from now on"),
        "{}",
        own.text
    );
    let other = mcp.call("project", json!({"action": "rules", "project": "wiki"}));
    let text = passed(&other);
    assert!(text.starts_with("# The rules of wiki"), "{text}");
    assert!(text.contains("One page per subject."), "{text}");
    let file = user.path("work/wiki/AGENTS.md");
    assert!(
        text.contains(&format!("fs_read {{\"path\": {}}}", json!(file))),
        "{text}"
    );
    let unknown = mcp.call("project", json!({"action": "rules", "project": "nowhere"}));
    assert_eq!(unknown.text, "refused: no project named nowhere");
}

#[test]
fn a_project_whose_rules_stand_alone_says_so() {
    let user = user();
    set_rules(&user, "app", json!({"alone": true}));
    let mcp = bot(&user, "Ada", "full", json!("all"));

    let first = read(&mcp, "app");

    assert!(
        first.contains(
            "They stand alone: the global rules (\"How to work\" in your instructions) do not \
             hold in app."
        ),
        "{first}"
    );
    assert!(first.contains(RULE), "{first}");
}

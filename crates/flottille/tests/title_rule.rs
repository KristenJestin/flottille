//! The title rule (#1889, `docs/tools.md`, "The session's title"): how the user wants sessions
//! titled, once for every project (`new_session_title_rule` of `providers.toml`) and per project
//! (`title_rule` of its file, which replaces the global one). A root reads it beside its title
//! guidance, and an agent that launches reads it in `agent_launch`'s guide; the fixed limits stay.
//! Against the real daemon with the fake ACP agent, throwaway repositories and temporary XDG
//! folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

const GLOBAL: &str = "Start with the ticket's key, then what is done, in French";
const OWN: &str = "Name the screen first, then the change";

fn user() -> User {
    let user = User::with_fake_agent();
    project(&user, "app");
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

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn shown(user: &User, agent: &str) -> Value {
    user.call("agent.show", json!({"agent": agent})).unwrap()
}

/// A root the user starts in `project`, its first turn ended: its id and its MCP session.
fn root(user: &User, project: &str) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let started = user
        .call(
            "agent.start",
            json!({"project": project, "message": "hello"}),
        )
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("the turn's end", || {
        shown(user, &id)["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization))
}

/// The session's part of an agent's instructions: after the cache boundary.
fn session_part(user: &User, agent: &str) -> String {
    let instructions = shown(user, agent)["agent"]["instructions"]
        .as_str()
        .unwrap()
        .to_owned();
    let (before, after) = instructions
        .split_once("__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__")
        .unwrap();
    assert!(
        !before.contains(GLOBAL) && !before.contains(OWN),
        "the shared part names no rule"
    );
    after.to_owned()
}

fn set_global(user: &User, rule: &str) {
    user.call(
        "provider.set_new_session_title_rule",
        json!({"title_rule": rule}),
    )
    .unwrap();
}

fn set_own(user: &User, project: &str, rule: &str) {
    user.call(
        "project.set_conventions",
        json!({"name": project, "title_rule": rule}),
    )
    .unwrap();
}

fn said(user: &User, args: &[&str]) -> String {
    let output = user.run(args);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn with_a_global_rule_a_new_root_s_instructions_hold_it_beside_the_title_guidance() {
    let user = user();
    let (before, _) = root(&user, "app");
    set_global(&user, GLOBAL);
    let (after, _) = root(&user, "app");

    let part = session_part(&user, &after);
    let guidance = "title the session with session_title, in the user's language: 3 to 8 words \
                    that say the work.";
    let rule = format!(
        "The user's rule for titles, within those limits (one line, 60 characters at most): \
         {GLOBAL}."
    );
    let at = part.find(guidance).expect("the title guidance");
    let ruled = part.find(&rule).expect("the rule beside it");
    assert!(ruled > at, "{part}");
    // Without one, nothing is added; a session started before keeps its frozen instructions.
    assert!(!session_part(&user, &before).contains("rule for titles"));
}

#[test]
fn without_a_rule_a_root_s_instructions_add_nothing() {
    let user = user();
    let (id, _) = root(&user, "app");
    assert!(!session_part(&user, &id).contains("rule for titles"));
}

#[test]
fn a_project_rule_replaces_the_global_one_for_that_project_s_sessions_only() {
    let user = user();
    project(&user, "shop");
    set_global(&user, GLOBAL);
    set_own(&user, "shop", OWN);

    let (shop, _) = root(&user, "shop");
    let (app, _) = root(&user, "app");

    let shop = session_part(&user, &shop);
    assert!(shop.contains(OWN), "{shop}");
    assert!(!shop.contains(GLOBAL), "{shop}");
    let app = session_part(&user, &app);
    assert!(app.contains(GLOBAL), "{app}");
    assert!(!app.contains(OWN), "{app}");
}

#[test]
fn a_pilot_s_agent_launch_guidance_holds_the_rule_in_force() {
    let user = user();
    project(&user, "shop");
    let (_, plain) = root(&user, "app");
    let guide = plain.call("agent_launch", json!({"action": "guide"})).text;
    assert!(!guide.contains("rule for titles"), "{guide}");

    set_global(&user, GLOBAL);
    set_own(&user, "shop", OWN);
    let (_, app) = root(&user, "app");
    let (_, shop) = root(&user, "shop");

    let guide = app.call("agent_launch", json!({"action": "guide"})).text;
    assert!(
        guide.contains(&format!(
            "The user's rule for titles, for the title you give (a session's or a helper's), \
             within its few words: {GLOBAL}."
        )),
        "{guide}"
    );
    let guide = shop.call("agent_launch", json!({"action": "guide"})).text;
    assert!(guide.contains(OWN) && !guide.contains(GLOBAL), "{guide}");
    // The listed description never carries it.
    let listed = app
        .tools()
        .into_iter()
        .find(|tool| tool["name"] == "agent_launch")
        .unwrap();
    assert!(!listed.to_string().contains(GLOBAL), "{listed}");
}

#[test]
fn an_agent_s_title_is_still_refused_past_60_characters_whatever_the_rule() {
    let user = user();
    set_global(
        &user,
        "Use long titles of twelve words, a hundred characters is fine",
    );
    let (id, mcp) = root(&user, "app");

    let long = "Rework every page of the Flottille site with a brand new design system";
    let answer = mcp.call("session_title", json!({"title": long}));
    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("at most 60 characters"),
        "{}",
        answer.text
    );
    assert_eq!(shown(&user, &id)["agent"]["title"], Value::Null);
}

#[test]
fn the_global_rule_is_set_by_the_command_line_and_said_by_provider_list() {
    let user = user();
    assert_eq!(
        user.call("provider.list", Value::Null).unwrap()["new_session_title_rule"],
        Value::Null
    );
    assert!(said(&user, &["provider", "list"]).contains("Title rule: none.\n"));

    assert_eq!(
        said(&user, &["provider", "new-session", "--title-rule", GLOBAL]),
        format!("New sessions are titled by your rule: {GLOBAL}.\n")
    );
    assert!(said(&user, &["provider", "list"]).contains(&format!("Title rule: {GLOBAL}.\n")));
    assert_eq!(
        user.call("provider.list", Value::Null).unwrap()["new_session_title_rule"],
        GLOBAL
    );
    let file = std::fs::read_to_string(user.path("config/flottille/providers.toml")).unwrap();
    assert!(
        file.contains(&format!("new_session_title_rule = \"{GLOBAL}\"")),
        "{file}"
    );

    assert_eq!(
        said(&user, &["provider", "new-session", "--title-rule", ""]),
        "New sessions are titled by Flottille's guidance alone.\n"
    );
    assert_eq!(
        user.call("provider.list", Value::Null).unwrap()["new_session_title_rule"],
        Value::Null
    );
}

#[test]
fn a_rule_on_several_lines_or_too_long_is_refused() {
    let user = user();
    let error = user
        .call(
            "provider.set_new_session_title_rule",
            json!({"title_rule": "Ticket first\nthen the rest"}),
        )
        .unwrap_err()
        .1;
    assert!(error.contains("one line"), "{error}");
    let error = user
        .call(
            "project.set_conventions",
            json!({"name": "app", "title_rule": "x".repeat(501)}),
        )
        .unwrap_err()
        .1;
    assert!(error.contains("500 characters"), "{error}");
}

#[test]
fn the_project_file_s_key_is_read_and_written() {
    let user = user();
    set_own(&user, "app", OWN);
    let file = std::fs::read_to_string(user.path("config/flottille/projects/app.toml")).unwrap();
    assert!(file.contains(&format!("title_rule = \"{OWN}\"")), "{file}");
    assert_eq!(
        user.call("project.settings", json!({"name": "app"}))
            .unwrap()["title_rule"],
        OWN
    );

    // Written by hand, it is read as well.
    std::fs::write(
        user.path("config/flottille/projects/app.toml"),
        file.replace(OWN, "Say the screen"),
    )
    .unwrap();
    assert_eq!(
        user.call("project.settings", json!({"name": "app"}))
            .unwrap()["title_rule"],
        "Say the screen"
    );

    assert_eq!(
        said(&user, &["project", "edit", "app", "--title-rule", OWN]),
        format!("Project app: its sessions are titled by its rule: {OWN}.\n")
    );
    assert_eq!(
        said(&user, &["project", "edit", "app", "--title-rule", ""]),
        "Project app: its sessions are titled by the global rule.\n"
    );
    let file = std::fs::read_to_string(user.path("config/flottille/projects/app.toml")).unwrap();
    assert!(!file.contains("title_rule"), "{file}");
}

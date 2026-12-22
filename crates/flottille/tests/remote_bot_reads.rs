//! A bot reads a project of another machine as one of its own (#2171, `docs/bots.md`, "Its
//! scope"; `docs/remote.md`, "Machines are one"): a call that names a project of its scope this
//! machine has not goes to the machine that lists it, which plays it in that project's main
//! checkout through the code it plays its own bots' calls with, and its answer comes back as a
//! local one. A hub served in the test on 127.0.0.1 and two daemons, each with its own temporary
//! HOME and XDG folders and fake agents, the fake `gh` on the server.

use crate::remote_asks::offline;
use crate::remote_bot_scope::{DOCS, bot, machines_with, no_request, passed};
use crate::remote_deliveries::{off, prompts_with};
use crate::remote_launch::{
    Machine, TestHub, a_while, allowing, done, eventually, pc_and_server, prompted, refusal,
    refused, sent_with, server_user,
};
use crate::remote_session_tools::tools_of;

use flottille_link::{BotScope, Call, MachineMessage};
use serde_json::{Value, json};

/// `pc` and `server` linked, both with `app`, `site` on the server alone.
fn machines() -> (TestHub, Machine, Machine) {
    let (hub, pc, server, _, _) = machines_with(server_user(allowing()).with_fake_gh());
    (hub, pc, server)
}

fn site(server: &Machine) -> std::path::PathBuf {
    server.user.path("work/site")
}

/// How many calls of `tool` the server says it played for an agent of pc.
fn played(server: &Machine, tool: &str) -> usize {
    server
        .log()
        .matches(&format!("flottille daemon: {tool} of agent "))
        .count()
}

#[test]
fn a_bot_reads_a_file_of_a_project_of_another_machine() {
    let (_hub, pc, server) = machines();
    std::fs::create_dir_all(site(&server).join("docs")).unwrap();
    std::fs::write(
        site(&server).join("docs/install.md"),
        "Unpack the archive first.\n",
    )
    .unwrap();
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));

    let read = mcp.call("fs_read", json!({"project": "site", "path": "README.md"}));
    assert!(passed(&read).contains("site"), "{}", read.text);
    let listed = mcp.call("fs_list", json!({"project": "site", "path": "."}));
    assert!(passed(&listed).contains("docs"), "{}", listed.text);
    let found = mcp.call(
        "search",
        json!({"project": "site", "pattern": "Unpack the archive"}),
    );
    let (path, _) = passed(&found)
        .lines()
        .find_map(|line| line.split_once(":1:"))
        .unwrap_or_else(|| panic!("no match in {}", found.text));
    let read = mcp.call("fs_read", json!({"project": "site", "path": path}));
    assert!(
        passed(&read).contains("Unpack the archive first."),
        "{}",
        read.text
    );

    assert!(no_request(&server), "{:#?}", server.requests());
    assert!(no_request(&pc), "{:#?}", pc.requests());
}

#[test]
fn a_long_answer_of_another_machine_is_read_whole_with_run_status() {
    let (_hub, pc, server) = machines();
    // The harness turns the limit off: on both, so that a cut made on the server would show.
    for machine in [&pc, &server] {
        machine
            .user
            .call("tool_results.set", json!({"limit": 8000}))
            .unwrap();
    }
    let lines: String = (1..=150)
        .map(|n| format!("needle {n} {}\n", "hay ".repeat(25)))
        .collect();
    std::fs::write(site(&server).join("long.txt"), lines).unwrap();
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));

    let found = mcp.call("search", json!({"project": "site", "pattern": "needle"}));
    let text = passed(&found);
    let at = text
        .find("res_")
        .unwrap_or_else(|| panic!("not cut: {text}"));
    let result: String = text[at..].chars().take_while(|c| *c != '"').collect();
    let rest = mcp.call("run_status", json!({"run": result, "start": 70}));

    assert!(passed(&rest).contains("needle 7"), "{}", rest.text);
}

#[test]
fn a_bot_reads_the_forge_and_the_tickets_of_a_project_of_another_machine() {
    let (_hub, pc, server) = machines();
    server.git(
        &site(&server),
        &["remote", "add", "origin", "git@github.com:acme/site.git"],
    );
    server
        .user
        .call(
            "project.set_settings",
            json!({"name": "site",
                "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/site"}}],
                "tracker": {"kind": "github", "repository": "."}}),
        )
        .unwrap();
    server.user.gh_script(json!({
        "pulls": {"acme/site": {
            "site/docs": {"number": 12, "title": "Publish the docs", "state": "OPEN",
                "isDraft": false, "baseRefName": "main",
                "url": "https://github.com/acme/site/pull/12"}}},
        "issues": {"acme/site": {
            "1": {"number": 1, "title": "The docs are out of date", "state": "OPEN",
                "body": "About it", "url": "https://github.com/acme/site/issues/1",
                "labels": [], "assignees": [], "comments": []}}}}));
    // No project of pc declares a forge nor a tracker: the bot has the tools for the server's.
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let listed = mcp.call("forge", json!({"action": "list", "project": "site"}));
    assert!(passed(&listed).contains("#12"), "{}", listed.text);
    let listed = mcp.call("tickets", json!({"action": "list", "in_project": "site"}));
    assert!(
        passed(&listed).contains("The docs are out of date"),
        "{}",
        listed.text
    );
    // Every tool that takes a project follows.
    let listed = mcp.call("workspace", json!({"action": "list", "project": "site"}));
    passed(&listed);
    let listed = mcp.call("routine", json!({"action": "list", "project": "site"}));
    passed(&listed);
    assert_eq!(played(&server, "workspace"), 1, "{}", server.log());
    assert_eq!(played(&server, "routine"), 1, "{}", server.log());

    assert!(no_request(&server), "{:#?}", server.requests());
    assert!(no_request(&pc), "{:#?}", pc.requests());
}

#[test]
fn a_bot_has_the_forge_once_another_machine_lists_a_project() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (id, mcp) = bot(&pc, "full", json!("all"));
    assert!(!mcp.names().contains(&"forge".to_owned()));

    let late = server.user.path("work/late");
    server.user.git_init(&late);
    server
        .user
        .call("project.add", json!({"folder": late, "name": "late"}))
        .unwrap();

    // Its record, not `mcp.names()`: the client keeps the list it read for a while.
    eventually("the forge for the project of the server", || {
        tools_of(&pc.agent(&id))
            .iter()
            .any(|tool| tool.ends_with("forge"))
    });
    // Its running session has it: the server answers the call.
    mcp.call("forge", json!({"action": "list", "project": "late"}));
    assert_eq!(played(&server, "forge"), 1, "{}", server.log());
}

#[test]
fn a_session_of_a_project_only_another_machine_has_is_read_by_its_title() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let read = mcp.call("session_read", json!({"project": "site", "session": DOCS}));

    passed(&read);
    assert_eq!(played(&server, "session_read"), 1, "{}", server.log());
}

#[test]
fn a_project_of_both_machines_is_read_here() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));

    let read = mcp.call("fs_read", json!({"project": "app", "path": "a.txt"}));

    assert!(passed(&read).contains("a, changed"), "{}", read.text);
    assert_eq!(played(&server, "fs_read"), 0, "{}", server.log());
}

#[test]
fn a_read_held_there_is_a_card_here_and_plays_once_allowed() {
    let (_hub, pc, server) = machines();
    std::fs::write(
        site(&server).join(".env"),
        "# The settings of site.\nPORT=4100\n",
    )
    .unwrap();
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));

    let read = mcp.call("fs_read", json!({"project": "site", "path": ".env"}));

    let text = done(&read);
    assert!(
        text.starts_with("Waiting for the user's approval, request #"),
        "not held: {text}"
    );
    // One request, of the machine the file is on, which every window of the user shows.
    let requests = server.requests();
    assert_eq!(requests.len(), 1, "{requests:#?}");
    assert_eq!(requests[0]["tool"], "fs_read");
    assert_eq!(requests[0]["held_by"], "user");
    assert_eq!(requests[0]["call"]["project"], "site", "{:#?}", requests[0]);
    assert_eq!(requests[0]["call"]["path"], ".env", "{:#?}", requests[0]);
    assert!(no_request(&pc), "{:#?}", pc.requests());

    server
        .user
        .call("approval.approve", json!({"number": requests[0]["number"]}))
        .unwrap();

    prompted(&pc, "The settings of site.");
    a_while();
    assert_eq!(prompts_with(&pc, "The settings of site."), 1);
    assert!(no_request(&server), "{:#?}", server.requests());
}

/// The call `args` of `fs_read` a runner's daemon sends for its bot `ada1`, whose scope covers
/// `app` alone.
fn forged_read(args: Value) -> MachineMessage {
    MachineMessage::Call(Box::new(Call {
        id: "call-ada1-read".into(),
        launch: String::new(),
        caller: "ada1".into(),
        agent: "ada1".into(),
        tool: "fs_read".into(),
        arguments: args.to_string(),
        project: String::new(),
        title: String::new(),
        tree: "ada1".into(),
        mode: "full".into(),
        switch: None,
        tools: vec!["fs_read".into()],
        bot: Some(BotScope {
            home_of_before: "app".into(),
            all: false,
            projects: vec!["app".into()],
            tasks: Vec::new(),
        }),
    }))
}

#[test]
fn a_project_out_of_its_scope_on_another_machine_is_refused() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "full", json!(["app"]));
    let outside =
        "refused: site is not in this bot's scope (app): the user changes it in the bot's settings";

    for (tool, args) in [
        ("fs_read", json!({"project": "site", "path": "README.md"})),
        ("fs_list", json!({"project": "site", "path": "."})),
        ("search", json!({"project": "site", "pattern": "site"})),
    ] {
        assert_eq!(refused(&mcp.call(tool, args)), outside, "{tool}");
        assert_eq!(played(&server, tool), 0, "{}", server.log());
    }

    // Sent all the same, the machine of the project refuses it by the scope the call carries.
    let key = pc.stand_in();
    let answers = sent_with(
        &key,
        &server,
        vec![forged_read(json!({"project": "site", "path": "README.md"}))],
    );
    assert_eq!(refusal(&answers[0]), outside);
    assert!(no_request(&server), "{:#?}", server.requests());
}

#[test]
fn a_machine_that_is_off_is_said() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    off(&server);
    offline(&pc, "server");

    let read = mcp.call("fs_read", json!({"project": "site", "path": "README.md"}));

    let text = refused(&read);
    assert!(text.contains("server is offline"), "{text}");
    assert!(text.contains("the project site"), "{text}");
    assert!(text.contains("call again once server is back"), "{text}");
    assert!(no_request(&pc), "{:#?}", pc.requests());
}

#[test]
fn a_project_no_machine_has_is_said_unknown() {
    let (_hub, pc, _server) = machines();
    let (_, mcp) = bot(&pc, "ask", json!("all"));

    for (tool, args) in [
        ("fs_read", json!({"project": "nope", "path": "README.md"})),
        ("forge", json!({"action": "list", "project": "nope"})),
    ] {
        assert_eq!(
            refused(&mcp.call(tool, args)),
            "refused: no project named nope",
            "{tool}"
        );
    }
}

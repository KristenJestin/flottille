//! A bot reads a project of another machine as one of its own (#2171, `docs/bots.md`, "Its
//! scope"; `docs/remote.md`, "Machines are one"): a call that names a project of its scope this
//! machine has not goes to the machine that lists it, which plays it in that project's main
//! checkout through the code it plays its own bots' calls with, and its answer comes back as a
//! local one. A hub served in the test on 127.0.0.1 and two daemons, each with its own temporary
//! HOME and XDG folders and fake agents, the fake `gh` on the server.

use crate::remote_asks::offline;
use crate::remote_bot_scope::{DOCS, bot, machines_with, no_request, passed};
use crate::remote_bot_sessions::task_for;
use crate::remote_deliveries::{off, prompts_with};
use crate::remote_launch::{
    Machine, TestHub, a_while, allowing, done, eventually, pair, pc_and_server, prompted, refusal,
    refused, sent_with, server_user,
};
use crate::remote_session_tools::tools_of;

use flottille_link::{BotScope, Call, MachineMessage};
use serde_json::{Value, json};

/// `pc` and `server` linked, both with `app`, `site` on the server alone.
pub(crate) fn machines() -> (TestHub, Machine, Machine) {
    let (hub, pc, server, _, _) = machines_with(server_user(allowing()).with_fake_gh());
    (hub, pc, server)
}

pub(crate) fn site(server: &Machine) -> std::path::PathBuf {
    server.user.path("work/site")
}

/// How many calls of `tool` the server says it played for an agent of pc.
pub(crate) fn played(server: &Machine, tool: &str) -> usize {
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

/// `folder`'s one remote, on `machine`.
fn remote_of(machine: &Machine, folder: &std::path::Path, url: &str) {
    machine.git(folder, &["remote", "add", "origin", url]);
}

#[test]
fn a_project_of_both_machines_is_read_here() {
    let (_hub, pc, server) = machines();
    // The same one: their repositories have the same remote.
    remote_of(&pc, &pc.folder(), "git@github.com:acme/app.git");
    remote_of(&server, &server.folder(), "https://github.com/acme/app.git");
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    let read = || mcp.call("fs_read", json!({"project": "app", "path": "a.txt"}));
    eventually("the remotes known", || !read().error);

    assert!(passed(&read()).contains("a, changed"), "{}", read().text);
    assert_eq!(played(&server, "fs_read"), 0, "{}", server.log());
}

#[test]
fn another_project_of_the_same_name_here_is_told_apart_by_its_machine() {
    let (_hub, pc, server) = machines();
    remote_of(&pc, &pc.folder(), "git@github.com:acme/app.git");
    remote_of(&server, &server.folder(), "git@github.com:other/app.git");
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let written = mcp.call(
        "workspace",
        json!({"action": "create", "project": "app", "name": "login"}),
    );
    let text = refused(&written);
    assert!(text.contains("pc, server"), "{text}");
    assert!(text.contains("machine"), "{text}");
    assert_eq!(played(&server, "workspace"), 0, "{}", server.log());

    let here = mcp.call(
        "fs_read",
        json!({"project": "app", "path": "a.txt", "machine": "pc"}),
    );
    assert!(passed(&here).contains("a, changed"), "{}", here.text);
    let there = mcp.call(
        "fs_read",
        json!({"project": "app", "path": "README.md", "machine": "server"}),
    );
    assert!(passed(&there).contains("app"), "{}", there.text);
    assert_eq!(played(&server, "fs_read"), 1, "{}", server.log());
}

#[test]
fn a_project_of_two_other_machines_is_read_only_when_they_are_the_same() {
    let (hub, pc, server) = machines();
    let laptop = Machine::of(server_user(allowing()));
    pair(&hub, &laptop, "laptop", "runner");
    pc.wait_for("laptop");
    let folder = laptop.user.path("work/site");
    laptop.user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "the site of the laptop\n").unwrap();
    laptop
        .user
        .call("project.add", json!({"folder": folder, "name": "site"}))
        .unwrap();
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    let read = || mcp.call("fs_read", json!({"project": "site", "path": "README.md"}));

    // Neither says a remote: nothing tells they are one.
    eventually("both listed", || {
        let answer = read();
        answer.text.starts_with("refused: site is not known")
            && answer.text.contains("server")
            && answer.text.contains("laptop")
    });
    let chosen = mcp.call(
        "fs_read",
        json!({"project": "site", "path": "README.md", "machine": "laptop"}),
    );
    assert!(
        passed(&chosen).contains("the site of the laptop"),
        "{}",
        chosen.text
    );
    let elsewhere = mcp.call(
        "fs_read",
        json!({"project": "site", "path": "README.md", "machine": "tablet"}),
    );
    assert!(
        refused(&elsewhere).contains("tablet has no project site"),
        "{}",
        elsewhere.text
    );

    remote_of(&laptop, &folder, "git@github.com:acme/site.git");
    remote_of(&server, &site(&server), "git@github.com:acme/site.git");
    eventually("the same project on both", || !read().error);
}

#[test]
fn machine_with_project_keeps_what_workspace_says_of_it() {
    let (_hub, pc, _server) = machines();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let listed = mcp.call(
        "workspace",
        json!({"action": "list", "project": "site", "machine": "tablet"}),
    );

    assert!(
        refused(&listed).starts_with("refused: with machine, workspace only removes"),
        "{}",
        listed.text
    );
}

#[test]
fn a_session_and_an_agent_of_a_bot_in_a_project_of_another_machine_say_what_works() {
    let (_hub, pc, _server) = machines();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let task = task_for(&mcp, "Publish the docs");

    for machine in [json!(null), json!("server")] {
        let launched = mcp.call(
            "agent_launch",
            json!({"kind": "led", "project": "site", "task": task, "machine": machine,
                "title": "Publish the docs", "brief": "Publish the docs."}),
        );
        let text = refused(&launched);
        assert!(text.contains("site is on server"), "{text}");
        assert!(text.contains("session_send"), "{text}");
        assert!(!text.contains("no project named"), "{text}");
    }
    let helped = mcp.call(
        "agent_launch",
        json!({"kind": "child", "project": "site", "title": "Read the README",
            "brief": "Read the README."}),
    );
    let text = refused(&helped);
    assert!(text.contains("site is on server"), "{text}");
    assert!(text.contains("fs_read"), "{text}");
}

/// A PNG of `side` by `side` pixels, each its own colour so that it does not compress to nothing.
fn png(side: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let mut seed = 7_u32;
    image::RgbImage::from_fn(side, side, |_, _| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [red, green, blue, _] = seed.to_be_bytes();
        image::Rgb([red, green, blue])
    })
    .write_to(&mut out, image::ImageFormat::Png)
    .unwrap();
    out.into_inner()
}

#[test]
fn a_picture_of_another_machine_is_shown_to_the_bot() {
    use base64::Engine as _;
    let (_hub, pc, server) = machines();
    // More than one answer of a link carries.
    let picture = png(700);
    assert!(picture.len() > 1 << 20, "{}", picture.len());
    std::fs::write(site(&server).join("login.png"), &picture).unwrap();
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));

    let (answer, images) =
        mcp.call_with_images("fs_read", json!({"project": "site", "path": "login.png"}));

    assert!(passed(&answer).contains("login.png"), "{}", answer.text);
    assert_eq!(images.len(), 1, "{}", answer.text);
    assert_eq!(images[0].0, "image/png");
    assert!(
        images[0].1 == base64::engine::general_purpose::STANDARD.encode(&picture),
        "another picture"
    );
}

#[test]
fn a_picture_held_there_is_shown_to_the_bot_once_allowed() {
    use base64::Engine as _;
    let (_hub, pc, server) = machines();
    let picture = png(24);
    let outside = server.user.path("Pictures/login.png");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    std::fs::write(&outside, &picture).unwrap();
    // The bot's agent takes images in its messages.
    pc.user
        .fake_script(json!({"images": true, "turns": [{"when": "", "do": [{"say": "Seen."}]}]}));
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));

    let held = mcp.call(
        "fs_read",
        json!({"project": "site", "path": outside.to_str().unwrap()}),
    );
    assert!(done(&held).contains("request #"), "{}", held.text);
    let number = server.requests()[0]["number"].clone();
    server
        .user
        .call("approval.approve", json!({"number": number}))
        .unwrap();

    prompted(
        &pc,
        &base64::engine::general_purpose::STANDARD.encode(&picture),
    );
}

#[test]
fn an_answer_past_what_one_result_holds_is_read_whole() {
    let (_hub, pc, server) = machines();
    remote_of(&server, &site(&server), "git@github.com:acme/site.git");
    server
        .user
        .call(
            "project.set_settings",
            json!({"name": "site",
                "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/site"}}],
                "tracker": {"kind": "github", "repository": "."}}),
        )
        .unwrap();
    let comments: Vec<Value> = (1..=15)
        .map(|n| {
            json!({"id": format!("c{n}"), "author": {"login": "ada"},
                "createdAt": "2026-10-01T10:00:00Z",
                "url": format!("https://github.com/acme/site/issues/1#issuecomment-{n}"),
                "body": format!("Comment {n}.\n{}", "It still fails here.\n".repeat(180))})
        })
        .collect();
    server.user.gh_script(json!({"issues": {"acme/site": {
        "1": {"number": 1, "title": "The docs are out of date", "state": "OPEN",
            "body": "About it", "url": "https://github.com/acme/site/issues/1",
            "labels": [], "assignees": [], "comments": comments}}}}));
    // The harness turns the cut of long results off: the server gives as much as it ever does.
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let shown = mcp.call(
        "tickets",
        json!({"action": "show", "in_project": "site", "ticket": "#1", "detail": "full"}),
    );
    let text = passed(&shown);
    let at = text
        .find("res_")
        .unwrap_or_else(|| panic!("not cut: {} characters", text.chars().count()));
    let result: String = text[at..].chars().take_while(|c| *c != '"').collect();
    off(&server);

    // Kept here: read with the server off, each of its comments in it.
    let mut whole = String::new();
    let mut from = 1;
    while from < 3_000 {
        let page = mcp.call(
            "run_status",
            json!({"run": result, "start": from, "tail": 300}),
        );
        if page.error {
            break;
        }
        whole.push_str(&page.text);
        from += 300;
    }
    for n in 1..=15 {
        assert!(whole.contains(&format!("Comment {n}.")), "comment {n}");
    }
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

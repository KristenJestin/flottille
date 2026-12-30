//! An agent lists the user's machines (`docs/tools.md`, "The project", `project {"action":
//! "machines"}`): the names `agent_launch` and `bot_create` take as `machine`, with what the
//! window's Machines says of each, read from the same method (`remote.machines`). A hub served in
//! the test on 127.0.0.1 and daemons, each with its own temporary HOME and XDG folders and fake
//! agents; a machine "off" is its daemon stopped.

use crate::common::User;
use crate::common::mcp::{Mcp, server_of};
use crate::remote_bot_scope::bot;
use crate::remote_launch::{
    Machine, done, eventually, pair, pc_and_server, refused, runner_user, server_user, sign_in,
};

use serde_json::{Value, json};

fn machines(mcp: &Mcp) -> String {
    done(&mcp.call("project", json!({"action": "machines"}))).to_owned()
}

/// The line of the machine `name` in `text`.
fn line<'a>(text: &'a str, name: &str) -> &'a str {
    text.lines()
        .find(|line| {
            line.starts_with(&format!("- {name} ")) || line.starts_with(&format!("- {name}:"))
        })
        .unwrap_or_else(|| panic!("no {name} in {text}"))
}

#[test]
fn an_agent_lists_the_users_machines_as_the_window_does() {
    // This one, a runner on, a runner off, a controller.
    let (hub, pc, _server) = pc_and_server(server_user(None), None);
    let attic_user = runner_user();
    sign_in(&attic_user);
    let attic = Machine::of(attic_user);
    pair(&hub, &attic, "attic", "runner");
    let laptop = Machine::of(runner_user());
    pair(&hub, &laptop, "laptop", "controller");
    pc.wait_for("attic");
    pc.wait_for("laptop");
    assert!(attic.user.run(&["daemon", "stop"]).status.success());
    eventually("attic off", || pc.seen("attic")["state"] == "offline");
    eventually("server's offer", || {
        pc.seen("server")["offers"]["agents"] == json!(["claude"])
    });

    // Answered at once in Ask too: it is a read.
    let (_, mcp) = pc.root("ask");
    let text = machines(&mcp);
    assert_eq!(
        line(&text, "pc"),
        "- pc (this machine): runner, online, runs claude; has app"
    );
    assert_eq!(
        line(&text, "server"),
        "- server: runner, online, runs claude; a launch brings app"
    );
    assert_eq!(
        line(&text, "attic"),
        "- attic: runner, offline, what it runs is said once it is back; a launch brings app"
    );
    assert_eq!(
        line(&text, "laptop"),
        "- laptop: controller, online, runs no agent for the others"
    );
    assert!(pc.requests().is_empty());

    // The machines of the window's method, each with its role and its state, and no other.
    let read = pc.user.call("remote.machines", json!({})).unwrap();
    let shown = read["machines"].as_array().unwrap();
    assert_eq!(text.matches("\n- ").count(), shown.len() + 1, "{text}");
    for machine in shown {
        let of = |key: &str| machine[key].as_str().unwrap();
        let said = format!("- {}: {}, {}, ", of("name"), of("role"), of("state"));
        assert!(line(&text, of("name")).starts_with(&said), "{said}: {text}");
    }
    // Nothing more than the window shows: no key, no address.
    for machine in shown.iter().chain([&read["this"]]) {
        for hidden in ["key", "fingerprint"] {
            let hidden = machine[hidden].as_str().unwrap();
            assert!(!text.contains(hidden), "{hidden}: {text}");
        }
    }
    let url = read["hub"]["url"].as_str().unwrap();
    assert!(!text.contains(url) && !text.contains("127.0.0.1"), "{text}");
}

#[test]
fn a_bot_lists_the_users_machines_with_no_project_of_its_own() {
    let (_hub, pc, _server) = pc_and_server(server_user(None), None);
    eventually("server's offer", || {
        pc.seen("server")["offers"]["agents"] == json!(["claude"])
    });
    let made = pc
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "auto"}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = pc.user.received_requests("session/new").len();
    pc.user
        .call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&pc.user, opened);
    let mcp = Mcp::initialize(&url, &authorization);

    let text = machines(&mcp);
    assert_eq!(
        line(&text, "server"),
        "- server: runner, online, runs claude; a launch brings app"
    );

    // Its tools say where the names come from.
    let tools = mcp.tools();
    let listed = |name: &str| -> &Value { tools.iter().find(|t| t["name"] == name).unwrap() };
    let actions = &listed("project")["inputSchema"]["properties"]["action"]["enum"];
    assert!(actions.as_array().unwrap().contains(&json!("machines")));
    for name in ["agent_launch", "bot_create"] {
        let tool = listed(name).to_string();
        assert!(tool.contains("project machines"), "{tool}");
    }
}

#[test]
fn the_machines_say_which_projects_a_launch_would_bring() {
    // The server has `site`; pc has `app`, whose setup copies its `.env`.
    let (_hub, pc, server) = pc_and_server(server_user(None), None);
    pc.register("[[setup]]\ncopy = [\".env\"]\n");
    std::fs::write(pc.folder().join(".env"), "TOKEN=invented\n").unwrap();
    let site = server.user.path("work/site");
    server.user.git_init(&site);
    server
        .user
        .call("project.add", json!({"folder": site, "name": "site"}))
        .unwrap();
    let (id, mcp) = bot(&pc, "ask", json!(["app", "site"]));

    eventually("the server's projects told", || {
        line(&machines(&mcp), "server").contains("has site")
    });
    let text = machines(&mcp);
    assert_eq!(
        line(&text, "pc"),
        "- pc (this machine): runner, online, runs claude; has app"
    );
    // `site` has no remote there: its sessions push nothing.
    assert_eq!(
        line(&text, "server"),
        "- server: runner, online, runs claude; has site (no remote there); a launch brings app \
         (needs .env from the vault)"
    );
    for said in [
        "nothing is to be added by hand",
        "the launch waits for the user, whose card shares it",
        "has no remote there",
        "refs/flottille/machines/<machine>/<launch>/<branch>",
        "flottille --machine <machine> project add <folder>",
    ] {
        assert!(text.contains(said), "lost: {said}\n{text}");
    }
    assert!(!text.contains("invented"), "{text}");

    // Out of its scope, a project is not said.
    pc.user
        .call("bot.set", json!({"bot": id, "scope": ["site"]}))
        .unwrap();
    let text = machines(&mcp);
    assert!(
        !text.contains("has app") && !text.contains("brings"),
        "{text}"
    );
}

#[test]
fn an_agent_of_a_machine_with_remote_off_is_told_it_is_the_only_one() {
    let user = User::with_fake_agent();
    let folder = user.path("work/app");
    user.git_init(&folder);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);

    // Its programs' accounts are said all the same: a launch here may name one.
    let text = machines(&mcp);
    let (first, accounts) = text.split_once('\n').unwrap();
    assert_eq!(
        first,
        "This machine is linked to no other (remote is off): machine takes no name."
    );
    assert!(
        accounts.starts_with("  accounts of claude: First account (the default one, "),
        "{text}"
    );
    // An action it does not have names this one.
    let unknown = mcp.call("project", json!({"action": "frobnicate"}));
    assert!(refused(&unknown).contains("machines"), "{}", unknown.text);
}

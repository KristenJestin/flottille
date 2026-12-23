//! The rules of a project another machine alone has (#2350, `docs/bots.md`, "The rules of its
//! projects"; `docs/remote.md`, "Machines are one"): they come to a bot as those of a project of
//! its own machine. A hub served in the test on 127.0.0.1 and two daemons, each with its own
//! temporary HOME and XDG folders and fake agents, the fake `gh` on the server.

use crate::remote_bot_reads::{machines, site};
use crate::remote_bot_scope::{bot, no_request, passed};
use crate::remote_bot_writes::{created, on_github};
use crate::remote_launch::Machine;

use serde_json::{Value, json};

const HEADING: &str = "# The rules of site";
const RULE: &str = "Say which page a ticket is about.";

fn set_rules(server: &Machine, text: &str) {
    server
        .user
        .call("rules.set", json!({"project": "site", "text": text}))
        .unwrap();
}

fn create() -> Value {
    json!({"action": "create", "in_project": "site", "title": "Publish the docs",
        "body": "They are out of date."})
}

#[test]
fn the_rules_of_a_project_another_machine_has() {
    let (_hub, pc, server) = machines();
    std::fs::write(site(&server).join("AGENTS.md"), "Run the checks.\n").unwrap();
    set_rules(&server, RULE);
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let read = || {
        let read = mcp.call("fs_read", json!({"project": "site", "path": "README.md"}));
        passed(&read).to_owned()
    };

    let first = read();
    assert!(first.contains(HEADING), "{first}");
    assert!(first.contains(RULE), "{first}");
    assert!(
        first.contains(
            "- AGENTS.md: fs_read {\"project\": \"site\", \"machine\": \"server\", \"path\": \
             \"AGENTS.md\"}"
        ),
        "{first}"
    );
    assert!(!read().contains(HEADING));

    set_rules(&server, "Squash every merge.");
    let changed = read();
    assert!(
        changed.contains("The rules of site changed since you were given them"),
        "{changed}"
    );
    assert!(changed.contains("Squash every merge."), "{changed}");
    assert!(!read().contains(HEADING));

    let asked = mcp.call("project", json!({"action": "rules", "project": "site"}));
    let text = passed(&asked);
    assert!(text.starts_with(HEADING), "{text}");
    assert_eq!(text.matches(HEADING).count(), 1, "{text}");
}

#[test]
fn a_bot_s_first_write_on_another_machine_waits_for_the_rules_there() {
    let (_hub, pc, server) = machines();
    on_github(&server);
    set_rules(&server, RULE);
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let first = mcp.call("tickets", create());

    assert!(first.error, "{}", first.text);
    let text = &first.text;
    assert!(
        text.starts_with("not done yet: this is your first write in site"),
        "{text}"
    );
    assert!(text.contains(RULE), "{text}");
    assert_eq!(created(&server), 0);
    assert!(no_request(&server), "{:#?}", server.requests());

    let second = mcp.call("tickets", create());
    assert!(passed(&second).contains("issues/7"), "{}", second.text);
    assert!(!second.text.contains(HEADING), "{}", second.text);
    assert_eq!(created(&server), 1);
}

#[test]
fn a_session_reads_the_rules_of_a_project_another_machine_has() {
    let (_hub, pc, server) = machines();
    set_rules(&server, RULE);
    let (_, mcp) = pc.root("full");

    let asked = mcp.call("project", json!({"action": "rules", "project": "site"}));

    let text = passed(&asked);
    assert!(text.starts_with(HEADING), "{text}");
    assert!(text.contains(RULE), "{text}");
}

//! The commands of a message the user runs on another machine (#2445, `docs/tools.md`, "Tasks and
//! runs"): read, run and told there through the very methods this machine's own go through. A hub
//! served in the test on 127.0.0.1 and two daemons, each with its own temporary HOME and XDG
//! folders and fake agents; a throwaway repository.

use crate::remote::{Machine, error_of, eventually, pc_and_server, signed};

use crate::common::User;
use serde_json::{Value, json};

/// `method` on `server`, asked from `pc` as its window asks it.
fn there(pc: &Machine, method: &str, params: Value) -> Value {
    pc.raw(&signed(&pc.device(), "n", "server", method, params))
}

/// A session of the project `app` on `machine`, its first turn ended: its id.
fn session(machine: &Machine) -> String {
    let user = &machine.user;
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    id
}

#[test]
fn a_cd_on_the_first_line_is_where_the_block_runs() {
    let (_hub, pc, server) = pc_and_server(User::with_fake_agent());
    let agent = session(&server);
    // A folder of the server alone: read there, never here.
    let folder = server.user.path("home/only-there");
    std::fs::create_dir_all(&folder).unwrap();
    let block = "cd ~/only-there\npwd\necho done";

    let read = there(&pc, "run.check", json!({"agent": agent, "line": block}));

    let read = &read["result"];
    assert_eq!(read["refused"], Value::Null, "{read}");
    assert_eq!(read["folder"], "~/only-there", "{read}");
    assert_eq!(read["machine"], "server", "{read}");
    let confirmed = json!({"words": read["words"], "folder": read["folder"],
        "machine": read["machine"], "commands": read["commands"]});
    let started = there(
        &pc,
        "run.start",
        json!({"agent": agent, "line": block, "read": confirmed}),
    );
    let id = started["result"]["run"]["run"].as_str();
    let id = id.unwrap_or_else(|| panic!("{started}")).to_owned();
    let output = || there(&pc, "run.output", json!({"run": id}))["result"].clone();
    eventually("its end", || output()["state"] == "exited");
    let real = folder.canonicalize().unwrap();
    let real = real.to_str().unwrap();
    let ended = output();
    assert_eq!(ended["folder"], real, "{ended}");
    assert_eq!(ended["exit_code"], 0, "{ended}");
    assert_eq!(ended["output"], format!("$ pwd\n{real}\n$ echo done\ndone"));
    eventually("its agent there is told", || {
        let prompts = server.user.received_requests("session/prompt");
        prompts.iter().any(|request| {
            let text = request["params"]["prompt"][0]["text"].as_str();
            text.is_some_and(|text| text.contains("Ran, in order: `pwd`, `echo done`."))
        })
    });
    let here = pc.user.call("run.list", json!({"ended": true})).unwrap();
    assert_eq!(here["commands"], json!([]), "nothing ran here");
}

#[test]
fn a_folder_that_is_not_there_runs_nothing_and_says_so() {
    let (_hub, pc, server) = pc_and_server(User::with_fake_agent());
    let agent = session(&server);
    // It is here, and not on the machine of the session.
    std::fs::create_dir_all(pc.user.path("home/only-here")).unwrap();
    let block = "cd ~/only-here\ntouch made";

    let read = there(&pc, "run.check", json!({"agent": agent, "line": block}))["result"].clone();

    let why = read["refused"].as_str().unwrap_or_default();
    assert!(why.contains("There is no folder"), "{read}");
    let confirmed = json!({"words": read["words"], "folder": read["folder"],
        "machine": read["machine"]});
    let refused = there(
        &pc,
        "run.start",
        json!({"agent": agent, "line": block, "read": confirmed}),
    );
    assert!(
        error_of(&refused).contains("There is no folder"),
        "{refused}"
    );
    let ran = server.user.call("run.list", json!({"ended": true}));
    assert_eq!(ran.unwrap()["commands"], json!([]));
}

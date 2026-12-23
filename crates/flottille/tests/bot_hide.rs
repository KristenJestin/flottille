//! A bot hidden on this machine (#2101, `docs/cli.md`, `flottille bot hide`): this machine's view
//! alone, kept by its daemon (`bot.hide`, `bot.unhide`, `bot.hidden`) as a project's is, the bot
//! left as it is. Against the real daemon with temporary XDG folders; no agent runs.

use crate::common;

use std::process::Output;

use common::User;
use serde_json::{Value, json};

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The bot `name` made through the daemon: its id.
fn bot(user: &User, name: &str) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": name, "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

/// What `flottille bot list --hidden --json` says is hidden on this machine: the bots' ids.
fn hidden_json(user: &User) -> Vec<String> {
    let output = user.run(&["bot", "list", "--hidden", "--json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let listed: Value = serde_json::from_slice(&output.stdout).unwrap();
    listed["hidden"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_cli_hides_and_shows_a_bot() {
    let user = User::with_fake_agent();
    let ada = bot(&user, "Ada");

    assert!(hidden_json(&user).is_empty(), "nothing is hidden at first");
    let none = user.run(&["bot", "list", "--hidden"]);
    assert!(none.status.success(), "{}", stderr(&none));
    assert!(
        stdout(&none).contains("No bot is hidden on this machine."),
        "{}",
        stdout(&none)
    );

    // By its name: what is kept is its id, the key of its row.
    let hidden = user.run(&["bot", "hide", "Ada"]);
    assert!(hidden.status.success(), "{}", stderr(&hidden));
    assert!(
        stdout(&hidden).contains("Hid Ada on this machine."),
        "{}",
        stdout(&hidden)
    );
    assert_eq!(hidden_json(&user), std::slice::from_ref(&ada));
    let listed = user.run(&["bot", "list", "--hidden"]);
    assert!(
        stdout(&listed)
            .lines()
            .any(|line| line.contains(&ada) && line.contains("Ada")),
        "{}",
        stdout(&listed)
    );
    // Hiding is a view of this machine: the bot is still there, listed as it was.
    let all = user.run(&["bot", "list"]);
    assert!(stdout(&all).contains("Ada"), "{}", stdout(&all));

    // Twice is once, by its id as by its name.
    assert!(user.run(&["bot", "hide", &ada]).status.success());
    assert_eq!(hidden_json(&user), std::slice::from_ref(&ada));

    let shown = user.run(&["bot", "unhide", "Ada"]);
    assert!(shown.status.success(), "{}", stderr(&shown));
    assert!(
        stdout(&shown).contains("Showing Ada again on this machine."),
        "{}",
        stdout(&shown)
    );
    assert!(hidden_json(&user).is_empty());
}

#[test]
fn bot_hide_json_prints_the_daemons_answer() {
    let user = User::with_fake_agent();
    let ada = bot(&user, "Ada");
    let hidden = user.run(&["bot", "hide", "Ada", "--json"]);
    assert!(hidden.status.success(), "{}", stderr(&hidden));
    let answer: Value = serde_json::from_slice(&hidden.stdout).unwrap();
    assert_eq!(answer, json!({"hidden": [ada]}));
    let shown = user.run(&["bot", "unhide", "Ada", "--json"]);
    let answer: Value = serde_json::from_slice(&shown.stdout).unwrap();
    assert_eq!(answer, json!({"hidden": []}));
}

#[test]
fn a_bot_that_is_no_bot_is_refused_by_bot_hide() {
    let user = User::with_fake_agent();
    let refused = user.run(&["bot", "hide", "Nobody"]);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("no bot named Nobody"),
        "{}",
        stderr(&refused)
    );
    assert!(hidden_json(&user).is_empty());
}

#[test]
fn the_daemon_keeps_the_hidden_bots_in_the_windows_state_apart_from_the_projects() {
    let user = User::with_fake_agent();
    let ada = bot(&user, "Ada");
    let answer = user.call("bot.hide", json!({"bot": ada})).unwrap();
    assert_eq!(answer, json!({"hidden": [ada.clone()]}));
    assert_eq!(
        user.call("bot.hidden", json!({})).unwrap(),
        json!({"hidden": [ada.clone()]})
    );
    // The window reads it as it opens, under its own key; no project is hidden by it.
    let state = user.call("window.get", json!({})).unwrap();
    assert_eq!(state["state"]["hidden_bots"], json!([ada.clone()]));
    assert!(state["state"]["hidden"].is_null(), "{state}");
    assert_eq!(
        user.call("project.hidden", json!({})).unwrap(),
        json!({"hidden": []})
    );
    // The bot itself is left as it was.
    let listed = user.call("bot.list", json!({})).unwrap();
    assert!(
        listed["bots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|bot| bot["id"] == ada.as_str()),
        "{listed}"
    );
    let shown = user.call("bot.unhide", json!({"bot": ada})).unwrap();
    assert_eq!(shown, json!({"hidden": []}));
}

#[test]
fn bot_hide_takes_a_name_in_any_case_as_the_other_bot_commands() {
    let user = User::with_fake_agent();
    let ada = bot(&user, "Ada");
    let hidden = user.run(&["bot", "hide", "ada"]);
    assert!(hidden.status.success(), "{}", stderr(&hidden));
    assert_eq!(hidden_json(&user), std::slice::from_ref(&ada));
    let shown = user.run(&["bot", "unhide", "ADA"]);
    assert!(shown.status.success(), "{}", stderr(&shown));
    assert!(hidden_json(&user).is_empty());
}

#[test]
fn two_bots_of_one_name_are_refused_with_their_ids_and_unhide_takes_the_hidden_one() {
    let user = User::with_fake_agent();
    let first = bot(&user, "Ada");
    let second = bot(&user, "Ada");
    let refused = user.run(&["bot", "hide", "Ada"]);
    assert!(!refused.status.success());
    let said = stderr(&refused);
    assert!(
        said.contains("2 bots are named Ada") && said.contains(&first) && said.contains(&second),
        "{said}"
    );
    assert!(hidden_json(&user).is_empty());

    // By its id, then shown again by its name: the hidden one of the two is meant.
    assert!(user.run(&["bot", "hide", &second]).status.success());
    let shown = user.run(&["bot", "unhide", "Ada"]);
    assert!(shown.status.success(), "{}", stderr(&shown));
    assert!(hidden_json(&user).is_empty());
}

#[test]
fn removing_a_bot_forgets_that_this_machine_hid_it() {
    let user = User::with_fake_agent();
    let ada = bot(&user, "Ada");
    user.call("bot.hide", json!({"bot": ada})).unwrap();
    user.call("bot.remove", json!({"bot": ada})).unwrap();
    assert!(hidden_json(&user).is_empty());
}

/// A program follows the user's choice (#2322): each change of the list says it whole, once, and
/// `bot list --json` marks every bot.
#[test]
fn hiding_a_bot_is_said_and_listed() {
    let user = User::with_fake_agent();
    let ada = bot(&user, "Ada");
    let bea = bot(&user, "Bea");
    let marks = || {
        let output = user.run(&["bot", "list", "--json"]);
        let listed: Value = serde_json::from_slice(&output.stdout).unwrap();
        [&ada, &bea].map(|id| {
            let bots = listed["bots"].as_array().unwrap();
            bots.iter().find(|bot| bot["id"] == id.as_str()).unwrap()["hidden"].clone()
        })
    };
    assert_eq!(marks(), [json!(false), json!(false)]);
    let watch = user.watch(&["--hello"]);
    assert_eq!(watch.next_event()["name"], "watch.started");
    let said = || {
        let seen = watch.until(|event| event["name"] == "bot.hidden_changed");
        seen.last().unwrap()["data"].clone()
    };

    assert!(user.run(&["bot", "hide", "Ada"]).status.success());
    assert_eq!(said(), json!({"hidden": [ada]}));
    assert_eq!(marks(), [json!(true), json!(false)]);

    // Hidden twice is hidden once: the next one said is Bea's.
    assert!(user.run(&["bot", "hide", "Ada"]).status.success());
    assert!(user.run(&["bot", "hide", "Bea"]).status.success());
    assert_eq!(said(), json!({"hidden": [ada, bea]}));

    assert!(user.run(&["bot", "unhide", "Ada"]).status.success());
    assert_eq!(said(), json!({"hidden": [bea]}));
    assert_eq!(marks(), [json!(false), json!(true)]);

    // One that is removed leaves the list.
    user.call("bot.remove", json!({"bot": bea})).unwrap();
    assert_eq!(said(), json!({"hidden": []}));
}

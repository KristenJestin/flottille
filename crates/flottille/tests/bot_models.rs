//! The models a bot may use (#2795, `docs/bots.md`, "The models it may use"): it chooses among those
//! its user gave it for its sessions and for its helpers, and any other is asked of them, by the
//! request every launch held for the user is; here and on another machine. Each provider is a fake
//! ACP agent of its own; no real agent runs and no sign-in is ever read.

use crate::common;
use crate::model_provider::{
    helper, on_codex, session, sessions, started_on, there, there_on, user, with,
};
use crate::remote_bot_scope::passed;
use crate::remote_launch::{done, eventually, refused};

use common::User;
use common::mcp::Answer;
use serde_json::{Value, json};

const ALL: [&str; 3] = ["claude", "opencode", "codex"];

fn opus() -> Value {
    json!({"provider": "claude", "model": "opus", "effort": null, "for": "hard work"})
}

fn sonnet() -> Value {
    json!({"provider": "claude", "model": "sonnet"})
}

fn two() -> Value {
    json!({"sessions_models": [opus(), sonnet()]})
}

fn bot(user: &User) -> Value {
    let id = user.call("bot.list", json!({})).unwrap()["bots"][0]["id"].clone();
    user.call("bot.show", json!({"bot": id})).unwrap()["bot"].clone()
}

fn set(user: &User, changes: Value) -> Result<Value, (String, String)> {
    let changes = with(json!({"bot": bot(user)["id"]}), changes);
    user.call("bot.set", changes)
}

fn requests(user: &User) -> Vec<Value> {
    let listed = user.call("approval.list", json!({})).unwrap();
    listed["requests"].as_array().unwrap().clone()
}

/// The one request `answer` waits for, with what its card says first.
fn asked(user: &User, answer: &Answer) -> (u64, String) {
    assert!(done(answer).contains("equest #"), "{}", answer.text);
    let requests = requests(user);
    assert_eq!(requests.len(), 1, "{requests:#?}");
    let says = requests[0]["says"][0].as_str().unwrap().to_owned();
    (requests[0]["number"].as_u64().unwrap(), says)
}

/// What the bot was told, by its prompts on Codex, once one holds `text`.
fn told(user: &User, text: &str) -> String {
    let prompts = || {
        let received = user.provider_received("codex");
        let received = received.iter().map(|entry| &entry["received"]);
        let prompts = received.filter(|message| message["method"] == "session/prompt");
        let prompts = prompts.map(|prompt| prompt["params"]["prompt"].to_string());
        prompts.collect::<Vec<_>>()
    };
    eventually(text, || prompts().iter().any(|said| said.contains(text)));
    let found = prompts().into_iter().rfind(|said| said.contains(text));
    found.unwrap()
}

fn on(provider: &str, model: &str) -> (Value, Value) {
    (json!(provider), json!(model))
}

#[test]
fn with_two_models_it_names_the_second_and_nothing_is_asked() {
    let user = user(&ALL);
    let mcp = on_codex(&user, two());

    for named in [sonnet(), json!({"model": "claude-sonnet-5"})] {
        let answer = mcp.call("agent_launch", session(&mcp, named));
        assert_eq!(started_on(&user, &answer), on("claude", "sonnet"));
    }
    assert!(requests(&user).is_empty());
}

#[test]
fn with_two_models_it_names_none_and_the_first_is_taken() {
    let user = user(&ALL);
    let mcp = on_codex(&user, two());

    let answer = mcp.call("agent_launch", session(&mcp, json!({})));

    assert_eq!(started_on(&user, &answer), on("claude", "opus"));
    assert!(requests(&user).is_empty());
}

#[test]
fn a_model_out_of_the_list_is_one_request_in_auto_and_in_full() {
    let user = user(&ALL);
    let mcp = on_codex(&user, two());
    let other = json!({"provider": "codex", "model": "gpt-5.5"});

    for mode in ["full", "auto"] {
        set(&user, json!({"mode": mode})).unwrap();
        let before = sessions(&user);
        let answer = mcp.call("agent_launch", session(&mcp, other.clone()));
        let (number, says) = asked(&user, &answer);
        assert_eq!(
            says,
            "Ada wants to use Codex · gpt-5.5 for the session \"Login\""
        );
        assert_eq!(sessions(&user), before, "nothing starts before the answer");
        user.call("approval.approve", json!({"number": number}))
            .unwrap();
        eventually("the session started", || sessions(&user) == before + 1);
        told(
            &user,
            &format!("Request #{number} (agent_launch) was approved"),
        );
        assert!(requests(&user).is_empty(), "asked once");
    }
    let listed = user.call("agent.list", json!({})).unwrap();
    for agent in listed["agents"].as_array().unwrap() {
        assert_eq!(agent["provider"], "codex", "{agent:#}");
    }
}

/// What the card of the one request that waits states: its title, its effect.
fn stated(user: &User) -> (String, String) {
    let requests = requests(user);
    assert_eq!(requests.len(), 1, "{requests:#?}");
    let says = &requests[0]["deed"]["says"];
    let text = |key: &str| says[key].as_str().unwrap().to_owned();
    (text("title"), text("does"))
}

#[test]
fn the_card_says_first_the_model_what_for_and_the_usual_one_and_an_allow_holds() {
    let user = user(&ALL);
    let models = json!({"sessions_models": [opus()], "helpers_models": [sonnet()]});
    let mcp = on_codex(&user, models);
    let other = json!({"provider": "codex", "model": "gpt-5.5"});
    let routine = json!({"action": "create", "name": "evening", "prompt": "Look.",
        "schedule": "every day 07:00", "zone": "UTC", "project": "app"});
    for (tool, args, title, usual) in [
        (
            "routine",
            with(routine, other.clone()),
            "Use Codex · gpt-5.5 for a routine?",
            "the usual one of its sessions is Claude · opus.",
        ),
        (
            "agent_launch",
            helper(other.clone()),
            "Use Codex · gpt-5.5 for a helper?",
            "the usual one of its helpers is Claude · Sonnet.",
        ),
        (
            "agent_launch",
            session(&mcp, other.clone()),
            "Use Codex · gpt-5.5 for a session?",
            "the usual one of its sessions is Claude · opus.",
        ),
    ] {
        let (number, _) = asked(&user, &mcp.call(tool, args));
        let (said, does) = stated(&user);
        assert_eq!(said, title);
        let first = format!("It is not in the models you gave this bot: {usual}");
        assert!(does.starts_with(&first), "{does}");
        let runs_on = &requests(&user)[0]["deed"]["runs_on"];
        assert_eq!(*runs_on, other);
        if title.ends_with("a session?") {
            // The usual one changes while it waits: what was allowed is the model asked.
            let mut models = bot(&user)["models"].clone();
            models["sessions_models"] = json!([sonnet()]);
            set(&user, json!({"models": models})).unwrap();
        }
        user.call("approval.approve", json!({"number": number}))
            .unwrap();
        told(&user, &format!("Request #{number} ({tool}) was approved"));
        assert!(requests(&user).is_empty(), "the Allow holds");
    }
}

#[test]
fn a_model_denied_is_told_with_the_list() {
    let user = user(&ALL);
    let mcp = on_codex(&user, two());
    let other = json!({"provider": "codex", "model": "gpt-5.5"});

    let answer = mcp.call("agent_launch", session(&mcp, other));
    let (number, _) = asked(&user, &answer);
    user.call("approval.deny", json!({"number": number}))
        .unwrap();

    let said = told(
        &user,
        &format!("Request #{number} (agent_launch) was refused"),
    );
    for line in ["hard work", "Small, clear tasks", "sonnet"] {
        assert!(said.contains(line), "{line}: {said}");
    }
    assert_eq!(sessions(&user), 0);
}

#[test]
fn a_model_given_while_its_request_waits_starts_once_allowed() {
    let user = user(&ALL);
    let mcp = on_codex(&user, json!({"sessions_models": [opus()]}));

    let answer = mcp.call("agent_launch", session(&mcp, sonnet()));
    let (number, _) = asked(&user, &answer);
    let mut models = bot(&user)["models"].clone();
    models["sessions_models"] = json!([opus(), sonnet()]);
    set(&user, json!({"models": models})).unwrap();
    user.call("approval.approve", json!({"number": number}))
        .unwrap();

    eventually("the session started", || sessions(&user) == 1);
}

#[test]
fn a_helper_is_held_to_its_own_list_and_an_empty_list_asks_nothing() {
    let user = user(&ALL);
    let mcp = on_codex(&user, json!({"helpers_models": [opus(), sonnet()]}));

    let answer = mcp.call("agent_launch", helper(sonnet()));
    assert_eq!(started_on(&user, &answer), on("claude", "sonnet"));
    // Its sessions have no list: any model.
    let other = json!({"provider": "codex", "model": "gpt-5.5"});
    let answer = mcp.call("agent_launch", session(&mcp, other.clone()));
    assert_eq!(started_on(&user, &answer), on("codex", "gpt-5.5"));
    assert!(requests(&user).is_empty());

    let answer = mcp.call("agent_launch", helper(other));
    let (_, says) = asked(&user, &answer);
    assert!(
        says.contains("for its helper \"Read the export\""),
        "{says}"
    );
}

#[test]
fn helpers_as_its_sessions_follow_that_list_as_it_changes() {
    let user = user(&ALL);
    let models = json!({"sessions_models": [opus()], "helpers_as_sessions": true});
    let mcp = on_codex(&user, models);
    assert_eq!(bot(&user)["models"]["helpers"], "opus", "for one of before");

    let answer = mcp.call("agent_launch", helper(json!({})));
    assert_eq!(started_on(&user, &answer), on("claude", "opus"));
    let mut models = bot(&user)["models"].clone();
    models["sessions_models"] = json!([sonnet(), opus()]);
    set(&user, json!({"models": models})).unwrap();

    let answer = mcp.call("agent_launch", helper(json!({})));
    assert_eq!(started_on(&user, &answer), on("claude", "sonnet"));
    let kept = bot(&user)["models"].clone();
    assert_eq!(kept["helpers_as_sessions"], true, "{kept:#}");
    assert_eq!(kept["helpers_models"], json!([]), "never a copy");
    assert_eq!(kept["helpers"], "sonnet");
}

#[test]
fn before_a_launch_it_reads_each_model_and_what_it_is_for() {
    let user = user(&ALL);
    let mcp = on_codex(&user, two());

    let added = mcp.call("bot_task", json!({"action": "add", "title": "Login"}));
    let (_, guide) = mcp.call_with_guide("agent_launch", session(&mcp, json!({})));

    let hard = "{\"provider\": \"claude\", \"model\": \"opus\"}: hard work";
    // What its provider says of it, as the user said nothing.
    let small = "{\"provider\": \"claude\", \"model\": \"sonnet\"}: Small, clear tasks";
    let guide = guide.expect("the first call brings the guide");
    for text in [&added.text, &guide] {
        for said in [
            hard,
            small,
            "You pick among these by the task, and ask the user for any other",
            "The first is the usual one, taken when you name none",
        ] {
            assert!(text.contains(said), "{said}: {text}");
        }
    }
    let any = "Models of your helpers: any model. You take the one you want, and do not ask";
    assert!(guide.contains(any), "{guide}");
    // Changed, its next launch brings it the new one.
    let mut models = bot(&user)["models"].clone();
    models["sessions_models"] = json!([opus()]);
    set(&user, json!({"models": models})).unwrap();
    let (_, guide) = mcp.call_with_guide("agent_launch", session(&mcp, json!({})));
    let guide = guide.expect("the guide again");
    let one = "You use this one, and ask the user for any other";
    assert!(guide.contains(one), "{guide}");
}

#[test]
fn a_bot_with_one_model_set_has_a_list_of_it_and_one_of_before_reads_it() {
    let user = user(&ALL);
    // As a client of before gives it.
    let _mcp = on_codex(
        &user,
        json!({"sessions_provider": "claude", "sessions": "opus", "sessions_effort": null}),
    );

    let models = bot(&user)["models"].clone();
    assert_eq!(models["sessions_models"].as_array().unwrap().len(), 1);
    assert_eq!(models["sessions_models"][0]["model"], "opus");
    // And what a version before reads of a list is its first line.
    let mut models = models;
    models["sessions_models"] = json!([sonnet(), opus()]);
    set(&user, json!({"models": models})).unwrap();
    let models = bot(&user)["models"].clone();
    assert_eq!(models["sessions"], "sonnet", "{models:#}");
    assert_eq!(models["sessions_provider"], "claude", "{models:#}");
}

#[test]
fn a_model_of_the_list_no_longer_offered_is_said_and_no_other_is_taken() {
    let user = user(&ALL);
    let mcp = on_codex(&user, two());
    // Its provider's list, once read again, has Sonnet alone.
    user.provider_script("claude", json!({"models": ["sonnet"], "turns": []}));
    let learnt = user.call(
        "agent.run",
        json!({"project": "app", "message": "hello", "provider": "claude", "model": "sonnet"}),
    );
    learnt.unwrap();
    eventually("the list read again", || {
        let listed = user.call("provider.list", json!({})).unwrap();
        let mut listed = listed["providers"].as_array().unwrap().iter();
        let claude = listed.find(|of| of["name"] == "claude").unwrap();
        claude["models"].as_array().unwrap().len() == 1
    });
    let before = sessions(&user);

    let answer = mcp.call("agent_launch", session(&mcp, json!({})));

    let why = refused(&answer);
    for said in [
        "provider claude offers no model opus",
        "no other was taken for it",
        "name another of the list, or tell the user",
    ] {
        assert!(why.contains(said), "{said}: {why}");
    }
    assert_eq!(sessions(&user), before);
    assert!(requests(&user).is_empty());
    let answer = mcp.call("agent_launch", session(&mcp, sonnet()));
    assert_eq!(started_on(&user, &answer), on("claude", "sonnet"));
}

#[test]
fn a_routine_with_a_model_named_follows_the_same_rule() {
    let user = user(&ALL);
    let mcp = on_codex(&user, two());
    let routine = |name: &str, more: Value| {
        let args = json!({"action": "create", "name": name, "prompt": "Look.",
            "schedule": "every day 07:00", "zone": "UTC", "project": "app"});
        mcp.call("routine", with(args, more))
    };

    done(&routine("morning", json!({"model": "sonnet"})));
    assert!(requests(&user).is_empty());
    let listed = user.call("routine.list", json!({})).unwrap();
    let kept = &listed["routines"][0]["agent"];
    assert_eq!(
        (&kept["provider"], &kept["model"]),
        (&json!("claude"), &json!("sonnet"))
    );

    let other = json!({"provider": "codex", "model": "gpt-5.5"});
    let (_, says) = asked(&user, &routine("evening", other));
    assert!(says.contains("for the routine evening"), "{says}");
}

#[test]
fn on_another_machine_it_is_asked_before_it_leaves_and_once() {
    let (_hub, pc, server, id, mcp) = there();
    let show = || pc.user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["models"].clone();
    let models = with(show(), json!({"sessions_models": [opus()]}));
    pc.user
        .call("bot.set", json!({"bot": id, "models": models}))
        .unwrap();
    // Its project is there, or the launch names the machine.
    let machine = json!({"machine": "server", "base": "as it is"});
    let before = server.agents().len();
    for (at, place) in [json!({"project": "site"}), machine]
        .into_iter()
        .enumerate()
    {
        let own = with(session(&mcp, json!({})), place.clone());
        let started = mcp.call("agent_launch", own);
        assert_eq!(there_on(&server, passed(&started)), on("claude", "opus"));

        let args = with(session(&mcp, sonnet()), place);
        let answer = mcp.call("agent_launch", args);
        let (number, says) = asked(&pc.user, &answer);
        assert!(says.contains("\"Login\" on server"), "{says}");
        assert_eq!(
            server.agents().len(),
            before + 2 * at + 1,
            "it did not leave"
        );
        pc.user
            .call("approval.approve", json!({"number": number}))
            .unwrap();
        eventually("the session there", || {
            server.agents().len() == before + 2 * at + 2
        });
        assert!(server.requests().is_empty(), "asked once");
        assert!(pc.requests().is_empty());
    }
    let models = server.agents();
    let sonnets = models.iter().filter(|of| of["model"] == "sonnet");
    assert_eq!(sonnets.count(), 2, "{models:#?}");
}

#[test]
fn the_list_is_set_from_the_command_line() {
    let user = user(&ALL);
    let ran = |args: &[&str]| {
        let output = user.run(args);
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(output.status.success(), "{args:?}: {error}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    ran(&[
        "bot",
        "create",
        "Ada",
        "--sessions-model",
        "claude/opus=hard work",
        "--sessions-model",
        "opencode/openai/gpt-5.5",
    ]);
    let models = bot(&user)["models"].clone();
    let lines = models["sessions_models"].as_array().unwrap();
    assert_eq!(lines[0]["for"], "hard work", "{models:#}");
    assert_eq!(lines[1]["provider"], "opencode", "{models:#}");
    assert_eq!(lines[1]["model"], "openai/gpt-5.5", "{models:#}");

    let said = ran(&["bot", "show", "Ada"]);
    assert!(
        said.contains("Sessions on: Claude · opus: hard work\n"),
        "{said}"
    );
    ran(&["bot", "set", "Ada", "--helpers-model", "as-sessions"]);
    let said = ran(&["bot", "show", "Ada"]);
    assert!(said.contains("Helpers on: as its sessions"), "{said}");
    ran(&["bot", "set", "Ada", "--sessions-model", "none"]);
    let models = bot(&user)["models"].clone();
    assert_eq!(models["sessions_models"], json!([]), "{models:#}");
    assert_eq!(models["sessions"], Value::Null, "{models:#}");
    assert_eq!(models["helpers_as_sessions"], true, "{models:#}");
    let line = ["--sessions-model", "claude/opus"];
    let output = user.run(&[&["bot", "set", "Ada"][..], &line, &line].concat());
    assert!(!output.status.success(), "the same model twice");
}

#[test]
fn a_client_that_changes_another_setting_leaves_the_list_whole() {
    let user = user(&ALL);
    let _mcp = on_codex(
        &user,
        json!({"sessions_models": [opus(), sonnet()], "helpers_as_sessions": true}),
    );
    let before = bot(&user)["models"].clone();
    assert_eq!(before["sessions_models"].as_array().unwrap().len(), 2);

    // The phone says the name alone.
    set(&user, json!({"name": "Nova"})).unwrap();
    assert_eq!(bot(&user)["name"], "Nova");
    assert_eq!(bot(&user)["models"], before);
    // A window of before says its models whole, as it knows them.
    let mut known = before.clone();
    let fields = known.as_object_mut().unwrap();
    for key in ["sessions_models", "helpers_models", "helpers_as_sessions"] {
        fields.remove(key);
    }
    set(&user, json!({"models": known})).unwrap();
    assert_eq!(bot(&user)["models"], before);
    // A command line of before says all it read back, with the model it changes.
    let mut models = before.clone();
    models["sessions"] = "sonnet".into();
    set(&user, json!({"models": models})).unwrap();
    let kept = bot(&user)["models"].clone();
    let lines = kept["sessions_models"].as_array().unwrap();
    let names: Vec<&Value> = lines.iter().map(|line| &line["model"]).collect();
    assert_eq!(names, ["sonnet", "opus"], "{kept:#}");
    assert_eq!(kept["helpers_as_sessions"], true, "{kept:#}");
    let mut models = kept;
    models["helpers"] = "opus".into();
    set(&user, json!({"models": models})).unwrap();
    let kept = bot(&user)["models"].clone();
    assert_eq!(kept["helpers_as_sessions"], false, "{kept:#}");
    assert_eq!(kept["helpers_models"][0]["model"], "opus", "{kept:#}");
}

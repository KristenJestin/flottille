//! The scenarios of a bot's agents (`docs/bots.md`, "Its agents"): its short reads, started as a
//! session starts its children, `agent_launch {"kind": "child"}` with a short title of the bot's,
//! not sessions, with the tools and the gate of a session's agent, on the bot's helpers' model, in the main checkout of a
//! project of its scope, counted in that project's children cap, ended by their `report`, which
//! wakes the bot, and stopped with the bot. The agents are fake ACP agents
//! (`crates/flottille-fake-agent`), in throwaway repositories and temporary XDG folders.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

/// What the agent of these tests is asked.
const BRIEF: &str = "Read the export code and say where the CSV is written.";
/// The short name the bot gives it.
const TITLE: &str = "Find the CSV writer";

/// The arguments of a bot's launch of an agent of its own, with `more`.
fn child(more: Value) -> Value {
    let mut args = json!({"kind": "child", "title": TITLE, "brief": BRIEF});
    for (key, value) in more.as_object().unwrap() {
        args[key] = value.clone();
    }
    args
}

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(
        json!({"models": ["fake-large", "fake-small"], "efforts": ["low", "high"],
            "turns": [
            {"when": "hello", "do": [{"say": "Hello from the bot."}]},
            // The helper's turn lasts as long as the test needs it.
            {"when": "Read the export code", "times": 1, "do": [{"hold": "release"}]}
        ]}),
    );
    user
}

fn project(user: &User) -> PathBuf {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    folder
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// A bot in `mode`, its helpers on `fake-small`: its id.
fn bot(user: &User, mode: &str) -> String {
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "role": "", "mode": mode,
            "models": {"helpers": "fake-small"}}),
    )
    .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn said(user: &User, id: &str) -> String {
    user.call("agent.show", json!({"agent": id})).unwrap()["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "agent.message")
        .filter_map(|event| event["data"]["text"].as_str())
        .collect()
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

/// The bot `id` once it answered its first message: its MCP session.
fn talked_to(user: &User, id: &str) -> Mcp {
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || {
        said(user, id).contains("Hello from the bot.")
    });
    Mcp::initialize(&url, &authorization)
}

/// The agent id (12 hexadecimal digits) an answer names first.
fn id_in(text: &str) -> String {
    text.split(|c: char| !c.is_ascii_hexdigit())
        .find(|word| word.len() == 12)
        .unwrap_or_else(|| panic!("no agent id in {text}"))
        .to_owned()
}

/// The bot launches an agent of its own: the agent's id, and its own MCP session once its process
/// opened.
fn helper(user: &User, bot: &Mcp) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let asked = bot.call("agent_launch", child(json!({})));
    assert!(!asked.error, "{}", asked.text);
    let id = id_in(&asked.text);
    let (url, authorization) = server_of(user, opened);
    (id, Mcp::initialize(&url, &authorization))
}

fn state_of(user: &User, id: &str) -> String {
    store(user)
        .agent(id)
        .unwrap()
        .map(|agent| agent.state.as_str().to_owned())
        .unwrap_or_default()
}

/// The agents of the bot's tree that run, as its page lists them: the bot itself left out.
fn shown_agents(user: &User, bot: &str) -> Vec<Value> {
    user.call("agent.tree", json!({"agent": bot})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["agent"].clone())
        .filter(|agent| {
            agent["id"] != bot && !matches!(agent["state"].as_str(), Some("ended" | "failed"))
        })
        .collect()
}

#[test]
fn a_bot_launches_a_child_with_its_title_on_its_helpers_model_and_no_session_row_appears() {
    let user = user();
    let folder = project(&user);
    let id = bot(&user, "auto");
    let mcp = talked_to(&user, &id);

    let (helper, _) = helper(&user, &mcp);

    let opened = user.received_requests("session/new");
    assert_eq!(
        opened.last().unwrap()["params"]["cwd"],
        folder.to_str().unwrap()
    );
    let shown = user.call("agent.show", json!({"agent": helper})).unwrap();
    assert_eq!(shown["agent"]["chosen"]["model"], "fake-small", "{shown:#}");
    assert_eq!(shown["agent"]["parent"], id.as_str(), "{shown:#}");
    // No session row: no list of sessions has it, the live trees neither.
    let sessions = user.call("agent.list", json!({})).unwrap()["agents"].clone();
    assert_eq!(sessions, json!([]));
    let trees = user.call("agent.list", json!({"live": true})).unwrap()["agents"].clone();
    assert_eq!(trees, json!([]));
    // The bot's tree lists it while it runs, by the short name the bot gave it.
    let agents = shown_agents(&user, &id);
    assert_eq!(agents.len(), 1, "{agents:#?}");
    assert_eq!(agents[0]["id"], helper.as_str());
    assert_eq!(agents[0]["title"], TITLE, "{agents:#?}");
    assert!(agents[0].get("helper").is_none(), "{agents:#?}");
}

#[test]
fn a_child_without_a_title_is_refused() {
    let user = user();
    project(&user);
    let id = bot(&user, "auto");
    let mcp = talked_to(&user, &id);
    let opened = user.received_requests("session/new").len();

    let missing = mcp.call("agent_launch", json!({"kind": "child", "brief": BRIEF}));
    assert!(missing.error, "{}", missing.text);
    assert!(missing.text.contains("title"), "{}", missing.text);
    for title in ["", "  "] {
        let empty = mcp.call("agent_launch", child(json!({"title": title})));
        assert!(empty.error, "{title:?}: {}", empty.text);
        assert!(empty.text.contains("title"), "{}", empty.text);
    }
    assert_eq!(user.received_requests("session/new").len(), opened);
    assert!(shown_agents(&user, &id).is_empty());
}

#[test]
fn a_title_on_several_lines_is_refused() {
    let user = user();
    project(&user);
    let id = bot(&user, "auto");
    let mcp = talked_to(&user, &id);
    let opened = user.received_requests("session/new").len();

    let refused = mcp.call(
        "agent_launch",
        child(json!({"title": "Find the CSV writer\nand the JSON one"})),
    );

    assert!(refused.error, "{}", refused.text);
    assert!(refused.text.contains("one line"), "{}", refused.text);
    assert_eq!(user.received_requests("session/new").len(), opened);
    assert!(shown_agents(&user, &id).is_empty());
}

#[test]
fn the_helper_tool_is_gone_from_a_bots_tools() {
    let user = user();
    project(&user);
    let id = bot(&user, "auto");
    let mcp = talked_to(&user, &id);

    let names = mcp.names();
    assert!(!names.iter().any(|name| name == "helper"), "{names:?}");
    let launch = mcp
        .tools()
        .into_iter()
        .find(|tool| tool["name"] == "agent_launch")
        .unwrap();
    let kinds = launch["inputSchema"]["properties"]["kind"]["enum"].clone();
    assert!(
        kinds.as_array().unwrap().contains(&json!("helper")),
        "{launch:#}"
    );
    let called = mcp.call("helper", json!({"brief": BRIEF}));
    assert!(called.error, "{}", called.text);
}

#[test]
fn a_model_and_an_effort_given_to_its_child_win_over_the_bots_defaults() {
    let user = user();
    project(&user);
    let id = bot(&user, "auto");
    // One of those the user gave it for its helpers: no other starts unasked.
    let models = json!({"helpers_models": [{"model": "fake-small"}, {"model": "fake-large"}]});
    user.call("bot.set", json!({"bot": id, "models": models}))
        .unwrap();
    let mcp = talked_to(&user, &id);

    let asked = mcp.call(
        "agent_launch",
        child(json!({"model": "fake-large", "effort": "high"})),
    );
    assert!(!asked.error, "{}", asked.text);
    let shown = user
        .call("agent.show", json!({"agent": id_in(&asked.text)}))
        .unwrap();
    assert_eq!(shown["agent"]["chosen"]["model"], "fake-large", "{shown:#}");
    assert_eq!(shown["agent"]["chosen"]["effort"], "high", "{shown:#}");
}

#[test]
fn with_no_helpers_model_its_child_runs_on_the_smallest_model_offered_else_the_default() {
    for (offered, expected) in [
        (json!(["fake-large", "haiku"]), json!("haiku")),
        (json!(["fake-large", "fake-small"]), Value::Null),
    ] {
        let user = user();
        user.fake_script(json!({"models": offered, "turns": [
            {"when": "hello", "do": [{"say": "Hello from the bot."}]}
        ]}));
        project(&user);
        let id = user
            .call(
                "bot.create",
                json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "role": ""}),
            )
            .unwrap()["bot"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let mcp = talked_to(&user, &id);

        let asked = mcp.call("agent_launch", child(json!({})));
        assert!(!asked.error, "{offered}: {}", asked.text);
        let shown = user
            .call("agent.show", json!({"agent": id_in(&asked.text)}))
            .unwrap();
        assert_eq!(shown["agent"]["chosen"]["model"], expected, "{shown:#}");
    }
}

/// Gives `folder` a branch only its remote has, `origin/feature`, with the file `BRANCH.md`.
fn with_a_remote_branch(user: &User, folder: &std::path::Path) {
    user.git(folder, &["checkout", "--quiet", "-b", "feature"]);
    std::fs::write(folder.join("BRANCH.md"), "written on the branch\n").unwrap();
    user.git(folder, &["add", "."]);
    user.git(folder, &["commit", "--quiet", "-m", "branch"]);
    user.git(
        folder,
        &["update-ref", "refs/remotes/origin/feature", "HEAD"],
    );
    user.git(folder, &["checkout", "--quiet", "main"]);
    user.git(folder, &["branch", "--quiet", "-D", "feature"]);
}

/// What the gate answers in `mode` to each call of an agent a bot started, or of one a session
/// started: the tools it has, then for each call whether it passed, was refused (and why) or was
/// held (its class and its reasons).
fn judged_in(mode: &str, of_a_bot: bool) -> (Vec<String>, Vec<(String, Vec<String>)>) {
    let user = user().with_allowing_judge();
    let folder = project(&user);
    with_a_remote_branch(&user, &folder);
    let starter = match of_a_bot {
        true => talked_to(&user, &bot(&user, mode)),
        false => {
            let opened = user.received_requests("session/new").len();
            user.call(
                "agent.run",
                json!({"project": "app", "message": "hello", "gate_mode": mode}),
            )
            .unwrap();
            let (url, authorization) = server_of(&user, opened);
            Mcp::initialize(&url, &authorization)
        }
    };
    let (id, agent) = helper(&user, &starter);
    let answers = [
        ("run", json!({"line": "git show origin/feature:BRANCH.md"})),
        ("run", json!({"line": "git log --oneline"})),
        ("run", json!({"line": "git grep app"})),
        ("fs_read", json!({"path": "README.md"})),
        ("run", json!({"line": "git log | head"})),
        ("fs_write", json!({"path": "NOTES.md", "content": "a\n"})),
        ("run", json!({"line": "touch RAN"})),
        ("run", json!({"line": "git reset --hard HEAD"})),
    ]
    .into_iter()
    .map(|(tool, args)| {
        let held = |user: &User| store(user).pending_requests_of(&id).unwrap();
        let before = held(&user).len();
        let answer = agent.call(tool, args);
        let after = held(&user);
        match (answer.error, after.len() > before) {
            (true, _) => ("refused".to_owned(), vec![answer.text]),
            (false, false) => ("passed".to_owned(), Vec::new()),
            (false, true) => {
                let request = after.last().unwrap();
                let class = if request.base { "base" } else { "judge" };
                (format!("held, {class}"), request.reasons.clone())
            }
        }
    })
    .collect();
    let mut names = agent.names();
    names.sort();
    (names, answers)
}

#[test]
fn a_bot_s_agent_is_judged_as_a_session_s_agent() {
    for mode in ["ask", "auto", "full"] {
        let (bots_tools, bots) = judged_in(mode, true);
        let (sessions_tools, sessions) = judged_in(mode, false);

        assert_eq!(bots_tools, sessions_tools, "{mode}");
        assert_eq!(bots, sessions, "{mode}");
        // What the gate knows as a read passes in every mode, and what it holds is held.
        for read in &bots[..4] {
            assert_eq!(read.0, "passed", "{mode}: {bots:#?}");
        }
        assert_eq!(bots[4].0, "refused", "{mode}: {bots:#?}");
        let write = if mode == "ask" {
            "held, judge"
        } else {
            "passed"
        };
        assert_eq!(bots[5].0, write, "{mode}: {bots:#?}");
    }
}

#[test]
fn its_child_reads_a_branch_with_git_in_ask_with_no_card() {
    let user = user();
    let folder = project(&user);
    with_a_remote_branch(&user, &folder);
    let id = bot(&user, "ask");
    let mcp = talked_to(&user, &id);
    let (_, helper) = helper(&user, &mcp);

    let shown = helper.call("run", json!({"line": "git show origin/feature:BRANCH.md"}));

    assert!(!shown.error, "{}", shown.text);
    assert!(
        shown.text.contains("written on the branch"),
        "{}",
        shown.text
    );
    let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    assert_eq!(requests, json!([]));
}

#[test]
fn its_childs_write_in_ask_is_a_card_of_the_users_done_once_allowed() {
    let user = user();
    let folder = project(&user);
    let id = bot(&user, "ask");
    let mcp = talked_to(&user, &id);
    let (helper_id, helper) = helper(&user, &mcp);

    let written = helper.call("fs_write", json!({"path": "NOTES.md", "content": "a\n"}));

    assert!(written.text.starts_with("Waiting for"), "{}", written.text);
    assert!(!folder.join("NOTES.md").exists());
    let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    assert_eq!(requests.as_array().unwrap().len(), 1, "{requests:#}");
    assert_eq!(requests[0]["agent"], helper_id.as_str(), "{requests:#}");
    assert_eq!(requests[0]["held_by"], "user", "{requests:#}");
    user.call("approval.approve", json!({"number": requests[0]["number"]}))
        .unwrap();
    eventually("the write", || folder.join("NOTES.md").exists());
}

#[test]
fn its_childs_question_reaches_the_bot_which_answers_it_with_agent_send() {
    let user = user();
    user.fake_script(json!({"models": ["fake-large", "fake-small"], "turns": [
        {"when": "hello", "do": [{"say": "Hello from the bot."}]},
        {"when": "Read the export code", "times": 1, "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Which export?"}}},
            {"say": "Waiting."}]},
        {"when": "The CSV one.", "times": 1, "do": [
            {"mcp": {"tool": "report", "arguments": {"text": "It is in src/export.rs."}}},
            {"say": "Done."}]}
    ]}));
    project(&user);
    let id = bot(&user, "auto");
    let mcp = talked_to(&user, &id);
    let prompted = |text: &str| {
        user.received_requests("session/prompt")
            .iter()
            .any(|prompt| prompt["params"]["prompt"].to_string().contains(text))
    };

    let asked = mcp.call("agent_launch", child(json!({})));
    assert!(!asked.error, "{}", asked.text);
    let helper_id = id_in(&asked.text);
    eventually("the bot asked", || prompted("Which export?"));
    // Its turn ended with its question open: it waits for the answer.
    eventually("the helper at rest", || {
        state_of(&user, &helper_id) == "idle"
    });
    let answered = mcp.call(
        "agent_send",
        json!({"agent_id": helper_id, "message": "The CSV one."}),
    );
    assert!(!answered.error, "{}", answered.text);

    eventually("its report", || prompted("It is in src/export.rs."));
    eventually("the helper's end", || {
        state_of(&user, &helper_id) == "ended"
    });
}

#[test]
fn its_childs_report_wakes_the_bot_with_the_text_and_the_child_ends_and_leaves_the_list() {
    let user = user();
    project(&user);
    let id = bot(&user, "auto");
    let mcp = talked_to(&user, &id);
    let (helper_id, helper) = helper(&user, &mcp);

    let reported = helper.call(
        "report",
        json!({"text": "The CSV is written by src/export.rs, line 40."}),
    );
    assert!(!reported.error, "{}", reported.text);
    // The helper's turn ends: the fake agent's hold is released in its own folder.
    std::fs::write(user.path("fake/release"), "").unwrap();

    eventually("the bot woken with the report", || {
        user.received_requests("session/prompt")
            .iter()
            .any(|prompt| {
                prompt["params"]["prompt"]
                    .to_string()
                    .contains("The CSV is written by src/export.rs, line 40.")
            })
    });
    eventually("the helper's end", || {
        state_of(&user, &helper_id) == "ended"
    });
    eventually("it left the list", || shown_agents(&user, &id).is_empty());
}

#[test]
fn at_the_children_cap_its_child_is_refused_with_the_caps_sentence() {
    let user = user();
    project(&user);
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("max_children = 12", "max_children = 1")).unwrap();
    let id = bot(&user, "auto");
    let mcp = talked_to(&user, &id);
    helper(&user, &mcp);

    let refused = mcp.call("agent_launch", child(json!({})));
    assert!(refused.error, "{}", refused.text);
    assert!(
        refused
            .text
            .contains("1 helpers already run in project app, its cap"),
        "{}",
        refused.text
    );
}

#[test]
fn the_bot_removed_while_its_child_runs_the_child_stops() {
    let user = user();
    project(&user);
    let id = bot(&user, "auto");
    let mcp = talked_to(&user, &id);
    let (helper_id, helper) = helper(&user, &mcp);
    eventually("the helper working", || {
        state_of(&user, &helper_id) == "working"
    });

    user.call("bot.remove", json!({"bot": id})).unwrap();

    eventually("the helper gone", || {
        store(&user).agent(&helper_id).unwrap().is_none()
    });
    assert!(store(&user).bot(&id).unwrap().is_none());
    // Its process stopped: its grant is revoked, and a call of its is turned away.
    let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        helper.call("fs_read", json!({"path": "README.md"}))
    }));
    match read {
        Ok(read) => assert!(read.error, "{}", read.text),
        Err(refused) => {
            let said = refused
                .downcast_ref::<String>()
                .cloned()
                .unwrap_or_default();
            assert!(said.contains("401"), "{said}");
        }
    }
}

#[test]
fn its_childs_held_request_goes_to_the_user_and_the_bot_is_not_asked() {
    let user = user();
    project(&user);
    let outside = user.path("elsewhere/notes.md");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    std::fs::write(&outside, "kept elsewhere\n").unwrap();
    let id = bot(&user, "ask");
    let mcp = talked_to(&user, &id);
    let (helper_id, helper) = helper(&user, &mcp);

    let read = helper.call("fs_read", json!({"path": outside}));
    assert!(read.text.starts_with("Waiting for"), "{}", read.text);
    assert!(!read.text.contains("parent"), "{}", read.text);

    let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    let requests = requests.as_array().unwrap();
    assert_eq!(requests.len(), 1, "{requests:#?}");
    assert_eq!(requests[0]["agent"], helper_id.as_str());
    assert_eq!(requests[0]["held_by"], "user", "{requests:#?}");
    // The bot is never asked to answer what it cannot.
    std::thread::sleep(Duration::from_millis(500));
    let asked_bot = user
        .received_requests("session/prompt")
        .iter()
        .any(|prompt| {
            prompt["params"]["prompt"]
                .to_string()
                .contains("approval_answer")
        });
    assert!(!asked_bot, "the bot was asked to answer a request");
}

#[test]
fn its_child_whose_turn_ends_without_a_report_ends_and_the_bot_is_told() {
    let user = user();
    user.fake_script(json!({"models": ["fake-large", "fake-small"], "turns": [
        {"when": "hello", "do": [{"say": "Hello from the bot."}]},
        {"when": "Read the export code", "times": 1, "do": [{"say": "I looked around."}]}
    ]}));
    project(&user);
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("max_children = 12", "max_children = 1")).unwrap();
    let id = bot(&user, "auto");
    let mcp = talked_to(&user, &id);
    let asked = mcp.call("agent_launch", child(json!({})));
    assert!(!asked.error, "{}", asked.text);
    let helper_id = id_in(&asked.text);

    eventually("the helper's end", || {
        state_of(&user, &helper_id) == "ended"
    });
    eventually("the bot told it ended without a report", || {
        user.received_requests("session/prompt")
            .iter()
            .any(|prompt| {
                prompt["params"]["prompt"]
                    .to_string()
                    .contains("ended without a report")
            })
    });
    // Its slot in the cap is free again.
    let again = mcp.call(
        "agent_launch",
        child(json!({"title": "Read the README", "brief": "Read the README."})),
    );
    assert!(!again.error, "{}", again.text);
}

/// The deliveries that tell the bot one of its agents ended without a report.
fn told_of_the_end(user: &User, bot: &str) -> Vec<String> {
    store(user)
        .last_deliveries(bot, 64)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == "child-ended")
        .map(|delivery| delivery.body)
        .collect()
}

/// The bot launches an agent whose only message is `text`: the bot's MCP session, the agent's id
/// and what the bot is told of its end.
fn ended_saying(user: &User, text: &str) -> (Mcp, String, String) {
    ended_after(user, json!([{"say": text}]))
}

/// The same of an agent whose only turn plays `steps`.
fn ended_after(user: &User, steps: Value) -> (Mcp, String, String) {
    user.fake_script(json!({"models": ["fake-large", "fake-small"], "turns": [
        {"when": "hello", "do": [{"say": "Hello from the bot."}]},
        {"when": "Read the export code", "times": 1, "do": steps}
    ]}));
    project(user);
    let id = bot(user, "auto");
    let mcp = talked_to(user, &id);
    let asked = mcp.call("agent_launch", child(json!({})));
    assert!(!asked.error, "{}", asked.text);
    let helper = id_in(&asked.text);
    eventually("the bot told of the end", || {
        !told_of_the_end(user, &id).is_empty()
    });
    let told = told_of_the_end(user, &id).remove(0);
    (mcp, helper, told)
}

#[test]
fn the_last_message_of_a_bot_s_agent_is_whole() {
    let user = user();
    let text = format!(
        "The CSV is written in export.rs.{}\nThe last line.",
        "\nOne more place was read.".repeat(240)
    );

    let (_, _, told) = ended_saying(&user, &text);

    assert!(
        told.ends_with(&format!("Its last message:\n\n{text}")),
        "{told}"
    );
}

#[test]
fn the_last_message_of_a_bot_s_agent_streamed_in_many_pieces_is_whole() {
    let user = user();
    let pieces: Vec<String> = (1..=300)
        .map(|n| format!("Place {n} was read.\n"))
        .collect();
    let steps: Vec<Value> = pieces
        .iter()
        .map(|piece| json!({"say": piece, "message": "m1"}))
        .collect();

    let (_, helper, told) = ended_after(&user, steps.into());

    let stored = store(&user)
        .last_agent_events(&helper, "agent.message", 1_000)
        .unwrap()
        .len();
    assert!(stored > 200, "only {stored} pieces");
    assert!(
        told.contains(&format!(
            "Its last message:\n\n{}",
            pieces.concat().trim_end()
        )),
        "{told}"
    );
}

#[test]
fn a_bot_reads_the_rest_of_its_agent_s_last_message_with_session_read() {
    let user = user();
    let text = format!(
        "The CSV is written in export.rs.{}\nThe last line.",
        "\nOne more place was read.".repeat(1_800)
    );

    let (mcp, helper, told) = ended_saying(&user, &text);

    let hint = format!("session_read {{\"session\": \"{helper}\"}} reads the rest]");
    assert!(told.contains(&hint), "{told}");
    let mut read = mcp.call("session_read", json!({"session": helper}));
    assert!(!read.error, "{}", read.text);
    while let Some((_, rest)) = read
        .text
        .split_once("more characters of this message: session_read ")
    {
        let args = serde_json::from_str(rest.lines().next().unwrap().trim_end_matches(')'));
        read = mcp.call("session_read", args.unwrap());
    }
    assert!(read.text.contains("The last line."), "{}", read.text);
}

/// The user, whose daemon's clock the test moves, with a bot's agent that asks its bot at once.
fn asking_user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({"models": ["fake-large", "fake-small"], "turns": [
        {"when": "hello", "do": [{"say": "Hello from the bot."}]},
        {"when": "Read the export code", "times": 1, "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Which export?"}}},
            {"say": "Waiting."}]}
    ]}));
    user
}

#[test]
fn a_bot_is_reminded_of_its_agent_whose_question_waits() {
    let user = asking_user();
    project(&user);
    let id = bot(&user, "auto");
    let mcp = talked_to(&user, &id);
    let asked = mcp.call("agent_launch", child(json!({})));
    assert!(!asked.error, "{}", asked.text);
    let helper_id = id_in(&asked.text);
    let prompt = |text: &str| {
        user.received_requests("session/prompt")
            .iter()
            .map(|prompt| prompt["params"]["prompt"].to_string())
            .find(|prompt| prompt.contains(text))
    };
    eventually("the bot asked", || prompt("Which export?").is_some());
    eventually("both at rest", || {
        state_of(&user, &helper_id) == "idle" && state_of(&user, &id) == "idle"
    });

    user.call("test.advance", json!({"ms": 21 * 60 * 1000}))
        .unwrap();

    eventually("the bot reminded", || {
        prompt("[flottille:children-status]").is_some()
    });
    let told = prompt("[flottille:children-status]").unwrap();
    assert!(told.contains(&helper_id), "{told}");
    assert!(told.contains("waiting for its parent's answer"), "{told}");
}

#[test]
fn its_child_is_told_the_bot_s_mode_changed_into_full_and_out_of_it() {
    let user = user();
    let folder = project(&user);
    let id = bot(&user, "ask");
    let mcp = talked_to(&user, &id);
    let (helper_id, helper) = helper(&user, &mcp);
    let told = || {
        store(&user)
            .last_deliveries(&helper_id, 64)
            .unwrap()
            .into_iter()
            .filter(|delivery| delivery.kind == "mode")
            .map(|delivery| delivery.body)
            .collect::<Vec<_>>()
    };

    user.call("bot.set", json!({"bot": id, "mode": "full"}))
        .unwrap();
    assert!(
        told().iter().any(|body| body.contains("to Full mode")),
        "{:?}",
        told()
    );
    let written = helper.call("fs_write", json!({"path": "NOTES.md", "content": "a\n"}));
    assert!(!written.error, "{}", written.text);
    assert!(folder.join("NOTES.md").exists(), "{}", written.text);

    user.call("bot.set", json!({"bot": id, "mode": "ask"}))
        .unwrap();
    assert!(
        told()
            .iter()
            .any(|body| body.contains("out of Full mode, to Ask")),
        "{:?}",
        told()
    );
    let held = helper.call("fs_write", json!({"path": "MORE.md", "content": "a\n"}));
    assert!(held.text.starts_with("Waiting for"), "{}", held.text);
}

#[test]
fn a_bot_s_message_to_a_wrong_id_names_no_tool_it_lacks() {
    let user = user();
    project(&user);
    let id = bot(&user, "auto");
    let mcp = talked_to(&user, &id);

    let sent = mcp.call(
        "agent_send",
        json!({"agent_id": "aaaaaaaaaaaa", "message": "The CSV one."}),
    );

    assert!(sent.error, "{}", sent.text);
    assert!(sent.text.contains("agent_launch"), "{}", sent.text);
    assert!(!sent.text.contains("agent_status"), "{}", sent.text);
}

#[test]
fn a_bot_s_agent_that_runs_as_flottille_is_updated_loses_its_mark_and_a_routine_s_run_keeps_it() {
    let user = asking_user();
    project(&user);
    let id = bot(&user, "auto");
    let mcp = talked_to(&user, &id);
    let asked = mcp.call("agent_launch", child(json!({})));
    assert!(!asked.error, "{}", asked.text);
    let helper_id = id_in(&asked.text);
    let session = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // As the Flottille of before left them.
    assert!(user.run(&["daemon", "stop"]).status.success());
    let db = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    db.execute_batch(&format!(
        "UPDATE agents SET read_only = 1 WHERE id IN ('{helper_id}', '{session}');
         DELETE FROM named_migrations WHERE name = 'bot_agents_unmarked';"
    ))
    .unwrap();
    drop(db);

    user.status();

    assert!(!store(&user).read_only(&helper_id).unwrap());
    assert!(store(&user).read_only(&session).unwrap());
}

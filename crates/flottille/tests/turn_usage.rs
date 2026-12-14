//! What each turn used, recorded by the daemon one row per turn and model
//! (`docs/reference/acp.md`, "What a turn used"), from the fake ACP agent and the fake `claude` and
//! `codex` behind Flottille's bridges. No real agent ever runs here.

use crate::common;

use common::User;
use flottille_core::agent::{TurnUsage, Used};
use flottille_core::store::Store;
use serde_json::{Value, json};

/// A project `app` over a throwaway repository with one commit.
fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

/// Starts a root agent on `message` and waits for the end of its turn.
fn run(user: &User, message: &str) -> String {
    let answer = user
        .call("agent.run", json!({"project": "app", "message": message}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    turn_ended(user, &id, answer["after"].as_u64().unwrap());
    id
}

fn turn_ended(user: &User, agent: &str, after: u64) {
    user.watch(&["--after", &after.to_string()])
        .until(|e| e["data"]["agent"] == agent && e["name"] == "agent.turn_ended");
}

fn send(user: &User, agent: &str, message: &str) {
    let sent = user
        .call("agent.send", json!({"agent": agent, "message": message}))
        .unwrap();
    turn_ended(user, agent, sent["after"].as_u64().unwrap());
}

fn agent(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone()
}

fn rows(user: &User) -> Vec<TurnUsage> {
    Store::open_read_only(&user.path("state/flottille/flottille.db"))
        .unwrap()
        .turn_usage()
        .unwrap()
}

/// What the fake `claude` says one model used in a turn.
fn claude_used(input: u64, output: u64, read: u64, write: u64, cost: f64) -> Value {
    json!({"inputTokens": input, "outputTokens": output, "cacheReadInputTokens": read,
        "cacheCreationInputTokens": write, "costUSD": cost})
}

/// What the fake `claude` counts by default, for its model `claude-fake-1`.
fn claude_default() -> Used {
    Used {
        model: Some("claude-fake-1".into()),
        input: Some(100),
        output: Some(20),
        cache_read: Some(1000),
        cache_write: Some(50),
        reasoning: None,
        cost_usd: Some(0.0125),
    }
}

#[test]
fn a_claude_turn_records_its_tokens_its_model_and_its_cost() {
    let user = User::with_fake_claude();
    project(&user);

    let id = run(&user, "hello");

    let rows = rows(&user);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(row.used, claude_default());
    assert_eq!(
        (
            row.agent.as_str(),
            row.session.as_str(),
            row.project.as_str()
        ),
        (id.as_str(), id.as_str(), "app")
    );
    assert_eq!(
        (
            row.provider.as_str(),
            row.role.as_str(),
            row.workspace.as_deref()
        ),
        ("claude", "lead", None)
    );
    assert_eq!(row.stop_reason, "end_turn");
    assert!(
        0 < row.started_at && row.started_at <= row.ended_at,
        "{row:?}"
    );
}

#[test]
fn a_claude_turn_counts_only_what_it_used_although_claude_says_the_session_s_totals() {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [{"when": "again", "used": {
        "claude-fake-1": claude_used(300, 40, 2000, 0, 0.02)
    }}]}));
    project(&user);
    let id = run(&user, "hello");

    send(&user, &id, "again");

    let rows = rows(&user);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(
        rows[1].used,
        Used {
            input: Some(300),
            output: Some(40),
            cache_read: Some(2000),
            cache_write: Some(0),
            cost_usd: Some(0.02),
            ..claude_default()
        }
    );
}

#[test]
fn a_resumed_claude_session_counts_only_its_new_turn() {
    let user = User::with_fake_claude().with_env("FLOTTILLE_IDLE_RELEASE_MS", "300");
    project(&user);
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    user.watch(&["--after", &answer["after"].to_string()])
        .until(|e| e["data"]["agent"] == id.as_str() && e["name"] == "agent.released");

    send(&user, &id, "again");

    let rows = rows(&user);
    assert_eq!(rows.len(), 2, "{rows:?}");
    // The resumed `claude` starts from the totals its session saved: the second turn is its own.
    assert_eq!(rows[1].used, claude_default());
}

#[test]
fn a_turn_with_several_models_records_one_row_per_model() {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [{"when": "hello", "used": {
        "claude-fake-1": claude_used(100, 20, 1000, 50, 0.0125),
        "claude-fake-small": claude_used(400, 30, 0, 200, 0.001)
    }}]}));
    project(&user);

    run(&user, "hello");

    let rows = rows(&user);
    let used: Vec<&Used> = rows.iter().map(|r| &r.used).collect();
    assert_eq!(
        used,
        [
            &claude_default(),
            &Used {
                model: Some("claude-fake-small".into()),
                input: Some(400),
                output: Some(30),
                cache_read: Some(0),
                cache_write: Some(200),
                reasoning: None,
                cost_usd: Some(0.001),
            }
        ]
    );
    assert_eq!(rows[0].started_at, rows[1].started_at);
    assert_eq!(rows[0].ended_at, rows[1].ended_at);
}

#[test]
fn a_session_started_with_an_alias_records_the_resolved_model() {
    let user = User::with_fake_claude().with_env("FLOTTILLE_IDLE_RELEASE_MS", "300");
    let two = json!({"claude-fake-1": claude_used(100, 20, 1000, 50, 0.0125),
        "claude-fake-small": claude_used(400, 30, 0, 200, 0.001)});
    user.claude_script(json!({"turns": [{"when": "hello", "used": two},
        {"when": "again", "used": two, "do": [{"say": "Again."}]}]}));
    project(&user);
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "hello", "model": "fable"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    user.watch(&["--after", &answer["after"].to_string()])
        .until(|e| e["data"]["agent"] == id.as_str() && e["name"] == "agent.released");
    // The bridge kept no totals of the session: its next turn is told from the turn's own
    // `usage`, which names no model, and the session used two.
    for entry in std::fs::read_dir(user.path("state/flottille/bridge/claude")).unwrap() {
        let path = entry.unwrap().path();
        if path.to_string_lossy().ends_with(".totals.json") {
            std::fs::remove_file(path).unwrap();
        }
    }

    send(&user, &id, "again");

    let rows = rows(&user);
    assert_eq!(rows.len(), 3, "{rows:?}");
    // Not the alias the session was started with: the model the provider answered with.
    assert_eq!(
        rows[2].used.model.as_deref(),
        Some("claude-fake-1"),
        "{rows:?}"
    );
}

#[test]
fn a_codex_turn_records_its_tokens_and_its_model() {
    let user = User::with_fake_codex();
    user.write_providers("[claude]\nenabled = false\n[codex]\nenabled = true\n");
    project(&user);

    let id = run(&user, "hello");

    let rows = rows(&user);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let model = agent(&user, &id)["taken"]["model"]
        .as_str()
        .map(str::to_owned);
    assert!(model.is_some());
    assert_eq!(rows[0].provider, "codex");
    // Codex counts the cached tokens in its input: the input recorded is the rest, as Claude's.
    assert_eq!(
        rows[0].used,
        Used {
            model,
            input: Some(200),
            output: Some(100),
            cache_read: Some(1000),
            cache_write: Some(0),
            reasoning: Some(40),
            cost_usd: None,
        }
    );
}

#[test]
fn an_acp_turn_records_the_usage_its_answer_gives() {
    let user = User::with_fake_agent();
    std::fs::write(
        user.path("fake/script.json"),
        json!({"turns": [{"when": "hello", "do": [{"say": "Hi."}], "answer_usage": {
            "totalTokens": 1240, "inputTokens": 1000, "outputTokens": 200, "thoughtTokens": 40,
            "cachedReadTokens": 30000
        }}]})
        .to_string(),
    )
    .unwrap();
    project(&user);

    let id = run(&user, "hello");

    let rows = rows(&user);
    assert_eq!(rows.len(), 1, "{rows:?}");
    // OpenCode names no model: the row's is the one the agent had taken.
    let model = agent(&user, &id)["taken"]["model"]
        .as_str()
        .map(str::to_owned);
    assert!(model.is_some());
    assert_eq!(
        rows[0].used,
        Used {
            model,
            input: Some(1000),
            output: Some(200),
            cache_read: Some(30000),
            cache_write: None,
            reasoning: Some(40),
            cost_usd: None,
        }
    );
}

#[test]
fn a_turn_an_agent_says_nothing_about_is_recorded_without_counts() {
    let user = User::with_fake_agent();
    project(&user);

    let id = run(&user, "hello");

    let rows = rows(&user);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].agent, id);
    assert_eq!(
        rows[0].used,
        Used {
            model: agent(&user, &id)["taken"]["model"]
                .as_str()
                .map(str::to_owned),
            ..Used::default()
        }
    );
}

#[test]
fn a_cancelled_turn_records_what_it_used() {
    let user = User::with_fake_claude();
    user.claude_script(
        json!({"turns": [{"when": "long", "do": [{"say": "Working on it. ".repeat(20)}, {"hang": true}]}]}),
    );
    project(&user);
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "a long task"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let after = answer["after"].as_u64().unwrap();
    user.watch(&["--after", &after.to_string()])
        .until(|e| e["data"]["agent"] == id.as_str() && e["name"] == "agent.message");

    user.call("agent.cancel", json!({"agent": id})).unwrap();
    turn_ended(&user, &id, after);

    let rows = rows(&user);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].stop_reason, "cancelled");
    assert_eq!(rows[0].used, claude_default());
}

/// The `tuning` of each turn recorded, in order, as the store keeps it.
fn tunings(user: &User) -> Vec<String> {
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store
        .prepare("SELECT tuning FROM turn_usage ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn switch(user: &User, settings: Value) {
    user.call("tool_results.set", settings).unwrap();
}

#[test]
fn a_turn_records_the_tuning_that_was_on() {
    let user = User::with_fake_agent();
    project(&user);

    run(&user, "hello");

    // The optimisations on during the turn, a sorted list of names: the filters and the outline
    // are on until the user turns them off.
    assert_eq!(tunings(&user), ["filters,outline"]);
}

#[test]
fn a_turn_with_filters_on_records_them_in_tuning() {
    let user = User::with_fake_agent();
    project(&user);
    switch(&user, json!({"filters": true, "outline": false}));
    let id = run(&user, "hello");

    switch(&user, json!({"filters": false}));
    send(&user, &id, "again");

    assert_eq!(tunings(&user), ["filters", ""]);
}

#[test]
fn a_turn_with_outline_on_records_it_in_tuning() {
    let user = User::with_fake_agent();
    project(&user);
    switch(&user, json!({"filters": false, "outline": true}));
    let id = run(&user, "hello");

    switch(&user, json!({"outline": false}));
    send(&user, &id, "again");

    assert_eq!(tunings(&user), ["outline", ""]);
}

#[test]
fn a_turn_with_unchanged_on_records_it_in_tuning() {
    // Only the Claude bridge can be told a file is unchanged (`docs/tools.md`): its turns record
    // the switch, another provider's do not.
    let user = User::with_fake_claude();
    project(&user);
    switch(
        &user,
        json!({"filters": false, "outline": false, "unchanged": true}),
    );
    let id = run(&user, "hello");

    switch(&user, json!({"unchanged": false}));
    send(&user, &id, "again");

    assert_eq!(tunings(&user), ["unchanged", ""]);

    let other = User::with_fake_codex();
    other.write_providers("[claude]\nenabled = false\n[codex]\nenabled = true\n");
    project(&other);
    switch(
        &other,
        json!({"filters": false, "outline": false, "unchanged": true}),
    );
    run(&other, "hello");
    assert_eq!(tunings(&other), [""]);
}

#[test]
fn a_turn_keeps_the_effort_its_agent_ran_with() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"models": ["fake-small"], "efforts": ["low", "high"]}));
    project(&user);
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "hello", "effort": "high"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    turn_ended(&user, &id, answer["after"].as_u64().unwrap());

    let rows = rows(&user);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].effort.as_deref(), Some("high"), "{rows:?}");
    // The user's own session: its purpose.
    assert_eq!(rows[0].purpose.as_deref(), Some("session"), "{rows:?}");
    assert_eq!(rows[0].review, None, "{rows:?}");
}

#[test]
fn a_turn_of_an_agent_with_no_effort_keeps_none() {
    let user = User::with_fake_agent();
    project(&user);

    run(&user, "hello");

    let rows = rows(&user);
    assert_eq!(rows[0].effort.as_deref(), Some(""), "{rows:?}");
}

/// What filled each turn's context, as the store keeps it: instructions, files read, tool outputs,
/// the agent's own replies, compactions, in estimated tokens.
fn filled(user: &User) -> Vec<[Option<u64>; 5]> {
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store
        .prepare(
            "SELECT filled_instructions, filled_files, filled_tools, filled_replies, \
             filled_compaction FROM turn_usage ORDER BY id",
        )
        .unwrap()
        .query_map([], |row| {
            Ok([
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ])
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// #1770: a turn records what its agent's context holds at its end, from what is known of it: its
/// instructions and tool list and the prompts it was sent, the results of `fs_read` (files read)
/// and of its other tools (tool outputs), its own output of the turns before, as 4 characters a
/// token.
#[test]
fn a_turn_records_what_filled_its_agent_s_context() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "read", "answer_usage": {"totalTokens": 40, "inputTokens": 10, "outputTokens": 30}, "do": [
            {"mcp": {"tool": "fs_read", "arguments": {"path": "notes.md"}}},
            {"mcp": {"tool": "fs_list", "arguments": {}}}]},
        {"when": "again", "answer_usage": {"totalTokens": 15, "inputTokens": 10, "outputTokens": 5},
            "do": [{"say": "ok"}]}
    ]}));
    project(&user);
    std::fs::write(
        user.path("work/app/notes.md"),
        "A line of the notes, forty characters.\n".repeat(100),
    )
    .unwrap();

    let id = run(&user, "read the notes");
    send(&user, &id, "again");

    let filled = filled(&user);
    assert_eq!(filled.len(), 2, "{filled:?}");
    let [instructions, files, tools, replies, compaction] = filled[0].map(Option::unwrap);
    // The instructions and the tool list are thousands of tokens.
    assert!(instructions > 1000, "{filled:?}");
    // The 4,000 characters of the file, about a thousand tokens.
    assert!((900..=1500).contains(&files), "{filled:?}");
    assert!(tools > 0 && tools < files, "{filled:?}");
    // The turn's own output is its replies' cost, not yet its context.
    assert_eq!((replies, compaction), (0, 0), "{filled:?}");
    let [
        later_instructions,
        later_files,
        later_tools,
        later_replies,
        _,
    ] = filled[1].map(Option::unwrap);
    // The second prompt adds to the instructions; the first turn's output is in the context now.
    assert!(later_instructions > instructions, "{filled:?}");
    assert_eq!((later_files, later_tools), (files, tools), "{filled:?}");
    assert_eq!(later_replies, 30, "{filled:?}");
}

/// #1770: the CLI's own compaction (`agent.compacted`, as the Claude adapter reports one) says no
/// size: the context starts again from what the agent was given, the file it read before gone.
#[test]
fn a_cli_s_own_compaction_starts_the_context_again() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "read", "do": [{"mcp": {"tool": "fs_read", "arguments": {"path": "notes.md"}}}]},
        {"when": "squash", "do": [
            {"mcp": {"tool": "fs_read", "arguments": {"path": "notes.md"}}},
            {"compaction": true}]}
    ]}));
    project(&user);
    std::fs::write(
        user.path("work/app/notes.md"),
        "A line of the notes, forty characters.\n".repeat(100),
    )
    .unwrap();

    let id = run(&user, "read the notes");
    send(&user, &id, "squash it");

    let filled = filled(&user);
    assert_eq!(filled.len(), 2, "{filled:?}");
    assert!(filled[0][1].unwrap() > 900, "{filled:?}");
    let [instructions, files, tools, replies, compaction] = filled[1].map(Option::unwrap);
    assert_eq!(
        (files, tools, replies, compaction),
        (0, 0, 0, 0),
        "{filled:?}"
    );
    // What it was given, without the first prompt.
    assert!(
        instructions > 1000 && instructions < filled[0][0].unwrap(),
        "{filled:?}"
    );
}

//! The statistics of what agents use (#547, `docs/usage.md`): weighted tokens, a task's cost over
//! its whole tree, its outcome as the forge reads it, and the cost per merged task. The turns are
//! rows written in the temporary store of a real daemon; the forge is the fake `gh`, the
//! repositories throwaway ones. No agent runs here.

use crate::common;

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::User;
use serde_json::{Value, json};

const HOUR: u64 = 3_600_000;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

/// A turn's row, written as the daemon writes it: a count left `None` is one the agent did not
/// give.
struct Row<'a> {
    agent: &'a str,
    session: &'a str,
    project: &'a str,
    workspace: Option<&'a str>,
    role: &'a str,
    /// The kind of agent: `claude` unless a test says another.
    provider: &'a str,
    model: &'a str,
    tuning: &'a str,
    input: Option<u64>,
    output: Option<u64>,
    cache_read: Option<u64>,
    cache_write: Option<u64>,
    reasoning: Option<u64>,
    /// The agent's title then; `None` for a root.
    title: Option<&'a str>,
    /// `None` for a row recorded before the effort and the purpose were.
    effort: Option<&'a str>,
    purpose: Option<&'a str>,
    /// The pilot of the review a row of `review` is of.
    review: Option<&'a str>,
    /// When the turn started: an hour ago unless a test says another time.
    at: Option<u64>,
    /// What filled the agent's context, in estimated tokens: instructions, files read, tool
    /// outputs, its own replies, compactions; `None` for a row recorded before it was.
    filled: Option<[u64; 5]>,
    /// The bot it was for, by its id (empty for none) and its name then; `None` for a row recorded
    /// before the bot was.
    bot: Option<(&'a str, Option<&'a str>)>,
}

impl Default for Row<'_> {
    fn default() -> Self {
        Row {
            agent: "a1",
            session: "a1",
            project: "app",
            workspace: None,
            role: "lead",
            provider: "claude",
            model: "fable",
            tuning: "",
            input: Some(0),
            output: Some(0),
            cache_read: Some(0),
            cache_write: Some(0),
            reasoning: None,
            title: None,
            effort: None,
            purpose: None,
            review: None,
            at: None,
            filled: None,
            bot: None,
        }
    }
}

/// Writes `rows` into the daemon's store, an hour ago, with the daemon running: the rows are
/// what the statistics read, and no agent can be made to use these counts.
fn write(user: &User, rows: &[Row]) {
    // The daemon makes its store when it starts.
    user.call("daemon.status", json!({})).unwrap();
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    for row in rows {
        let at = row.at.unwrap_or(now() - HOUR);
        let filled = |at: usize| row.filled.map(|filled| filled[at]);
        store
            .execute(
                "INSERT INTO turn_usage (agent, title, session, project, workspace, provider, \
                 role, model, started_at, ended_at, stop_reason, input, output, cache_read, \
                 cache_write, reasoning, cost_usd, tuning, effort, purpose, review, \
                 filled_instructions, filled_files, filled_tools, filled_replies, \
                 filled_compaction, bot, bot_name) \
                 VALUES (?1, ?15, ?2, ?3, ?4, ?19, ?5, ?6, ?7, ?8, 'end_turn', ?9, ?10, \
                 ?11, ?12, ?13, 0.5, ?14, ?16, ?17, ?18, ?20, ?21, ?22, ?23, ?24, ?25, ?26)",
                rusqlite::params![
                    row.agent,
                    row.session,
                    row.project,
                    row.workspace,
                    row.role,
                    row.model,
                    at,
                    at + 1000,
                    row.input,
                    row.output,
                    row.cache_read,
                    row.cache_write,
                    row.reasoning,
                    row.tuning,
                    row.title,
                    row.effort,
                    row.purpose,
                    row.review,
                    row.provider,
                    filled(0),
                    filled(1),
                    filled(2),
                    filled(3),
                    filled(4),
                    row.bot.map(|(bot, _)| bot),
                    row.bot.and_then(|(_, name)| name)
                ],
            )
            .unwrap();
    }
}

/// A row of `input` tokens alone (weighted: `input`) of `agent` in `workspace` of `project`.
fn spent<'a>(
    project: &'a str,
    workspace: Option<&'a str>,
    session: &'a str,
    agent: &'a str,
    input: u64,
) -> Row<'a> {
    Row {
        agent,
        session,
        project,
        workspace,
        input: Some(input),
        ..Row::default()
    }
}

/// `usage.stats` over the last day, of `project` or of all, split `by`.
fn stats(user: &User, project: Option<&str>, by: &str) -> Value {
    let until = now() + HOUR;
    user.call(
        "usage.stats",
        json!({"project": project, "since": until - 24 * HOUR, "until": until, "by": by}),
    )
    .unwrap()
}

fn weighted(value: &Value) -> f64 {
    value["weighted"].as_f64().unwrap()
}

/// A project `name` over a throwaway repository with one commit, pushed to a bare `origin` of
/// its own.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path(&format!("remotes/{name}.git"));
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    user.git(
        &folder,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    user.git(&folder, &["push", "--quiet", "origin", "HEAD"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

/// Creates the workspace `name` of `project`, without a fetch: its branch.
fn workspace(user: &User, project: &str, name: &str) -> String {
    let created = user
        .call(
            "workspace.create",
            json!({"project": project, "name": name, "offline": true}),
        )
        .unwrap();
    let workspace = if created["workspace"].is_object() {
        &created["workspace"]
    } else {
        &created
    };
    let branch = workspace["branch"].as_str().unwrap().to_owned();
    let deadline = Instant::now() + Duration::from_secs(30);
    while user
        .call("workspace.show", json!({"project": project, "name": name}))
        .map(|shown| shown["state"] != "ready" && shown["workspace"]["state"] != "ready")
        .unwrap_or(true)
    {
        assert!(Instant::now() < deadline, "{name} never got ready");
        std::thread::sleep(Duration::from_millis(50));
    }
    branch
}

fn remove(user: &User, project: &str, name: &str) {
    user.call(
        "workspace.remove",
        json!({"project": project, "name": name}),
    )
    .unwrap();
}

/// What `gh pr list --json` answers of a pull request of `acme/api` from `branch`.
fn pull(number: u64, branch: &str, state: &str) -> Value {
    json!({
        "number": number, "title": format!("Work {number}"), "state": state, "isDraft": false,
        "headRefName": branch, "baseRefName": "main",
        "headRefOid": "0123456789abcdef0123456789abcdef01234567",
        "url": format!("https://github.com/acme/api/pull/{number}"),
        "author": {"login": "someone"}, "assignees": [], "labels": [],
        "updatedAt": "2026-01-01T00:00:00Z", "mergeable": "MERGEABLE",
        "reviewDecision": "REVIEW_REQUIRED", "statusCheckRollup": [], "comments": [],
        "reviews": []
    })
}

fn forge_user() -> User {
    User::new()
        .with_fake_gh()
        .with_fetcher()
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
}

/// The project `app` on GitHub (`acme/api`), with three workspaces: `login`, whose pull request
/// was merged; `search`, removed with none; `draft`, still there with an open one.
fn three_tasks(user: &User) {
    project(user, "app");
    let login = workspace(user, "app", "login");
    workspace(user, "app", "search");
    let draft = workspace(user, "app", "draft");
    // Once the workspaces are made from the bare remote, it says where its forge is.
    user.git(
        &user.path("work/app"),
        &["remote", "set-url", "origin", "git@github.com:acme/api.git"],
    );
    user.gh_script(json!({"pulls": {"acme/api": {
        login.clone(): pull(1, &login, "MERGED"),
        draft.clone(): pull(2, &draft, "OPEN"),
    }}}));
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [
            {"path": ".", "forge": {"kind": "github", "repository": "acme/api"}}]}),
    )
    .unwrap();
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    remove(user, "app", "search");
}

fn tasks(stats: &Value) -> (u64, u64, u64, u64) {
    let tasks = &stats["tasks"];
    (
        tasks["merged"].as_u64().unwrap(),
        tasks["failed"].as_u64().unwrap(),
        tasks["in_progress"].as_u64().unwrap(),
        tasks["unknown"].as_u64().unwrap(),
    )
}

#[test]
fn a_turn_s_weighted_tokens_follow_the_written_weights() {
    let user = User::new();
    write(
        &user,
        &[
            // 100 + 1.25 × 40 + 0.1 × 1000 + 5 × 20 = 350; the reasoning is in the output already.
            Row {
                input: Some(100),
                output: Some(20),
                cache_read: Some(1000),
                cache_write: Some(40),
                reasoning: Some(7),
                ..Row::default()
            },
            // A count the agent did not give is 0 here, and the row says it was missing.
            Row {
                input: Some(10),
                output: None,
                cache_read: None,
                cache_write: None,
                reasoning: Some(999),
                ..Row::default()
            },
        ],
    );

    let stats = stats(&user, None, "model");
    let total = &stats["total"];
    assert_eq!(weighted(total), 360.0, "{stats}");
    assert_eq!(
        (
            total["input"].as_u64(),
            total["output"].as_u64(),
            total["cache_read"].as_u64(),
            total["cache_write"].as_u64(),
            total["missing"].as_u64()
        ),
        (Some(110), Some(20), Some(1000), Some(40), Some(1)),
        "{stats}"
    );
    assert_eq!(
        stats["weights"],
        json!({"input": 1.0, "cache_write": 1.25, "cache_read": 0.1, "output": 5.0})
    );
    // The cost in USD is kept, never shown here.
    assert!(!stats.to_string().contains("cost_usd"), "{stats}");
    // The weights are those written for the user.
    let written =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/usage.md"))
            .unwrap();
    assert!(
        written.contains("input + 1.25 × cache_write + 0.1 × cache_read + 5 × output"),
        "docs/usage.md does not write the weights"
    );
}

#[test]
fn a_task_s_cost_sums_its_whole_tree() {
    let user = forge_user();
    three_tasks(&user);
    write(
        &user,
        &[
            // The root of the task, its child, and a session it led, all in `login`.
            spent("app", Some("login"), "root", "root", 100),
            Row {
                role: "child",
                ..spent("app", Some("login"), "root", "child", 200)
            },
            spent("app", Some("login"), "led", "led", 300),
            // A turn in `main` is in the totals, not in a task.
            spent("app", None, "other", "other", 1000),
        ],
    );

    let stats = stats(&user, Some("app"), "day");
    assert_eq!(weighted(&stats["total"]), 1600.0, "{stats}");
    assert_eq!(tasks(&stats), (1, 0, 0, 0), "{stats}");
    assert_eq!(
        stats["tasks"]["cost_per_merged_task"].as_f64(),
        Some(600.0),
        "{stats}"
    );
}

#[test]
fn a_merged_workspace_is_a_success_and_a_removed_one_a_failure() {
    let user = forge_user();
    three_tasks(&user);
    write(
        &user,
        &[
            spent("app", Some("login"), "s1", "s1", 1),
            spent("app", Some("search"), "s2", "s2", 1),
            spent("app", Some("draft"), "s3", "s3", 1),
        ],
    );

    // Merged, failed, in progress; the merged one stays a success once removed.
    assert_eq!(tasks(&stats(&user, None, "day")), (1, 1, 1, 0));
    remove(&user, "app", "login");
    assert_eq!(tasks(&stats(&user, None, "day")), (1, 1, 1, 0));
}

#[test]
fn a_task_whose_branch_was_renamed_then_removed_after_its_merge_is_a_success() {
    let user = forge_user();
    project(&user, "app");
    workspace(&user, "app", "login");
    user.git(
        &user.path("work/app"),
        &["remote", "set-url", "origin", "git@github.com:acme/api.git"],
    );
    // The workspace was made on `login`; its pull request is from the branch it was renamed to.
    user.call(
        "workspace.rename_branch",
        json!({"project": "app", "name": "login", "branch": "fix/login-redirect"}),
    )
    .unwrap();
    user.gh_script(json!({"pulls": {"acme/api": {
        "fix/login-redirect": pull(1, "fix/login-redirect", "MERGED"),
    }}}));
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [
            {"path": ".", "forge": {"kind": "github", "repository": "acme/api"}}]}),
    )
    .unwrap();
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    write(&user, &[spent("app", Some("login"), "s1", "s1", 1)]);
    remove(&user, "app", "login");

    assert_eq!(tasks(&stats(&user, None, "day")), (1, 0, 0, 0));
}

#[test]
fn a_merged_pull_request_from_a_fork_is_not_the_workspace_s() {
    let user = forge_user();
    project(&user, "app");
    let login = workspace(&user, "app", "login");
    user.git(
        &user.path("work/app"),
        &["remote", "set-url", "origin", "git@github.com:acme/api.git"],
    );
    // Someone's fork merged a pull request from a branch of the same name.
    let mut forked = pull(1, &login, "MERGED");
    forked["isCrossRepository"] = json!(true);
    user.gh_script(json!({"pulls": {"acme/api": {login.clone(): forked}}}));
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [
            {"path": ".", "forge": {"kind": "github", "repository": "acme/api"}}]}),
    )
    .unwrap();
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    write(&user, &[spent("app", Some("login"), "s1", "s1", 1)]);
    remove(&user, "app", "login");

    assert_eq!(tasks(&stats(&user, None, "day")), (0, 1, 0, 0));
}

#[test]
fn a_failed_task_s_cost_counts_against_the_cost_per_merged_task() {
    let user = forge_user();
    three_tasks(&user);
    write(
        &user,
        &[
            spent("app", Some("login"), "s1", "s1", 600),
            spent("app", Some("search"), "s2", "s2", 400),
            // In progress: left out of the ratio.
            spent("app", Some("draft"), "s3", "s3", 5000),
        ],
    );

    let stats = stats(&user, None, "day");
    assert_eq!(
        stats["tasks"]["cost_per_merged_task"].as_f64(),
        Some(1000.0),
        "{stats}"
    );
    assert_eq!(weighted(&stats["total"]), 6000.0, "{stats}");

    // The command line says the same, as JSON.
    let output = user.run(&["usage", "--json", "--since", "1d"]);
    assert!(output.status.success(), "{output:?}");
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        printed["tasks"]["cost_per_merged_task"].as_f64(),
        Some(1000.0),
        "{printed}"
    );
}

#[test]
fn one_call_answers_the_other_splits_beside_its_own() {
    let user = forge_user();
    three_tasks(&user);
    write(
        &user,
        &[
            spent("app", Some("login"), "s1", "s1", 100),
            Row {
                model: "sonnet",
                ..spent("app", Some("login"), "s2", "s2", 300)
            },
        ],
    );

    let until = now() + HOUR;
    let stats = user
        .call(
            "usage.stats",
            json!({"since": until - 24 * HOUR, "until": until, "by": "day",
                "also": ["model", "tuning"]}),
        )
        .unwrap();
    assert_eq!(stats["groups"].as_array().unwrap().len(), 1, "{stats}");
    let models: Vec<_> = stats["also"]["model"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| (group["key"].as_str().unwrap(), weighted(group)))
        .collect();
    assert_eq!(models, [("fable", 100.0), ("sonnet", 300.0)], "{stats}");
    assert_eq!(
        stats["also"]["tuning"].as_array().unwrap().len(),
        1,
        "{stats}"
    );
}

#[test]
fn a_project_without_a_forge_is_left_out_of_the_ratio() {
    let user = forge_user();
    three_tasks(&user);
    project(&user, "notes");
    workspace(&user, "notes", "idea");
    remove(&user, "notes", "idea");
    write(
        &user,
        &[
            spent("app", Some("login"), "s1", "s1", 600),
            spent("notes", Some("idea"), "s4", "s4", 9000),
        ],
    );

    // Its task shows its cost and has no known outcome: neither a failure nor a success.
    let all = stats(&user, None, "day");
    assert_eq!(tasks(&all), (1, 0, 0, 1), "{all}");
    assert_eq!(
        all["tasks"]["cost_per_merged_task"].as_f64(),
        Some(600.0),
        "{all}"
    );
    assert_eq!(weighted(&all["total"]), 9600.0, "{all}");
    let notes = stats(&user, Some("notes"), "day");
    assert_eq!(tasks(&notes), (0, 0, 0, 1), "{notes}");
    assert!(notes["tasks"]["cost_per_merged_task"].is_null(), "{notes}");
    assert_eq!(weighted(&notes["total"]), 9000.0, "{notes}");
}

#[test]
fn usage_stats_splits_by_tuning() {
    let user = forge_user();
    three_tasks(&user);
    write(
        &user,
        &[
            spent("app", Some("login"), "s1", "s1", 100),
            Row {
                tuning: "outline",
                cache_read: Some(1000),
                ..spent("app", Some("login"), "s1", "s1", 200)
            },
            Row {
                tuning: "filtered,outline",
                ..spent("app", Some("search"), "s2", "s2", 400)
            },
        ],
    );

    let stats = stats(&user, None, "tuning");
    let groups = stats["groups"].as_array().unwrap();
    let split: Vec<(&str, f64)> = groups
        .iter()
        .map(|group| (group["key"].as_str().unwrap(), weighted(group)))
        .collect();
    assert_eq!(
        split,
        [("", 100.0), ("filtered,outline", 400.0), ("outline", 300.0)],
        "{stats}"
    );
    // Each part has its own tasks: what a merged task cost with and without it.
    let by = |key: &str| groups.iter().find(|group| group["key"] == key).unwrap();
    assert_eq!(by("outline")["tasks"]["merged"], 1, "{stats}");
    assert_eq!(
        by("outline")["tasks"]["cost_per_merged_task"].as_f64(),
        Some(300.0)
    );
    assert_eq!(by("filtered,outline")["tasks"]["failed"], 1, "{stats}");
    assert!(by("filtered,outline")["tasks"]["cost_per_merged_task"].is_null());
    // And the share of it that was cache reads.
    assert_eq!(
        by("outline")["cache_read_share"].as_f64(),
        Some(100.0 / 300.0)
    );
}

/// The parts of a split, each key with its weighted tokens, in the order given.
fn parts(groups: &Value) -> Vec<(String, f64)> {
    groups
        .as_array()
        .unwrap()
        .iter()
        .map(|group| (group["key"].as_str().unwrap().to_owned(), weighted(group)))
        .collect()
}

fn owned(parts: &[(&str, f64)]) -> Vec<(String, f64)> {
    parts.iter().map(|(k, w)| ((*k).to_owned(), *w)).collect()
}

#[test]
fn usage_by_purpose_and_effort_splits_the_total_exactly() {
    let user = User::new();
    write(
        &user,
        &[
            Row {
                effort: Some("high"),
                purpose: Some("session"),
                ..spent("app", None, "s1", "s1", 100)
            },
            Row {
                effort: Some("xhigh"),
                purpose: Some("review"),
                review: Some("p1"),
                model: "opus",
                ..spent("app", None, "s1", "p1", 300)
            },
            Row {
                effort: Some("xhigh"),
                purpose: Some("review"),
                review: Some("p1"),
                model: "opus",
                ..spent("app", None, "s1", "bugs", 200)
            },
            // The judge's model has no effort: none.
            Row {
                effort: Some(""),
                purpose: Some("judge"),
                model: "haiku",
                ..spent("app", None, "s1", "judge", 50)
            },
            Row {
                effort: Some("low"),
                purpose: Some("compaction"),
                ..spent("app", None, "s1", "compactor", 25)
            },
        ],
    );

    let stats = stats(&user, None, "purpose,effort");
    assert_eq!(stats["by"], "purpose,effort", "{stats}");
    assert_eq!(
        parts(&stats["groups"]),
        owned(&[
            ("compaction", 25.0),
            ("judge", 50.0),
            ("review", 500.0),
            ("session", 100.0)
        ]),
        "{stats}"
    );
    let total: f64 = parts(&stats["groups"]).iter().map(|(_, w)| w).sum();
    assert_eq!(total, weighted(&stats["total"]), "{stats}");
    // Each purpose is split by effort, and its parts sum to it.
    for group in stats["groups"].as_array().unwrap() {
        let inner: f64 = parts(&group["split"]).iter().map(|(_, w)| w).sum();
        assert_eq!(inner, weighted(group), "{group}");
    }
    let of = |key: &str| {
        stats["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|group| group["key"] == key)
            .unwrap()
            .clone()
    };
    assert_eq!(parts(&of("review")["split"]), owned(&[("xhigh", 500.0)]));
    assert_eq!(parts(&of("judge")["split"]), owned(&[("", 50.0)]));

    // By purpose and model: a table of the first by the second.
    let stats = self::stats(&user, None, "purpose,model");
    let review = stats["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["key"] == "review")
        .unwrap()
        .clone();
    assert_eq!(parts(&review["split"]), owned(&[("opus", 500.0)]));
    // Purpose alone and effort alone.
    assert_eq!(
        parts(&self::stats(&user, None, "effort")["groups"]),
        owned(&[("", 50.0), ("high", 100.0), ("low", 25.0), ("xhigh", 500.0)])
    );
}

#[test]
fn usage_by_session_lists_the_costliest_first_and_sums_the_rest() {
    let user = User::new();
    let names: Vec<(String, String)> = (0..23)
        .map(|n| (format!("s{n:02}"), format!("Session {n}")))
        .collect();
    let rows: Vec<Row> = names
        .iter()
        .enumerate()
        .flat_map(|(n, (id, title))| {
            [
                Row {
                    title: Some(title),
                    ..spent("app", None, id, id, 10 * (n as u64 + 1))
                },
                // A child's turn counts in its session, under the session's title.
                Row {
                    title: Some("Child"),
                    ..spent("app", None, id, "child", 1)
                },
            ]
        })
        .collect();
    write(&user, &rows);

    let stats = stats(&user, None, "session");
    let groups = stats["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 21, "{stats}");
    assert_eq!(groups[0]["key"], "s22", "{stats}");
    assert_eq!(groups[0]["title"], "Session 22", "{stats}");
    assert_eq!(weighted(&groups[0]), 231.0, "{stats}");
    assert_eq!(groups[19]["key"], "s03", "{stats}");
    // The rest, in one line: three sessions of 11, 21 and 31.
    assert_eq!(groups[20]["key"], "", "{stats}");
    assert_eq!(groups[20]["others"], 3, "{stats}");
    assert_eq!(weighted(&groups[20]), 63.0, "{stats}");
    let total: f64 = groups.iter().map(weighted).sum();
    assert_eq!(total, weighted(&stats["total"]), "{stats}");
}

#[test]
fn the_cost_of_a_review_is_shown_beside_the_cost_of_a_task() {
    let user = forge_user();
    three_tasks(&user);
    let review = |pilot: &'static str, agent: &'static str, effort, input| Row {
        effort: Some(effort),
        purpose: Some("review"),
        review: Some(pilot),
        ..spent("app", Some("login"), "s1", agent, input)
    };
    write(
        &user,
        &[
            Row {
                purpose: Some("session"),
                effort: Some("high"),
                ..spent("app", Some("login"), "s1", "s1", 600)
            },
            // Two reviews of the task: a pilot and two passes, then a pilot alone.
            review("p1", "p1", "xhigh", 100),
            review("p1", "bugs1", "xhigh", 150),
            review("p1", "security1", "xhigh", 150),
            review("p2", "p2", "high", 200),
        ],
    );

    let stats = stats(&user, None, "purpose");
    // The task: 1,200 for one merged.
    assert_eq!(
        stats["tasks"]["cost_per_merged_task"].as_f64(),
        Some(1200.0),
        "{stats}"
    );
    let reviews = &stats["reviews"];
    assert_eq!(reviews["count"], 2, "{stats}");
    assert_eq!(reviews["weighted"].as_f64(), Some(600.0), "{stats}");
    assert_eq!(reviews["per_review"].as_f64(), Some(300.0), "{stats}");
    assert_eq!(reviews["agents"], 4, "{stats}");
    assert_eq!(reviews["agents_per_review"].as_f64(), Some(2.0), "{stats}");
    assert_eq!(reviews["efforts"], json!(["high", "xhigh"]), "{stats}");
    // A review costs a quarter of a merged task.
    assert_eq!(reviews["share_of_task"].as_f64(), Some(0.25), "{stats}");
}

#[test]
fn older_turns_count_as_unknown_effort_and_purpose() {
    let user = User::new();
    write(
        &user,
        &[
            // Recorded before the effort and the purpose were.
            spent("app", None, "s1", "s1", 100),
            Row {
                effort: Some(""),
                purpose: Some("session"),
                ..spent("app", None, "s1", "s1", 10)
            },
        ],
    );

    let stats = stats(&user, None, "effort");
    assert_eq!(
        parts(&stats["groups"]),
        owned(&[("", 10.0), ("unknown", 100.0)]),
        "{stats}"
    );
    let stats = self::stats(&user, None, "purpose");
    assert_eq!(
        parts(&stats["groups"]),
        owned(&[("session", 10.0), ("unknown", 100.0)]),
        "{stats}"
    );
    // No review: no cost of one.
    assert_eq!(stats["reviews"]["count"], 0, "{stats}");
    assert!(stats["reviews"]["per_review"].is_null(), "{stats}");
}

#[test]
fn an_alias_row_already_recorded_is_counted_under_its_model() {
    let user = User::new();
    write(
        &user,
        &[
            // An agent started on the alias `opus` recorded it on one turn, the model it stood for
            // on the others.
            Row {
                agent: "a1",
                model: "claude-opus-5-5",
                input: Some(100),
                ..Row::default()
            },
            Row {
                agent: "a1",
                model: "claude-haiku-5-5",
                input: Some(5),
                ..Row::default()
            },
            Row {
                agent: "a1",
                model: "opus",
                input: Some(10),
                ..Row::default()
            },
            // An agent whose rows never say what `opus` stood for: kept apart, and said.
            Row {
                agent: "a2",
                session: "a2",
                model: "opus",
                input: Some(1),
                ..Row::default()
            },
        ],
    );

    let stats = stats(&user, None, "model");
    assert_eq!(
        parts(&stats["groups"]),
        owned(&[
            ("claude-haiku-5-5", 5.0),
            ("claude-opus-5-5", 110.0),
            ("opus", 1.0)
        ]),
        "{stats}"
    );
    let groups = stats["groups"].as_array().unwrap();
    assert_eq!(groups[2]["alias"], true, "{stats}");
    assert!(groups[1].get("alias").is_none(), "{stats}");
}

#[test]
fn a_model_named_like_a_word_of_another_stays_a_model_of_its_own() {
    let user = User::new();
    write(
        &user,
        &[
            // Two real models of Codex, one a word of the other: only Claude's rows hold aliases.
            Row {
                provider: "codex",
                model: "o3",
                input: Some(10),
                ..Row::default()
            },
            Row {
                provider: "codex",
                model: "o3-mini",
                input: Some(100),
                ..Row::default()
            },
            Row {
                agent: "a2",
                session: "a2",
                provider: "codex",
                model: "o3",
                input: Some(1),
                ..Row::default()
            },
        ],
    );

    let stats = stats(&user, None, "model");
    assert_eq!(
        parts(&stats["groups"]),
        owned(&[("o3", 11.0), ("o3-mini", 100.0)]),
        "{stats}"
    );
    for group in stats["groups"].as_array().unwrap() {
        assert!(group.get("alias").is_none(), "{stats}");
    }
}

#[test]
fn the_cache_is_said_as_the_context_read_from_it_and_as_its_share_of_the_cost() {
    let user = User::new();
    write(
        &user,
        &[Row {
            // Weighted: 100 + 1.25 × 100 + 0.1 × 800 = 305; the context: 100 + 100 + 800.
            input: Some(100),
            cache_write: Some(100),
            cache_read: Some(800),
            ..Row::default()
        }],
    );

    let total = &stats(&user, None, "model")["total"];
    assert_eq!(total["cache_hit"].as_f64(), Some(0.8), "{total}");
    assert_eq!(
        total["cache_read_share"].as_f64(),
        Some(80.0 / 305.0),
        "{total}"
    );
}

#[test]
fn a_review_s_judgements_and_compactions_are_in_its_cost() {
    let user = User::new();
    write(
        &user,
        &[
            Row {
                effort: Some("xhigh"),
                purpose: Some("review"),
                review: Some("p1"),
                ..spent("app", None, "s1", "p1", 300)
            },
            // The compaction of its pilot and a judgement of one of its calls.
            Row {
                effort: Some("low"),
                purpose: Some("compaction"),
                review: Some("p1"),
                ..spent("app", None, "s1", "compactor", 100)
            },
            Row {
                effort: Some(""),
                purpose: Some("judge"),
                review: Some("p1"),
                ..spent("app", None, "s1", "judge", 50)
            },
            // The session's own judgement is not the review's.
            Row {
                effort: Some(""),
                purpose: Some("judge"),
                ..spent("app", None, "s1", "judge", 20)
            },
        ],
    );

    let stats = stats(&user, None, "purpose");
    let reviews = &stats["reviews"];
    assert_eq!(reviews["count"], 1, "{stats}");
    assert_eq!(reviews["per_review"].as_f64(), Some(450.0), "{stats}");
    // Its agents and efforts are its own agents'.
    assert_eq!(reviews["agents"], 1, "{stats}");
    assert_eq!(reviews["efforts"], json!(["xhigh"]), "{stats}");
}

/// An ended agent `id` of `project`, as the daemon stores one, and a tool call of it that ended
/// `outcome` an hour ago (`docs/events.md`, `agent.tool_served`).
fn served(user: &User, project: &str, id: &str, outcome: &str) {
    user.call("daemon.status", json!({})).unwrap();
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    let at = now() - HOUR;
    store
        .execute(
            "INSERT OR IGNORE INTO agents (id, provider, role, project, folder, state, created_at, \
             updated_at, instructions, tools) \
             VALUES (?1, 'claude', 'lead', ?2, '/work', 'ended', ?3, ?3, '', '[]')",
            rusqlite::params![id, project, at],
        )
        .unwrap();
    let data = json!({"agent": id, "tool": "run", "outcome": outcome});
    store
        .execute(
            "INSERT INTO events (at, name, data) VALUES (?1, 'agent.tool_served', ?2)",
            rusqlite::params![at, data.to_string()],
        )
        .unwrap();
}

#[test]
fn the_calls_of_a_project_are_its_agents_alone() {
    let user = User::new();
    served(&user, "app", "a1", "refused");
    served(&user, "app", "a1", "failed");
    served(&user, "web", "w1", "refused");
    served(&user, "web", "w1", "refused");
    served(&user, "web", "w1", "ok");

    let count = |stats: &Value| {
        stats["calls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|week| {
                (
                    week["refused"].as_u64().unwrap(),
                    week["failed"].as_u64().unwrap(),
                )
            })
            .fold((0, 0), |(r, f), (wr, wf)| (r + wr, f + wf))
    };
    assert_eq!(count(&stats(&user, Some("app"), "day")), (1, 1));
    assert_eq!(count(&stats(&user, Some("web"), "day")), (2, 0));
    assert_eq!(count(&stats(&user, None, "day")), (3, 1));
}

#[test]
fn a_part_that_wrote_and_read_nothing_is_too_short_to_cache_only_where_writes_are_counted() {
    let user = User::new();
    write(
        &user,
        &[
            // Claude counts what it writes to the cache: none written, every prompt was too short.
            Row {
                model: "haiku",
                ..spent("app", None, "s1", "s1", 300)
            },
            // OpenAI caches by itself and says no write: a 0 tells nothing of the prompts' length.
            Row {
                provider: "codex",
                model: "gpt-mini",
                ..spent("app", None, "s2", "s2", 400)
            },
        ],
    );

    let stats = stats(&user, None, "model");

    let part = |key: &str| {
        stats["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|group| group["key"] == key)
            .cloned()
            .unwrap()
    };
    assert_eq!(part("haiku")["too_short_to_cache"], true, "{stats}");
    assert_eq!(part("gpt-mini")["too_short_to_cache"], false, "{stats}");
    // Their sum holds a turn whose writes say nothing.
    assert_eq!(stats["total"]["too_short_to_cache"], false, "{stats}");
}

/// A call of `tool` by the agent `id` (the child of `parent` when one is said), an hour ago,
/// refused with `answer` as its agent was told it: the daemon's `agent.tool_served`, then the
/// agent's own report of the call with that answer (`docs/events.md`, `agent.tool_call`).
fn refused(user: &User, id: &str, parent: Option<&str>, tool: &str, key: &str, answer: &str) {
    served_call(user, id, parent, tool, Some(key), "refused");
    report(user, id, key, answer);
}

/// The daemon's `agent.tool_served` of a call of `tool` by the agent `id`, an hour ago, keyed by
/// `key` when its agent gave one (Claude does), that ended `outcome`.
fn served_call(
    user: &User,
    id: &str,
    parent: Option<&str>,
    tool: &str,
    key: Option<&str>,
    outcome: &str,
) {
    served_call_at(user, id, parent, tool, key, outcome, now() - HOUR);
}

/// [`served_call`], answered at `at`.
fn served_call_at(
    user: &User,
    id: &str,
    parent: Option<&str>,
    tool: &str,
    key: Option<&str>,
    outcome: &str,
    at: u64,
) {
    user.call("daemon.status", json!({})).unwrap();
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    store
        .execute(
            "INSERT OR IGNORE INTO agents (id, provider, role, project, folder, state, created_at, \
             updated_at, instructions, tools, parent) \
             VALUES (?1, 'claude', 'lead', 'app', '/work', 'ended', ?2, ?2, '', '[]', ?3)",
            rusqlite::params![id, at, parent],
        )
        .unwrap();
    agent_event_at(
        &store,
        id,
        "agent.tool_served",
        json!({"agent": id, "tool": tool, "call_key": key, "outcome": outcome}),
        at,
    );
}

/// The agent `id`'s report of its call `key`, which says the `answer` it was told.
fn report(user: &User, id: &str, key: &str, answer: &str) {
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    agent_event(
        &store,
        id,
        "agent.tool_call",
        json!({"agent": id, "id": key, "update": true, "status": "failed",
            "content": [{"type": "content", "content": {"type": "text", "text": answer}}]}),
    );
}

/// An event of the agent `id`, an hour ago, as the daemon appends one.
fn agent_event(store: &rusqlite::Connection, id: &str, name: &str, data: Value) {
    agent_event_at(store, id, name, data, now() - HOUR);
}

/// An event of the agent `id` at `at`, as the daemon appends one.
fn agent_event_at(store: &rusqlite::Connection, id: &str, name: &str, data: Value, at: u64) {
    store
        .execute(
            "INSERT INTO events (at, name, data) VALUES (?1, ?2, ?3)",
            rusqlite::params![at, name, data.to_string()],
        )
        .unwrap();
    store
        .execute(
            "INSERT INTO agent_events (seq, agent, name) VALUES (last_insert_rowid(), ?1, ?2)",
            rusqlite::params![id, name],
        )
        .unwrap();
}

/// The reasons of the period's only week.
fn reasons(user: &User) -> Vec<Value> {
    let stats = stats(user, None, "day");
    let weeks = stats["calls"].as_array().unwrap();
    assert_eq!(weeks.len(), 1, "{weeks:?}");
    weeks[0]["reasons"].as_array().unwrap().clone()
}

#[test]
fn a_week_lists_its_most_frequent_refusal_reasons_with_their_counts() {
    let user = User::new();
    // Three refusals of the same rule, of two calls, whatever follows their first sentence; one
    // of another tool; then eleven others, once each.
    for (n, then) in ["Use `args`.", "Pass the words alone.", "Use `args`."]
        .iter()
        .enumerate()
    {
        refused(
            &user,
            "s1",
            None,
            "run",
            &format!("k{n}"),
            &format!("refused: shell syntax is not allowed: `|`. {then}"),
        );
    }
    for n in 0..2 {
        refused(
            &user,
            "s1",
            None,
            "fs_read",
            &format!("r{n}"),
            "refused: the path is outside the workspace.\nRead it from the project.",
        );
    }
    for n in 0..11 {
        refused(
            &user,
            "s1",
            None,
            "web",
            &format!("w{n}"),
            &format!("refused: site{n:02}.example is not allowed. Ask the user."),
        );
    }

    let reasons = reasons(&user);

    // The ten most frequent, the most frequent first, the ties by tool and reason.
    assert_eq!(reasons.len(), 10, "{reasons:?}");
    let said: Vec<(&str, &str, u64)> = reasons
        .iter()
        .map(|reason| {
            (
                reason["tool"].as_str().unwrap(),
                reason["reason"].as_str().unwrap(),
                reason["count"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        said[..3],
        [
            ("run", "refused: shell syntax is not allowed: `|`.", 3),
            ("fs_read", "refused: the path is outside the workspace.", 2),
            ("web", "refused: site00.example is not allowed.", 1),
        ]
    );
    assert_eq!(
        said[9],
        ("web", "refused: site07.example is not allowed.", 1)
    );
}

#[test]
fn a_reason_links_to_an_example_session() {
    let user = User::new();
    // The refusal came to a child of the session `s1`: its example opens `s1`, where the child is.
    refused(&user, "s1", None, "run", "k0", "refused: no such task.");
    refused(
        &user,
        "c1",
        Some("s1"),
        "fs_write",
        "k1",
        "refused: the file is read-only.",
    );

    let reasons = reasons(&user);

    let of = |tool: &str| {
        reasons
            .iter()
            .find(|reason| reason["tool"] == tool)
            .unwrap_or_else(|| panic!("no reason of {tool}: {reasons:?}"))
    };
    assert_eq!(of("fs_write")["session"], "s1", "{reasons:?}");
    assert_eq!(of("fs_write")["agent"], "c1", "{reasons:?}");
    assert_eq!(of("run")["session"], "s1", "{reasons:?}");
}

#[test]
fn the_reasons_hold_no_secret() {
    let user = User::new();
    let token = format!("ghp_{}", "a1B2c3D4e5".repeat(4));
    refused(
        &user,
        "s1",
        None,
        "run",
        "k0",
        &format!("refused: curl -H 'Authorization: token {token}' is not allowed. Use `web`."),
    );

    let reasons = reasons(&user);

    let said = serde_json::to_string(&reasons).unwrap();
    assert!(!said.contains(&token), "{said}");
    assert!(!said.contains("a1B2c3D4e5"), "{said}");
    assert_eq!(
        reasons[0]["reason"], "refused: curl -H 'Authorization: token [masked]' is not allowed.",
        "{said}"
    );
}

#[test]
fn a_failed_call_is_listed_by_what_its_agent_was_told() {
    let user = User::new();
    served_call(&user, "s1", None, "run", Some("k0"), "failed");
    report(
        &user,
        "s1",
        "k0",
        "the call failed: cargo exited with status 101. error[E0308]: mismatched types",
    );

    let reasons = reasons(&user);

    assert_eq!(reasons.len(), 1, "{reasons:?}");
    assert_eq!(
        reasons[0]["reason"],
        "the call failed: cargo exited with status 101."
    );
    assert_eq!(reasons[0]["count"], 1);
}

#[test]
fn a_call_whose_answer_was_not_reported_has_no_reason_recorded() {
    let user = User::new();
    // An agent that gives no call key (any but Claude), and one whose report never came.
    served_call(&user, "s1", None, "run", None, "refused");
    served_call(&user, "s1", None, "run", Some("k1"), "refused");

    let reasons = reasons(&user);

    assert_eq!(
        reasons,
        [json!({"tool": "run", "reason": null, "count": 2, "session": "s1", "agent": "s1"})]
    );
}

#[test]
fn a_report_of_another_call_or_past_the_next_fifty_is_not_the_reason() {
    let user = User::new();
    // `k0`'s report never came, another call's did.
    served_call(&user, "s1", None, "run", Some("k0"), "refused");
    report(&user, "s1", "other", "refused: not this one.");
    // `k1`'s came after fifty reports of other calls: too late to be looked for.
    served_call(&user, "s1", None, "run", Some("k1"), "refused");
    for n in 0..50 {
        report(&user, "s1", &format!("o{n}"), "done.");
    }
    report(&user, "s1", "k1", "refused: too late to be read.");
    // `k2`'s is the fiftieth report after it: still read.
    served_call(&user, "s1", None, "run", Some("k2"), "refused");
    for n in 0..49 {
        report(&user, "s1", &format!("p{n}"), "done.");
    }
    report(&user, "s1", "k2", "refused: read in time.");

    let reasons = reasons(&user);

    let said: Vec<(Value, u64)> = reasons
        .iter()
        .map(|reason| (reason["reason"].clone(), reason["count"].as_u64().unwrap()))
        .collect();
    assert_eq!(
        said,
        [(Value::Null, 2), (json!("refused: read in time."), 1)],
        "{reasons:?}"
    );
}

const DAY: u64 = 24 * HOUR;
const WEEK: u64 = 7 * DAY;

/// The time a weekly test runs at, and the zone its daemon's machine is in (#2082): a week
/// starts on a Monday there, so the turns are placed from that start, never from now alone.
struct Clock {
    at: u64,
    zone: &'static str,
}

impl Clock {
    /// Now, on a machine in UTC.
    fn now() -> Clock {
        Clock {
            at: now(),
            zone: "UTC",
        }
    }

    /// `local` (`2026-12-20T23:30`) on a machine in `zone`.
    fn at(local: &str, zone: &'static str) -> Clock {
        let at = format!("{local}[{zone}]")
            .parse::<jiff::Zoned>()
            .unwrap()
            .timestamp()
            .as_millisecond();
        Clock {
            at: at as u64,
            zone,
        }
    }

    /// `user`, whose daemon's machine is in the clock's zone.
    fn user(&self, user: User) -> User {
        user.with_env("TZ", self.zone)
    }

    /// An instant of the week `weeks` weeks before the clock's: as far into that week as half the
    /// time the clock is into its own, so in that week whatever the day and hour.
    fn weeks_back(&self, weeks: u64) -> u64 {
        let zone = jiff::tz::TimeZone::get(self.zone).unwrap();
        let day = jiff::Timestamp::from_millisecond(self.at as i64)
            .unwrap()
            .to_zoned(zone.clone())
            .date();
        let monday = day
            .checked_sub(jiff::Span::new().days(day.weekday().to_monday_zero_offset()))
            .unwrap()
            .to_zoned(zone)
            .unwrap()
            .timestamp()
            .as_millisecond() as u64;
        self.at - weeks * WEEK - (self.at - monday) / 2
    }

    /// The end of a period that holds the clock's week and no later one: a millisecond past the
    /// clock, so that a turn placed on a clock at Monday 00:00:00.000 is inside it (`until` is not).
    fn until(&self) -> u64 {
        self.at + 1
    }
}

/// `usage.stats` over the `days` days to the clock, of every project, split by day.
fn stats_over(user: &User, clock: &Clock, days: u64) -> Value {
    let until = clock.until();
    user.call(
        "usage.stats",
        json!({"since": until - days * DAY, "until": until, "by": "day"}),
    )
    .unwrap()
}

/// The weeks of the trend that had turns, the oldest first.
fn worked_weeks(stats: &Value) -> Vec<Value> {
    stats["weeks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|week| week["weighted"].as_f64().unwrap() > 0.0)
        .cloned()
        .collect()
}

fn close(value: &Value, expected: f64) -> bool {
    value
        .as_f64()
        .is_some_and(|value| (value - expected).abs() < 1e-9)
}

/// #1770: three weeks of the tasks of `app`. Two weeks ago, `login` (merged) and `search`
/// (removed, failed) cost 1,000 each and a call was refused; last week `login` cost 600 of input
/// and 4,000 read from the cache, two calls refused; this week `login` cost 500.
#[test]
fn the_weekly_trend_shows_each_week_s_cost_per_merged_task_cache_share_failure_share_and_refusals()
{
    let clock = Clock::now();
    let user = clock.user(forge_user());
    three_tasks(&user);
    write(
        &user,
        &[
            Row {
                at: Some(clock.weeks_back(2)),
                ..spent("app", Some("login"), "s1", "s1", 1000)
            },
            Row {
                at: Some(clock.weeks_back(2)),
                ..spent("app", Some("search"), "s2", "s2", 1000)
            },
            Row {
                at: Some(clock.weeks_back(1)),
                cache_read: Some(4000),
                ..spent("app", Some("login"), "s1", "s1", 600)
            },
            Row {
                at: Some(clock.weeks_back(0)),
                ..spent("app", Some("login"), "s1", "s1", 500)
            },
        ],
    );
    served_call_at(
        &user,
        "s2",
        None,
        "run",
        None,
        "refused",
        clock.weeks_back(2),
    );
    served_call_at(
        &user,
        "s1",
        None,
        "run",
        None,
        "refused",
        clock.weeks_back(1),
    );
    served_call_at(
        &user,
        "s1",
        None,
        "run",
        None,
        "refused",
        clock.weeks_back(1),
    );
    served_call_at(
        &user,
        "s1",
        None,
        "run",
        None,
        "failed",
        clock.weeks_back(1),
    );

    let stats = stats_over(&user, &clock, 22);

    let all = stats["weeks"].as_array().unwrap();
    // Every week from the first that had a turn, the oldest first, each named by its Monday.
    assert_eq!(all.len(), 3, "{stats}");
    assert!(
        all.windows(2)
            .all(|two| two[0]["week"].as_str() < two[1]["week"].as_str()),
        "{stats}"
    );
    let weeks = worked_weeks(&stats);
    assert_eq!(weeks.len(), 3, "{stats}");
    let (first, second, third) = (&weeks[0], &weeks[1], &weeks[2]);
    assert!(close(&first["cost_per_merged_task"], 2000.0), "{first}");
    assert_eq!((&first["merged"], &first["failed"]), (&json!(1), &json!(1)));
    assert!(close(&first["failed_share"], 0.5), "{first}");
    assert!(close(&first["cache_read_share"], 0.0), "{first}");
    assert_eq!(first["refused"], 1, "{first}");

    assert!(close(&second["cost_per_merged_task"], 1000.0), "{second}");
    assert!(close(&second["failed_share"], 0.0), "{second}");
    assert!(close(&second["cache_read_share"], 0.4), "{second}");
    // A failed call is not a refused one.
    assert_eq!(second["refused"], 2, "{second}");
    // The change from the week before: the cost as a ratio, the shares in points, the refusals
    // as a count.
    let change = &second["change"];
    assert!(close(&change["cost_per_merged_task"], -0.5), "{change}");
    assert!(close(&change["failed_share"], -0.5), "{change}");
    assert!(close(&change["cache_read_share"], 0.4), "{change}");
    assert_eq!(change["refused"], 1, "{change}");

    assert!(close(&third["cost_per_merged_task"], 500.0), "{third}");
    assert_eq!(third["refused"], 0, "{third}");
    assert!(
        close(&third["change"]["cost_per_merged_task"], -0.5),
        "{third}"
    );
    assert_eq!(third["change"]["refused"], -2, "{third}");
}

#[test]
fn a_week_with_another_tuning_is_marked() {
    let clock = Clock::now();
    let user = clock.user(User::new());
    write(
        &user,
        &[
            Row {
                at: Some(clock.weeks_back(2)),
                tuning: "filters",
                ..spent("app", Some("a"), "s1", "s1", 100)
            },
            Row {
                at: Some(clock.weeks_back(1)),
                tuning: "filters",
                ..spent("app", Some("a"), "s1", "s1", 100)
            },
            Row {
                at: Some(clock.weeks_back(0)),
                tuning: "filters,outline",
                ..spent("app", Some("a"), "s1", "s1", 100)
            },
            Row {
                at: Some(clock.weeks_back(0)),
                tuning: "filters",
                ..spent("app", Some("a"), "s1", "s1", 100)
            },
        ],
    );

    let stats = stats_over(&user, &clock, 22);

    let weeks = worked_weeks(&stats);
    assert_eq!(weeks.len(), 3, "{stats}");
    // The first week has none before it to differ from; the second ran the same sets.
    assert_eq!(weeks[0]["tuning_changed"], false, "{stats}");
    assert_eq!(weeks[1]["tuning_changed"], false, "{stats}");
    assert_eq!(weeks[1]["tunings"], json!(["filters"]), "{stats}");
    assert_eq!(weeks[2]["tuning_changed"], true, "{stats}");
    assert_eq!(
        weeks[2]["tunings"],
        json!(["filters", "filters,outline"]),
        "{stats}"
    );
}

/// What filled each turn's context splits its weighted tokens: its output is the agent's own
/// replies, the rest is shared by what its context held. A compaction's turn is a compaction's
/// cost, the judge's is the calls' it judged, and a row recorded before is not recorded.
#[test]
fn a_task_s_tokens_are_split_by_what_filled_its_context() {
    let user = User::new();
    write(
        &user,
        &[
            // 1,000 input and 100 output: 1,500 weighted, the 1,000 shared 1:2:1:1:0.
            Row {
                output: Some(100),
                purpose: Some("session"),
                filled: Some([100, 200, 100, 100, 0]),
                ..spent("app", Some("login"), "s1", "s1", 1000)
            },
            Row {
                purpose: Some("compaction"),
                filled: None,
                ..spent("app", Some("login"), "s1", "s1", 300)
            },
            Row {
                purpose: Some("judge"),
                ..spent("app", Some("login"), "s1", "s1", 70)
            },
            spent("app", Some("search"), "s2", "s2", 50),
        ],
    );

    let stats = stats(&user, None, "day");

    let filled = &stats["filled"];
    for (part, expected) in [
        ("instructions", 200.0),
        ("files", 400.0),
        ("tools", 270.0),
        ("replies", 700.0),
        ("compaction", 300.0),
        ("unknown", 50.0),
    ] {
        assert!(close(&filled[part], expected), "{part}: {filled}");
    }
    let task = |name: &str| {
        stats["costliest"]
            .as_array()
            .unwrap()
            .iter()
            .find(|task| task["workspace"] == name)
            .cloned()
            .unwrap()
    };
    let login = task("login");
    assert!(close(&login["filled"]["files"], 400.0), "{login}");
    assert!(close(&login["filled"]["compaction"], 300.0), "{login}");
    assert!(close(&task("search")["filled"]["unknown"], 50.0), "{stats}");
}

/// The ten costliest tasks of the period, the costliest first, each with what explains its cost:
/// its turns, its refused calls, its compactions, the share of its tokens that tool outputs
/// filled, how it ended, and the session that cost it the most.
#[test]
fn the_costliest_tasks_list_their_causes_and_open_their_session() {
    let user = forge_user();
    three_tasks(&user);
    let at = now() - 2 * HOUR;
    let mut rows = vec![
        // `search`: 3 turns, one of them a compaction, the most of it in `s2`.
        Row {
            at: Some(at),
            filled: Some([0, 1, 1, 0, 0]),
            purpose: Some("session"),
            ..spent("app", Some("search"), "s2", "s2", 4000)
        },
        Row {
            at: Some(at + 1),
            purpose: Some("session"),
            filled: Some([1, 0, 0, 0, 0]),
            ..spent("app", Some("search"), "s3", "s3", 1000)
        },
        Row {
            at: Some(at + 2),
            purpose: Some("compaction"),
            ..spent("app", Some("search"), "s2", "s2", 1000)
        },
        // `login`: one turn, its two models two rows.
        Row {
            at: Some(at),
            ..spent("app", Some("login"), "s1", "s1", 2000)
        },
        Row {
            at: Some(at),
            model: "haiku",
            ..spent("app", Some("login"), "s1", "s1", 1000)
        },
        spent("app", None, "m", "m", 9000),
    ];
    // Eleven tasks of a project with no forge, each cheaper than those of `app`.
    let names: Vec<String> = (0..11).map(|n| format!("t{n:02}")).collect();
    for (n, name) in names.iter().enumerate() {
        rows.push(spent("web", Some(name), "w", "w", 100 + n as u64));
    }
    write(&user, &rows);
    served_call(&user, "s2", None, "run", None, "refused");
    served_call(&user, "s3", None, "run", None, "refused");
    served_call(&user, "s3", None, "run", None, "failed");

    let stats = stats(&user, None, "day");

    let costliest = stats["costliest"].as_array().unwrap();
    assert_eq!(costliest.len(), 10, "{stats}");
    let search = &costliest[0];
    assert_eq!(
        (&search["project"], &search["workspace"]),
        (&json!("app"), &json!("search"))
    );
    assert!(close(&search["weighted"], 6000.0), "{search}");
    assert_eq!(search["outcome"], "failed", "{search}");
    assert_eq!(search["turns"], 3, "{search}");
    assert_eq!(search["refused"], 2, "{search}");
    assert_eq!(search["compactions"], 1, "{search}");
    // 2,000 of the first turn's 4,000 was a file read; 2,000 a tool's output; of 6,000.
    assert!(
        close(&search["tool_output_share"], 4000.0 / 6000.0),
        "{search}"
    );
    assert_eq!(search["session"], "s2", "{search}");
    let login = &costliest[1];
    assert_eq!(login["workspace"], "login", "{login}");
    assert_eq!(login["outcome"], "merged", "{login}");
    assert_eq!(login["turns"], 1, "{login}");
    assert_eq!(login["refused"], 0, "{login}");
    assert_eq!(login["compactions"], 0, "{login}");
    // Nothing of it is known of what filled its context.
    assert_eq!(login["tool_output_share"], Value::Null, "{login}");
    assert_eq!(login["session"], "s1", "{login}");
    // `main` is no task; the cheapest of `web` are past the ten.
    assert!(
        costliest
            .iter()
            .all(|task| task["workspace"] != Value::Null)
    );
    assert_eq!(costliest[2]["workspace"], "t10", "{stats}");
    assert_eq!(costliest[2]["outcome"], "unknown", "{stats}");
    assert_eq!(costliest[9]["workspace"], "t03", "{stats}");
}

/// A period from the start of time lists the weeks from the first with a turn or a refused call,
/// not the thousands of empty ones before; an empty week between two is kept.
#[test]
fn a_period_from_the_start_lists_the_weeks_from_the_first_turn() {
    let stats = from_the_start(&Clock::now());

    let weeks = stats["weeks"].as_array().unwrap();
    assert_eq!(weeks.len(), 4, "{stats}");
    assert_eq!(worked_weeks(&stats).len(), 2, "{stats}");
    // The week after a week with no turn has nothing to change from.
    assert_eq!(weeks[3]["change"], Value::Null, "{stats}");
}

/// #2082: a turn three weeks back and one this week, over a period from the start of time to the
/// clock.
fn from_the_start(clock: &Clock) -> Value {
    let user = clock.user(User::new());
    write(
        &user,
        &[
            Row {
                at: Some(clock.weeks_back(3)),
                ..spent("app", Some("a"), "s1", "s1", 100)
            },
            Row {
                at: Some(clock.weeks_back(0)),
                ..spent("app", Some("a"), "s1", "s1", 100)
            },
        ],
    );
    user.call(
        "usage.stats",
        json!({"since": 0, "until": clock.until(), "by": "day"}),
    )
    .unwrap()
}

/// #2082: the same turns give the same weeks at the last hour of a week and the first of the
/// next, in UTC and in a zone ahead of it, each named by its Monday in the machine's zone.
#[test]
fn the_weekly_trend_is_the_same_at_the_edges_of_a_week_in_utc_and_ahead_of_it() {
    for zone in ["UTC", "Asia/Tokyo"] {
        for (local, mondays) in [
            (
                "2026-12-20T23:30",
                ["2026-11-23", "2026-11-30", "2026-12-07", "2026-12-14"],
            ),
            (
                "2026-12-21T00:30",
                ["2026-11-30", "2026-12-07", "2026-12-14", "2026-12-21"],
            ),
        ] {
            let stats = from_the_start(&Clock::at(local, zone));

            let weeks: Vec<&str> = stats["weeks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|week| week["week"].as_str().unwrap())
                .collect();
            assert_eq!(weeks, mondays, "{local} in {zone}: {stats}");
            let worked: Vec<Value> = worked_weeks(&stats)
                .iter()
                .map(|week| week["week"].clone())
                .collect();
            assert_eq!(
                worked,
                [json!(mondays[0]), json!(mondays[3])],
                "{local} in {zone}: {stats}"
            );
        }
    }
}

/// #2706: a turn keeps the bot it was for when its agent, and the bot itself, are forgotten; one
/// recorded before the bot was, whose agent was forgotten already, is said not recorded.
#[test]
fn a_forgotten_agent_s_turns_stay_its_bot_s_and_those_of_before_are_not_recorded() {
    let user = User::new();
    write(
        &user,
        &[
            Row {
                bot: Some(("b1", Some("Ada"))),
                ..spent("app", None, "gone", "gone", 300)
            },
            Row {
                bot: Some(("", None)),
                ..spent("app", None, "mine", "mine", 200)
            },
            spent("app", None, "old", "old", 100),
        ],
    );

    let stats = stats(&user, None, "bot");

    assert_eq!(
        parts(&stats["groups"]),
        owned(&[("b1", 300.0), ("", 200.0), ("unknown", 100.0)]),
        "{stats}"
    );
    assert_eq!(stats["groups"][0]["title"], "Ada", "{stats}");
}

/// #2706: the command line names each bot, the turns of none and those not recorded.
#[test]
fn flottille_usage_by_bot_says_how_much_each_bot_used() {
    let user = User::new();
    write(
        &user,
        &[
            Row {
                bot: Some(("b1", Some("Ada"))),
                ..spent("app", None, "s1", "s1", 3000)
            },
            Row {
                bot: Some(("b2", Some("Bo"))),
                ..spent("app", None, "s2", "s2", 4000)
            },
            Row {
                bot: Some(("", None)),
                ..spent("app", None, "s3", "s3", 200)
            },
            spent("app", None, "s4", "s4", 100),
        ],
    );

    let output = user.run(&["usage", "--since", "1d", "--by", "bot"]);

    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = said
        .lines()
        .skip_while(|line| *line != "By bot:")
        .skip(1)
        .map(|line| line.split(" (too short").next().unwrap().trim())
        .collect();
    assert_eq!(
        lines,
        [
            "Bo (b2)  4,000",
            "Ada (b1)  3,000",
            "No bot  200",
            "Not recorded  100"
        ],
        "{said}"
    );
}

/// #2706: the hours are the machine's own, in the order they passed: the one that comes twice as
/// the clocks go back is two hours.
#[test]
fn the_split_by_hour_is_in_local_hours_across_a_change_of_time() {
    let user = User::new().with_env("TZ", "Europe/Paris");
    let at = |utc: &str| {
        let at: jiff::Timestamp = utc.parse().unwrap();
        at.as_millisecond() as u64
    };
    let turn = |utc: &str, input: u64| Row {
        at: Some(at(utc)),
        ..spent("app", None, "s1", "s1", input)
    };
    write(
        &user,
        &[
            turn("2026-10-25T01:30:00Z", 4),
            turn("2026-10-24T23:10:00Z", 1),
            turn("2026-10-25T00:30:00Z", 2),
            turn("2026-10-25T00:50:00Z", 1),
            turn("2026-10-25T02:05:00Z", 5),
        ],
    );

    let stats = user
        .call(
            "usage.stats",
            json!({"since": at("2026-10-24T22:00:00Z"), "until": at("2026-10-25T23:00:00Z"),
                "by": "hour"}),
        )
        .unwrap();

    assert_eq!(
        parts(&stats["groups"]),
        owned(&[
            ("2026-10-25T01:00+02:00", 1.0),
            ("2026-10-25T02:00+02:00", 3.0),
            ("2026-10-25T02:00+01:00", 4.0),
            ("2026-10-25T03:00+01:00", 5.0),
        ]),
        "{stats}"
    );
}

/// #2706: a period under a day is read as any other, beside the one before it, as long.
#[test]
fn a_period_under_a_day_is_said_with_the_period_before() {
    let user = User::new();
    let until = now();
    let ago = |hours: u64, input: u64| Row {
        at: Some(until - hours * HOUR),
        ..spent("app", None, "s1", "s1", input)
    };
    write(&user, &[ago(1, 100), ago(5, 50), ago(8, 30), ago(13, 7)]);

    let stats = user
        .call(
            "usage.stats",
            json!({"since": until - 6 * HOUR, "until": until, "by": "hour"}),
        )
        .unwrap();

    assert_eq!(weighted(&stats["total"]), 150.0, "{stats}");
    assert_eq!(weighted(&stats["before"]["total"]), 30.0, "{stats}");
    assert_eq!(stats["before"]["since"], until - 12 * HOUR, "{stats}");
    assert_eq!(stats["before"]["until"], until - 6 * HOUR, "{stats}");
}

/// #2707: split by project, the turns of none are a part of their own, and the parts add up.
#[test]
fn the_split_by_project_adds_up_to_the_total() {
    let user = User::new();
    write(
        &user,
        &[
            spent("app", Some("w"), "s1", "s1", 300),
            spent("site", None, "s2", "s2", 200),
            spent("", None, "s3", "s3", 7),
        ],
    );

    let stats = stats(&user, None, "project");

    assert_eq!(
        parts(&stats["groups"]),
        owned(&[("", 7.0), ("app", 300.0), ("site", 200.0)]),
        "{stats}"
    );
    assert_eq!(weighted(&stats["total"]), 507.0, "{stats}");
}

/// #2707: the answer says the machine's time zone, which its days are of, and when its first turn
/// was, whatever the period asked: before any, there is none.
#[test]
fn the_answer_says_the_time_zone_and_the_first_turn() {
    let user = User::new().with_env("TZ", "Asia/Tokyo");
    let before = stats(&user, None, "day");
    assert_eq!(before["zone"], "Asia/Tokyo", "{before}");
    assert_eq!(before["first"], Value::Null, "{before}");

    let at = now() - 400 * 24 * HOUR;
    let old = Row {
        at: Some(at),
        ..spent("app", None, "s1", "s1", 5)
    };
    write(&user, &[old, spent("app", None, "s1", "s1", 1)]);

    let after = stats(&user, None, "day");
    assert_eq!(after["first"], at, "{after}");
    assert_eq!(weighted(&after["total"]), 1.0, "{after}");
}

/// #2707: a costly task says whose it was, what its session is called and when it last worked.
#[test]
fn a_costly_task_says_its_session_s_title_its_bot_and_its_last_turn() {
    let user = User::new();
    let at = now() - 3 * HOUR;
    let turn = |session: &'static str, at: u64, input: u64, bot: Option<&'static str>| Row {
        at: Some(at),
        title: Some(if session == "s1" {
            "Draw the map"
        } else {
            "Look"
        }),
        bot: bot.map(|bot| (bot, Some("Ada"))),
        ..spent("app", Some("map"), session, session, input)
    };
    write(
        &user,
        &[
            turn("s1", at, 900, Some("b1")),
            turn("s2", at + HOUR, 100, Some("")),
        ],
    );

    let task = stats(&user, None, "day")["costliest"][0].clone();

    assert_eq!(task["session"], "s1", "{task}");
    assert_eq!(task["title"], "Draw the map", "{task}");
    assert_eq!(task["bot"], "b1", "{task}");
    assert_eq!(task["last"], at + HOUR, "{task}");
}

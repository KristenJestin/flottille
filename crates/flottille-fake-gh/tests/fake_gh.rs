//! The fake `gh` answers as its script says. Its being tested here is also what makes `cargo test`
//! build its binary, which the forge's tests run.

use std::process::Command;

use serde_json::{Value, json};

fn fake(dir: &std::path::Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_flottille-fake-gh"));
    command.env("FLOTTILLE_FAKE_GH_DIR", dir);
    command
}

#[test]
fn auth_status_follows_the_script_and_every_call_is_recorded() {
    let dir = tempfile::tempdir().unwrap();

    let signed_in = fake(dir.path()).args(["auth", "status"]).status().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"signed_in": false}).to_string(),
    )
    .unwrap();
    let signed_out = fake(dir.path()).args(["auth", "status"]).status().unwrap();

    assert!(signed_in.success());
    assert!(!signed_out.success());
    let received = std::fs::read_to_string(dir.path().join("received.jsonl")).unwrap();
    let calls: Vec<Value> = received
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["args"], json!(["auth", "status"]));
}

#[test]
fn an_issue_is_answered_from_the_script_and_one_it_does_not_hold_is_not_found() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"issues": {"acme/api": {"12": {"number": 12, "title": "It fails"}}}}).to_string(),
    )
    .unwrap();

    let found = fake(dir.path())
        .args([
            "issue",
            "view",
            "12",
            "-R",
            "acme/api",
            "--json",
            "number,title",
        ])
        .output()
        .unwrap();
    let missing = fake(dir.path())
        .args([
            "issue",
            "view",
            "13",
            "-R",
            "acme/api",
            "--json",
            "number,title",
        ])
        .status()
        .unwrap();

    assert_eq!(
        serde_json::from_slice::<Value>(&found.stdout).unwrap()["title"],
        "It fails"
    );
    assert_eq!(missing.code(), Some(1));
}

#[test]
fn the_host_comes_from_r_first_then_from_gh_host_as_the_real_gh_takes_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"issues": {
            "acme/api": {"12": {"number": 12, "title": "On GitHub"}},
            "ghe.example.com/acme/api": {"12": {"number": 12, "title": "Elsewhere"}}
        }})
        .to_string(),
    )
    .unwrap();
    let title = |repository: &str| {
        let output = fake(dir.path())
            .env("GH_HOST", "ghe.example.com")
            .args(["issue", "view", "12", "-R", repository, "--json", "title"])
            .output()
            .unwrap();
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["title"].clone()
    };

    assert_eq!(title("acme/api"), "Elsewhere");
    assert_eq!(title("github.com/acme/api"), "On GitHub");
}

#[test]
fn issues_are_listed_by_state_label_assignee_and_words() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"issues": {"acme/api": {
            "1": {"number": 1, "title": "Login fails", "state": "OPEN",
                  "labels": [{"name": "bug"}], "assignees": [{"login": "ana"}]},
            "2": {"number": 2, "title": "Add search", "state": "OPEN", "labels": [], "assignees": []},
            "3": {"number": 3, "title": "Old login bug", "state": "CLOSED",
                  "labels": [{"name": "bug"}], "assignees": []}}}})
        .to_string(),
    )
    .unwrap();
    let list = |extra: &[&str]| -> Value {
        let mut args = vec!["issue", "list", "-R", "acme/api", "--json", "number"];
        args.extend(extra);
        let output = fake(dir.path()).args(args).output().unwrap();
        assert!(output.status.success());
        serde_json::from_slice(&output.stdout).unwrap()
    };

    assert_eq!(list(&[]), json!([{"number": 2}, {"number": 1}]));
    assert_eq!(
        list(&["--state", "all", "--label", "bug"]),
        json!([{"number": 3}, {"number": 1}])
    );
    assert_eq!(list(&["--assignee", "ana"]), json!([{"number": 1}]));
    assert_eq!(
        list(&["--state", "all", "--search", "LOGIN"]),
        json!([{"number": 3}, {"number": 1}])
    );
    assert_eq!(list(&["--limit", "1"]), json!([{"number": 2}]));
}

#[test]
fn issue_and_pull_request_writes_answer_for_what_the_script_holds() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"created_issue": 9,
               "issues": {"acme/api": {"1": {"number": 1, "state": "OPEN"}}},
               "pulls": {"acme/api": {"login": {"number": 4, "state": "OPEN"}}}})
        .to_string(),
    )
    .unwrap();
    let run = |args: &[&str]| fake(dir.path()).args(args).output().unwrap();

    let created = run(&[
        "issue", "create", "-R", "acme/api", "--title", "t", "--body", "b",
    ]);
    assert_eq!(
        String::from_utf8_lossy(&created.stdout).trim(),
        "https://github.com/acme/api/issues/9"
    );
    for verb in ["comment", "edit", "close", "reopen"] {
        assert!(
            run(&["issue", verb, "1", "-R", "acme/api"])
                .status
                .success()
        );
        assert!(
            !run(&["issue", verb, "5", "-R", "acme/api"])
                .status
                .success()
        );
    }
    for verb in ["comment", "edit"] {
        assert!(
            run(&["pr", verb, "4", "-R", "acme/api", "--body", "b"])
                .status
                .success()
        );
        assert!(
            !run(&["pr", verb, "5", "-R", "acme/api", "--body", "b"])
                .status
                .success()
        );
    }
}

#[test]
fn pull_requests_are_listed_by_state_and_branch_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"pulls": {"acme/api": {
            "login": {"number": 4, "state": "OPEN", "title": "Login"},
            "old": {"number": 2, "state": "MERGED", "title": "Old"},
            "search": {"number": 5, "state": "OPEN", "isDraft": true}}}})
        .to_string(),
    )
    .unwrap();
    let list = |extra: &[&str]| -> Value {
        let mut args = vec![
            "pr",
            "list",
            "-R",
            "acme/api",
            "--json",
            "number,headRefName",
        ];
        args.extend(extra);
        let output = fake(dir.path()).args(args).output().unwrap();
        serde_json::from_slice(&output.stdout).unwrap()
    };

    assert_eq!(
        list(&[]),
        json!([{"number": 5, "headRefName": "search"}, {"number": 4, "headRefName": "login"}])
    );
    assert_eq!(
        list(&["--state", "merged"]),
        json!([{"number": 2, "headRefName": "old"}])
    );
    assert_eq!(
        list(&["--state", "all", "--head", "login"]),
        json!([{"number": 4, "headRefName": "login"}])
    );
}

#[test]
fn a_merge_by_a_method_the_repository_forbids_fails_and_repo_view_says_the_allowed_ones() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"pulls": {"acme/app": {"app/login": {"number": 12}}},
            "merge_methods": {"acme/app": ["merge", "rebase"]}})
        .to_string(),
    )
    .unwrap();
    let merge = |method: &str| {
        fake(dir.path())
            .args(["pr", "merge", "12", "-R", "github.com/acme/app", method])
            .output()
            .unwrap()
    };

    let squash = merge("--squash");
    let rebase = merge("--rebase");
    let allowed = fake(dir.path())
        .args([
            "repo",
            "view",
            "github.com/acme/app",
            "--json",
            "mergeCommitAllowed,rebaseMergeAllowed,squashMergeAllowed",
        ])
        .output()
        .unwrap();
    let viewed = fake(dir.path())
        .args([
            "pr",
            "view",
            "12",
            "-R",
            "github.com/acme/app",
            "--json",
            "headRefName",
        ])
        .output()
        .unwrap();

    assert!(!squash.status.success());
    assert!(
        String::from_utf8_lossy(&squash.stderr).contains("not allowed on this repository"),
        "{squash:?}"
    );
    assert!(rebase.status.success(), "{rebase:?}");
    assert!(allowed.status.success(), "{allowed:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&allowed.stdout).unwrap(),
        json!({"mergeCommitAllowed": true, "rebaseMergeAllowed": true,
            "squashMergeAllowed": false})
    );
    // A pull request's branch is the key it is held under.
    let viewed: Value = serde_json::from_slice(&viewed.stdout).unwrap();
    assert_eq!(viewed["headRefName"], "app/login");
}

#[test]
fn a_view_can_lose_the_fields_the_script_omits() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"pulls": {"acme/app": {"app/login": {"number": 12, "title": "Login"}}},
            "view_omits": {"acme/app": ["number"]}})
        .to_string(),
    )
    .unwrap();
    let view = |number: &str| {
        fake(dir.path())
            .args([
                "pr",
                "view",
                number,
                "-R",
                "github.com/acme/app",
                "--json",
                "number",
            ])
            .output()
            .unwrap()
    };

    let viewed = view("12");

    assert!(viewed.status.success(), "{viewed:?}");
    let viewed: Value = serde_json::from_slice(&viewed.stdout).unwrap();
    assert_eq!(viewed["title"], "Login");
    assert!(viewed.get("number").is_none(), "{viewed}");
}

#[test]
fn a_failed_job_s_log_is_printed_from_the_script_and_one_it_does_not_hold_is_not_found() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"logs": {"acme/app": {"456": "test\tRun tests\t2026-01-01T00:00:00.0000000Z boom\n"}}})
            .to_string(),
    )
    .unwrap();
    let view = |job: &str| {
        fake(dir.path())
            .args([
                "run",
                "view",
                "--job",
                job,
                "--log-failed",
                "-R",
                "github.com/acme/app",
            ])
            .output()
            .unwrap()
    };

    let held = view("456");
    let gone = view("457");

    assert!(held.status.success());
    assert_eq!(
        String::from_utf8_lossy(&held.stdout),
        "test\tRun tests\t2026-01-01T00:00:00.0000000Z boom\n"
    );
    assert!(!gone.status.success());
    assert!(String::from_utf8_lossy(&gone.stderr).contains("log not found"));
}

#[test]
fn the_boards_of_an_owner_their_fields_and_an_item_edit_answer_from_the_script() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"projects": {"acme": [{"id": "PVT_a", "number": 3, "title": "Roadmap"}]},
               "project_fields": {"acme/3": [{"id": "F_s", "name": "Status",
                   "options": [{"id": "o1", "name": "Todo"}]}]}})
        .to_string(),
    )
    .unwrap();
    let run = |args: &[&str]| fake(dir.path()).args(args).output().unwrap();
    let json_of = |output: std::process::Output| -> Value {
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    };

    let projects = json_of(run(&[
        "project", "list", "--owner", "acme", "--format", "json",
    ]));
    let fields = json_of(run(&[
        "project",
        "field-list",
        "3",
        "--owner",
        "acme",
        "--format",
        "json",
    ]));
    let unknown = run(&[
        "project",
        "field-list",
        "9",
        "--owner",
        "acme",
        "--format",
        "json",
    ]);
    let edited = run(&[
        "project",
        "item-edit",
        "--id",
        "PVTI_1",
        "--project-id",
        "PVT_a",
        "--field-id",
        "F_s",
        "--single-select-option-id",
        "o1",
    ]);

    assert_eq!(projects["projects"][0]["number"], 3);
    assert_eq!(fields["fields"][0]["options"][0]["name"], "Todo");
    assert!(!unknown.status.success());
    assert!(edited.status.success());
}

#[test]
fn a_missing_project_scope_fails_every_project_call_as_gh_does() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"missing_scope": true,
               "issues": {"acme/api": {"1": {"number": 1, "projectItems": []}}}})
        .to_string(),
    )
    .unwrap();
    let run = |args: &[&str]| fake(dir.path()).args(args).output().unwrap();

    let listed = run(&["project", "list", "--owner", "acme", "--format", "json"]);
    let viewed = run(&[
        "issue",
        "view",
        "1",
        "-R",
        "acme/api",
        "--json",
        "projectItems",
    ]);
    let plain = run(&["issue", "view", "1", "-R", "acme/api", "--json", "title"]);

    for output in [listed, viewed] {
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("missing required scopes"),
            "{output:?}"
        );
    }
    assert!(plain.status.success());
}

#[test]
fn an_issue_closes_for_a_reason_gh_knows_only() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"issues": {"acme/api": {"1": {"number": 1, "state": "OPEN"}}}}).to_string(),
    )
    .unwrap();
    let close = |reason: &str| {
        fake(dir.path())
            .args(["issue", "close", "1", "-R", "acme/api", "--reason", reason])
            .output()
            .unwrap()
            .status
            .success()
    };

    assert!(close("completed"));
    assert!(close("not planned"));
    assert!(!close("done"));
}

#[test]
fn run_fail_makes_the_run_list_alone_fail() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"runs": {"acme/app": []}, "run_fail": {"acme/app": "HTTP 502: Bad Gateway"}})
            .to_string(),
    )
    .unwrap();
    let run = |args: &[&str]| {
        fake(dir.path())
            .args(args)
            .args(["-R", "github.com/acme/app"])
            .output()
            .unwrap()
    };

    let runs = run(&["run", "list"]);
    let pulls = run(&["pr", "list"]);

    assert_eq!(runs.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&runs.stderr).contains("502"));
    assert!(pulls.status.success());
}

#[test]
fn the_events_of_a_pull_request_are_answered_from_the_script_and_filtered_for_jq() {
    let dir = tempfile::tempdir().unwrap();
    let event = |event: &str, login: &str| json!({"event": event, "actor": {"login": login}, "created_at": "2026-01-01T10:00:00Z"});
    std::fs::write(
        dir.path().join("script.json"),
        json!({"events": {"acme/api": {"7": [event("labeled", "alice"), event("merged", "bob")]}}})
            .to_string(),
    )
    .unwrap();
    let asked = |number: &str, jq: bool| {
        let path = format!("repos/acme/api/issues/{number}/events");
        let mut args = vec!["api", &path, "--hostname", "github.com", "--paginate"];
        if jq {
            args.extend(["--jq", "the filter"]);
        }
        let out = fake(dir.path()).args(args).output().unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    };

    assert_eq!(
        serde_json::from_str::<Value>(&asked("7", false))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(asked("7", true), "merged\tbob\t2026-01-01T10:00:00Z\n");
    assert_eq!(asked("8", true), "");
}

#[test]
fn a_pull_request_is_made_ready_and_a_branch_is_found_only_when_the_script_lists_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"pulls": {"acme/api": {"app/x": {"number": 4}}},
            "branches": {"acme/api": ["main"]}, "delete_head_branches": {"acme/api": true}})
        .to_string(),
    )
    .unwrap();
    let run = |args: &[&str]| fake(dir.path()).args(args).output().unwrap();

    assert!(
        run(&["pr", "ready", "4", "-R", "acme/api"])
            .status
            .success()
    );
    assert!(
        !run(&["pr", "ready", "5", "-R", "acme/api"])
            .status
            .success()
    );
    assert!(
        run(&["api", "repos/acme/api/branches/main"])
            .status
            .success()
    );
    let unknown = run(&["api", "repos/acme/api/branches/nowhere"]);
    assert!(!unknown.status.success());
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("404"));
    let repository = run(&["repo", "view", "acme/api", "--json", "deleteBranchOnMerge"]);
    assert_eq!(
        serde_json::from_slice::<Value>(&repository.stdout).unwrap(),
        json!({"deleteBranchOnMerge": true})
    );
}

#[test]
fn step_fail_makes_one_pull_request_write_fail_and_the_others_work() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"pulls": {"acme/api": {"app/x": {"number": 4}}},
            "step_fail": {"acme/api": {"ready": "HTTP 502: Bad Gateway"}}})
        .to_string(),
    )
    .unwrap();
    let run = |args: &[&str]| fake(dir.path()).args(args).output().unwrap();

    let edited = run(&["pr", "edit", "4", "-R", "acme/api", "--title", "T"]);
    let ready = run(&["pr", "ready", "4", "-R", "acme/api"]);

    assert!(edited.status.success());
    assert!(!ready.status.success());
    assert!(String::from_utf8_lossy(&ready.stderr).contains("HTTP 502"));
}

#[test]
fn the_people_of_a_repository_are_the_script_s_and_a_repository_with_none_is_not_found() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"assignees": {"acme/api": [{"login": "jdoe"}, {"login": "broe"}]}}).to_string(),
    )
    .unwrap();
    let run = |args: &[&str]| fake(dir.path()).args(args).output().unwrap();

    let logins = run(&[
        "api",
        "repos/acme/api/assignees",
        "-F",
        "per_page=100",
        "--jq",
        ".[].login",
    ]);
    let json = run(&["api", "repos/acme/api/assignees"]);
    let none = run(&["api", "repos/acme/api/collaborators"]);

    assert_eq!(String::from_utf8_lossy(&logins.stdout), "jdoe\nbroe\n");
    assert_eq!(
        serde_json::from_slice::<Value>(&json.stdout).unwrap(),
        json!([{"login": "jdoe"}, {"login": "broe"}])
    );
    assert!(!none.status.success());
    assert!(String::from_utf8_lossy(&none.stderr).contains("404"));
}

#[test]
fn the_people_of_a_repository_are_given_a_page_at_a_time_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let users: Vec<Value> = (1..=5).map(|n| json!({"login": format!("u{n}")})).collect();
    std::fs::write(
        dir.path().join("script.json"),
        json!({"collaborators": {"acme/api": users}}).to_string(),
    )
    .unwrap();
    let page = |n: &str| {
        let out = fake(dir.path())
            .args([
                "api",
                "repos/acme/api/collaborators",
                "-F",
                "per_page=2",
                "-F",
                n,
                "--jq",
                ".[].login",
            ])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };

    assert_eq!(page("page=1"), "u1\nu2\n");
    assert_eq!(page("page=3"), "u5\n");
    assert_eq!(page("page=4"), "");
}

#[test]
fn a_cut_write_is_done_and_never_answered() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("script.json");
    std::fs::write(
        &script,
        json!({"user": "someone", "issues": {"acme/api": {"1": {"number": 1}}},
            "cut": {"issue create": {"issues": {"acme/api": {"2": {"number": 2,
                "createdAt": "$now"}}}}}})
        .to_string(),
    )
    .unwrap();

    let mut writing = fake(dir.path())
        .args(["issue", "create", "-R", "acme/api", "--title", "It fails"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let held = || {
        let text = std::fs::read_to_string(&script).unwrap();
        serde_json::from_str::<Value>(&text).unwrap()["issues"]["acme/api"].clone()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while held()["2"].is_null() {
        assert!(std::time::Instant::now() < deadline, "never written");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    // Written, with the time of the call, beside what was there; and still not answered.
    assert!(writing.try_wait().unwrap().is_none());
    writing.kill().unwrap();
    assert!(writing.wait_with_output().unwrap().stdout.is_empty());
    assert_eq!(held()["1"]["number"], 1);
    let at = held()["2"]["createdAt"].as_str().unwrap().to_owned();
    assert!(
        at.len() == 20 && at.starts_with("20") && at.ends_with('Z'),
        "{at}"
    );
}

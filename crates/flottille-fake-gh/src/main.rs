//! A scripted `gh` for the tests of Flottille's forge reads and writes (`docs/forges.md`,
//! `docs/commands.md`), so that no test
//! ever calls GitHub nor uses anyone's sign-in. It answers the few commands Flottille runs, from a
//! script, and records every call.
//!
//! # Its folder
//!
//! Everything goes through one folder, named by `FLOTTILLE_FAKE_GH_DIR`:
//!
//! - `script.json`, written by the test (optional: without it, signed in with no pull request);
//!   read again at every call, so that a test changes what the next call answers;
//! - `received.jsonl`, written by the fake: one `{"args": [...], "env": {...}}` per call, `env`
//!   holding the forge variables it was given (`GH_TOKEN`, `GITHUB_TOKEN`, `GH_CONFIG_DIR`,
//!   `GH_HOST`).
//!
//! # The script
//!
//! ```json
//! {"signed_in": true,
//!  "pulls": {"acme/app": {"app/login": {"number": 12, "title": "…", "state": "OPEN", "…": "…"}}},
//!  "fail": {"acme/api": "HTTP 502: Bad Gateway"}}
//! ```
//!
//! `signed_in: false` makes `gh auth status` end with 1, saying it is not logged in; `status_fail`
//! (`"error connecting to api.github.com"`) makes it end with 1 in the shape gh prints for any
//! failure of its API call (`X Failed to log in…`, `- The token in keyring is invalid.`, `- Error:`
//! then that text), as a check that could not reach the service does (#1315); the fake `glab` prints
//! it as `x gitlab.com: API call failed: <text>`. `pulls` gives, by repository and branch,
//! the object `gh pr view --json` answers (`gh pr list --json` answers the fields it asks that the
//! object has); a branch with none has no pull request. `fail` makes every `pr` call on that
//! repository end with 1, saying its text. `issues` gives, by repository and number, the object
//! `gh issue view --json` answers; an issue it does not hold is not found. `fail` makes `issue`
//! calls fail the same way.
//!
//! As the real `gh` does, `-R` names the host first (`github.com/acme/app`) or takes it from
//! `GH_HOST`, else `github.com`. The script's keys are `owner/name` on `github.com`, and
//! `host/owner/name` on any other host.
//!
//! The writes answer as `gh` does when they work: `pr create` prints the new pull request's URL
//! (numbered `created`, 1 by default), `pr merge` and `run rerun` print nothing, and `run list`
//! prints `runs` of the repository (`{"runs": {"acme/app": [{"databaseId": 7, …}]}}`), `[]`
//! without; `api repos/<owner>/<name>/actions/runs?…` answers the same runs as the REST API names
//! them (a conditional request, below). `pr comment` prints the new comment's URL (`…/pull/N#issuecomment-<commented>`, 1 by default), `pr edit`, `pr close` and `pr reopen` the pull request's URL, of one the script holds.
//! With `merge_methods` (`{"acme/app": ["merge", "rebase"]}`), `pr merge` fails for a method
//! (`--squash`, `--merge`, `--rebase`) the repository does not allow, as GitHub refuses it, and
//! `repo view <repository> --json …Allowed` says them (every one without). `pr view` gives a pull
//! request its branch as `headRefName` when the script does not. `view_omits`
//! (`{"acme/app": ["number"]}`) takes those fields out of what `pr view` answers, as a `gh` whose
//! output lost them.
//!
//! `pr list` keeps, as `gh` does, the pull requests of `--state` (`open` by default: `OPEN`,
//! drafts included; `closed`, `merged`, `all`) and of `--head` when given, newest first, at most
//! `--limit`; each with the fields `--json` asks that it has, `headRefName` being its branch.
//!
//! `step_fail` (`{"acme/app": {"ready": "HTTP 502: Bad Gateway"}}`) makes `pr comment`, `edit`,
//! `close`, `reopen` or `ready` of that repository alone fail that way, as a write that ends
//! half way does.
//! `view_fail` (`{"acme/app": {"12": "HTTP 502: Bad Gateway"}}`) makes `pr view` and `issue view`
//! of that number alone fail that way; `list_delay_ms` makes `pr list` wait that long first,
//! `listing_delay_ms` a `pr list` of every branch alone (a round's, not a branch's `--head`),
//! `listing_wait_for` (a path) the same list until that file exists, 20 s at most: a round held
//! for as long as a test wants, whatever the machine's load,
//! `view_stale` (`{"acme/app": {"12": {…}}}`) makes `pr view` and `issue view` of that number answer
//! that object, as a detail that lags behind the lists does; `view_delay_ms` delays `pr view`. `read_delay_ms` makes every `pr` and `issue` call wait that long
//! before it answers or fails, as a network of seconds does. `milestones_delay_ms` does the same for
//! the `api` call that lists the milestones of a repository.
//!
//! A `--search` of `pr list` and `issue list` keeps, for each `updated:>=<time>` it holds, the
//! objects whose `updatedAt` is that time or later (compared as the RFC 3339 texts they are, as
//! GitHub's search reads the qualifier), with `--state all` too; `pr list` reads no other word
//! of it; a `merged:<from>..<to>` or `closed:<from>..<to>` keeps those whose `mergedAt` or `closedAt`
//! is within, both ends included. `api user` prints the script's `user` (`{"login": "someone"}` without), or fails saying
//! `user_fail` when the script has it. `unlisted` (`{"acme/app": [5]}`) keeps those numbers out
//! of `pr list` and `issue list`, while `pr view` and `issue view` still answer them: an issue
//! transferred elsewhere, which GitHub still answers by its old number with its new url.
//!
//! The links and comments of an issue (#365, `docs/tickets.md`, "Links and comments"), through
//! `gh api <path> [--method M] [-F|-f key=value]`: `api repos/<owner>/<name>/issues/<n>` prints
//! `{"number": n, "id": <the issue's id>}` of an issue the script holds (`id` its own, `1000 + n`
//! without), not found otherwise; the writes (`…/issues/<n>/sub_issues` POST and
//! `…/issues/<n>/sub_issue` DELETE with `sub_issue_id`, `…/issues/<n>/dependencies/blocked_by`
//! POST with `issue_id` and `…/blocked_by/<id>` DELETE, `…/issues/comments/<id>` PATCH with
//! `body` and DELETE) end with 0 and print `{}`: the test reads them in the record.
//!
//! A review (#364, `docs/tools.md`, "The forge"): `api repos/<owner>/<name>/pulls/<n>/reviews
//! --method POST --input <file>` answers `{"id": 1}` for a pull request the script holds (not found
//! otherwise, `fail` as for the other calls); the record's `input` holds what the file held, as
//! JSON, since the file is gone when the call ends.
//!
//! The review threads of a pull request (#359): `api graphql`, its queries and mutations described
//! at `graphql`.
//!
//! `commit_pulls` (`{"acme/app": {"<sha>": [{"number": 12, "merged": true, "base": "main"}]}}`)
//! gives the pull requests `api repos/<owner>/<name>/commits/<sha>/pulls` lists: the numbers of the
//! merged ones whose base its `--jq` names, one a line; `commit_logins` (`{"acme/app": {"<sha>": "maya"}}`) the login `…/commits/<sha>` says of its
//! author, an empty answer for another.
//!
//! `events` gives, by repository and number, what `gh api repos/<owner>/<name>/issues/<number>/events`
//! lists (`{"acme/app": {"7": [{"event": "merged", "actor": {"login": "bob"}, "created_at":
//! "2026-01-01T10:00:00Z"}]}}`), `[]` without; with a `--jq`, the `merged` and `closed` ones as
//! tab-separated lines (`event`, login, time), the filter Flottille asks for a closing comment, or,
//! when the filter names `assignee`, the events that say who made a change, one object a line.
//! Each event is GitHub's as documented (`actor.type` is `User` or `Bot`; an `assigned` or `unassigned` one names its
//! `assignee`). `events_fail` (`{"acme/app": "HTTP 403: Resource not accessible"}`) makes the
//! events of that repository fail that way.
//!
//! The people of a repository (#795, `docs/tools.md`, "People"): `assignees` and `collaborators` give,
//! by repository, what `gh api repos/<owner>/<name>/assignees` and `…/collaborators` list
//! (`{"assignees": {"acme/app": [{"login": "jdoe"}]}}`), a page of `-F per_page=N -F page=M` at a time when asked; a repository with none is not found.
//! The name a person set is on the pull requests (`author`, `reviews`, `reviewRequests`,
//! `assignees`: `{"login": "jdoe", "name": "Jane Doe"}`), which `pr list --json` gives.
//!
//! `releases` (`{"acme/app": ["v0.4.5", {"tag": "v0.5.0-beta.1", "prerelease": true}]}`) is what
//! `api repos/<owner>/<name>/releases?per_page=<n>&page=<p>` lists, newest first, a page at a
//! time as the forge pages it (`per_page` at most 100, `page` from 1). A line is `tag`, `draft`
//! and `prerelease` separated by tabs, which is what the `--jq` Flottille gives prints. `contains`
//! (`{"acme/app": {"v0.4.5": ["abc123"]}}`) is the commits each tag holds, which `api
//! repos/<owner>/<name>/compare/<commit>...<tag> --jq .status` says (`ahead`, or `diverged` for a
//! commit the tag does not hold). A pull request's `mergeCommit` is part of the object `pulls`
//! gives.
//!
//! `run_fail` (`{"acme/app": "HTTP 502: Bad Gateway"}`) makes `run list` alone fail that way, the
//! pull request calls still working.
//!
//! `run view --job <id> --log-failed` (or `--log`, the whole log) prints the log `logs` holds for that job of the repository
//! (`{"logs": {"acme/app": {"456": "build\tRun tests\t2026-01-01T00:00:00.0000000Z …\n"}}}`),
//! as `gh` prints a failed job's steps; a job it does not hold is a log `gh` cannot find. A
//! `log_delay_ms` makes it wait that long first, as a slow network does. `run view <id> --json …`
//! prints what `run_views` holds for that run (`{"run_views": {"acme/app": {"77": {"jobs": […],
//! "…": "…"}}}}`), a run it does not hold being not found. `workflow run <workflow>` prints the
//! link of the run it started (numbered `dispatched`, 1 by default), as `gh` does when GitHub gives
//! it, and `run cancel <id>` that the cancel was asked. `run list --branch <b>` keeps the runs whose
//! `headBranch` is that branch (a run with none is kept), and `--workflow <w>` those whose
//! `workflowName` is `w` or whose `path` (the workflow's file, which a test gives) ends with the
//! file `w`, as GitHub takes either.
//!
//! `edit_starts` (`{"acme/app": {"12": [{"__typename": "CheckRun", "name": "build", …}]}}`) adds
//! those checks to the `statusCheckRollup` that `pr view` answers for that pull request once a
//! `pr edit`, `pr ready` or `pr reopen` was received: the checks a change starts (a workflow
//! that runs on it), none for a repository whose workflows ignore it.
//!
//! `view_fail_after_write` (`{"acme/app": "HTTP 502: Bad Gateway"}`) makes `pr view` of that
//! repository fail that way once such a write was received.
//!
//! `branch_fail` (`{"acme/app": {"fix/1404-x": "Get \"https://api.github.com/…\": i/o timeout"}}`)
//! makes the `api repos/<owner>/<name>/branches/<branch>` of that branch alone fail that way, as a
//! network that drops does; a branch the script's `branches` does not list is `Not Found (HTTP
//! 404)`, and the path is percent-decoded as a server does (`%25` is a `%` of the name; a `%`
//! that starts no escape is `Bad Request (HTTP 400)`).
//!
//! `default_branch` (`{"acme/api": "develop"}`) is what `api repos/<owner>/<name> --jq
//! .default_branch` answers; a repository it does not name is `Not Found (HTTP 404)`.
//!
//! `issue list` keeps the issues of `--state` (`open` by default), with a `--label` and an
//! `--assignee` (`labels[].name`, `assignees[].login`) when given and, for `--search`, those whose
//! title or body hold its words (a simplification of GitHub's search; an `in:title,body,comments`
//! qualifier names where they are looked for instead), newest first, at most
//! `--limit`. `issue create` prints the new issue's URL (numbered `created_issue`, 1 by default);
//! `issue comment`, `edit`, `close` and `reopen` need an issue the script holds and print its
//! URL (`issue comment`: the comment's, `…#issuecomment-<commented>`); `issue close --reason` takes `completed` or `not planned` only.
//!
//! The milestones (#758, `docs/tickets.md`, "Milestones"): `milestones` gives, by repository, what
//! `gh api repos/<owner>/<name>/milestones` lists (`{"acme/api": [{"number": 1, "title": "v0.1",
//! "state": "open", "due_on": null, "open_issues": 2, "closed_issues": 1, "html_url": "…"}]}`); the
//! calls that make and change one are described at `milestones`. An issue of the script holds its
//! `milestone` (`{"number": 1, "title": "v0.1"}`) for `issue view --json milestone` and `issue list
//! --milestone`; `issue create` and `edit` refuse a `--milestone` the repository does not list.
//!
//! The boards of GitHub Projects: an issue of the script holds `projectItems` (`gh issue view
//! --json projectItems`: `[{"id": "PVTI_1", "project": {"id": "PVT_a", "title": "Roadmap"},
//! "status": {"optionId": "o1", "name": "Todo"}}]`); `projects` gives, by owner, what `gh project
//! list --owner` lists (`{"acme": [{"id": "PVT_a", "number": 3, "title": "Roadmap"}]}`);
//! `project_fields` gives, by `owner/number`, what `gh project field-list` lists (`{"acme/3":
//! [{"id": "F_s", "name": "Status", "options": [{"id": "o1", "name": "Todo"}]}]}`); `project
//! item-edit` answers nothing. `missing_scope: true` makes every `project` call, and an `issue
//! view` asking `projectItems`, fail as `gh` does without the `project` scope.
//!
//! `scopes` (`["repo", "read:org"]`) is what `auth status` lists as `- Token scopes:` after the
//! token, as gh does for a classic token; without it no such line is printed (a fine-grained
//! token has none to list).
//!
//! The conditional requests and the limit (#2144, `docs/forges.md`, "GitHub's limit"): `api <path>
//! -i` prints the head of the answer, its `Etag` made of what the script holds, before the body;
//! with `-H "If-None-Match: <etag>"` of an answer that did not change, the head alone, and ends
//! with 1, noting the call in `free.jsonl` (GitHub does not count it): as `gh` 2.106 was seen to do,
//! it says `gh: HTTP 304`, but with a `--jq`, which it runs on the empty body, `unexpected end of
//! JSON input`. The head says what is left of REST (`rest_left`, else `rate_left`) and until when. Read
//! so: `pulls?…` and `issues?…` of a repository (30 at most, the last changed first),
//! `commits/<sha>/check-runs` and `…/status` (the `statusCheckRollup` of the pull requests whose
//! `headRefOid` is that commit; as on GitHub, a check that moves changes nothing of `pulls`),
//! `actions/runs/<id>` (`run_views`) and `actions/runs?…` (`runs`). `limited: true` makes every
//! call fail as GitHub refuses past its limit, `limited: "secondary"` as it refuses what comes
//! too fast, but `api rate_limit`, which says `rate_left` (5000 without) of 5000 left, none when
//! limited so, until `rate_reset` (seconds since the epoch); a refusal of a call with `-i` has a
//! head too, with `Retry-After: <retry_after>` when the script says one (as GitHub documents
//! them: no refusal of its was seen).
//!
//! `cut` (`{"issue create": {"issues": {…}}}`) makes a write that is done and never answered: see
//! `cut.rs`, which the fake `bkt` and `acli` share. A pull request and an issue give their
//! `createdAt`, and a comment its `viewerDidAuthor`, when the script does.
//!
//! The sign-in (#1185): `auth status` (signed in as the script's `user`, its token line
//! `status_token`), `auth login` and `auth logout` play the scripted sign-in of `sign_in.rs`,
//! which every fake program shares. Called through a link named `glab`, the fake is GitLab's
//! `glab` for its version and its sign-in alone, its folder `FLOTTILLE_FAKE_GLAB_DIR`.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

mod cut;
mod sign_in;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Called as `glab` (a link named so), it is GitLab's command line, for its sign-in alone, in
    // a folder of its own.
    let called = std::env::args_os()
        .next()
        .and_then(|zero| Path::new(&zero).file_name().map(|name| name.to_owned()));
    let glab_called = called.as_deref() == Some(std::ffi::OsStr::new("glab"));
    let variable = match glab_called {
        true => "FLOTTILLE_FAKE_GLAB_DIR",
        false => "FLOTTILLE_FAKE_GH_DIR",
    };
    let dir = PathBuf::from(std::env::var_os(variable).expect(variable));
    let env: Map<String, Value> = ["GH_TOKEN", "GITHUB_TOKEN", "GH_CONFIG_DIR", "GH_HOST"]
        .iter()
        .filter_map(|name| Some((name.to_string(), Value::from(std::env::var(name).ok()?))))
        .collect();
    let mut record = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("received.jsonl"))
        .expect("the record");
    // One `write` of the whole line: `writeln!` on a `File` writes the JSON piece by piece, and
    // the pieces of two processes appending together would mix (#325).
    // The file `--input` names is gone once the call ends: its content is kept in the record.
    let input = args
        .iter()
        .position(|arg| arg == "--input")
        .and_then(|at| std::fs::read_to_string(args.get(at + 1)?).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let line = format!("{}\n", json!({"args": args, "env": env, "input": input}));
    record.write_all(line.as_bytes()).expect("the record");
    let script: Value = std::fs::read_to_string(dir.join("script.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({}));
    if glab_called {
        std::process::exit(glab(&dir, &script, &args));
    }
    if let Some(code) = limited(&script, &args).or_else(|| conditional(&dir, &script, &args)) {
        std::process::exit(code);
    }
    if let Some(code) = auth(&dir, &script, &args) {
        std::process::exit(code);
    }
    cut::cut(&dir, &script, &args);
    std::process::exit(answer(&script, &args));
}

/// GitHub's limit (`limited`, `rate_left`, `rate_reset`: see the top of this file).
fn limited(script: &Value, args: &[String]) -> Option<i32> {
    if args.starts_with(&["api".to_owned(), "rate_limit".to_owned()]) {
        let left = match script["limited"] == true {
            true => 0,
            false => script["rate_left"].as_u64().unwrap_or(5000),
        };
        let of = json!({"limit": 5000, "remaining": left, "reset": script["rate_reset"].as_u64()
            .unwrap_or(4_000_000_000)});
        println!("{}", json!({"resources": {"core": of, "graphql": of}}));
        return Some(0);
    }
    if args == ["--version"] {
        return None;
    }
    if script["limited"].is_null() || script["limited"] == false {
        return None;
    }
    if args.iter().any(|arg| arg == "-i") {
        let retry = script["retry_after"].as_u64();
        println!(
            "HTTP/2.0 403 Forbidden\n{}{}\r\n{{\"message\":\"refused\"}}",
            rest_head(script),
            retry.map_or(String::new(), |after| format!("Retry-After: {after}\r\n"))
        );
    }
    if script["limited"] == true {
        eprintln!("gh: API rate limit exceeded for user ID 1. (HTTP 403)");
    } else {
        eprintln!("gh: You have exceeded a secondary rate limit. (HTTP 403)");
    }
    Some(1)
}

/// What the head of an answer says of what is left of REST.
fn rest_head(script: &Value) -> String {
    let left = match script["limited"] == true {
        true => 0,
        false => script["rest_left"]
            .as_u64()
            .or(script["rate_left"].as_u64())
            .unwrap_or(5000),
    };
    let reset = script["rate_reset"].as_u64().unwrap_or(4_000_000_000);
    format!(
        "X-Ratelimit-Limit: 5000\r\nX-Ratelimit-Remaining: {left}\r\nX-Ratelimit-Reset: \
         {reset}\r\nX-Ratelimit-Resource: core\r\n"
    )
}

/// `api <path> -i [-H "If-None-Match: <etag>"]` (see the top of this file); none for any other
/// call.
fn conditional(dir: &Path, script: &Value, args: &[String]) -> Option<i32> {
    if args.first()? != "api" || !args.iter().any(|arg| arg == "-i") {
        return None;
    }
    let path = args.get(1)?;
    let route = path.split('?').next().unwrap_or(path);
    let parts: Vec<&str> = route.split('/').collect();
    let ["repos", owner, name, rest @ ..] = &parts[..] else {
        eprintln!("fake gh: api {path} is not a call Flottille makes");
        return Some(2);
    };
    let repository = format!("{owner}/{name}");
    if let Some(failure) = script["fail"][&repository].as_str() {
        eprintln!("{failure}");
        return Some(1);
    }
    let not_found = || {
        println!(
            "HTTP/2.0 404 Not Found\n{}\r\n{{\"message\":\"Not Found\"}}",
            rest_head(script)
        );
        eprintln!("gh: Not Found (HTTP 404)");
        Some(1)
    };
    // The pull requests as the REST API lists them: nothing of their checks.
    let pulls: Vec<Value> = script["pulls"][&repository]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, pull)| pull["number"].is_u64())
        .map(|(branch, pull)| {
            let mut pull = pull.clone();
            pull["headRefName"] = json!(branch);
            for field in ["statusCheckRollup", "mergeable"] {
                pull.as_object_mut().map(|fields| fields.remove(field));
            }
            pull
        })
        .collect();
    let listed = |mut all: Vec<Value>| {
        all.sort_by(|a, b| b["updatedAt"].as_str().cmp(&a["updatedAt"].as_str()));
        let rows: Vec<Value> = all
            .iter()
            .take(30)
            .map(|one| {
                let mut row = json!({"number": one["number"], "updated_at": one["updatedAt"]});
                // What each `--jq` keeps: the branch of a pull request, whether an issue is one.
                match rest {
                    ["pulls"] => row["head"] = one["headRefName"].clone(),
                    _ => row["pull"] = one.get("headRefName").is_some().into(),
                }
                row
            })
            .collect();
        (json!(all), json!(rows))
    };
    let (whole, body) = match rest {
        ["pulls"] => listed(pulls),
        ["issues"] => {
            let issues = script["issues"][&repository].as_object();
            listed(
                issues
                    .into_iter()
                    .flat_map(|all| all.values().cloned())
                    .chain(pulls)
                    .collect(),
            )
        }
        ["commits", sha, which @ ("check-runs" | "status")] => {
            let checks: Vec<&Value> = script["pulls"][&repository]
                .as_object()
                .into_iter()
                .flat_map(|all| all.values())
                .filter(|pull| pull["headRefOid"] == *sha)
                .flat_map(|pull| pull["statusCheckRollup"].as_array().into_iter().flatten())
                .filter(|check| (check["__typename"] == "StatusContext") == (*which == "status"))
                .collect();
            (json!(checks), json!({"total": checks.len()}))
        }
        ["actions", "runs", id] => match script["run_views"][&repository].get(*id) {
            Some(run) => (
                run.clone(),
                json!({"status": run["status"], "conclusion": run["conclusion"]}),
            ),
            None => return not_found(),
        },
        ["actions", "runs"] => {
            let branch = path
                .split(['?', '&'])
                .find_map(|pair| pair.strip_prefix("branch="))
                .and_then(percent_decoded);
            let runs = rest_runs(script, &repository, branch.as_deref());
            (json!(runs), json!({"workflow_runs": runs}))
        }
        _ => {
            eprintln!("fake gh: api {path} is not a call Flottille makes");
            return Some(2);
        }
    };
    let mut hash = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&whole.to_string(), &mut hash);
    let etag = format!("\"{:x}\"", std::hash::Hasher::finish(&hash));
    if args
        .iter()
        .any(|arg| *arg == format!("If-None-Match: {etag}"))
    {
        let mut free = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("free.jsonl"))
            .expect("the free calls");
        free.write_all(format!("{}\n", json!({"args": args})).as_bytes())
            .expect("the free calls");
        print!(
            "HTTP/2.0 304 Not Modified\nEtag: {etag}\r\n{}\r\n",
            rest_head(script)
        );
        match args.iter().any(|arg| arg == "--jq") {
            true => eprintln!("unexpected end of JSON input"),
            false => eprintln!("gh: HTTP 304"),
        }
        return Some(1);
    }
    println!(
        "HTTP/2.0 200 OK\nEtag: {etag}\r\n{}\r\n{body}",
        rest_head(script)
    );
    Some(0)
}

/// The script's `runs` of the repository as the REST API names them, kept to `branch`; a run's
/// `headRepository` (`owner/name`) is the repository itself unless the script names another (a
/// fork).
fn rest_runs(script: &Value, repository: &str, branch: Option<&str>) -> Vec<Value> {
    script["runs"][repository]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|run| {
            branch.is_none_or(|branch| run["headBranch"].as_str().is_none_or(|on| on == branch))
        })
        .map(|run| {
            let head = run["headRepository"].as_str().unwrap_or(repository);
            json!({"id": run["databaseId"], "name": run["workflowName"],
                "display_title": run["displayTitle"], "path": run["path"],
                "status": run["status"],
                "conclusion": run["conclusion"].as_str().filter(|c| !c.is_empty()),
                "event": run["event"], "head_branch": run["headBranch"],
                "html_url": run["url"],
                "head_repository": {"full_name": head},
                "repository": {"full_name": repository}})
        })
        .collect()
}

/// The login of the account the fake is signed in as: the script's `user`, else `someone`.
fn login_name(script: &Value) -> String {
    script["user"]["login"]
        .as_str()
        .unwrap_or("someone")
        .to_owned()
}

/// `gh auth status`, `login` and `logout`, as `gh` 2.60 prints them (`internal/authflow/flow.go`
/// for the sign-in: a terminal-less `--web` prints the code and the address, and waits); none for
/// any other command. `status_token` is the masked token line `gh auth status` prints, which
/// Flottille must never keep.
fn auth(dir: &Path, script: &Value, args: &[String]) -> Option<i32> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let code = match words.as_slice() {
        ["auth", "status", ..] => {
            wait(script);
            // `status_fail` is the cause of a failed check; gh prints every failure of its API call
            // but a timeout in the shape of a bad token (cli/cli, `auth/status/status.go`), the
            // cause last, whether it is a refused connection, a 502 or a 401.
            if let Some(why) = script["status_fail"].as_str() {
                eprintln!(
                    "github.com\n  X Failed to log in to github.com account {} (keyring)\n  - \
                     Active account: true\n  - The token in keyring is invalid.\n  - Error: {why}",
                    login_name(script)
                );
                return Some(1);
            }
            if !sign_in::signed_in(dir, script) {
                eprintln!(
                    "You are not logged into any GitHub hosts. To log in, run: gh auth login"
                );
                return Some(1);
            }
            let token = script["status_token"]
                .as_str()
                .unwrap_or("gho_************************************");
            eprintln!(
                "github.com\n  ✓ Logged in to github.com account {} (keyring)\n  - Active account: \
                 true\n  - Git operations protocol: https\n  - Token: {token}",
                login_name(script)
            );
            // As gh lists a classic token's scopes; a token that has none to list (a fine-grained
            // one) prints no line.
            if let Some(scopes) = script["scopes"].as_array() {
                let scopes: Vec<String> = scopes
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|scope| format!("'{scope}'"))
                    .collect();
                eprintln!("  - Token scopes: {}", scopes.join(", "));
            }
            0
        }
        ["auth", "login", ..] => sign_in::login(dir, script, args, |address, code| {
            // `sign_in.wording`: what each version of gh prints (observed: 2.104.0 without a
            // clipboard utility; the parentheses are the wording the issue of #1248 reports).
            match script["sign_in"]["wording"].as_str() {
                Some("older") => eprintln!("! First copy your one-time code: {code}"),
                Some("no clipboard") => {
                    eprintln!("\n! Failed to copy one-time code to clipboard");
                    eprintln!(
                        "  No clipboard utilities available. Please install xsel, xclip, \
                         wl-clipboard or Termux:API add-on for termux-clipboard-get/set."
                    );
                    eprintln!("! First copy your one-time code: {code}");
                }
                // A program that shows no code the dialog could read.
                Some("no code") => eprintln!("\n! One-time code copied to clipboard"),
                _ => eprintln!("\n! One-time code ({code}) copied to clipboard"),
            }
            eprintln!("Open this URL to continue in your web browser: {address}");
        }),
        ["auth", "logout", ..] => {
            let code = sign_in::logout(dir, args);
            eprintln!("✓ Logged out of github.com account {}", login_name(script));
            code
        }
        _ => return None,
    };
    if code == 0 && words.get(1) == Some(&"login") {
        eprintln!(
            "✓ Authentication complete.\n✓ Logged in as {}",
            login_name(script)
        );
    }
    Some(code)
}

/// The fake as `glab`: its version, and its sign-in as glab's device flow prints it
/// (`internal/oauth2/device.go`: the code, then the address, on its error output).
fn glab(dir: &Path, script: &Value, args: &[String]) -> i32 {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["--version"] => {
            println!("glab 1.53.0 (2026-01-01)");
            0
        }
        ["auth", "status", ..] => {
            // As glab prints a check whose API call failed: a lowercase `x`, the host, the cause.
            if let Some(why) = script["status_fail"].as_str() {
                eprintln!("gitlab.com\n  x gitlab.com: API call failed: {why}");
                return 1;
            }
            if sign_in::signed_in(dir, script) {
                eprintln!("gitlab.com\n  ✓ Logged in to gitlab.com as someone");
                0
            } else {
                eprintln!("gitlab.com\n  x gitlab.com: API call failed: 401 Unauthorized");
                1
            }
        }
        ["auth", "login", ..] => sign_in::login(dir, script, args, |address, code| {
            eprintln!("\nFirst copy your one-time code: {code}");
            eprintln!("Then open this URL on any device to authorize: {address}\n");
            eprintln!("Waiting for authorization...");
        }),
        ["auth", "logout", ..] => sign_in::logout(dir, args),
        _ => {
            eprintln!("fake glab: unknown command {words:?}");
            2
        }
    }
}

/// Whether a `pr edit`, `pr ready` or `pr reopen` was received.
fn written_yet() -> bool {
    std::env::var_os("FLOTTILLE_FAKE_GH_DIR")
        .and_then(|dir| std::fs::read_to_string(PathBuf::from(dir).join("received.jsonl")).ok())
        .is_some_and(|record| {
            record
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .any(|call| {
                    call["args"][0] == "pr"
                        && matches!(call["args"][1].as_str(), Some("edit" | "ready" | "reopen"))
                })
        })
}

/// The fields `--json` asks of each object that it has (`number` when none is asked), and
/// `headRefName`, the branch a pull request is keyed by, when it is asked and not given.
fn fields_of(objects: &[&Value], fields: Option<&str>, branches: Option<&[&str]>) -> Vec<Value> {
    let fields = fields.unwrap_or("number");
    objects
        .iter()
        .enumerate()
        .map(|(at, object)| {
            let mut asked: Map<String, Value> = fields
                .split(',')
                .filter(|field| !object[field].is_null())
                .map(|field| (field.to_owned(), object[field].clone()))
                .collect();
            if let Some(branch) = branches.map(|branches| branches[at])
                && fields.split(',').any(|field| field == "headRefName")
            {
                asked
                    .entry("headRefName")
                    .or_insert_with(|| Value::from(branch));
            }
            Value::from(asked)
        })
        .collect()
}

/// Whether the script keeps `object` out of the lists of `repository`.
fn unlisted(script: &Value, repository: &str, object: &Value) -> bool {
    script["unlisted"][repository]
        .as_array()
        .is_some_and(|numbers| numbers.contains(&object["number"]))
}

/// Whether `object` was updated at or after every `updated:>=` of a search.
fn updated_since(object: &Value, search: Option<&str>) -> bool {
    search
        .into_iter()
        .flat_map(str::split_whitespace)
        .all(|word| {
            let within = |key: &str, range: &str| {
                let (from, to) = range.split_once("..").unwrap_or((range, range));
                object[key]
                    .as_str()
                    .is_some_and(|at| (from..=to).contains(&at))
            };
            if let Some(range) = word.strip_prefix("merged:") {
                return within("mergedAt", range);
            }
            if let Some(range) = word.strip_prefix("closed:") {
                return within("closedAt", range);
            }
            word.strip_prefix("updated:>=")
                .is_none_or(|since| object["updatedAt"].as_str().is_some_and(|at| at >= since))
        })
}

/// A script's `delay_ms` makes the sign-in check slow, as a program that hangs on the network.
fn wait(script: &Value) {
    if let Some(ms) = script["delay_ms"].as_u64() {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

/// The milestones of a repository (#758): `api repos/<owner>/<name>/milestones?state=<s>` prints
/// the script's, those of the state asked (`all` keeps every one); `--method POST` makes one,
/// numbered after the last and open, as GitHub does, and refuses a title the repository has;
/// `milestones/<n> --method PATCH` changes one the script holds and prints it. Each `-f key=value`
/// is a field of what is made or changed; the test reads them in the record.
fn milestones(script: &Value, path: &str, rest: &[&str]) -> i32 {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let parts: Vec<&str> = path.split('/').collect();
    let (owner, name) = match parts[..] {
        ["repos", owner, name, "milestones", ..] => (owner, name),
        _ => {
            eprintln!("fake gh: api {path} is not a call Flottille makes");
            return 2;
        }
    };
    let repository = format!("{owner}/{name}");
    if let Some(ms) = script["milestones_delay_ms"].as_u64() {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
    if let Some(failure) = script["fail"][&repository].as_str() {
        eprintln!("{failure}");
        return 1;
    }
    let held: Vec<Value> = script["milestones"][&repository]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut fields = Map::new();
    for pair in rest.windows(2).filter(|pair| pair[0] == "-f") {
        let (key, value) = pair[1].split_once('=').unwrap_or_default();
        fields.insert(key.to_owned(), Value::from(value));
    }
    let method = rest
        .windows(2)
        .find(|pair| pair[0] == "--method")
        .map_or("GET", |pair| pair[1]);
    match (method, parts.get(4)) {
        ("GET", None) => {
            let state = query
                .split('&')
                .find_map(|pair| pair.strip_prefix("state="))
                .unwrap_or("open");
            let kept: Vec<&Value> = held
                .iter()
                .filter(|m| state == "all" || m["state"] == state)
                .collect();
            println!("{}", json!(kept));
            0
        }
        ("POST", None) => {
            let title = fields.get("title").and_then(Value::as_str).unwrap_or("");
            if held.iter().any(|m| m["title"] == title) {
                eprintln!(
                    "gh: Validation Failed: {{\"resource\":\"Milestone\",\"code\":\"already_exists\",\
                     \"field\":\"title\"}} (HTTP 422)"
                );
                return 1;
            }
            let number = held.iter().filter_map(|m| m["number"].as_u64()).max();
            let number = number.unwrap_or(0) + 1;
            println!(
                "{}",
                json!({"number": number, "title": title, "state": "open",
                    "description": fields.get("description"), "due_on": fields.get("due_on"),
                    "open_issues": 0, "closed_issues": 0,
                    "html_url": format!("https://github.com/{repository}/milestone/{number}")})
            );
            0
        }
        ("PATCH", Some(number)) => match held.iter().find(|m| {
            number
                .parse::<u64>()
                .is_ok_and(|n| m["number"].as_u64() == Some(n))
        }) {
            Some(milestone) => {
                let mut changed = milestone.clone();
                for (key, value) in &fields {
                    changed[key] = value.clone();
                }
                println!("{changed}");
                0
            }
            None => {
                eprintln!("gh: Not Found (HTTP 404)");
                1
            }
        },
        _ => {
            eprintln!("fake gh: api {path} {method} is not a call Flottille makes");
            2
        }
    }
}

/// The review threads of a pull request (#359, `docs/forges.md`, "Review threads"), through `gh
/// api graphql -f query=… [-f|-F key=value]…`, as GitHub's GraphQL API answers them: a query of
/// `reviewThreads` (`owner`, `name`, `number`) prints the script's `threads` of that pull request
/// (`{"threads": {"acme/app": {"12": [{"id": "PRRT_1", "isResolved": false, "isOutdated": false,
/// "path": "src/login.rs", "line": 14, "startLine": null, "originalLine": 14,
/// "originalStartLine": null, "diffSide": "RIGHT", "comments": {"nodes": [{"author": {"login":
/// "alice"}, "body": "…", "createdAt": "…", "url": "…#discussion_r1"}]}}]}}}`), none for a pull
/// request of `pulls` without, and fails as GitHub does for one it holds neither of; only the first
/// 100 of them, as GraphQL pages, with the whole `totalCount`. A query of `node(id: $thread)`
/// prints that thread with its `pullRequest {number repository {nameWithOwner}}`, wherever it is.
/// `addPullRequestReviewThreadReply` (`thread`, `body`) prints the new comment's link
/// (`…/pull/<n>#discussion_r<replied>`, 1 by default), `resolveReviewThread` and
/// `unresolveReviewThread` (`thread`) the thread with its new state; a thread id the script holds
/// nowhere is a node GitHub cannot resolve. `fail` makes them fail as the other calls.
fn graphql(script: &Value, words: &[&str]) -> i32 {
    let mut fields = Map::new();
    for pair in words
        .windows(2)
        .filter(|pair| matches!(pair[0], "-f" | "-F"))
    {
        if let Some((key, value)) = pair[1].split_once('=') {
            fields.insert(key.to_owned(), Value::from(value));
        }
    }
    let field = |key: &str| fields.get(key).and_then(Value::as_str).unwrap_or_default();
    let query = field("query");
    // Every thread of the script, with the repository and the pull request it is on.
    let all: Vec<(String, String, Value)> = script["threads"]
        .as_object()
        .into_iter()
        .flatten()
        .flat_map(|(repository, pulls)| {
            pulls
                .as_object()
                .into_iter()
                .flatten()
                .flat_map(move |(number, threads)| {
                    threads
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(move |t| (repository.clone(), number.clone(), t.clone()))
                })
        })
        .collect();
    if query.contains("reviewThreads") {
        let repository = format!("{}/{}", field("owner"), field("name"));
        if let Some(failure) = script["fail"][&repository].as_str() {
            eprintln!("{failure}");
            return 1;
        }
        let number = field("number");
        let held = script["pulls"][&repository]
            .as_object()
            .into_iter()
            .flat_map(|branches| branches.values())
            .any(|pull| number.parse().ok() == pull["number"].as_u64());
        let threads = &script["threads"][&repository][number];
        if !held && threads.is_null() {
            eprintln!(
                "GraphQL: Could not resolve to a PullRequest with the number of {number}. \
                 (repository.pullRequest)"
            );
            return 1;
        }
        // `reviewThreads(first: 100)`: GraphQL's page is 100 at most, the count is the whole.
        let all = threads.as_array().cloned().unwrap_or_default();
        let nodes: Vec<Value> = all.iter().take(100).cloned().collect();
        println!(
            "{}",
            json!({"data": {"repository": {"pullRequest": {"reviewThreads":
                {"totalCount": all.len(), "nodes": nodes}}}}})
        );
        return 0;
    }
    // `node(id: $thread)`: one thread by its id, with the pull request it is on, whatever the page.
    if query.contains("node(id") {
        let id = field("thread");
        let Some((repository, number, thread)) = all.iter().find(|(_, _, t)| t["id"] == id) else {
            eprintln!("GraphQL: Could not resolve to a node with the global id of '{id}'. (node)");
            return 1;
        };
        let mut node = thread.clone();
        node["pullRequest"] = json!({"number": number.parse::<u64>().ok(),
            "repository": {"nameWithOwner": repository}});
        println!("{}", json!({"data": {"node": node}}));
        return 0;
    }
    let mutation = [
        "addPullRequestReviewThreadReply",
        "unresolveReviewThread",
        "resolveReviewThread",
    ]
    .into_iter()
    .find(|name| query.contains(name));
    let Some(mutation) = mutation else {
        eprintln!("fake gh: a GraphQL query Flottille does not make: {query}");
        return 2;
    };
    let id = field("thread");
    let Some((repository, number, thread)) = all.iter().find(|(_, _, t)| t["id"] == id) else {
        eprintln!(
            "GraphQL: Could not resolve to a node with the global id of '{id}'. ({mutation})"
        );
        return 1;
    };
    if let Some(failure) = script["fail"][repository].as_str() {
        eprintln!("{failure}");
        return 1;
    }
    let answer = match mutation {
        "addPullRequestReviewThreadReply" => {
            if field("body").trim().is_empty() {
                eprintln!("GraphQL: Body can't be blank ({mutation})");
                return 1;
            }
            let url = format!(
                "https://github.com/{repository}/pull/{number}#discussion_r{}",
                script["replied"].as_u64().unwrap_or(1)
            );
            json!({"comment": {"url": url}})
        }
        _ => json!({"thread": {"id": thread["id"],
            "isResolved": mutation == "resolveReviewThread"}}),
    };
    println!("{}", json!({"data": {mutation: answer}}));
    0
}

/// What `gh` prints for `args`, and its exit code.
fn answer(script: &Value, args: &[String]) -> i32 {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    if words == ["--version"] {
        println!("gh version 2.60.0 (2026-01-01)\nhttps://github.com/cli/cli/releases/tag/v2.60.0");
        return 0;
    }
    let option = |name: &str| {
        words
            .iter()
            .position(|word| *word == name)
            .and_then(|at| words.get(at + 1).copied())
    };
    // The repository as the script names it: its host first unless it is `github.com`.
    let repository = option("-R").map(|asked| match asked.split('/').collect::<Vec<_>>()[..] {
        ["github.com", owner, name] => format!("{owner}/{name}"),
        [_, _, _] => asked.to_owned(),
        _ => match std::env::var("GH_HOST") {
            Ok(host) if !host.is_empty() && host != "github.com" => format!("{host}/{asked}"),
            _ => asked.to_owned(),
        },
    });
    let repository = repository.as_deref();
    if let (Some("pr" | "issue"), Some(ms)) =
        (words.first().copied(), script["read_delay_ms"].as_u64())
    {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
    let asks_boards = words.starts_with(&["issue", "view"])
        && option("--json").is_some_and(|fields| fields.contains("projectItems"));
    if script["missing_scope"] == true && (words.first() == Some(&"project") || asks_boards) {
        eprintln!(
            "error: your authentication token is missing required scopes [read:project]\n\
             To request it, run:  gh auth refresh -s read:project"
        );
        return 1;
    }
    match words.as_slice() {
        ["project", "list", ..] => {
            let projects = &script["projects"][option("--owner").unwrap_or_default()];
            let projects = projects.as_array().cloned().unwrap_or_default();
            println!(
                "{}",
                json!({"projects": projects, "totalCount": projects.len()})
            );
            0
        }
        ["project", "field-list", number, ..] => {
            let key = format!("{}/{number}", option("--owner").unwrap_or_default());
            match script["project_fields"][&key].as_array() {
                Some(fields) => {
                    println!("{}", json!({"fields": fields, "totalCount": fields.len()}));
                    0
                }
                None => {
                    eprintln!(
                        "GraphQL: Could not resolve to a ProjectV2 with the number {number}."
                    );
                    1
                }
            }
        }
        ["project", "item-edit", ..] => {
            let flags = [
                "--id",
                "--project-id",
                "--field-id",
                "--single-select-option-id",
            ];
            if flags.iter().any(|flag| option(flag).is_none()) {
                eprintln!("fake gh: item-edit needs --id, --project-id, --field-id and an option");
                return 2;
            }
            0
        }
        ["api", path, rest @ ..]
            if path.starts_with("repos/")
                && path
                    .split('?')
                    .next()
                    .is_some_and(|p| p.ends_with("/releases")) =>
        {
            // The releases of a repository, newest first, one page of them (`releases`: see the
            // top of this file), each as `tag<TAB>draft<TAB>prerelease`.
            let _ = rest;
            let (route, query) = path.split_once('?').unwrap_or((path, ""));
            let parts: Vec<&str> = route.split('/').collect();
            let [_, owner, name, "releases"] = parts[..] else {
                eprintln!("fake gh: api {path} is not a call Flottille makes");
                return 2;
            };
            let Some(releases) = script["releases"][format!("{owner}/{name}")].as_array() else {
                eprintln!("gh: Not Found (HTTP 404)");
                return 1;
            };
            let number = |key: &str, default: usize| {
                query
                    .split('&')
                    .find_map(|pair| pair.strip_prefix(&format!("{key}=")))
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(default)
            };
            let per_page = number("per_page", 30).clamp(1, 100);
            let page = number("page", 1).max(1);
            for release in releases.iter().skip((page - 1) * per_page).take(per_page) {
                let (tag, draft, prerelease) = match release {
                    Value::String(tag) => (tag.as_str(), false, false),
                    object => (
                        object["tag"].as_str().unwrap_or_default(),
                        object["draft"].as_bool().unwrap_or(false),
                        object["prerelease"].as_bool().unwrap_or(false),
                    ),
                };
                println!("{tag}\t{draft}\t{prerelease}");
            }
            0
        }
        ["api", path, ..] if path.starts_with("repos/") && path.contains("/compare/") => {
            // `repos/<owner>/<name>/compare/<commit>...<tag>`: the `--jq .status` of the tag
            // against the commit, `ahead` when the script's `contains` says the tag holds the
            // commit, `diverged` when it does not.
            let parts: Vec<&str> = path.split('/').collect();
            let [_, owner, name, "compare", range] = parts[..] else {
                eprintln!("fake gh: api {path} is not a call Flottille makes");
                return 2;
            };
            let Some((commit, tag)) = range.split_once("...") else {
                eprintln!("fake gh: api {path} is not a call Flottille makes");
                return 2;
            };
            let held = script["contains"][format!("{owner}/{name}")][tag]
                .as_array()
                .is_some_and(|commits| commits.iter().any(|held| held == commit));
            println!("{}", if held { "ahead" } else { "diverged" });
            0
        }
        ["api", "graphql", ..] => graphql(script, &words),
        ["api", path, rest @ ..] if path.starts_with("repos/") && path.ends_with("/reviews") => {
            let parts: Vec<&str> = path.split('/').collect();
            let [_, owner, name, "pulls", number, "reviews"] = parts[..] else {
                eprintln!("fake gh: api {path} is not a call Flottille makes");
                return 2;
            };
            let repository = format!("{owner}/{name}");
            if rest.windows(2).all(|pair| pair != ["--method", "POST"])
                || !rest.contains(&"--input")
            {
                eprintln!("fake gh: a review is posted with --method POST --input");
                return 2;
            }
            let held = script["pulls"][&repository]
                .as_object()
                .into_iter()
                .flat_map(|branches| branches.values())
                .any(|pull| number.parse().ok() == pull["number"].as_u64());
            if !held {
                eprintln!("gh: Not Found (HTTP 404)");
                return 1;
            }
            if let Some(failure) = script["fail"][&repository].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            println!("{}", json!({"id": 1, "state": "COMMENTED"}));
            0
        }
        ["api", path, rest @ ..] if path.starts_with("repos/") && path.contains("/milestones") => {
            milestones(script, path, rest)
        }
        ["api", path, rest @ ..]
            if path.starts_with("repos/")
                && (path.contains("/comments/")
                    || path.contains("/sub_issue")
                    || path.contains("/dependencies/")) =>
        {
            let allowed = ["--method", "-F", "-f"];
            if rest.first().is_none_or(|flag| !allowed.contains(flag)) {
                eprintln!("fake gh: api {path} is not a call Flottille makes");
                return 2;
            }
            println!("{{}}");
            0
        }
        ["api", path]
            if path.starts_with("repos/")
                && path.contains("/issues/")
                && path.matches('/').count() == 4 =>
        {
            let parts: Vec<&str> = path.split('/').collect();
            let [_, owner, name, "issues", number] = parts[..] else {
                eprintln!("fake gh: api {path} is not a call Flottille makes");
                return 2;
            };
            match script["issues"][format!("{owner}/{name}")].get(number) {
                Some(issue) => {
                    let id = issue["id"]
                        .as_u64()
                        .unwrap_or(1000 + number.parse().unwrap_or(0));
                    println!(
                        "{}",
                        json!({"number": number.parse::<u64>().unwrap_or(0), "id": id})
                    );
                    0
                }
                None => {
                    eprintln!("gh: Not Found (HTTP 404)");
                    1
                }
            }
        }
        ["api", path, ..] if path.starts_with("repos/") && path.contains("/commits/") => {
            // The pull requests a commit came with, or the login of its author, as the `--jq` of
            // each prints them.
            let (repository, commit) = path["repos/".len()..]
                .split_once("/commits/")
                .unwrap_or_default();
            if let Some(failure) = script["fail"][repository].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            match commit.strip_suffix("/pulls") {
                Some(sha) => {
                    let pulls = script["commit_pulls"][repository][sha].as_array();
                    let jq = words
                        .iter()
                        .position(|w| *w == "--jq")
                        .and_then(|at| words.get(at + 1))
                        .copied()
                        .unwrap_or_default();
                    for pull in pulls.into_iter().flatten() {
                        // The filter Flottille gives keeps those merged into one base.
                        let base = format!(".base.ref == {}", pull["base"]);
                        if pull["merged"] == true && jq.contains(&base) {
                            println!("{}", pull["number"]);
                        }
                    }
                }
                None => println!(
                    "{}",
                    script["commit_logins"][repository][commit]
                        .as_str()
                        .unwrap_or_default()
                ),
            }
            0
        }
        ["api", path, ..] if path.starts_with("repos/") && path.contains("/issues/") => {
            // `repos/<owner>/<name>/issues/<number>/events`, the events of an issue or pull
            // request, oldest first.
            let parts: Vec<&str> = path.split('?').next().unwrap_or(path).split('/').collect();
            let [_, owner, name, _, number, "events"] = parts[..] else {
                eprintln!("fake gh: api {path} is not a call Flottille makes");
                return 2;
            };
            let key = format!("{owner}/{name}");
            if let Some(failure) = script["events_fail"][&key].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            let events = script["events"][&key][number].clone();
            let events = if events.is_null() { json!([]) } else { events };
            // The two `--jq` Flottille gives, which the fake does not run. The one that names
            // `assignee` keeps what says who made a change (`who`): each such event, as one
            // object a line, with the fields it keeps.
            let jq = words
                .iter()
                .position(|w| *w == "--jq")
                .and_then(|at| words.get(at + 1))
                .copied();
            if jq.is_some_and(|jq| jq.contains("assignee")) {
                let kept = [
                    "closed",
                    "reopened",
                    "merged",
                    "assigned",
                    "unassigned",
                    "ready_for_review",
                    "convert_to_draft",
                ];
                for event in events.as_array().into_iter().flatten() {
                    if event["event"].as_str().is_some_and(|e| kept.contains(&e)) {
                        println!(
                            "{}",
                            json!({
                                "event": event["event"],
                                "created_at": event["created_at"],
                                "actor": {"login": event["actor"]["login"],
                                          "type": event["actor"]["type"]},
                                "assignee": {"login": event["assignee"]["login"]}
                            })
                        );
                    }
                }
            // The other: the `merged` and `closed` events as `event`, the actor's login and the
            // time, tab-separated.
            } else if jq.is_some() {
                for event in events.as_array().into_iter().flatten() {
                    if matches!(event["event"].as_str(), Some("merged" | "closed")) {
                        println!(
                            "{}\t{}\t{}",
                            event["event"].as_str().unwrap_or_default(),
                            event["actor"]["login"].as_str().unwrap_or_default(),
                            event["created_at"].as_str().unwrap_or_default()
                        );
                    }
                }
            } else {
                println!("{events}");
            }
            0
        }
        ["api", path, ..]
            if path.starts_with("repos/")
                && (path.ends_with("/assignees") || path.ends_with("/collaborators")) =>
        {
            // The people of a repository (#795), as `gh api repos/<owner>/<name>/assignees` or
            // `…/collaborators` lists them: the script's `assignees` or `collaborators`, by
            // repository, each a user; a repository with none listed is not found, as one whose
            // listing the user may not read is. With the `--jq .[].login` Flottille gives, the
            // logins one per line.
            let parts: Vec<&str> = path.split('/').collect();
            let [_, owner, name, source] = parts[..] else {
                eprintln!("fake gh: api {path} is not a call Flottille makes");
                return 2;
            };
            let Some(users) = script[source][format!("{owner}/{name}")].as_array() else {
                eprintln!("gh: Not Found (HTTP 404)");
                return 1;
            };
            // `-F per_page=N -F page=M`: the page of `users` a real server gives, 1-based.
            let field = |key: &str| {
                words
                    .iter()
                    .find_map(|w| w.strip_prefix(&format!("{key}=")))
                    .and_then(|n| n.parse::<usize>().ok())
            };
            let users: Vec<Value> = match field("per_page") {
                Some(size) => {
                    let from = (field("page").unwrap_or(1).max(1) - 1) * size;
                    users.iter().skip(from).take(size).cloned().collect()
                }
                None => users.clone(),
            };
            if words.contains(&"--jq") {
                for user in &users {
                    println!("{}", user["login"].as_str().unwrap_or_default());
                }
            } else {
                println!("{}", Value::from(users));
            }
            0
        }
        ["api", path, .., "--jq", ".default_branch"] if path.starts_with("repos/") => {
            let Some(branch) = script["default_branch"][&path["repos/".len()..]].as_str() else {
                eprintln!("gh: Not Found (HTTP 404)");
                return 1;
            };
            println!("{branch}");
            0
        }
        ["api", path, ..] if path.starts_with("repos/") && path.contains("/branches/") => {
            // `repos/<owner>/<name>/branches/<branch>`: a branch the script lists, else any when
            // it lists none.
            let (repository, branch) = path["repos/".len()..]
                .split_once("/branches/")
                .unwrap_or_default();
            // A server decodes the path (`%25` is a `%` of the branch's name) and answers a bad
            // escape with a 400.
            let Some(branch) = percent_decoded(branch) else {
                eprintln!("gh: Bad Request (HTTP 400)");
                return 1;
            };
            if let Some(failure) = script["branch_fail"][repository][&branch].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            let known = match script["branches"][repository].as_array() {
                Some(branches) => branches.iter().any(|b| *b == branch),
                None => true,
            };
            if !known {
                eprintln!("gh: Not Found (HTTP 404)");
                return 1;
            }
            println!("{branch}");
            0
        }
        ["api", "user", ..] => {
            if let Some(failure) = script["user_fail"].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            match &script["user"] {
                Value::Null => println!("{}", json!({"login": "someone"})),
                user => println!("{user}"),
            }
            0
        }
        ["issue", "view", number, ..] => {
            let Some(repository) = repository else {
                eprintln!("fake gh: no -R");
                return 2;
            };
            if let Some(failure) = script["fail"][repository]
                .as_str()
                .or(script["view_fail"][repository][*number].as_str())
            {
                eprintln!("{failure}");
                return 1;
            }
            let stale = script["view_stale"][repository].get(*number);
            match stale.or(script["issues"][repository].get(*number)) {
                Some(issue) => {
                    println!("{issue}");
                    0
                }
                None => {
                    eprintln!(
                        "GraphQL: Could not resolve to an Issue with the number of {number}."
                    );
                    1
                }
            }
        }
        ["issue", "list", ..] => {
            let Some(repository) = repository else {
                eprintln!("fake gh: no -R");
                return 2;
            };
            if let Some(failure) = script["fail"][repository].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            let state = option("--state").unwrap_or("open");
            let limit: usize = option("--limit").and_then(|n| n.parse().ok()).unwrap_or(30);
            let named = |list: &Value, key: &str, name: &str| {
                list.as_array()
                    .into_iter()
                    .flatten()
                    .any(|item| item[key] == name)
            };
            let mut issues: Vec<&Value> = script["issues"][repository]
                .as_object()
                .into_iter()
                .flat_map(|issues| issues.values())
                .filter(|issue| match state {
                    "all" => true,
                    state => issue["state"].as_str() == Some(&state.to_uppercase()),
                })
                .filter(|issue| {
                    option("--label").is_none_or(|l| named(&issue["labels"], "name", l))
                })
                .filter(|issue| {
                    option("--assignee").is_none_or(|a| named(&issue["assignees"], "login", a))
                })
                .filter(|issue| {
                    option("--milestone").is_none_or(|m| {
                        issue["milestone"]["title"] == m
                            || m.parse::<u64>()
                                .is_ok_and(|n| issue["milestone"]["number"].as_u64() == Some(n))
                    })
                })
                .filter(|issue| !unlisted(script, repository, issue))
                .filter(|issue| updated_since(issue, option("--search")))
                .filter(|issue| {
                    option("--search").is_none_or(|words| {
                        // `in:` names where the words are looked for; title and body without.
                        let places = words
                            .split_whitespace()
                            .find_map(|word| word.strip_prefix("in:"))
                            .unwrap_or("title,body");
                        let mut text = String::new();
                        for place in places.split(',') {
                            match place {
                                "comments" => {
                                    for comment in
                                        issue["comments"].as_array().into_iter().flatten()
                                    {
                                        text.push_str(&format!(" {}", comment["body"]));
                                    }
                                }
                                place => text.push_str(&format!(" {}", issue[place])),
                            }
                        }
                        let text = text.to_lowercase();
                        words
                            .split_whitespace()
                            .filter(|word| {
                                !["updated:", "closed:", "in:"]
                                    .iter()
                                    .any(|qualifier| word.starts_with(qualifier))
                            })
                            .all(|word| text.contains(&word.to_lowercase()))
                    })
                })
                .collect();
            issues.sort_by_key(|issue| std::cmp::Reverse(issue["number"].as_u64()));
            issues.truncate(limit);
            println!(
                "{}",
                Value::from(fields_of(&issues, option("--json"), None))
            );
            0
        }
        [
            "issue",
            "create" | "comment" | "edit" | "close" | "reopen",
            ..,
        ] => {
            let Some(repository) = repository else {
                eprintln!("fake gh: no -R");
                return 2;
            };
            if let Some(failure) = script["fail"][repository].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            // As `gh` does: a milestone the repository does not have is an error, never made.
            if let Some(asked) = option("--milestone")
                && !script["milestones"][repository]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|m| m["title"] == asked)
            {
                eprintln!("could not add to milestone '{asked}': '{asked}' not found");
                return 1;
            }
            if words[1] == "close"
                && option("--reason").is_some_and(|r| !["completed", "not planned"].contains(&r))
            {
                eprintln!("invalid argument for \"--reason\": expected completed or not planned");
                return 1;
            }
            let number = match words[1] {
                "create" => script["created_issue"].as_u64().unwrap_or(1).to_string(),
                _ => {
                    let number = words.get(2).copied().unwrap_or_default();
                    if script["issues"][repository].get(number).is_none() {
                        eprintln!(
                            "GraphQL: Could not resolve to an Issue with the number of {number}."
                        );
                        return 1;
                    }
                    number.to_owned()
                }
            };
            if words[1] == "comment" {
                // As `gh issue comment` does: the comment's own link.
                let id = script["commented"].as_u64().unwrap_or(1);
                println!("https://github.com/{repository}/issues/{number}#issuecomment-{id}");
            } else {
                println!("https://github.com/{repository}/issues/{number}");
            }
            0
        }
        [
            "pr",
            "comment" | "edit" | "close" | "reopen" | "ready",
            number,
            ..,
        ] => {
            let Some(repository) = repository else {
                eprintln!("fake gh: no -R");
                return 2;
            };
            if let Some(failure) = script["fail"][repository]
                .as_str()
                .or(script["step_fail"][repository][words[1]].as_str())
            {
                eprintln!("{failure}");
                return 1;
            }
            let held = script["pulls"][repository]
                .as_object()
                .into_iter()
                .flat_map(|branches| branches.values())
                .any(|pull| number.parse().ok() == pull["number"].as_u64());
            if !held {
                eprintln!("no pull requests found for #{number}");
                return 1;
            }
            if words[1] == "comment" {
                // As `gh pr comment` does: the comment's own link.
                let id = script["commented"].as_u64().unwrap_or(1);
                println!("https://github.com/{repository}/pull/{number}#issuecomment-{id}");
            } else {
                println!("https://github.com/{repository}/pull/{number}");
            }
            0
        }
        ["repo", "view", asked, ..] => {
            let repository = asked.strip_prefix("github.com/").unwrap_or(asked);
            let methods = &script["merge_methods"][repository];
            let allows = |method: &str| {
                methods
                    .as_array()
                    .is_none_or(|methods| methods.iter().any(|m| m == method))
            };
            let all = json!({"mergeCommitAllowed": allows("merge"),
                "rebaseMergeAllowed": allows("rebase"), "squashMergeAllowed": allows("squash"),
                "deleteBranchOnMerge": script["delete_head_branches"][repository] == true});
            println!("{}", fields_of(&[&all], option("--json"), None)[0]);
            0
        }
        ["pr", "merge", ..]
            if script["merge_methods"][repository.unwrap_or_default()]
                .as_array()
                .is_some_and(|methods| {
                    !["squash", "merge", "rebase"].iter().any(|method| {
                        words.contains(&format!("--{method}").as_str())
                            && methods.iter().any(|m| m == method)
                    })
                }) =>
        {
            let method = ["squash", "merge", "rebase"]
                .into_iter()
                .find(|method| words.contains(&format!("--{method}").as_str()))
                .unwrap_or("squash");
            eprintln!(
                "GraphQL: Merge method {method} merging is not allowed on this repository \
                 (mergePullRequest)"
            );
            1
        }
        ["run", "view", ..] if words.contains(&"--log-failed") || words.contains(&"--log") => {
            let (Some(repository), Some(job)) = (repository, option("--job")) else {
                eprintln!("fake gh: run view needs -R and --job");
                return 2;
            };
            if let Some(failure) = script["fail"][repository].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            if let Some(ms) = script["log_delay_ms"].as_u64() {
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            match script["logs"][repository][job].as_str() {
                Some(log) => {
                    print!("{log}");
                    0
                }
                None => {
                    eprintln!("failed to get run log: log not found");
                    1
                }
            }
        }
        ["run", "view", id, ..] => {
            let Some(repository) = repository else {
                eprintln!("fake gh: no -R");
                return 2;
            };
            if let Some(failure) = script["fail"][repository].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            match script["run_views"][repository].get(*id) {
                Some(run) => {
                    println!("{run}");
                    0
                }
                None => {
                    eprintln!("could not find any workflow run with ID {id}");
                    1
                }
            }
        }
        ["workflow", "run", workflow, ..] => {
            let Some(repository) = repository else {
                eprintln!("fake gh: no -R");
                return 2;
            };
            if let Some(failure) = script["fail"][repository].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            println!("✓ Created workflow_dispatch event for {workflow}");
            println!(
                "https://github.com/{repository}/actions/runs/{}",
                script["dispatched"].as_u64().unwrap_or(1)
            );
            0
        }
        ["run", "cancel", id, ..] => {
            let Some(repository) = repository else {
                eprintln!("fake gh: no -R");
                return 2;
            };
            if let Some(failure) = script["fail"][repository].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            println!("✓ Request to cancel workflow {id} submitted.");
            0
        }
        ["pr", "create" | "merge", ..] | ["run", "list" | "rerun", ..] => {
            let Some(repository) = repository else {
                eprintln!("fake gh: no -R");
                return 2;
            };
            if let Some(failure) = script["fail"][repository].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            if words[..2] == ["run", "list"]
                && let Some(failure) = script["run_fail"][repository].as_str()
            {
                eprintln!("{failure}");
                return 1;
            }
            match words[..2] {
                ["pr", "create"] => println!(
                    "https://github.com/{repository}/pull/{}",
                    script["created"].as_u64().unwrap_or(1)
                ),
                // `--branch` keeps the runs of that branch; a run that says none is kept.
                ["run", "list"] => {
                    let runs: Vec<&Value> = script["runs"][repository]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|run| {
                            option("--branch").is_none_or(|branch| {
                                run["headBranch"].as_str().is_none_or(|on| on == branch)
                            })
                        })
                        // As GitHub takes it: the workflow's name, or its file's.
                        .filter(|run| {
                            option("--workflow").is_none_or(|workflow| {
                                run["workflowName"] == workflow
                                    || run["path"].as_str().is_some_and(|path| {
                                        path.rsplit('/').next() == Some(workflow)
                                    })
                            })
                        })
                        .collect();
                    println!("{}", json!(runs));
                }
                _ => {}
            }
            0
        }
        ["pr", sub @ ("list" | "view"), rest @ ..] => {
            let Some(repository) = repository else {
                eprintln!("fake gh: no -R");
                return 2;
            };
            if let Some(failure) = script["fail"][repository].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            if *sub == "view"
                && let Some(failure) = script["view_fail"][repository]
                    [rest.first().copied().unwrap_or_default()]
                .as_str()
            {
                eprintln!("{failure}");
                return 1;
            }
            let pulls = &script["pulls"][repository];
            if *sub == "list" {
                if let Some(ms) = script["list_delay_ms"].as_u64() {
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                }
                if let (Some(ms), None) = (script["listing_delay_ms"].as_u64(), option("--head")) {
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                }
                if let (Some(path), None) = (script["listing_wait_for"].as_str(), option("--head"))
                {
                    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
                    while !std::path::Path::new(path).exists() && std::time::Instant::now() < until
                    {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                }
                let state = option("--state").unwrap_or("open");
                let limit: usize = option("--limit").and_then(|n| n.parse().ok()).unwrap_or(30);
                let mut found: Vec<(&String, &Value)> = pulls
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter(|(branch, _)| option("--head").is_none_or(|head| head == *branch))
                    .filter(|(_, pull)| pull["number"].is_u64())
                    .filter(|(_, pull)| !unlisted(script, repository, pull))
                    .filter(|(_, pull)| updated_since(pull, option("--search")))
                    .filter(|(_, pull)| match (state, pull["state"].as_str()) {
                        ("all", _) => true,
                        ("open", state) => state.is_none_or(|s| s == "OPEN"),
                        (asked, Some(state)) => state.eq_ignore_ascii_case(asked),
                        _ => false,
                    })
                    .collect();
                found.sort_by_key(|(_, pull)| std::cmp::Reverse(pull["number"].as_u64()));
                found.truncate(limit);
                let branches: Vec<&str> = found.iter().map(|(b, _)| b.as_str()).collect();
                let pulls: Vec<&Value> = found.iter().map(|(_, pull)| *pull).collect();
                let listed = fields_of(&pulls, option("--json"), Some(&branches));
                println!("{}", Value::from(listed));
                return 0;
            }
            if let Some(ms) = script["view_delay_ms"].as_u64() {
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            if written_yet()
                && let Some(failure) = script["view_fail_after_write"][repository].as_str()
            {
                eprintln!("{failure}");
                return 1;
            }
            let number: u64 = rest.first().and_then(|n| n.parse().ok()).unwrap_or(0);
            if let Some(stale) = script["view_stale"][repository].get(number.to_string()) {
                println!("{stale}");
                return 0;
            }
            let found = pulls
                .as_object()
                .into_iter()
                .flatten()
                .find(|(_, pull)| pull["number"] == number);
            match found {
                Some((branch, pull)) => {
                    let mut pull = pull.clone();
                    if pull["headRefName"].is_null() {
                        pull["headRefName"] = Value::from(branch.as_str());
                    }
                    for omitted in script["view_omits"][repository]
                        .as_array()
                        .into_iter()
                        .flatten()
                    {
                        if let Some(field) = omitted.as_str() {
                            pull.as_object_mut().map(|fields| fields.remove(field));
                        }
                    }
                    if written_yet()
                        && let Some(started) =
                            script["edit_starts"][repository][number.to_string()].as_array()
                    {
                        let mut rollup = pull["statusCheckRollup"]
                            .as_array()
                            .cloned()
                            .unwrap_or_default();
                        rollup.extend(started.iter().cloned());
                        pull["statusCheckRollup"] = Value::from(rollup);
                    }
                    println!("{pull}");
                    0
                }
                None => {
                    eprintln!("no pull requests found for #{number}");
                    1
                }
            }
        }
        _ => {
            eprintln!("fake gh: not a command Flottille runs: {}", words.join(" "));
            2
        }
    }
}

/// `text` with its `%XX` escapes decoded, none when one is not an escape.
fn percent_decoded(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = text.get(at + 1..at + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

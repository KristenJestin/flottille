//! What was done between two dates (#2247, `docs/done.md`): one read of the pull requests merged,
//! the tickets closed or moved, the time logged, the commits that came with no pull request, the
//! sessions that reported, the bots' tasks done and the decisions noted, of everyone or of one
//! person, for an agent, a bot and the command line. The forge is the fake `gh`, the tracker a fake
//! Jira on this machine (or the fake `gh`'s issues), the clone a throwaway one: two people, Maya and
//! the user, Kim, over two weeks.

use crate::common;
use crate::ticket_worklog::Jira;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use common::User;
use common::mcp::{Mcp, server_of};
use jiff::ToSpan as _;
use jiff::civil::Date;
use serde_json::{Value, json};

const SITE: &str = "example.atlassian.net";

/// The first day of the two weeks, the last being today: what Flottille holds is of today.
fn first() -> Date {
    today() - 13.days()
}

fn today() -> Date {
    jiff::Timestamp::now()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .date()
}

/// The day `n` of the two weeks, from 0.
fn day(n: i32) -> String {
    (first() + n.days()).to_string()
}

fn at(n: i32) -> String {
    format!("{}T10:00:00Z", day(n))
}

fn user() -> User {
    User::with_fake_agent()
        .with_fake_gh()
        .with_fake_ssh(&[])
        .with_env("TZ", "UTC")
}

/// What the remote `name` serves over the fake `ssh`: the clone's own branch, always up to date.
fn served(user: &User, name: &str, folder: &Path) {
    std::fs::create_dir_all(user.path("remotes")).unwrap();
    let remote = user.path(&format!("remotes/{name}.git"));
    std::os::unix::fs::symlink(folder.join(".git"), remote).unwrap();
}

/// A project `app` on GitHub with `tracker`: its folder.
fn project(user: &User, tracker: Value) -> PathBuf {
    let folder = user.path("work/app");
    user.git_init(&folder);
    served(user, "app", &folder);
    user.git(
        &folder,
        &["remote", "add", "origin", "git@github.com:acme/app.git"],
    );
    commit(
        &folder,
        "Start",
        "Kim Doe",
        "kim@example.com",
        "2020-01-01T10:00:00Z",
    );
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [{"path": ".",
                "forge": {"kind": "github", "repository": "acme/app"}}],
            "tracker": tracker}),
    )
    .unwrap();
    folder
}

/// A commit on `main` at `at`, by `name`: its hash.
fn commit(folder: &Path, subject: &str, name: &str, email: &str, at: &str) -> String {
    let git = |args: &[&str]| {
        let done = Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", name)
            .env("GIT_AUTHOR_EMAIL", email)
            .env("GIT_COMMITTER_NAME", name)
            .env("GIT_COMMITTER_EMAIL", email)
            .env("GIT_AUTHOR_DATE", at)
            .env("GIT_COMMITTER_DATE", at)
            .output()
            .unwrap();
        assert!(
            done.status.success(),
            "{}",
            String::from_utf8_lossy(&done.stderr)
        );
        String::from_utf8(done.stdout).unwrap().trim().to_owned()
    };
    git(&["commit", "--quiet", "--allow-empty", "-m", subject]);
    git(&["branch", "-M", "main"]);
    git(&["rev-parse", "HEAD"])
}

/// The two weeks on GitHub: Maya's #12, merged by Kim on day 1, Kim's #13 on day 8, one merged
/// before; and on `main`, beside what #12 left, a commit of each and one that came with #11.
fn two_weeks(folder: &Path) -> Value {
    let merge = commit(
        folder,
        "Add the export (#12)",
        "Maya Lind",
        "maya@example.com",
        &at(1),
    );
    let maya = commit(
        folder,
        "Fix ABC-3 in place",
        "Maya Lind",
        "maya@example.com",
        &at(2),
    );
    let with_one = commit(folder, "Rebased work", "Kim Doe", "kim@example.com", &at(3));
    let kim = commit(
        folder,
        "Bump the version",
        "Kim Doe",
        "kim@example.com",
        &at(9),
    );
    let pull = |number: u64, title: &str, author: &str, merged: String, commit: &str| {
        json!({"number": number, "title": title, "state": "MERGED", "isDraft": false,
            "baseRefName": "main", "url": format!("https://github.com/acme/app/pull/{number}"),
            "author": {"login": author}, "mergedBy": {"login": "kim"}, "mergedAt": merged,
            "body": "", "mergeCommit": {"oid": commit}})
    };
    json!({
        "user": {"login": "kim"},
        "pulls": {"acme/app": {
            "feat/abc-1-export": pull(12, "Add the export", "maya", at(1), &merge),
            "feat/login": pull(13, "Login page", "kim", at(8), &"c".repeat(40)),
            "feat/old": pull(9, "Old work", "maya", "2020-02-01T10:00:00Z".into(), &"d".repeat(40)),
        }},
        // One came with #11; Kim's is in an open release and in a pull request merged elsewhere.
        "commit_pulls": {"acme/app": {
            with_one: [{"number": 11, "merged": true, "base": "main"}],
            kim.clone(): [{"number": 20, "merged": false, "base": "main"},
                {"number": 21, "merged": true, "base": "stable"}]}},
        "commit_logins": {"acme/app": {merge: "maya", maya: "maya", kim: "kim"}},
    })
}

/// The Jira of the two weeks: Maya moves ABC-1 on day 2, Kim closes it on day 3, Maya logs 1h30 on
/// it on day 2 and Kim 1h on day 4; a move and a worklog of before are theirs too.
fn jira() -> Jira {
    Jira::reply(|request| {
        let maya = json!({"accountId": "m1", "displayName": "Maya L.",
            "emailAddress": "maya@example.com"});
        let kim = json!({"accountId": "k1", "displayName": "Kim Doe"});
        let jira_time = |n: i32| format!("{}T10:00:00.000+0000", day(n));
        let path = request.path.split('?').next().unwrap_or_default();
        let status = |at: String, who: &Value, from: (&str, &str), to: (&str, &str)| {
            json!({"created": at, "author": who, "items": [{"field": "status",
                "from": from.0, "fromString": from.1, "to": to.0, "toString": to.1}]})
        };
        let body = match path.trim_start_matches("/rest/api/3/") {
            "myself" => kim,
            "search/jql" => json!({"isLast": true, "issues": [
                {"key": "ABC-1", "fields": {"summary": "Export the invoices"}}]}),
            "status" => json!([
                {"id": "1", "statusCategory": {"key": "new"}},
                {"id": "2", "statusCategory": {"key": "indeterminate"}},
                {"id": "3", "statusCategory": {"key": "done"}}]),
            "issue/ABC-1/changelog" => json!({"isLast": true, "total": 3, "values": [
                status("2020-01-01T10:00:00.000+0000".into(), &maya, ("1", "To Do"), ("1", "Ready")),
                status(jira_time(2), &maya, ("1", "Ready"), ("2", "In Review")),
                status(jira_time(3), &kim, ("2", "In Review"), ("3", "Done"))]}),
            "issue/ABC-1/worklog" => json!({"total": 3, "worklogs": [
                {"id": "1", "author": maya, "started": "2020-01-01T10:00:00.000+0000",
                    "timeSpentSeconds": 60},
                {"id": "2", "author": maya, "started": jira_time(2), "timeSpentSeconds": 5400},
                {"id": "3", "author": kim, "started": jira_time(4), "timeSpentSeconds": 3600}]}),
            other => panic!("the fake Jira is not asked {other}"),
        };
        ("200 OK", body.to_string())
    })
}

fn on_jira(user: &User) -> PathBuf {
    let folder = project(
        user,
        json!({"kind": "jira", "site": SITE, "projects": ["ABC"]}),
    );
    user.call(
        "key.set",
        json!({"feature": "tracker:app", "secret": "a-key-never-shown",
            "account": "kim@example.com"}),
    )
    .unwrap();
    folder
}

fn done(user: &User, params: Value) -> Value {
    user.call_within("done.show", params, Duration::from_secs(90))
        .unwrap()
}

/// Every line of the answer, in its order.
fn lines(answer: &Value) -> Vec<Value> {
    answer["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["lines"].as_array().unwrap().clone())
        .collect()
}

/// The lines of `kind`: the day, who, and what of each.
fn of_kind(answer: &Value, kind: &str) -> Vec<(String, String, String)> {
    lines(answer)
        .iter()
        .filter(|line| line["kind"] == kind)
        .map(|line| {
            (
                line["day"].as_str().unwrap().to_owned(),
                line["who"]["name"].as_str().unwrap_or("nobody").to_owned(),
                line["what"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// A root of `app` and its tools.
fn root(user: &User) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let run = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "Add the export"}),
        )
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    (
        run["agent"]["id"].as_str().unwrap().to_owned(),
        Mcp::initialize(&url, &authorization),
    )
}

/// A bot of the scope `["app"]` and its tools.
fn bot(user: &User) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full",
                "scope": ["app"]}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    (id, Mcp::initialize(&url, &authorization))
}

#[test]
fn what_was_done_between_two_dates() {
    let jira = jira();
    let user = user().with_env("FLOTTILLE_TEST_JIRA_BASE", &jira.base);
    let folder = on_jira(&user);
    user.gh_script(two_weeks(&folder));

    // A session that reported, a bot's task done with its proof, a decision: today.
    let (session, mcp) = root(&user);
    let reported = mcp.call(
        "report",
        json!({"text": "The export is in.\nNothing is left."}),
    );
    assert!(!reported.error, "{}", reported.text);
    let (_, ada) = bot(&user);
    let added = ada.call(
        "bot_task",
        json!({"action": "add", "title": "Ship the export"}),
    );
    assert!(!added.error, "{}", added.text);
    let task: u64 = added.text["Task ".len()..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let proof = "https://github.com/acme/app/pull/12";
    let ended = ada.call(
        "bot_task",
        json!({"action": "update", "task": task, "state": "done", "proof": proof}),
    );
    assert!(!ended.error, "{}", ended.text);
    user.call(
        "memory.write",
        json!({"scope": "project", "project": "app", "type": "decision",
            "title": "Exports are CSV", "fields": {"why": "Nobody opens the XLSX."}}),
    )
    .unwrap();

    let asked = json!({"project": "app", "from": day(0), "to": day(13)});
    let answer = done(&user, asked.clone());
    assert_eq!(
        answer["totals"],
        json!({"pulls": 2, "tickets_closed": 1, "tickets_moved": 1, "seconds": 9000,
            "commits": 2, "sessions": 1, "tasks": 1, "decisions": 1}),
        "{answer:#}"
    );
    // By day, in order.
    let days: Vec<&str> = answer["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["key"].as_str().unwrap())
        .collect();
    assert_eq!(
        days,
        [day(1), day(2), day(3), day(4), day(8), day(9), day(13)]
    );

    // Each with its author, who merged it, its ticket and its link.
    let all = lines(&answer);
    let export = all.iter().find(|l| l["kind"] == "pull").unwrap();
    assert_eq!(export["what"], "#12 Add the export");
    assert_eq!(export["by"]["name"], "Kim Doe (you)");
    assert_eq!(export["ticket"], "ABC-1");
    assert_eq!(export["url"], proof);
    assert_eq!(
        of_kind(&answer, "ticket_moved"),
        [(day(2), "Maya Lind".into(), "Export the invoices".into())]
    );
    let closed = all.iter().find(|l| l["kind"] == "ticket_closed").unwrap();
    assert_eq!(closed["detail"], "In Review → Done");
    assert_eq!(closed["url"], format!("https://{SITE}/browse/ABC-1"));
    // What a pull request left on the branch is no commit of its own, nor one it came with.
    let commits = of_kind(&answer, "commit");
    assert_eq!(commits.len(), 2, "{commits:?}");
    assert!(commits[0].2.ends_with("Fix ABC-3 in place"), "{commits:?}");
    assert!(commits[1].2.ends_with("Bump the version"), "{commits:?}");
    let report = all.iter().find(|l| l["kind"] == "session").unwrap();
    assert_eq!(report["agent"], session);
    assert_eq!(report["detail"], "The export is in. Nothing is left.");
    let shipped = all.iter().find(|l| l["kind"] == "task").unwrap();
    assert_eq!(shipped["url"], proof);
    let decided = all.iter().find(|l| l["kind"] == "decision").unwrap();
    assert_eq!(decided["what"], "Exports are CSV");
    assert_eq!(decided["detail"], "Nobody opens the XLSX.");
    assert!(!answer.to_string().contains("a-key-never-shown"));

    // The lines of one ticket together.
    let mut by_ticket = asked;
    by_ticket["by_ticket"] = json!(true);
    let answer = done(&user, by_ticket);
    let first = &answer["groups"][0];
    assert_eq!(first["name"], "ABC-1 Export the invoices");
    assert_eq!(first["lines"].as_array().unwrap().len(), 5, "{first:#}");
    let last = answer["groups"].as_array().unwrap().last().unwrap();
    assert_eq!(last["name"], "No ticket");

    // An agent and a bot read the same, nothing asked of anyone; the totals come first.
    let args = json!({"action": "done", "from": day(0), "to": day(13)});
    for (who, tools) in [("a session", &mcp), ("a bot", &ada)] {
        let said = tools.call("project", args.clone());
        assert!(!said.error, "{who}: {}", said.text);
        let totals = said.text.find("2 pull requests merged, 1 ticket closed");
        let pull = said.text.find("[#12 Add the export]");
        assert!(totals.is_some() && totals < pull, "{who}: {}", said.text);
    }
    assert!(
        user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let elsewhere = ada.call("project", json!({"action": "done", "project": "site"}));
    assert!(elsewhere.error, "{}", elsewhere.text);

    // The command line.
    let (from, to) = (day(0), day(13));
    let ran = user.run(&["done", "--from", &from, "--to", &to, "--project", "app"]);
    assert!(ran.status.success(), "{ran:?}");
    let text = String::from_utf8(ran.stdout).unwrap();
    assert!(text.starts_with("# What was done"), "{text}");
    let ran = user.run(&["done", "--from", &from, "--to", &to, "--json"]);
    let answer: Value = serde_json::from_slice(&ran.stdout).unwrap();
    assert_eq!(answer["totals"]["pulls"], 2);
}

#[test]
fn by_one_person() {
    let jira = jira();
    let user = user().with_env("FLOTTILLE_TEST_JIRA_BASE", &jira.base);
    let folder = on_jira(&user);
    user.gh_script(two_weeks(&folder));
    let asked = |by: &str| {
        done(
            &user,
            json!({"project": "app", "from": day(0), "to": day(13), "by": by}),
        )
    };

    // Maya is `maya` on GitHub, an e-mail in git and "Maya L." on Jira: one person.
    let answer = asked("maya");
    assert_eq!(
        answer["totals"],
        json!({"pulls": 1, "tickets_closed": 0, "tickets_moved": 1, "seconds": 5400,
            "commits": 1, "sessions": 0, "tasks": 0, "decisions": 0}),
        "{answer:#}"
    );
    for named in ["maya@example.com", "Maya Lind", "lind"] {
        assert_eq!(asked(named)["totals"], answer["totals"], "{named}");
    }
    // The user is whom the machine is signed in as, everywhere.
    let mine = asked("me");
    assert_eq!(mine["totals"]["pulls"], 1, "{mine:#}");
    assert_eq!(mine["totals"]["tickets_closed"], 1);
    assert_eq!(mine["totals"]["seconds"], 3600);
    assert_eq!(mine["totals"]["commits"], 1);
    // Nobody is guessed.
    let nobody = asked("zoe");
    assert_eq!(nobody["totals"]["pulls"], 0);
    assert_eq!(
        nobody["nothing"], "Nobody seen in this period is called zoe.",
        "{nobody:#}"
    );
    assert!(nobody["said"].is_null());
    // A person as an answer said them is known in a period that holds nothing of theirs, and by
    // an account alone where they only logged time.
    let known = answer["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|person| person["id"] == "maya")
        .unwrap();
    let known = json!({"name": known["name"], "emails": known["emails"],
        "logins": known["logins"], "ids": known["ids"]});
    let empty = done(
        &user,
        json!({"project": "app", "from": day(10), "to": day(12), "by": known}),
    );
    assert_eq!(
        empty["nothing"], "Nothing by Maya Lind in this period.",
        "{empty:#}"
    );
    assert_eq!(empty["by"]["name"], "Maya Lind");
    let by_account = done(
        &user,
        json!({"project": "app", "from": day(0), "to": day(13), "by": {"ids": ["m1"]}}),
    );
    assert_eq!(by_account["totals"], answer["totals"]);
    assert_eq!(answer["people"].as_array().unwrap().len(), 2, "{answer:#}");
}

#[test]
fn a_source_that_cannot_be_read_is_said() {
    let user = user();
    // Jira with no key of its tracker, and a forge that refuses.
    let folder = project(
        &user,
        json!({"kind": "jira", "site": SITE, "projects": ["ABC"]}),
    );
    let mut script = two_weeks(&folder);
    script["fail"] = json!({"acme/app": "HTTP 502: Bad Gateway"});
    user.gh_script(script);
    let answer = done(&user, json!({"from": day(0), "to": day(13)}));
    let not_read = answer["not_read"].as_array().unwrap();
    let why = |source: &str| {
        not_read
            .iter()
            .find(|gone| gone["source"] == source)
            .unwrap_or_else(|| panic!("{source} is not said: {answer:#}"))["why"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(why("Pull requests"), "GitHub did not answer (502)");
    assert!(!why("Commits").is_empty());
    // One reason for two sources is said once.
    assert!(why("Tickets, time logged").contains("no tracker key"));
    let text = answer["markdown"].as_str().unwrap();
    assert_eq!(
        answer["nothing"],
        "Nothing was found in what could be read."
    );
    assert!(
        answer["said"].is_null() && !text.contains("**Totals:**"),
        "{text}"
    );
    assert!(text.contains("**Not read:**"), "{text}");
    assert!(
        text.contains("- Tickets, time logged: this project has no tracker key"),
        "{text}"
    );
}

#[test]
fn a_period_before_flottille_knew_the_project() {
    let user = user();
    let folder = project(&user, json!({"kind": "github", "repository": "."}));
    let commit = commit(
        &folder,
        "By hand",
        "Maya Lind",
        "maya@example.com",
        "2021-03-02T10:00:00Z",
    );
    user.gh_script(json!({
        "user": {"login": "kim"},
        "pulls": {"acme/app": {"feat/search": {"number": 4, "title": "Search", "state": "MERGED",
            "isDraft": false, "baseRefName": "main", "url": "https://github.com/acme/app/pull/4",
            "author": {"login": "maya"}, "mergedBy": {"login": "maya"},
            "mergedAt": "2021-03-03T10:00:00Z", "body": "Closes #3"}}},
        "issues": {"acme/app": {"3": {"number": 3, "title": "Search the docs", "state": "CLOSED",
            "url": "https://github.com/acme/app/issues/3", "closedAt": "2021-03-03T10:00:01Z"}}},
        "events": {"acme/app": {"3": [{"event": "closed", "created_at": "2021-03-03T10:00:01Z",
            "actor": {"login": "maya", "type": "User"}}]}},
        "commit_logins": {"acme/app": {commit: "maya"}},
    }));
    let answer = done(
        &user,
        json!({"project": "app", "from": "2021-03-01", "to": "2021-03-14"}),
    );
    let maya = || "Maya Lind".to_owned();
    assert_eq!(
        of_kind(&answer, "pull"),
        [("2021-03-03".to_owned(), maya(), "#4 Search".to_owned())],
        "{answer:#}"
    );
    assert_eq!(
        of_kind(&answer, "ticket_closed"),
        [(
            "2021-03-03".to_owned(),
            maya(),
            "Search the docs".to_owned()
        )]
    );
    assert_eq!(of_kind(&answer, "commit").len(), 1);
    let pull = lines(&answer)
        .into_iter()
        .find(|line| line["kind"] == "pull")
        .unwrap();
    assert_eq!(pull["ticket"], "#3");
    // Nothing of it was kept: the same read says it again.
    assert_eq!(answer["totals"]["sessions"], 0);
}

#[test]
fn a_period_that_is_none_is_refused() {
    let user = user();
    project(&user, Value::Null);
    let refused = |params: Value| user.call("done.show", params).unwrap_err().1;
    let said = refused(json!({"from": "2026-12-20", "to": "2026-12-14"}));
    assert!(said.contains("before it starts"), "{said}");
    let said = refused(json!({"from": "last friday"}));
    assert!(said.contains("YYYY-MM-DD"), "{said}");
    let said = refused(json!({"from": "2020-01-01", "to": "2026-12-14"}));
    assert!(said.contains("366 days"), "{said}");
    let said = refused(json!({"project": "nope"}));
    assert!(said.contains("nope"), "{said}");
}

#[test]
fn forge_list_says_the_author_and_the_merge_and_keeps_by_them() {
    let user = user();
    let folder = project(&user, Value::Null);
    user.gh_script(two_weeks(&folder));
    let (_, mcp) = root(&user);
    let list = |args: Value| {
        let mut call = json!({"action": "list"});
        for (key, value) in args.as_object().unwrap() {
            call[key] = value.clone();
        }
        let said = mcp.call("forge", call);
        assert!(!said.error, "{}", said.text);
        said.text
    };
    let merged = list(json!({"state": "merged"}));
    assert!(
        merged.contains(&format!("pull/12 · by maya · merged {} by kim", at(1))),
        "{merged}"
    );
    assert!(merged.contains("#9") && merged.contains("#13"), "{merged}");
    let hers = list(json!({"state": "merged", "author": "Maya"}));
    assert!(hers.contains("#12") && !hers.contains("#13"), "{hers}");
    let week = list(json!({"since": day(0), "until": day(6)}));
    assert!(week.contains("#12"), "{week}");
    // The days are said, those left out too.
    assert!(
        week.contains(&format!(
            "from {} to {}, both days included",
            day(0),
            day(6)
        )),
        "{week}"
    );
    let until = list(json!({"until": day(6)}));
    assert!(
        until.contains(&format!("from {} to {}, both", day(0), day(6))),
        "{until}"
    );
    assert!(!week.contains("#13") && !week.contains("#9"), "{week}");
    let refused = mcp.call(
        "forge",
        json!({"action": "list", "state": "open", "since": day(0)}),
    );
    assert!(
        refused.error && refused.text.contains("leave state out"),
        "{}",
        refused.text
    );
}

/// The calls of the fake `gh` since the first `after`, each as its words.
fn asked_since(user: &User, after: usize) -> Vec<String> {
    user.gh_received()[after..]
        .iter()
        .map(|call| {
            let words = call["args"].as_array().unwrap().iter();
            words
                .map(|w| w.as_str().unwrap())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

#[test]
fn grouping_and_keeping_a_person_ask_nothing_again() {
    let user = user();
    let folder = project(&user, json!({"kind": "github", "repository": "."}));
    let mut script = two_weeks(&folder);
    script["issues"] = json!({"acme/app": {"3": {"number": 3, "title": "Search", "state": "CLOSED",
        "url": "https://github.com/acme/app/issues/3", "closedAt": at(3)}}});
    user.gh_script(script);
    let asked = json!({"project": "app", "from": day(0), "to": day(13)});
    done(&user, asked.clone());
    let first = user.gh_received().len();
    for (key, value) in [("by_ticket", json!(true)), ("by", json!("maya"))] {
        let mut again = asked.clone();
        again[key] = value;
        assert!(done(&user, again)["totals"]["pulls"].as_u64().unwrap() > 0);
    }
    assert_eq!(asked_since(&user, first), Vec::<String>::new());
    // Someone known by a name alone is asked with the source that says it.
    let by = |who: Value| {
        let mut again = asked.clone();
        again["by"] = who;
        done(&user, again)
    };
    let nobody = by(json!({"name": "Maya Lind", "source": "Bitbucket"}));
    let nothing = nobody["nothing"].as_str().unwrap();
    assert!(nothing.starts_with("Nothing by Maya Lind in "), "{nothing}");

    // Checked again, the lists are read; what never changes is not: how each commit came, whose
    // it is, who closed each issue.
    let mut fresh = asked;
    fresh["fresh"] = json!(true);
    done(&user, fresh);
    let again = asked_since(&user, first);
    assert!(
        again.iter().any(|call| call.starts_with("pr list")),
        "{again:?}"
    );
    assert!(
        !again
            .iter()
            .any(|call| call.contains("/commits/") || call.contains("/issues/")),
        "{again:?}"
    );
}

#[test]
fn a_read_replaced_by_another_of_its_view_is_dropped() {
    let user = user();
    let folder = project(&user, Value::Null);
    let mut script = two_weeks(&folder);
    script["listing_delay_ms"] = json!(3000);
    user.gh_script(script);
    let asked =
        |from: i32| json!({"project": "app", "from": day(from), "to": day(13), "view": "window"});
    std::thread::scope(|scope| {
        let before =
            scope.spawn(|| user.call_within("done.show", asked(0), Duration::from_secs(60)));
        std::thread::sleep(Duration::from_millis(1000));
        let after = done(&user, asked(5));
        assert_eq!(after["from"], day(5));
        assert_eq!(before.join().unwrap().unwrap_err().0, "replaced");
    });
}

#[test]
fn a_project_whose_file_cannot_be_used_is_said() {
    let user = user();
    let folder = project(&user, Value::Null);
    user.gh_script(two_weeks(&folder));
    user.write_project_file("site", "folder = 3\n");
    let answer = done(&user, json!({"from": day(0), "to": day(13)}));
    let said = answer["not_read"]
        .as_array()
        .unwrap()
        .iter()
        .find(|gone| gone["project"] == "site")
        .unwrap_or_else(|| panic!("site is not said: {answer:#}"));
    assert!(
        said["why"].as_str().unwrap().contains("site.toml"),
        "{said}"
    );
    assert_eq!(answer["totals"]["pulls"], 2);
}

#[test]
fn a_title_and_a_detail_never_become_markdown() {
    let user = user();
    let folder = project(&user, Value::Null);
    user.gh_script(two_weeks(&folder));
    user.call(
        "memory.write",
        json!({"scope": "project", "project": "app", "type": "decision",
            "title": "Keep <b>snake_case</b>", "fields": {"why": "*Every* [name] has it"}}),
    )
    .unwrap();
    let answer = done(&user, json!({"project": "app"}));
    let text = answer["markdown"].as_str().unwrap();
    assert!(text.contains("Keep \\<b\\>snake\\_case\\</b\\>"), "{text}");
}

#[test]
fn on_bitbucket_cloud_a_merge_has_its_day_and_the_user_is_you() {
    let user = User::with_fake_agent()
        .with_fake_bkt()
        .with_fake_ssh(&[])
        .with_env("TZ", "UTC");
    let folder = user.path("work/app");
    user.git_init(&folder);
    served(&user, "app", &folder);
    user.git(
        &folder,
        &["remote", "add", "origin", "git@bitbucket.org:acme/app.git"],
    );
    commit(
        &folder,
        "Start",
        "Kim Doe",
        "kim@example.com",
        "2020-01-01T10:00:00Z",
    );
    let direct = commit(&folder, "By hand", "Kim Doe", "kim@example.com", &at(4));
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [{"path": ".",
            "forge": {"kind": "bitbucket-cloud", "repository": "acme/app"}}]}),
    )
    .unwrap();
    let kim = json!({"display_name": "Kim Doe", "account_id": "k1"});
    let maya = json!({"display_name": "Maya Lind", "account_id": "m1"});
    let pull = |id: u64, author: &Value| {
        json!({"id": id, "title": format!("Work {id}"), "state": "MERGED", "author": author,
            "updated_on": at(12), "description": "",
            "source": {"branch": {"name": format!("work-{id}")}},
            "destination": {"branch": {"name": "main"}},
            "links": {"html": {"href": format!("https://bitbucket.org/acme/app/pull-requests/{id}")}}})
    };
    let merged = |by: &Value, on: i32| json!({"values": [{"update": {"state": "MERGED", "date": at(on), "author": by}}]});
    let base = "/repositories/acme/app";
    user.bkt_script(json!({"api": {
        "/user": kim,
        format!("{base}/pullrequests"): {"values": [pull(1, &kim), pull(2, &maya)]},
        format!("{base}/pullrequests/1/activity"): merged(&maya, 2),
        format!("{base}/pullrequests/2/activity"): merged(&kim, 3),
        format!("{base}/commit/{direct}/pullrequests"): {"values": [
            {"id": 9, "state": "OPEN", "destination": {"branch": {"name": "main"}}}]},
    }}));
    let mine = done(
        &user,
        json!({"project": "app", "from": day(0), "to": day(13), "by": "me"}),
    );
    let named = of_kind(&mine, "pull");
    assert_eq!(
        named,
        [(day(2), "Kim Doe (you)".to_owned(), "#1 Work 1".to_owned())],
        "{mine:#}"
    );
    let all = done(
        &user,
        json!({"project": "app", "from": day(0), "to": day(13)}),
    );
    assert_eq!(all["totals"]["pulls"], 2);
    assert_eq!(
        all["totals"]["commits"], 1,
        "an open one hides no commit: {all:#}"
    );
}

#[test]
fn a_routine_that_only_reads_is_told_what_was_done() {
    let user = user();
    let folder = project(&user, Value::Null);
    user.gh_script(two_weeks(&folder));
    user.call(
        "routine.add",
        json!({"project": "app", "name": "The week", "prompt": "Say what was done this week",
            "schedule": "fridays 17:00", "mode": "read_only"}),
    )
    .unwrap();
    let opened = user.received_requests("session/new").len();
    user.call("routine.run", json!({"routine": "The week"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let said = mcp.call("project", json!({"action": "done"}));
    assert!(!said.error, "{}", said.text);
    assert!(said.text.contains("#13 Login page"), "{}", said.text);
}

//! The scenarios of a project's work (`docs/projects.md`, "Its work"; `project.work`): a ticket, its
//! sessions and its pull request are one piece of it when what ties them is sure, whose state the
//! daemon says in a sentence. Read through the fake `gh`, in throwaway repositories; nothing is
//! asked of a real forge.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent()
        .with_fake_gh()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    fixture(&user);
    user
}

/// A project `app` of two repositories, `api` and `web`, on GitHub, the issues of `api` its tracker.
fn fixture(user: &User) {
    let folder = user.path("work/app");
    for repository in ["api", "web"] {
        let dir = folder.join(repository);
        user.git_init(&dir);
        std::fs::write(dir.join("README.md"), "app\n").unwrap();
        user.git(&dir, &["add", "."]);
        user.git(&dir, &["commit", "--quiet", "-m", "start"]);
        let remote = user.path(&format!("remotes/{repository}.git"));
        user.git(
            &user.path(""),
            &["init", "--quiet", "--bare", remote.to_str().unwrap()],
        );
        user.git(&dir, &["remote", "add", "origin", remote.to_str().unwrap()]);
        user.git(&dir, &["push", "--quiet", "origin", "main"]);
        let page = format!("git@github.com:acme/{repository}.git");
        user.git(&dir, &["remote", "set-url", "origin", &page]);
    }
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [
                {"path": "api", "forge": {"kind": "github", "repository": "acme/api"}},
                {"path": "web", "forge": {"kind": "github", "repository": "acme/web"}}],
            "tracker": {"kind": "github", "repository": "api"}}),
    )
    .unwrap();
}

/// A ready workspace `name` of both repositories on the branch `app/<name>`, linked to `ticket`.
fn workspace(user: &User, name: &str, ticket: Option<&str>) {
    let made = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": name, "offline": true}),
        )
        .unwrap();
    assert_eq!(made["state"], "ready", "{made}");
    if let Some(ticket) = ticket {
        user.call(
            "workspace.link_ticket",
            json!({"project": "app", "name": name, "ticket": ticket}),
        )
        .unwrap();
    }
}

/// Later than any time before it: each script is a change GitHub says by a newer `updatedAt`.
fn changed() -> String {
    static CHANGES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CHANGES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    format!("2999-01-01T{:02}:{:02}:00Z", n / 60 % 24, n % 60)
}

fn issue(number: u64, title: &str, state: &str) -> Value {
    json!({"number": number, "title": title, "state": state, "body": "What it is.",
        "url": format!("https://github.com/acme/api/issues/{number}"),
        "createdAt": "2026-10-01T10:00:00Z", "updatedAt": changed(), "comments": []})
}

/// The pull request `number` of `repository` on `branch`, its checks each `COMPLETED` once ended.
fn pull(repository: &str, number: u64, branch: &str, body: &str, checks: &[&str]) -> Value {
    let checks: Vec<Value> = checks
        .iter()
        .enumerate()
        .map(|(at, status)| {
            let conclusion = match *status {
                "COMPLETED" => "SUCCESS",
                _ => "",
            };
            json!({"__typename": "CheckRun", "name": format!("check {at}"), "status": status,
                "conclusion": conclusion,
                "detailsUrl": format!("https://github.com/acme/{repository}/actions/runs/9/job/{at}")})
        })
        .collect();
    json!({"number": number, "title": format!("Change {repository} {number}"), "state": "OPEN",
        "isDraft": false, "headRefName": branch, "headRefOid": "aaaaaaa1", "baseRefName": "main",
        "url": format!("https://github.com/acme/{repository}/pull/{number}"), "body": body,
        "statusCheckRollup": checks, "comments": [], "reviews": [], "updatedAt": changed()})
}

/// The forge now has `issues`, and the pull requests of `api` and of `web`: a round reads them.
fn forge_has(user: &User, issues: &[Value], api: &[Value], web: &[Value]) {
    let by = |field: &str, all: &[Value]| -> Value {
        let named = all.iter().map(|one| {
            let name = one[field].as_str().map(str::to_owned);
            (name.unwrap_or(one[field].to_string()), one.clone())
        });
        Value::Object(named.collect())
    };
    user.gh_script(json!({
        "issues": {"acme/api": by("number", issues)},
        "pulls": {"acme/api": by("headRefName", api), "acme/web": by("headRefName", web)},
    }));
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
}

/// A session started with `message` in `workspace`, or the main checkout, its first turn over.
fn session(user: &User, workspace: Option<&str>, message: &str) -> String {
    let mut asked = json!({"project": "app", "message": message});
    if let Some(workspace) = workspace {
        asked["workspace"] = workspace.into();
    }
    let answer = user.call("agent.run", asked).unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its first turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    id
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn work(user: &User) -> Value {
    user.call("project.work", json!({"project": "app"}))
        .unwrap()
}

/// The pieces once `check` holds of them.
fn pieces_once(user: &User, what: &str, check: impl Fn(&[Value]) -> bool) -> Vec<Value> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let work = work(user);
        let pieces = work["pieces"].as_array().unwrap();
        if check(pieces) {
            return pieces.clone();
        }
        assert!(Instant::now() < deadline, "{what}: {work:#}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What `piece` holds in `list`, each by `field`.
fn held<'a>(piece: &'a Value, list: &str, field: &str) -> Vec<&'a str> {
    let list = piece[list].as_array().unwrap().iter();
    list.map(|one| one[field].as_str().unwrap()).collect()
}

const ENDED: &str = "COMPLETED";
const RUNS: &str = "IN_PROGRESS";

#[test]
fn a_pull_request_with_no_ticket_is_a_piece_of_its_own() {
    let user = user();
    let alone = pull("api", 12, "fix-typo", "Fixes a typo.", &[ENDED, RUNS]);
    forge_has(&user, &[], &[alone], &[]);

    let pieces = pieces_once(&user, "one piece", |pieces| pieces.len() == 1);

    let piece = &pieces[0];
    assert_eq!(piece["title"], "Change api 12", "{piece}");
    assert_eq!(piece["state"], "in_progress", "{piece}");
    assert_eq!(
        piece["doing"],
        json!({"code": "checks", "pull": "#12", "ended": 1, "of": 2,
            "says": "Waits for the checks, 1 of 2"})
    );
    assert_eq!(held(piece, "pulls", "key"), ["#12"]);
    assert_eq!(piece["tickets"], json!([]), "{piece}");
    assert_eq!(piece["sessions"], json!([]), "{piece}");
}

#[test]
fn a_ticket_with_two_sessions_is_one_piece() {
    let user = user();
    forge_has(&user, &[issue(5, "The login fails", "OPEN")], &[], &[]);
    workspace(&user, "login", Some("#5"));
    let first = session(&user, Some("login"), "hello");
    let second = session(&user, Some("login"), "hello again");
    // One with no ticket is a piece of its own.
    let other = session(&user, None, "hello there");

    let pieces = pieces_once(&user, "the two pieces", |pieces| {
        pieces.len() == 2 && pieces.iter().all(|one| one["state"] == "in_progress")
    });

    let of_ticket = pieces.iter().find(|one| one["id"] == "ticket #5").unwrap();
    assert_eq!(of_ticket["title"], "The login fails", "{of_ticket}");
    assert_eq!(
        held(of_ticket, "sessions", "id"),
        [first.as_str(), second.as_str()]
    );
    assert_eq!(of_ticket["workspaces"], json!(["login"]), "{of_ticket}");
    let alone = pieces.iter().find(|one| one["id"] != "ticket #5").unwrap();
    assert_eq!(held(alone, "sessions", "id"), [other.as_str()]);
    assert_eq!(alone["title"], alone["sessions"][0]["title"], "{alone}");
}

#[test]
fn a_ticket_worked_on_in_two_repositories_is_one_piece() {
    let user = user();
    workspace(&user, "login", Some("#5"));
    let branch = "app/login";
    let session = session(&user, Some("login"), "hello");
    forge_has(
        &user,
        &[
            issue(5, "The login fails", "OPEN"),
            issue(6, "The logout hangs", "OPEN"),
        ],
        &[
            pull("api", 12, branch, "", &[ENDED]),
            pull("api", 13, "logout", "Closes #6", &[]),
        ],
        // Named from another repository, by its whole name.
        &[
            pull("web", 12, branch, "", &[ENDED]),
            pull("web", 14, "logout-page", "Fixes acme/api#6.", &[]),
        ],
    );

    let pieces = pieces_once(&user, "the two pieces", |pieces| pieces.len() == 2);

    let of = |key: &str| {
        let id = format!("ticket {key}");
        pieces.iter().find(|one| one["id"] == id).unwrap()
    };
    let both = |piece| {
        let mut pulls: Vec<(&str, &str)> = held(piece, "pulls", "repository")
            .into_iter()
            .zip(held(piece, "pulls", "key"))
            .collect();
        pulls.sort_unstable();
        pulls
    };
    assert_eq!(both(of("#5")), [("api", "#12"), ("web", "#12")]);
    assert_eq!(held(of("#5"), "sessions", "id"), [session.as_str()]);
    assert_eq!(both(of("#6")), [("api", "#13"), ("web", "#14")]);
}

#[test]
fn a_link_that_is_only_likely_is_not_made() {
    let user = user();
    workspace(&user, "login", None);
    let issues = [
        issue(5, "The login fails", "OPEN"),
        issue(6, "Change api 12", "OPEN"),
    ];
    // It mentions one, and is titled as another.
    let mentions = pull("api", 12, "fix-login", "See #5.", &[]);
    // It closes an issue of its own repository, which is not the tracker.
    let elsewhere = pull("web", 13, "fix-login", "Closes #5", &[]);
    forge_has(&user, &issues, &[mentions], &[elsewhere]);
    let opened = user.received_requests("session/new").len();
    let reader = session(&user, Some("login"), "hello");
    let (url, authorization) = server_of(&user, opened);
    let read = Mcp::initialize(&url, &authorization)
        .call("tickets", json!({"action": "show", "ticket": "#5"}));
    assert!(!read.error, "{}", read.text);

    let pieces = pieces_once(&user, "five pieces", |pieces| pieces.len() == 5);

    for piece in &pieces {
        let parts = ["tickets", "pulls", "sessions"]
            .iter()
            .map(|list| piece[*list].as_array().unwrap().len());
        assert_eq!(parts.sum::<usize>(), 1, "{piece}");
    }
    let state = |id: &str| &pieces.iter().find(|one| one["id"] == id).unwrap()["state"];
    assert_eq!(state("ticket #5"), "to_do");
    assert_eq!(state(&format!("session {reader}")), "in_progress");
}

#[test]
fn a_piece_goes_from_to_do_to_done_and_each_change_is_told_once() {
    let user = user();
    let login = |state: &str| issue(5, "The login fails", state);
    forge_has(&user, &[login("OPEN")], &[], &[]);
    let one = |state: &'static str| {
        let pieces = pieces_once(&user, state, |all| {
            all.len() == 1 && all[0]["state"] == state
        });
        pieces[0].clone()
    };
    assert_eq!(
        one("to_do")["doing"],
        json!({"code": "to_do", "says": "To do"})
    );
    let watch = user.watch(&["--after", "0"]);
    let told = || {
        let events = watch.within(Duration::from_secs(2));
        let ours = |event: &&Value| event["name"] == "project.work_changed";
        let told: Vec<Value> = events
            .iter()
            .filter(ours)
            .map(|event| event["data"].clone())
            .collect();
        told
    };
    told();

    workspace(&user, "login", Some("#5"));
    assert_eq!(told(), [json!({"project": "app"})]);
    assert_eq!(
        one("in_progress")["doing"],
        json!({"code": "in_progress", "says": "In progress"})
    );
    // A round that finds the same says nothing.
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    assert_eq!(told(), Vec::<Value>::new());

    let mut merged = pull("api", 12, "app/login", "", &[ENDED]);
    merged["state"] = "MERGED".into();
    forge_has(&user, &[login("OPEN")], &[merged.clone()], &[]);
    one("in_progress");
    forge_has(&user, &[login("CLOSED")], &[merged], &[]);
    let done = one("done");
    assert_eq!(done["doing"]["code"], "done", "{done}");
    assert_eq!(done["doing"]["says"], "Done", "{done}");
    assert!(done["doing"]["at"].as_u64().is_some(), "{done}");
    assert_eq!(work(&user)["counts"]["done"], 1);
}

#[test]
fn a_bot_s_task_names_its_piece_and_says_it_waits_for_the_user() {
    let user = user();
    forge_has(
        &user,
        &[issue(5, "The login fails", "OPEN")],
        &[pull("api", 12, "fix-login", "", &[ENDED])],
        &[],
    );
    assert_eq!(work(&user)["counts"]["waiting_for_you"], 0);
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full"}),
        )
        .unwrap();
    let bot = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": bot, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let added = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "#5: Sign in again", "ticket": "#5",
            "pull": "https://github.com/acme/api/pull/12", "state": "waiting_for_you"}),
    );
    assert!(!added.error, "{}", added.text);

    let waits = |pieces: &[Value]| pieces.len() == 1 && pieces[0]["state"] == "waiting_for_you";
    let pieces = pieces_once(&user, "the piece of the task", waits);

    let piece = &pieces[0];
    assert_eq!(piece["asks"], Value::Null, "it only says that it waits");
    // The key it holds is not said twice.
    assert_eq!(piece["title"], "Sign in again", "{piece}");
    assert_eq!(
        piece["doing"],
        json!({"code": "you", "says": "Waits for you"})
    );
    assert_eq!(held(piece, "tickets", "key"), ["#5"]);
    assert_eq!(held(piece, "pulls", "key"), ["#12"]);
    assert_eq!(held(piece, "tasks", "bot"), [bot.as_str()]);
    let ran = user.run(&["project", "work", "app"]);
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        "Waiting for you\n  Sign in again (#5, api #12)\n"
    );
    assert_eq!(
        work(&user)["bots"],
        json!([{"id": bot, "name": "Ada", "machine": null, "open": 1}])
    );

    // What it asks is answered on its own card.
    let question = json!({"question": "Keep the old sign-in?\nTwo people use it."});
    let asked = mcp.call("ask", question);
    assert!(!asked.error, "{}", asked.text);
    let pieces = pieces_once(&user, "what it asks", |pieces| {
        waits(pieces) && !pieces[0]["asks"].is_null()
    });
    assert_eq!(
        pieces[0]["asks"],
        json!({"agent": bot, "machine": null, "text": "Keep the old sign-in?"})
    );
}

#[test]
fn the_bots_of_a_project_are_those_that_cover_it_who_has_work_there_first() {
    let user = user();
    let other = user.path("work/other");
    user.git_init(&other);
    std::fs::write(other.join("README.md"), "other\n").unwrap();
    user.git(&other, &["add", "."]);
    user.git(&other, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": other, "name": "other"}))
        .unwrap();
    for (name, scope) in [
        ("Ada", json!("all")),
        ("Bea", json!(["other"])),
        ("Cleo", json!(["app"])),
    ] {
        let look = json!({"colour": "#3b82f6"});
        user.call(
            "bot.create",
            json!({"name": name, "look": look, "scope": scope}),
        )
        .unwrap();
    }
    let named = || {
        let work = work(&user);
        let bots = work["bots"].as_array().unwrap().iter();
        bots.map(|bot| {
            (
                bot["name"].as_str().unwrap().to_owned(),
                bot["open"].clone(),
            )
        })
        .collect::<Vec<_>>()
    };
    assert_eq!(
        named(),
        [("Ada".into(), json!(0)), ("Cleo".into(), json!(0))]
    );

    let listed = user.call("bot.list", json!({})).unwrap();
    let bots = listed["bots"].as_array().unwrap();
    let cleo = bots.iter().find(|bot| bot["name"] == "Cleo").unwrap();
    let cleo = cleo["id"].as_str().unwrap();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": cleo, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let added = Mcp::initialize(&url, &authorization).call(
        "bot_task",
        json!({"action": "add", "title": "Sign in again", "ticket": "https://github.com/acme/api/issues/5"}),
    );
    assert!(!added.error, "{}", added.text);

    eventually("who has work there comes first", || {
        named() == [("Cleo".into(), json!(1)), ("Ada".into(), json!(0))]
    });
}

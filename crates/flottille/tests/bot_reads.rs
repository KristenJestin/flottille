//! A bot reads to understand (#2130, `docs/bots.md`, "Its tools of work are at the margin"): a file
//! the user points to, a file of a project of its scope, it reads itself with `fs_read`, `fs_list`
//! and `search`, judged by the gate like any agent's read. A read naming a project of its scope, or
//! a full path in one, is made in that project's main checkout, as that project's sessions read
//! there. Against the real daemon with the fake ACP agent, throwaway projects and temporary XDG
//! folders.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

fn user() -> User {
    scripted(User::with_fake_agent())
}

fn scripted(user: User) -> User {
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello from the bot."}]}
    ]}));
    for name in ["app", "kit"] {
        project(&user, name);
    }
    user
}

/// A git repository in `folder` with a README holding `text`, committed.
fn repository(user: &User, folder: &std::path::Path, text: &str) {
    user.git_init(folder);
    std::fs::write(folder.join("README.md"), format!("{text}\n")).unwrap();
    user.git(folder, &["add", "."]);
    user.git(folder, &["commit", "--quiet", "-m", "start"]);
}

/// A project `name` over a throwaway repository with one commit: its folder.
fn project(user: &User, name: &str) -> PathBuf {
    let folder = user.path(&format!("work/{name}"));
    repository(user, &folder, &format!("The {name} readme."));
    user.call("project.add", json!({"folder": folder, "name": name}))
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

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

/// The bot Ada in Ask, its scope `app`, once it answered its first message: its MCP session.
fn bot(user: &User) -> Mcp {
    bot_in(user, "ask", json!(["app"]))
}

/// The bot Ada in `mode`, its scope `scope`, once it answered its first message: its MCP session.
fn bot_in(user: &User, mode: &str, scope: Value) -> Mcp {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": mode, "scope": scope}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["name"] == "agent.message")
    });
    Mcp::initialize(&url, &authorization)
}

/// A session the user opens in `app`'s main checkout, in `mode`, its first turn ended: its MCP
/// session.
fn session_in_app(user: &User, mode: &str) -> Mcp {
    let opened = user.received_requests("session/new").len();
    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("the session's turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    user.call("agent.mode", json!({"agent": id, "mode": mode}))
        .unwrap();
    Mcp::initialize(&url, &authorization)
}

fn requests(user: &User) -> Vec<Value> {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .clone()
}

/// A call held for the user: its request's number.
fn held(answer: &Answer) -> u64 {
    assert!(!answer.error, "{}", answer.text);
    let rest = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .unwrap_or_else(|| panic!("not held: {}", answer.text));
    rest.split_once('.').unwrap().0.parse().unwrap()
}

/// What a call came to: read, held for the user, or refused.
fn outcome(answer: &Answer) -> &'static str {
    if answer.error {
        "refused"
    } else if answer.text.starts_with("Waiting for the user's approval") {
        "held"
    } else {
        "read"
    }
}

#[test]
fn a_bot_in_ask_reads_a_downloaded_file_once_the_user_approves_its_one_request() {
    let user = user();
    let mcp = bot(&user);
    let downloaded = user.path("Downloads/notes.txt");
    std::fs::create_dir_all(downloaded.parent().unwrap()).unwrap();
    std::fs::write(&downloaded, "Ship the export on Friday.\n").unwrap();

    let read = mcp.call("fs_read", json!({"path": downloaded.to_str().unwrap()}));

    let number = held(&read);
    let listed = requests(&user);
    assert_eq!(listed.len(), 1, "{listed:#?}");
    assert_eq!(listed[0]["tool"], "fs_read");
    assert_eq!(listed[0]["held_by"], "user");
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    let id = format!("approval-{number}");
    eventually("the read delivered", || {
        store(&user).delivery(&id).unwrap().is_some()
    });
    let body = store(&user).delivery(&id).unwrap().unwrap().body;
    assert!(body.contains("Ship the export on Friday."), "{body}");
    assert!(requests(&user).is_empty());
}

#[test]
fn a_file_of_a_project_of_its_scope_is_read_without_a_request() {
    let user = user();
    let mcp = bot(&user);
    let app = user.path("work/app");

    let read = mcp.call(
        "fs_read",
        json!({"path": app.join("README.md").to_str().unwrap()}),
    );
    let listed = mcp.call("fs_list", json!({"path": app.to_str().unwrap()}));
    let found = mcp.call(
        "search",
        json!({"pattern": "app readme", "repository": app.to_str().unwrap()}),
    );

    assert!(!read.error, "{}", read.text);
    assert!(read.text.contains("The app readme."), "{}", read.text);
    assert!(!listed.error, "{}", listed.text);
    assert!(listed.text.contains("README.md"), "{}", listed.text);
    assert!(!found.error, "{}", found.text);
    assert!(found.text.contains("README.md:1"), "{}", found.text);
    assert!(requests(&user).is_empty(), "{:#?}", requests(&user));
}

#[test]
fn a_file_of_a_project_out_of_its_scope_is_asked_for_as_any_read_outside() {
    let user = user();
    let mcp = bot(&user);
    let kit = user.path("work/kit/README.md");

    let read = mcp.call("fs_read", json!({"path": kit.to_str().unwrap()}));

    held(&read);
    assert_eq!(requests(&user).len(), 1);
}

#[test]
fn a_bot_reads_a_project_of_its_scope_by_its_name_and_what_search_answers_reads_back() {
    let user = user();
    let mcp = bot(&user);

    let found = mcp.call("search", json!({"pattern": "app readme", "project": "app"}));
    let path = found.text.lines().find_map(|line| line.split_once(":1:"));
    let (path, _) = path.unwrap_or_else(|| panic!("no match in {}", found.text));
    let read = mcp.call("fs_read", json!({"project": "app", "path": path}));
    let listed = mcp.call("fs_list", json!({"project": "app", "path": "."}));

    assert!(!found.error, "{}", found.text);
    assert!(read.text.contains("The app readme."), "{}", read.text);
    assert!(listed.text.contains("README.md"), "{}", listed.text);
    assert!(requests(&user).is_empty(), "{:#?}", requests(&user));
}

#[test]
fn a_read_naming_a_project_out_of_its_scope_is_refused_and_a_session_names_none() {
    let user = user();
    let mcp = bot(&user);

    let read = mcp.call("fs_read", json!({"project": "kit", "path": "README.md"}));

    assert!(read.error, "{}", read.text);
    assert!(
        read.text
            .starts_with("refused: kit is not in this bot's scope (app)"),
        "{}",
        read.text
    );
    let session = session_in_app(&user, "full");
    let read = session.call("fs_read", json!({"project": "kit", "path": "README.md"}));
    assert!(read.error, "{}", read.text);
    assert!(
        read.text
            .starts_with("refused: only a bot names another project to fs_read"),
        "{}",
        read.text
    );
    assert!(requests(&user).is_empty(), "{:#?}", requests(&user));
}

#[test]
fn search_on_the_folder_of_a_project_of_two_repositories_searches_both() {
    let user = user();
    let shop = user.path("work/shop");
    repository(&user, &shop.join("api"), "The api readme.");
    repository(&user, &shop.join("web"), "The web readme.");
    user.call("project.add", json!({"folder": shop, "name": "shop"}))
        .unwrap();
    let mcp = bot_in(&user, "ask", json!(["shop"]));

    let found = mcp.call(
        "search",
        json!({"pattern": "readme", "repository": shop.to_str().unwrap()}),
    );

    assert!(!found.error, "{}", found.text);
    assert!(found.text.contains("api/README.md:1"), "{}", found.text);
    assert!(found.text.contains("web/README.md:1"), "{}", found.text);
    assert!(requests(&user).is_empty(), "{:#?}", requests(&user));
}

#[test]
fn a_path_from_home_into_a_project_of_its_scope_is_read_without_a_request() {
    let user = user();
    // The test's home is `home/`: `~/lab` is `lab`'s folder.
    let lab = user.path("home/lab");
    repository(&user, &lab, "The lab readme.");
    user.call("project.add", json!({"folder": lab, "name": "lab"}))
        .unwrap();
    let mcp = bot_in(&user, "ask", json!(["lab"]));

    let read = mcp.call("fs_read", json!({"path": "~/lab/README.md"}));

    assert!(!read.error, "{}", read.text);
    assert!(read.text.contains("The lab readme."), "{}", read.text);
    assert!(requests(&user).is_empty(), "{:#?}", requests(&user));
}

#[test]
fn of_nested_projects_a_full_path_is_read_in_the_deepest() {
    let user = user();
    let docs = user.path("work/app/docs");
    repository(&user, &docs, "The docs readme.");
    user.call("project.add", json!({"folder": docs, "name": "docs"}))
        .unwrap();
    let mcp = bot_in(&user, "ask", json!(["app", "docs"]));

    // In `app`, `docs` is a folder of its repository, which `repository` refuses; in `docs`, it is
    // the project's top.
    let found = mcp.call(
        "search",
        json!({"pattern": "docs readme", "repository": docs.to_str().unwrap()}),
    );

    assert!(!found.error, "{}", found.text);
    assert!(found.text.contains("README.md:1"), "{}", found.text);
    assert!(requests(&user).is_empty(), "{:#?}", requests(&user));
}

/// `.env` in `app`, a link in `app` to a file of `kit` (out of scope), and `app/../kit`: the bot's
/// read of each, in `mode`, ends as a session of `app` in the same mode reading it there. Its
/// outcomes.
fn read_as_a_session_of_app(user: &User, mode: &str) -> Vec<&'static str> {
    let app = user.path("work/app");
    std::fs::write(app.join(".env"), "TOKEN=abc\n").unwrap();
    std::os::unix::fs::symlink(user.path("work/kit/README.md"), app.join("kit-readme")).unwrap();
    let paths = [
        app.join(".env"),
        app.join("kit-readme"),
        app.join("../kit/README.md"),
    ];
    let bot = bot_in(user, mode, json!(["app"]));
    let session = session_in_app(user, mode);
    let mut outcomes = Vec::new();
    for path in &paths {
        let path = path.to_str().unwrap();
        let by_bot = bot.call("fs_read", json!({"path": path}));
        let by_session = session.call("fs_read", json!({"path": path}));
        assert_eq!(
            outcome(&by_bot),
            outcome(&by_session),
            "{path}: the bot's {} / the session's {}",
            by_bot.text,
            by_session.text
        );
        outcomes.push(outcome(&by_bot));
    }
    outcomes
}

#[test]
fn in_ask_a_sensitive_file_a_link_out_and_a_dotdot_path_are_asked_for_as_by_a_session() {
    let user = user();

    let outcomes = read_as_a_session_of_app(&user, "ask");

    assert_eq!(outcomes, ["held", "held", "held"]);
}

#[test]
fn in_auto_a_sensitive_file_a_link_out_and_a_dotdot_path_end_as_a_sessions_reads() {
    let user = scripted(User::with_fake_agent().with_allowing_judge());

    let outcomes = read_as_a_session_of_app(&user, "auto");

    // The link and `..` lead out of `app`: the judge decides, as for the session.
    assert_ne!(outcomes[1], "refused");
    assert_ne!(outcomes[2], "refused");
}

#[test]
fn in_full_a_sensitive_file_a_link_out_and_a_dotdot_path_end_as_a_sessions_reads() {
    let user = user();

    let outcomes = read_as_a_session_of_app(&user, "full");

    assert!(!outcomes.contains(&"refused"), "{outcomes:?}");
}

#[test]
fn a_held_read_naming_app_says_app_on_its_card_and_reads_apps_file_once_approved() {
    let user = user();
    std::fs::write(
        user.path("work/app/.env"),
        "# The settings of app.\nPORT=4100\n",
    )
    .unwrap();
    let mcp = bot(&user);

    let read = mcp.call("fs_read", json!({"project": "app", "path": ".env"}));

    let number = held(&read);
    let listed = requests(&user);
    assert_eq!(listed.len(), 1, "{listed:#?}");
    assert_eq!(listed[0]["call"]["project"], "app", "{:#?}", listed[0]);
    assert_eq!(listed[0]["call"]["path"], ".env", "{:#?}", listed[0]);
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    let id = format!("approval-{number}");
    eventually("the read delivered", || {
        store(&user).delivery(&id).unwrap().is_some()
    });
    let body = store(&user).delivery(&id).unwrap().unwrap().body;
    assert!(body.contains("The settings of app."), "{body}");
}

#[test]
fn an_empty_or_null_project_is_no_project_for_a_bot_and_for_a_session() {
    let user = user();
    let mcp = bot(&user);
    let readme = user.path("work/app/README.md");
    let session = session_in_app(&user, "ask");

    for project in [json!(""), json!(null)] {
        let by_bot = mcp.call(
            "fs_read",
            json!({"project": project, "path": readme.to_str().unwrap()}),
        );
        let by_session = session.call("fs_read", json!({"project": project, "path": "README.md"}));
        for read in [by_bot, by_session] {
            assert!(!read.error, "{project}: {}", read.text);
            assert!(read.text.contains("The app readme."), "{}", read.text);
        }
    }
    assert!(requests(&user).is_empty(), "{:#?}", requests(&user));
}

#[test]
fn a_path_through_a_link_and_dotdot_is_resolved_as_written_not_read_in_app() {
    let user = user();
    let kit_sub = user.path("work/kit/sub");
    std::fs::create_dir_all(&kit_sub).unwrap();
    let app = user.path("work/app");
    std::os::unix::fs::symlink(&kit_sub, app.join("into-kit")).unwrap();
    let mcp = bot(&user);
    let session = session_in_app(&user, "ask");
    // Without the disk it is `app/README.md`; the link followed first, it is `kit/README.md`.
    let path = app.join("into-kit/../README.md");
    let path = path.to_str().unwrap();

    let by_bot = mcp.call("fs_read", json!({"path": path}));
    let by_session = session.call("fs_read", json!({"path": path}));

    assert_eq!(outcome(&by_bot), "held", "{}", by_bot.text);
    assert_eq!(outcome(&by_session), "held", "{}", by_session.text);
}

#[test]
fn an_unknown_project_is_said_unknown_and_a_broken_one_broken() {
    let user = user();
    std::fs::write(user.project_file("kit"), "this is not = = toml\n").unwrap();
    let mcp = bot_in(&user, "ask", json!("all"));

    let unknown = mcp.call("fs_read", json!({"project": "nope", "path": "README.md"}));
    let broken = mcp.call("fs_read", json!({"project": "kit", "path": "README.md"}));

    assert!(unknown.error, "{}", unknown.text);
    assert_eq!(unknown.text, "refused: no project named nope");
    assert!(broken.error, "{}", broken.text);
    assert!(broken.text.starts_with("refused: "), "{}", broken.text);
    assert!(!broken.text.contains("no project named"), "{}", broken.text);
    assert!(!broken.text.contains("another machine"), "{}", broken.text);
    assert!(requests(&user).is_empty(), "{:#?}", requests(&user));
}

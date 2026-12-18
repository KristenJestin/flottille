//! A bot's scope (`docs/bots.md`, "Its scope"): the projects it covers, or all, and its leave.
//! Inside it, the bot reads, writes to and ends every root session with no leave per pair, judged
//! in its mode; outside it, it is refused before anything is asked. The gate's requests stay the
//! user's. Against the real daemon with the fake ACP agent and the fake `gh`, throwaway projects
//! and temporary XDG folders.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

/// The sentence a call outside the scope `(app, site)` is refused with, for the project `kit`.
const OUTSIDE: &str = "refused: kit is not in this bot's scope (app, site): the user changes it \
    in the bot's settings";

fn user() -> User {
    let user = User::with_fake_agent().with_fake_gh();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello from the agent."}]}
    ]}));
    for name in ["app", "site", "kit"] {
        project(&user, name);
    }
    user
}

/// A project `name` over a throwaway repository with one commit: its folder.
fn project(user: &User, name: &str) -> PathBuf {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
    folder
}

/// The project `name` on GitHub's `acme/<name>`, its forge and its tracker declared.
fn with_tracker(user: &User, name: &str) {
    on_github(user, name);
    user.call(
        "project.set_settings",
        json!({"name": name,
            "repositories": [{"path": ".", "forge": {"kind": "github", "repository": format!("acme/{name}")}}],
            "tracker": {"kind": "github", "repository": "."}}),
    )
    .unwrap();
}

/// The open issue #1 of `acme/<name>`, titled `title`, for the fake `gh`.
fn issue(name: &str, title: &str) -> Value {
    json!({"1": {"number": 1, "title": title, "state": "OPEN", "body": "About it",
        "url": format!("https://github.com/acme/{name}/issues/1"),
        "labels": [], "assignees": [], "comments": []}})
}

/// The project `name` on GitHub's `acme/<name>`, its forge declared.
fn on_github(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git(
        &folder,
        &[
            "remote",
            "add",
            "origin",
            &format!("git@github.com:acme/{name}.git"),
        ],
    );
    user.call(
        "project.set_settings",
        json!({"name": name,
            "repositories": [{"path": ".", "forge": {"kind": "github", "repository": format!("acme/{name}")}}]}),
    )
    .unwrap();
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

fn shown(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone()
}

/// A session the user opens in `project`, titled `title`, its first turn ended: its id.
fn root(user: &User, project: &str, title: &str) -> String {
    let started = user
        .call("agent.run", json!({"project": project, "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the turn's end", || shown(user, &id)["state"] == "idle");
    user.call("agent.rename", json!({"agent": id, "title": title}))
        .unwrap();
    id
}

/// The bot Ada, at home in `app`, in `mode`, its scope `scope`, once it answered its first
/// message: its id and its MCP session.
fn bot(user: &User, mode: &str, scope: Value) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "home": "app", "mode": mode}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    user.call("bot.set", json!({"bot": id, "scope": scope}))
        .unwrap();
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
    (id, Mcp::initialize(&url, &authorization))
}

fn requests(user: &User) -> Vec<Value> {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .clone()
}

/// The bodies of the `session_send` messages delivered to `agent`.
fn written_to(user: &User, agent: &str) -> Vec<String> {
    store(user)
        .last_deliveries(agent, 32)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == "session")
        .map(|delivery| delivery.body)
        .collect()
}

fn passed(answer: &Answer) -> &str {
    assert!(!answer.error, "{}", answer.text);
    assert!(!answer.text.starts_with("Waiting for"), "{}", answer.text);
    &answer.text
}

/// A call held for the user, judged in the bot's mode and asking no leave: its one request.
fn judged_card(user: &User, answer: &Answer, tool: &str) -> Value {
    assert!(
        answer.text.starts_with("Waiting for the user's approval"),
        "{}",
        answer.text
    );
    let requests = requests(user);
    assert_eq!(requests.len(), 1, "{requests:#?}");
    assert_eq!(requests[0]["tool"], tool);
    assert_eq!(requests[0]["class"], "judge", "{:#?}", requests[0]);
    let reasons = requests[0]["reasons"].to_string();
    assert!(!reasons.contains("the user lets it"), "{reasons}");
    assert!(!reasons.contains("the user decides"), "{reasons}");
    requests[0].clone()
}

fn refused_outside(user: &User, answer: &Answer) {
    assert!(answer.error, "{}", answer.text);
    assert_eq!(answer.text, OUTSIDE);
    assert!(requests(user).is_empty());
}

#[test]
fn bot_set_takes_a_scope_and_bot_show_gives_it_with_the_home_always_in_it() {
    let user = user();
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "home": "app"}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    // A new bot covers all projects.
    assert_eq!(made["bot"]["scope"], "all");

    user.call("bot.set", json!({"bot": id, "scope": ["site"]}))
        .unwrap();
    let scope =
        |user: &User| user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["scope"].clone();
    assert_eq!(scope(&user), json!(["app", "site"]));

    user.call("bot.set", json!({"bot": id, "scope": "all"}))
        .unwrap();
    assert_eq!(scope(&user), "all");

    let (code, said) = user
        .call("bot.set", json!({"bot": id, "scope": ["ghost"]}))
        .unwrap_err();
    assert_eq!(code, "not-found", "{said}");
    assert_eq!(scope(&user), "all");

    // A new home joins the scope; the old one stays, as the user left it.
    user.call("bot.set", json!({"bot": id, "scope": ["site"]}))
        .unwrap();
    user.call("bot.set", json!({"bot": id, "home": "kit"}))
        .unwrap();
    assert_eq!(scope(&user), json!(["kit", "app", "site"]));
}

#[test]
fn sessions_lists_the_roots_of_app_and_site_not_of_kit() {
    let user = user();
    let in_app = root(&user, "app", "Rework the login");
    let in_site = root(&user, "site", "Publish the docs");
    let in_kit = root(&user, "kit", "Release the fonts");
    let (_, mcp) = bot(&user, "ask", json!(["app", "site"]));

    let listed = mcp.call("sessions", json!({}));

    let text = passed(&listed);
    assert!(requests(&user).is_empty());
    assert!(text.contains("Rework the login"), "{text}");
    assert!(text.contains(&in_app), "{text}");
    assert!(text.contains("Publish the docs"), "{text}");
    assert!(text.contains(&in_site), "{text}");
    assert!(text.contains("site"), "{text}");
    assert!(!text.contains("Release the fonts"), "{text}");
    assert!(!text.contains(&in_kit), "{text}");
    // Each with its state and its place.
    let line = text.lines().find(|line| line.contains(&in_site)).unwrap();
    assert!(line.contains("idle"), "{line}");
    assert!(line.contains("main"), "{line}");

    let only_site = mcp.call("sessions", json!({"project": "site"}));
    let text = passed(&only_site);
    assert!(text.contains(&in_site), "{text}");
    assert!(!text.contains(&in_app), "{text}");

    let refused = mcp.call("sessions", json!({"project": "kit"}));
    refused_outside(&user, &refused);
}

#[test]
fn session_read_of_a_root_of_site_the_user_opened_passes_with_no_leave_card() {
    let user = user();
    let in_site = root(&user, "site", "Publish the docs");
    let (_, mcp) = bot(&user, "full", json!(["app", "site"]));

    let read = mcp.call("session_read", json!({"session": in_site}));

    let text = passed(&read);
    assert!(text.contains("Hello from the agent."), "{text}");
    assert!(requests(&user).is_empty());
    // By its project and title alike.
    let read = mcp.call(
        "session_read",
        json!({"project": "site", "session": "Publish the docs"}),
    );
    passed(&read);
}

#[test]
fn session_read_of_a_root_of_site_in_ask_is_a_card_judged_as_a_read_not_a_leave() {
    let user = user();
    let in_site = root(&user, "site", "Publish the docs");
    let (_, mcp) = bot(&user, "ask", json!(["app", "site"]));

    let read = mcp.call("session_read", json!({"session": in_site}));

    judged_card(&user, &read, "session_read");
}

#[test]
fn session_send_to_a_root_of_site_asks_no_leave_a_card_in_ask() {
    let user = user();
    let in_site = root(&user, "site", "Publish the docs");
    let (_, mcp) = bot(&user, "ask", json!(["app", "site"]));

    let sent = mcp.call(
        "session_send",
        json!({"session": in_site, "text": "Merge it once green."}),
    );

    judged_card(&user, &sent, "session_send");
    assert!(written_to(&user, &in_site).is_empty());
}

#[test]
fn session_send_to_a_root_of_site_passes_in_full_with_no_leave() {
    let user = user();
    let in_site = root(&user, "site", "Publish the docs");
    let in_app = root(&user, "app", "Rework the login");
    let (_, mcp) = bot(&user, "full", json!(["app", "site"]));

    for to in [&in_site, &in_app] {
        let sent = mcp.call(
            "session_send",
            json!({"session": to, "text": "Merge it once green."}),
        );
        passed(&sent);
        eventually("the message delivered", || {
            written_to(&user, to)
                .iter()
                .any(|body| body.contains("Merge it once green."))
        });
    }
    assert!(requests(&user).is_empty());
}

#[test]
fn agent_stop_on_a_root_of_site_the_bot_did_not_launch_is_judged_in_its_mode() {
    let user = user();
    let in_site = root(&user, "site", "Publish the docs");
    let other = root(&user, "site", "Fix the footer");
    let (id, mcp) = bot(&user, "ask", json!(["app", "site"]));

    // Ask: a card, judged, not held for the user every time.
    let asked = mcp.call("agent_stop", json!({"agent_id": in_site}));
    judged_card(&user, &asked, "agent_stop");
    let number = requests(&user)[0]["number"].as_u64().unwrap();
    user.call("approval.deny", json!({"number": number}))
        .unwrap();
    eventually("the request answered", || requests(&user).is_empty());

    // Full: it ends.
    user.call("bot.set", json!({"bot": id, "mode": "full"}))
        .unwrap();
    let ended = mcp.call("agent_stop", json!({"agent_id": other}));
    let text = passed(&ended);
    assert!(text.contains("Ended the session"), "{text}");
    eventually("the session ended", || {
        shown(&user, &other)["state"] == "ended"
    });
    assert!(requests(&user).is_empty());
}

#[test]
fn session_read_of_a_root_of_kit_is_refused_with_the_scope_sentence_and_no_request() {
    let user = user();
    let in_kit = root(&user, "kit", "Release the fonts");
    let (_, mcp) = bot(&user, "full", json!(["app", "site"]));

    refused_outside(&user, &mcp.call("session_read", json!({"session": in_kit})));
    refused_outside(
        &user,
        &mcp.call(
            "session_read",
            json!({"project": "kit", "session": "Release the fonts"}),
        ),
    );
    // A title not found there lists nothing of kit's either.
    refused_outside(
        &user,
        &mcp.call(
            "session_read",
            json!({"project": "kit", "session": "Nothing"}),
        ),
    );
    refused_outside(
        &user,
        &mcp.call("session_send", json!({"session": in_kit, "text": "Hello."})),
    );
    refused_outside(&user, &mcp.call("agent_stop", json!({"agent_id": in_kit})));
    assert!(written_to(&user, &in_kit).is_empty());
    assert_eq!(shown(&user, &in_kit)["state"], "idle");
}

#[test]
fn forge_with_project_site_acts_there_and_with_kit_is_refused() {
    let user = user();
    on_github(&user, "site");
    on_github(&user, "kit");
    user.gh_script(json!({"pulls": {"acme/site": {
        "site/docs": {"number": 12, "title": "Publish the docs", "state": "OPEN",
            "isDraft": false, "baseRefName": "main",
            "url": "https://github.com/acme/site/pull/12"}}}}));
    let (_, mcp) = bot(&user, "full", json!(["app", "site"]));

    let listed = mcp.call("forge", json!({"action": "list", "project": "site"}));

    let text = passed(&listed);
    assert!(text.contains("#12"), "{text}");
    assert!(text.contains("Publish the docs"), "{text}");
    refused_outside(
        &user,
        &mcp.call("forge", json!({"action": "list", "project": "kit"})),
    );
    refused_outside(
        &user,
        &mcp.call("workspace", json!({"action": "list", "project": "kit"})),
    );
    let workspaces = mcp.call("workspace", json!({"action": "list", "project": "site"}));
    passed(&workspaces);
}

#[test]
fn with_scope_all_a_project_registered_afterwards_is_reached() {
    let user = user();
    let (_, mcp) = bot(&user, "full", json!("all"));
    project(&user, "late");
    let in_late = root(&user, "late", "Start the late one");

    let read = mcp.call("session_read", json!({"session": in_late}));

    let text = passed(&read);
    assert!(text.contains("Hello from the agent."), "{text}");
    let listed = mcp.call("sessions", json!({}));
    assert!(passed(&listed).contains(&in_late));
}

#[test]
fn a_child_of_a_session_of_app_is_refused_by_session_read() {
    let user = user();
    let opened = user.received_requests("session/new").len();
    let lead = root(&user, "app", "Lead the work");
    let (url, authorization) = server_of(&user, opened);
    let lead_mcp = Mcp::initialize(&url, &authorization);
    let launched = lead_mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "worker", "brief": "Write the tests."}),
    );
    let child = passed(&launched)
        .split(|c: char| !c.is_ascii_hexdigit())
        .find(|word| word.len() == 12)
        .unwrap()
        .to_owned();
    assert_ne!(child, lead);
    let (_, mcp) = bot(&user, "full", json!(["app", "site"]));

    let refused = mcp.call("session_read", json!({"session": child}));

    assert!(refused.error, "{}", refused.text);
    assert!(
        refused.text.contains("is a child agent, not a session"),
        "{}",
        refused.text
    );
    let refused = mcp.call("agent_stop", json!({"agent_id": child}));
    assert!(
        refused.text.contains("is a child of another session"),
        "{}",
        refused.text
    );
    assert!(requests(&user).is_empty());
}

#[test]
fn a_gate_request_of_a_session_stays_the_users_the_bot_has_no_approval_answer() {
    let user = user();
    let (_, mcp) = bot(&user, "ask", json!("all"));

    assert!(!mcp.names().iter().any(|name| name == "approval_answer"));
    assert!(mcp.names().iter().any(|name| name == "sessions"));
    assert!(mcp.names().iter().any(|name| name == "agent_stop"));
    // It launches sessions, the user's (`bot_sessions`), never a child.
    assert!(mcp.names().iter().any(|name| name == "agent_launch"));
    let answered = mcp.call(
        "approval_answer",
        json!({"request_id": 1, "decision": "deny", "why": "No."}),
    );
    assert!(answered.error, "{}", answered.text);
}

#[test]
fn tickets_with_in_project_site_reads_its_tracker_and_with_kit_is_refused() {
    let user = user();
    with_tracker(&user, "site");
    with_tracker(&user, "kit");
    user.gh_script(json!({"issues": {
        "acme/site": issue("site", "The docs are out of date"),
        "acme/kit": issue("kit", "The fonts are blurry")}}));
    let (_, mcp) = bot(&user, "full", json!(["app", "site"]));

    let listed = mcp.call("tickets", json!({"action": "list", "in_project": "site"}));

    let text = passed(&listed);
    assert!(text.contains("The docs are out of date"), "{text}");
    assert!(!text.contains("The fonts are blurry"), "{text}");
    refused_outside(
        &user,
        &mcp.call("tickets", json!({"action": "list", "in_project": "kit"})),
    );
}

#[test]
fn a_session_that_is_no_bot_naming_another_project_is_refused() {
    let user = user();
    with_tracker(&user, "app");
    let opened = user.received_requests("session/new").len();
    root(&user, "app", "Rework the login");
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);

    for (tool, args) in [
        ("forge", json!({"action": "list", "project": "site"})),
        ("workspace", json!({"action": "list", "project": "site"})),
        ("tickets", json!({"action": "list", "in_project": "site"})),
        ("routine", json!({"action": "list", "project": "site"})),
    ] {
        let refused = mcp.call(tool, args);
        assert!(refused.error, "{tool}: {}", refused.text);
        assert!(
            refused.text.starts_with(&format!(
                "refused: only a bot names another project to {tool}"
            )),
            "{tool}: {}",
            refused.text
        );
    }
    assert!(requests(&user).is_empty());
}

#[test]
fn a_bot_cannot_read_write_to_or_end_another_bot() {
    let user = user();
    let other = user
        .call(
            "bot.create",
            json!({"name": "Grace", "look": {"colour": "#3b82f6"}, "home": "app"}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (_, mcp) = bot(&user, "full", json!("all"));

    for (tool, args) in [
        ("session_read", json!({"session": other})),
        (
            "session_send",
            json!({"session": other, "text": "Stop now."}),
        ),
        ("agent_stop", json!({"agent_id": other})),
    ] {
        let refused = mcp.call(tool, args);
        assert!(refused.error, "{tool}: {}", refused.text);
        assert!(
            refused.text.contains("is a bot, not a session"),
            "{tool}: {}",
            refused.text
        );
    }
    assert!(requests(&user).is_empty());
    assert!(
        !passed(&mcp.call("sessions", json!({}))).contains(&other),
        "a bot is listed among the sessions"
    );
    let listed = user.call("bot.list", json!({})).unwrap()["bots"].clone();
    assert!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .any(|bot| bot["id"] == other.as_str() && bot["state"] != "offline"),
        "{listed}"
    );
}

//! A vault entry's group (#1762, `docs/vault.md`, "An entry"): one optional group of the user's per
//! entry, which orders what an agent's `vault list` gives and filters it, and which an agent's ask
//! may propose. Against the real daemon with the fake ACP agent and the in-memory keyring the tests'
//! configuration chooses; no real agent, keyring or site is reached.

use crate::common;

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::json;

/// A project `name` over a throwaway repository.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

fn set(user: &User, name: &str, group: Option<&str>, project: Option<&str>) {
    user.call(
        "vault.set",
        json!({"name": name, "secret": format!("{name}-s3cret-value"), "group": group,
            "project": project, "description": format!("The account {name}"),
            "url": format!("https://{name}.example.com/login")}),
    )
    .unwrap();
}

/// A root agent of `app` and the client of its tools.
fn agent(user: &User) -> Mcp {
    user.fake_script(json!({"turns": [{"when": "start", "do": [{"say": "ready"}]}]}));
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, 0);
    Mcp::initialize(&url, &authorization)
}

/// The entries' names in the order a list says them, from the lines `- <name>…`.
fn names(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.strip_prefix("- "))
        .map(|line| line.split(':').next().unwrap_or(line).to_owned())
        .collect()
}

#[test]
fn an_agents_vault_list_filtered_by_a_group_gives_that_group_s_entries_alone() {
    let user = User::with_fake_agent();
    project(&user, "app");
    project(&user, "web");
    set(
        &user,
        "acme-preview-sales-1",
        Some("Preview accounts"),
        None,
    );
    set(&user, "tools-key", None, None);
    set(&user, "acme-dev-sso", Some("Dev SSO"), Some("app"));
    set(
        &user,
        "acme-preview-admin",
        Some("Preview accounts"),
        Some("app"),
    );
    set(&user, "app-notes", None, Some("app"));
    set(&user, "web-preview", Some("Preview accounts"), Some("web"));
    let mcp = agent(&user);

    // Every project's first, then the project's own; by group within each, those with none last.
    let all = mcp.call("vault", json!({"action": "list"}));
    assert!(!all.error, "{}", all.text);
    assert_eq!(
        names(&all.text),
        [
            "acme-preview-sales-1",
            "tools-key",
            "acme-dev-sso",
            "acme-preview-admin",
            "app-notes"
        ],
        "{}",
        all.text
    );
    // Each with its group, what it is for and its URL.
    assert!(
        all.text.contains(
            "- acme-preview-admin: The account acme-preview-admin\n  group: Preview accounts\n  \
             url: https://acme-preview-admin.example.com/login"
        ),
        "{}",
        all.text
    );

    let group = mcp.call(
        "vault",
        json!({"action": "list", "group": "Preview accounts"}),
    );
    assert!(!group.error, "{}", group.text);
    // Another project's entry of that group is no entry of this agent's.
    assert_eq!(
        names(&group.text),
        ["acme-preview-sales-1", "acme-preview-admin"],
        "{}",
        group.text
    );

    let none = mcp.call("vault", json!({"action": "list", "group": "Nothing"}));
    assert!(!none.error, "{}", none.text);
    assert!(names(&none.text).is_empty(), "{}", none.text);
    assert!(none.text.contains("Nothing"), "{}", none.text);
}

#[test]
fn an_agents_ask_proposing_a_group_carries_it_to_the_request() {
    let user = User::with_fake_agent();
    project(&user, "app");
    set(&user, "acme-dev-sso", Some("Dev SSO"), Some("app"));
    let mcp = agent(&user);

    let asked = mcp.call(
        "vault",
        json!({"action": "ask", "name": "acme-preview-sales-2", "why": "to sign in to preview",
            "group": "Preview accounts"}),
    );
    assert!(!asked.error, "{}", asked.text);

    let asks = user.call("vault.asks", json!({})).unwrap();
    assert_eq!(asks["asks"][0]["group"], "Preview accounts", "{asks}");
}

#[test]
fn an_entry_s_group_is_saved_trimmed_and_cleared_when_empty() {
    let user = User::with_fake_agent();
    user.call(
        "vault.set",
        json!({"name": "sso", "secret": "ss0-s3cret-value", "group": "  Dev SSO "}),
    )
    .unwrap();
    let listed = user.call("vault.list", json!({})).unwrap();
    assert_eq!(listed["entries"][0]["group"], "Dev SSO", "{listed}");

    user.call("vault.set", json!({"name": "sso", "group": ""}))
        .unwrap();
    let listed = user.call("vault.list", json!({})).unwrap();
    assert!(listed["entries"][0]["group"].is_null(), "{listed}");
}

/// #1935: an agent's list says every URL of an entry and its group, each on a line of its own.
#[test]
fn an_agents_vault_list_shows_every_url_and_the_group() {
    let user = User::with_fake_agent();
    project(&user, "app");
    user.call(
        "vault.set",
        json!({"name": "dev-sso", "secret": "d3v-ss0-s3cret", "group": "Dev SSO",
            "url": ["https://id.example.com/realms/dev/", "https://id.example.com/realms/qa/"]}),
    )
    .unwrap();
    let mcp = agent(&user);

    let listed = mcp.call("vault", json!({"action": "list"}));
    assert!(!listed.error, "{}", listed.text);
    for line in [
        "  group: Dev SSO",
        "  url: https://id.example.com/realms/dev/",
        "  url: https://id.example.com/realms/qa/",
    ] {
        assert!(listed.text.contains(line), "{line}: {}", listed.text);
    }
}

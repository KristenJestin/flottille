//! A project's work across machines (`docs/projects.md`, "Its work"; `docs/remote.md`, "Machines are
//! one"): a session of another machine is in the piece of its ticket, as one of this machine is. A
//! hub served in the test and two daemons, each with its own temporary HOME and XDG folders and fake
//! agents.

use crate::remote::{Machine, eventually, pc_and_server_on};

use crate::common::User;
use serde_json::{Value, json};

/// A project named `name` of the repository `acme/app`, its issues the tracker, on `user`.
fn project(user: &User, name: &str) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/app.git");
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    user.git(
        &folder,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    user.git(&folder, &["push", "--quiet", "origin", "main"]);
    let page = "git@github.com:acme/app.git";
    user.git(&folder, &["remote", "set-url", "origin", page]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
    user.call(
        "project.set_settings",
        json!({"name": name,
            "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}],
            "tracker": {"kind": "github", "repository": "."}, "branch_prefix": "app"}),
    )
    .unwrap();
}

fn round(user: &User, name: &str) {
    user.gh_script(json!({
        "issues": {"acme/app": {"5": {"number": 5, "title": "The export is slow", "state": "OPEN",
            "body": "What it is.", "url": "https://github.com/acme/app/issues/5",
            "createdAt": "2026-10-01T10:00:00Z", "updatedAt": "2999-01-01T00:00:00Z",
            "comments": []}}},
        "pulls": {"acme/app": {"app/there": {"number": 12, "title": "Stream the export",
            "state": "OPEN", "isDraft": false, "headRefName": "app/there", "baseRefName": "main",
            "headRefOid": "aaaaaaa1", "url": "https://github.com/acme/app/pull/12", "body": "",
            "statusCheckRollup": [], "comments": [], "reviews": [],
            "updatedAt": "2999-01-01T00:00:00Z"}}}}));
    user.call("items.refresh", json!({"project": name}))
        .unwrap();
}

/// A session in the new workspace `workspace` of `name`.
fn session(user: &User, name: &str, workspace: &str) -> String {
    let asked = json!({"project": name, "name": workspace, "offline": true});
    user.call("workspace.create", asked).unwrap();
    let asked = json!({"project": name, "workspace": workspace, "message": "hello"});
    let started = user.call("agent.run", asked).unwrap();
    started["agent"]["id"].as_str().unwrap().to_owned()
}

#[test]
fn a_session_of_another_machine_on_the_same_ticket_is_in_the_same_piece() {
    let agents = || User::with_fake_agent().with_fake_gh();
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agents()), agents());
    project(&pc.user, "app");
    // The same project has another name there.
    project(&server.user, "export");
    round(&pc.user, "app");
    let here = session(&pc.user, "app", "here");
    let there = session(&server.user, "export", "there");
    let link = |user: &User, name: &str, workspace: &str| {
        let asked = json!({"project": name, "name": workspace, "ticket": "#5"});
        user.call("workspace.link_ticket", asked).unwrap();
    };
    link(&pc.user, "app", "here");
    eventually("its session there is listed here", || {
        let work = pc.user.call("project.work", json!({"project": "app"}));
        work.unwrap()["pieces"].to_string().contains(&there)
    });
    // Linked once it is known here: the change crosses too.
    link(&server.user, "export", "there");

    let mut last = Value::Null;
    let mut both = vec![here, there.clone()];
    both.sort_unstable();
    eventually("the two sessions in one piece", || {
        last = pc
            .user
            .call("project.work", json!({"project": "app"}))
            .unwrap();
        let pieces = last["pieces"].as_array().unwrap();
        let mut held: Vec<String> = pieces
            .first()
            .into_iter()
            .flat_map(|piece| piece["sessions"].as_array().unwrap())
            .map(|session| session["id"].as_str().unwrap().to_owned())
            .collect();
        held.sort_unstable();
        pieces.len() == 1 && held == both
    });

    let piece = &last["pieces"][0];
    assert_eq!(piece["id"], "ticket #5", "{piece}");
    // The pull request of its branch there is its own, as one of this machine's is.
    assert_eq!(piece["pulls"][0]["key"], "#12", "{piece}");
    let sessions = piece["sessions"].as_array().unwrap();
    let of_server = sessions.iter().find(|one| one["id"] == there).unwrap();
    assert_eq!(of_server["machine"], "server", "{piece}");
}

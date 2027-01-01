//! The sections of a session's rail, in the window (#1690), on GPUI's test platform in front of a
//! real daemon whose agents are the fake ACP agent: every section folds and unfolds by its
//! heading, every one is open at first but Subscriptions, and their headings line up. No window
//! opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use flottille_core::subscription::{NO_DEADLINE, Subscription};
use flottille_window::Shell;
use flottille_window::session::SessionPage;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

/// Each section of the rail: its heading, its name, and the section the heading folds.
const SECTIONS: [(&str, &str, &str); 7] = [
    ("rail-agents-heading", "Agents", "rail-agents"),
    ("rail-workspace-heading", "Workspace", "rail-workspace"),
    ("rail-runs-heading", "Runs", "rail-runs"),
    ("rail-coming-heading", "Coming up", "rail-coming"),
    (
        "rail-subscriptions-heading",
        "Subscriptions",
        "rail-subscriptions",
    ),
    ("rail-leaves-heading", "Write access", "rail-leaves"),
    ("rail-exceptions-heading", "Exceptions", "rail-exceptions"),
];

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The project `app` over a throwaway repository pushed to a throwaway bare remote, with a task,
/// and its ready workspace `w`, on the branch `app/w`.
fn app(user: &User) {
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    let check = folder.join("check.sh");
    std::fs::write(&check, "#!/bin/sh\necho checked\n").unwrap();
    std::fs::set_permissions(&check, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    user.git(&folder, &["add", "README.md", "check.sh"]);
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
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    // A task of the project, which the Runs section offers to run.
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str("\n[tasks.check]\nline = \"./check.sh\"\n");
    std::fs::write(&file, text).unwrap();
    user.call("workspace.create", json!({"project": "app", "name": "w"}))
        .unwrap();
    eventually("the workspace", || {
        user.call("workspace.show", json!({"project": "app", "name": "w"}))
            .unwrap()["state"]
            == "ready"
    });
}

/// A session the user starts in the workspace `w`, its first turn ended: its id and MCP session.
fn root(user: &User) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "w", "message": "hello"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("its first turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization))
}

/// The number of the request a held call waits on.
fn held(text: &str) -> u64 {
    text.strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .map(|(number, _)| number.parse().unwrap())
        .unwrap_or_else(|| panic!("not held: {text}"))
}

/// A session whose rail has every section: its agents, its workspace, a run, a wake, a leave to
/// write to another session, an exception, and a request that waits for the user. Its id and
/// MCP session.
fn everything(user: &User) -> (String, Mcp) {
    app(user);
    let (agent, mcp) = root(user);
    let (other, _) = root(user);
    let (third, _) = root(user);
    let store = Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    // Write access: the user lets it write to another session.
    let send = mcp.call("session_send", json!({"session": other, "text": "Hello."}));
    user.call("approval.approve", json!({"number": held(&send.text)}))
        .unwrap();
    eventually("the leave", || store.has_leave(&agent, &other).unwrap());
    // An exception, and the run it let through.
    let push = mcp.call(
        "run",
        json!({"line": "git push --force origin HEAD:refs/heads/app/w",
            "exception": "a check refuses an old commit the squash drops"}),
    );
    user.call("approval.approve", json!({"number": held(&push.text)}))
        .unwrap();
    eventually("the exception", || {
        store.exception(&agent, "force-push").unwrap().is_some()
    });
    // A run of the project's task, which ends.
    let run = mcp.call("run", json!({"task": "check"}));
    assert!(!run.error, "{}", run.text);
    // A pull request it waits for, written as a restart would find it, and a date it keeps.
    Store::open(&user.path("state/flottille/flottille.db"))
        .unwrap()
        .subscribe(&Subscription {
            id: "sub-1".into(),
            agent: agent.clone(),
            source: "forge".into(),
            target: json!({"project": "app", "repository": ".", "number": 12}),
            events: vec!["checks".into()],
            from: "anyone".into(),
            seen: json!({}),
            created_at: 1,
            expires_at: NO_DEADLINE,
        })
        .unwrap();
    let wake = mcp.call("wake", json!({"minutes": 20, "why": "the deploy"}));
    assert!(!wake.error, "{}", wake.text);
    // A request left waiting for the user.
    let send = mcp.call("session_send", json!({"session": third, "text": "Hello."}));
    held(&send.text);
    (agent, mcp)
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(1000.)));
    (shell, cx)
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn step(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..30 {
        step(cx);
    }
}

fn page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<SessionPage>> {
    shell.read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
}

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn expanded(cx: &mut VisualTestContext, id: &str) -> Option<bool> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.expanded())
    })
}

fn height(cx: &mut VisualTestContext, id: &str) -> f32 {
    cx.update(|window, _| f32::from(window.find(id.to_owned()).bounds().size.height))
}

fn left(cx: &mut VisualTestContext, id: &str) -> f32 {
    cx.update(|window, _| f32::from(window.find(id.to_owned()).bounds().origin.x))
}

/// The window on the session of [`everything`], every section of its rail drawn and at rest.
fn shown<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, Mcp, &'a mut VisualTestContext) {
    let (agent, mcp) = everything(user);
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&agent)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&agent), cx));
    until(&shell, cx, "the session's page shows", |cx| {
        page(&shell, cx).is_some_and(|page| page.read_with(cx, |page, _| page.id() == agent))
    });
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.run_until_parked();
        step(cx);
        let missing: Vec<&str> = SECTIONS
            .iter()
            .filter(|(heading, ..)| !present(cx, heading))
            .map(|(_, name, _)| *name)
            .collect();
        if missing.is_empty() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "sections never drawn: {missing:?}"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    settle(cx);
    (shell, mcp, cx)
}

/// A click on `heading`, its fold seen over frames, and played out.
fn toggle(cx: &mut VisualTestContext, heading: &'static str, section: &str) {
    let before = height(cx, section);
    cx.update(|window, cx| window.click(heading.to_owned(), cx));
    step(cx);
    step(cx);
    let midway = height(cx, section);
    settle(cx);
    let after = height(cx, section);
    assert_ne!(before, after, "{heading} folds or unfolds its section");
    assert!(
        before.min(after) < midway && midway < before.max(after),
        "{heading} moves over frames: {before} → {midway} → {after}"
    );
}

#[gpui_kit::test]
fn every_section_of_the_rail_folds_by_its_heading(cx: &mut TestAppContext) {
    let user = User::with_fake_agent().with_allowing_judge();
    let (_shell, _mcp, cx) = shown(&user, cx);

    // From the top down, each section toggled brings the next heading into the rail's sight,
    // then from the bottom up, each toggled back.
    let mut was = Vec::new();
    for (heading, name, section) in SECTIONS {
        assert_eq!(
            label(cx, &format!("{heading}-title")).as_deref(),
            Some(name)
        );
        let open = expanded(cx, heading).expect("the heading says whether it is open");
        toggle(cx, heading, section);
        assert_eq!(expanded(cx, heading), Some(!open), "{name} toggled");
        was.push(open);
    }
    for ((heading, name, section), open) in SECTIONS.into_iter().zip(was).rev() {
        toggle(cx, heading, section);
        assert_eq!(expanded(cx, heading), Some(open), "{name} toggled back");
    }
}

#[gpui_kit::test]
fn every_section_is_open_by_default_but_subscriptions(cx: &mut TestAppContext) {
    let user = User::with_fake_agent().with_allowing_judge();
    let (_shell, _mcp, cx) = shown(&user, cx);

    for (heading, name, _) in SECTIONS {
        assert_eq!(
            expanded(cx, heading),
            Some(name != "Subscriptions"),
            "{name} at first"
        );
    }
}

#[gpui_kit::test]
fn the_rail_s_headings_are_aligned(cx: &mut TestAppContext) {
    let user = User::with_fake_agent().with_allowing_judge();
    let (_shell, _mcp, cx) = shown(&user, cx);

    let edge = |cx: &mut VisualTestContext, part: &str| -> Vec<(&str, f32)> {
        SECTIONS
            .iter()
            .map(|(heading, name, _)| (*name, left(cx, &format!("{heading}-{part}"))))
            .collect()
    };
    let titles = edge(cx, "title");
    assert!(
        titles.iter().all(|(_, x)| *x == titles[0].1),
        "every name at the same left edge: {titles:?}"
    );
    // In plain words, the count is beside the name and the chevron after them.
    let (counts, chevrons) = (edge(cx, "count"), edge(cx, "chevron"));
    for ((title, count), chevron) in titles.iter().zip(counts).zip(chevrons) {
        assert!(title.1 < count.1 && count.1 <= chevron.1, "{}", title.0);
    }
}

#[gpui_kit::test]
fn a_folded_section_stays_folded_when_the_rail_refreshes(cx: &mut TestAppContext) {
    let user = User::with_fake_agent().with_allowing_judge();
    let (shell, mcp, cx) = shown(&user, cx);

    for (heading, ..) in SECTIONS {
        cx.update(|window, cx| window.click(heading, cx));
        settle(cx);
    }
    // Something new for the rail: another wake.
    let wake = mcp.call("wake", json!({"minutes": 30, "why": "the second deploy"}));
    assert!(!wake.error, "{}", wake.text);
    until(&shell, cx, "the rail lists the new wake", |cx| {
        page(&shell, cx).is_some_and(|page| {
            page.read_with(cx, |page, cx| {
                page.subscriptions(cx)
                    .read(cx)
                    .rows()
                    .iter()
                    .any(|row| row.pull == "the second deploy")
            })
        })
    });
    settle(cx);
    for (heading, name, _) in SECTIONS {
        assert_eq!(
            expanded(cx, heading),
            Some(name == "Subscriptions"),
            "{name} as the user left it"
        );
    }
}

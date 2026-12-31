//! Machines, Projects and Version on the page of the settings (#2708): who works on each machine
//! in two piles, which the mouse or the keyboard spreads and a reader is told whole; what each
//! machine is, does and is called; the projects of a machine; the version, the check and what is
//! for who works on Flottille. On GPUI's test platform in front of real daemons, each with its own
//! temporary HOME and XDG folders and fake agents, and a hub served in the test on 127.0.0.1. No
//! window opens on a screen.

use crate::common::User;
use crate::remote::{Machine, TestHub, pair, pc_and_server_on, set_up};
use crate::window_any_machine::{click, present, project, runner, settle, step, until, window};

use std::time::Duration;

use flottille_window::Shell;
use flottille_window::settings::Reveal;
use flottille_window::settings::frame::SettingsAsPage;
use flottille_window::shell::Selection;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, point, px};
use serde_json::{Value, json};

/// Agents that stay at work until they are ended.
fn busy() -> User {
    let user = runner();
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "On it."}, {"hang": true}]}]}));
    user
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn width(cx: &mut VisualTestContext, id: &str) -> f32 {
    let id = id.to_owned();
    cx.update(|window, _| {
        let found = window.try_find(id);
        found.map_or(0., |found| f32::from(found.bounds().size.width))
    })
}

/// The window of `machine`, the settings being the page, on a subject of it.
fn page<'a>(
    machine: &Machine,
    at: Reveal,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    cx.update(|cx| cx.set_global(SettingsAsPage(true)));
    let (shell, cx) = window(machine, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_settings_at(at, window, cx)
    });
    settle(&shell, cx);
    (shell, cx)
}

/// A session of `project` on the machine of `user`: its id.
fn session(user: &User, project: &str) -> String {
    let params = json!({"project": project, "message": "Look at the tests"});
    let started = user.call("agent.start", params).unwrap();
    started["agent"]["id"].as_str().unwrap().to_owned()
}

/// A bot of the machine of `user`, at work: its id.
fn bot(user: &User, name: &str) -> String {
    let look = json!({"face": {"head": "egg", "colour": "purple", "mouth": true}});
    let made = user
        .call("bot.create", json!({"name": name, "look": look}))
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    user.call("bot.send", json!({"bot": id, "message": "go"}))
        .unwrap();
    id
}

fn state_is(shell: &Entity<Shell>, cx: &mut VisualTestContext, name: &str, words: &str) {
    let id = format!("member-state-{name}");
    until(shell, cx, &format!("{name} says {words}"), |cx| {
        label(cx, &id).as_deref() == Some(words)
    });
}

fn move_to(cx: &mut VisualTestContext, id: Option<&str>) {
    let at = match id.map(str::to_owned) {
        Some(id) => cx.update(|window, _| window.find(id).bounds().center()),
        None => point(px(2.), px(2.)),
    };
    cx.simulate_mouse_move(at, None, Default::default());
}

#[gpui_kit::test]
fn a_session_that_starts_and_ends_elsewhere_moves_the_piles(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(runner()), busy());
    project(&server.user, "app");
    let (shell, cx) = page(&pc, Reveal::Machines, cx);
    state_is(&shell, cx, "server", "On");
    assert!(!present(cx, "member-projects-server"), "nobody works there");

    let id = session(&server.user, "app");
    state_is(&shell, cx, "server", "1 at work");
    settle(&shell, cx);
    assert_eq!(
        label(cx, "member-projects-server").as_deref(),
        Some("Projects: app")
    );
    // A session of the user's has no face.
    assert!(!present(cx, "member-bots-server"));
    assert!(width(cx, "member-projects-server-app") > 20.);

    // It leaves its pile sideways, not at once.
    server
        .user
        .call("agent.stop", json!({"agent": id}))
        .unwrap();
    let mut widths = Vec::new();
    until(&shell, cx, "the pile is gone", |cx| {
        let now = width(cx, "member-projects-server-app");
        now == 0.
    });
    state_is(&shell, cx, "server", "On");
    session(&server.user, "app");
    until(&shell, cx, "it is back", |cx| {
        let now = width(cx, "member-projects-server-app");
        now > 0.
    });
    for _ in 0..40 {
        widths.push(width(cx, "member-projects-server-app"));
        step(&shell, cx);
    }
    assert!(
        widths.iter().any(|now| *now < 20.) && widths.last() > Some(&20.),
        "it unfolds: {widths:?}"
    );
}

#[gpui_kit::test]
fn a_bot_at_work_on_another_machine_has_its_face_there(cx: &mut TestAppContext) {
    let there = runner();
    there.fake_script(json!({"turns": [
        {"when": "LAUNCH", "do": [
            {"mcp": {"tool": "bot_task", "arguments": {"action": "add", "title": "The tests"}}},
            {"mcp": {"tool": "agent_launch", "arguments": {"kind": "led", "task": 1,
                "project": "app", "title": "The tests", "brief": "KEEP AT IT"}}}
        ]},
        {"when": "KEEP AT IT", "do": [{"say": "Reading."}, {"hang": true}]}
    ]}));
    let (_hub, pc, server) = pc_and_server_on(Machine::of(runner()), there);
    project(&server.user, "app");
    let made = server.user.call(
        "bot.create",
        json!({"name": "Edda", "look": {"colour": "#e5534b"}}),
    );
    let id = made.unwrap()["bot"]["id"].as_str().unwrap().to_owned();
    let set = server.user.run(&["bot", "set", "Edda", "--mode", "full"]);
    assert!(set.status.success(), "{set:?}");
    let sent = json!({"bot": id, "message": "LAUNCH"});
    server.user.call("bot.send", sent).unwrap();

    let (shell, cx) = page(&pc, Reveal::Machines, cx);
    until(&shell, cx, "the session it launched is there", |cx| {
        label(cx, "member-projects-server").as_deref() == Some("Projects: app")
    });
    until(&shell, cx, "the face of its bot is there", |cx| {
        label(cx, "member-bots-server").as_deref() == Some("Bots: Edda")
    });
}

#[gpui_kit::test]
fn a_machine_that_is_off_says_so_and_since_when(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(runner()), runner());
    let (shell, cx) = page(&pc, Reveal::Machines, cx);
    state_is(&shell, cx, "server", "On");
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    pc.wait_for("server", "offline");
    state_is(&shell, cx, "server", "Off");

    // Its menu says it in words, with since when; what one can do is under them.
    click(&shell, "member-more-server", cx);
    let said: Vec<String> = (0..6)
        .filter_map(|n| label(cx, &format!("member-says-server-{n}")))
        .collect();
    assert!(
        said.iter().any(|line| line.starts_with("Off since ")),
        "{said:?}"
    );
    assert_eq!(
        label(cx, "member-says-role-server").as_deref(),
        Some("Runs bots and sessions")
    );
    assert!(present(cx, "member-look-server") && present(cx, "member-remove-server"));
}

#[gpui_kit::test]
fn a_machine_of_a_former_version_says_its_number(cx: &mut TestAppContext) {
    let hello = json!({"flottille": "0.0.1", "protocols": [flottille_protocol::PROTOCOL]});
    let older = runner().with_env("FLOTTILLE_TEST_LINK_HELLO", &hello.to_string());
    let (_hub, pc, _server) = pc_and_server_on(Machine::of(runner()), older);
    let (shell, cx) = page(&pc, Reveal::Machines, cx);
    until(&shell, cx, "its version", |cx| {
        label(cx, "member-version-server").as_deref() == Some("0.0.1")
    });
    assert!(!present(cx, "member-version-pc"), "this one is of today");
}

#[gpui_kit::test]
fn a_machine_with_no_bot_has_the_icon_of_a_conversation(cx: &mut TestAppContext) {
    let hub = TestHub::new();
    let (pc, server, desk) = (
        Machine::of(runner()),
        Machine::of(runner()),
        Machine::of(runner()),
    );
    set_up(&hub, &pc);
    pair(&hub, &server, "server", "runner");
    pair(&hub, &desk, "desk", "controller");
    pc.wait_for("server", "online");
    pc.wait_for("desk", "online");
    let (shell, cx) = page(&pc, Reveal::Machines, cx);
    until(&shell, cx, "the three are listed", |cx| {
        present(cx, "member-desk")
    });
    assert_eq!(
        label(cx, "member-runs-server").as_deref(),
        Some("Runs bots and sessions")
    );
    assert_eq!(
        label(cx, "member-runs-desk").as_deref(),
        Some("Answers for you, runs nothing")
    );
    assert!(!present(cx, "member-bots-desk") && !present(cx, "member-projects-desk"));

    // It could run bots: the way is in its menu, a command where the hub is.
    click(&shell, "member-more-desk", cx);
    click(&shell, "member-role-desk", cx);
    assert_eq!(
        label(cx, "machine-guide-command").as_deref(),
        Some("flottille-hub role desk runner")
    );
}

#[gpui_kit::test]
fn a_machine_with_ten_bots_shows_three_and_how_many_more(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server_on(Machine::of(busy()), runner());
    let names: Vec<String> = (1..=10).map(|n| format!("Bot{n}")).collect();
    let ids: Vec<String> = names.iter().map(|name| bot(&pc.user, name)).collect();
    let (shell, cx) = page(&pc, Reveal::Machines, cx);
    state_is(&shell, cx, "pc", "10 at work");
    settle(&shell, cx);
    let shown = |cx: &mut VisualTestContext| {
        ids.iter()
            .filter(|id| width(cx, &format!("member-bots-pc-{id}")) > 20.)
            .count()
    };
    assert_eq!(shown(cx), 3);
    assert_eq!(label(cx, "member-bots-pc-more").as_deref(), Some("+7"));

    // Under the mouse it spreads, over a moment, and shows them all.
    move_to(cx, Some("member-bots-pc"));
    let mut widths = Vec::new();
    for _ in 0..40 {
        step(&shell, cx);
        widths.push(width(cx, "member-bots-pc"));
    }
    assert_eq!(shown(cx), 10);
    assert!(!present(cx, "member-bots-pc-more"));
    let (least, most) = (widths[0], *widths.last().unwrap());
    assert!(
        widths.iter().any(|now| *now > least && *now < most),
        "it spreads: {widths:?}"
    );
    move_to(cx, None);
    settle(&shell, cx);
    assert_eq!(shown(cx), 3);
}

/// The Tab key: the platform goes to the next stop.
fn next(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("tab");
    cx.update(|window, cx| window.focus_next(cx));
    settle(shell, cx);
}

#[gpui_kit::test]
fn the_piles_are_read_whole_and_spread_by_the_keyboard(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server_on(Machine::of(busy()), runner());
    let names = ["Ada", "Basil", "Cleo", "Dora"];
    let ids: Vec<String> = names.iter().map(|name| bot(&pc.user, name)).collect();
    let (shell, cx) = page(&pc, Reveal::Machines, cx);
    state_is(&shell, cx, "pc", "4 at work");
    settle(&shell, cx);
    // A reader is told the four, whatever is shown.
    let said = label(cx, "member-bots-pc").unwrap();
    assert!(said.starts_with("Bots: "), "{said}");
    assert!(names.iter().all(|name| said.contains(name)), "{said}");
    let fourth = |cx: &mut VisualTestContext| {
        let shown = |id: &&String| present(cx, &format!("member-bots-pc-{id}"));
        ids.iter().filter(shown).count()
    };
    assert_eq!(fourth(cx), 3);

    let mut spread = false;
    for _ in 0..80 {
        next(&shell, cx);
        spread = fourth(cx) == 4;
        if spread {
            break;
        }
    }
    assert!(spread, "the Tab key reaches the pile");
    next(&shell, cx);
    assert_eq!(fourth(cx), 3, "it closes as the keyboard leaves it");
}

#[gpui_kit::test]
fn a_pile_spreads_at_once_with_reduced_motion(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server_on(Machine::of(busy()), runner());
    let ids: Vec<String> = ["Ada", "Basil", "Cleo", "Dora"]
        .map(|name| bot(&pc.user, name))
        .to_vec();
    let (shell, cx) = page(&pc, Reveal::Machines, cx);
    state_is(&shell, cx, "pc", "4 at work");
    settle(&shell, cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    move_to(cx, Some("member-bots-pc"));
    step(&shell, cx);
    step(&shell, cx);
    for id in &ids {
        assert!(width(cx, &format!("member-bots-pc-{id}")) > 29.);
    }
}

#[gpui_kit::test]
fn the_name_the_picture_and_the_colour_of_a_machine_change_together(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server_on(Machine::of(runner()), runner());
    let (shell, cx) = page(&pc, Reveal::Machines, cx);
    until(&shell, cx, "the server is listed", |cx| {
        present(cx, "member-server")
    });
    click(&shell, "member-more-server", cx);
    click(&shell, "member-look-server", cx);
    assert!(present(cx, "machine-look"));
    // Nothing changed yet: nothing to save.
    click(&shell, "machine-look-save", cx);
    assert!(present(cx, "machine-look-save"));

    let field = shell.read_with(cx, |shell, cx| {
        let section = shell.machines().read(cx);
        section.rename_field().unwrap().clone()
    });
    cx.update(|window, cx| {
        field.update(cx, |field, cx| field.set_value("attic", window, cx));
    });
    settle(&shell, cx);
    click(&shell, "machine-look-icon-laptop", cx);
    click(&shell, "machine-look-colour-red", cx);
    click(&shell, "machine-look-save", cx);
    until(&shell, cx, "the machine has its new name", |cx| {
        present(cx, "member-attic")
    });
    until(&shell, cx, "and its new look", |cx| {
        label(cx, "member-icon-attic").as_deref() == Some("laptop in red")
    });
    assert!(!present(cx, "machine-look-save"), "the dialog closed");
}

#[gpui_kit::test]
fn a_machine_is_removed_once_it_is_confirmed(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server_on(Machine::of(runner()), runner());
    let (shell, cx) = page(&pc, Reveal::Machines, cx);
    until(&shell, cx, "the server is listed", |cx| {
        present(cx, "member-server")
    });
    click(&shell, "member-more-server", cx);
    click(&shell, "member-remove-server", cx);
    assert!(present(cx, "member-server"), "it asks first");
    click(&shell, "member-removal-action", cx);
    until(&shell, cx, "it is gone", |cx| !present(cx, "member-server"));
}

#[gpui_kit::test]
fn the_projects_of_a_machine_lead_to_their_settings(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(runner()), runner());
    project(&pc.user, "app");
    project(&server.user, "app");
    project(&server.user, "reports");
    cx.update(|cx| cx.set_global(SettingsAsPage(true)));
    let (shell, cx) = window(&pc, cx);
    click(&shell, "settings", cx);
    click(&shell, "settings-subject-projects", cx);
    until(&shell, cx, "this machine's project", |cx| {
        present(cx, "settings-project-app")
    });
    assert!(!present(cx, "settings-project-reports"));
    let line = label(cx, "settings-project-line-app").unwrap();
    assert!(line.ends_with("code/app · 1 repository"), "{line}");

    // One that is added comes in.
    project(&pc.user, "garden");
    until(&shell, cx, "the project added", |cx| {
        present(cx, "settings-project-garden")
    });

    // Another machine's are its own, and lead to its settings of them.
    click(&shell, "settings-machine", cx);
    click(&shell, "settings-machine-server", cx);
    until(&shell, cx, "the server's projects", |cx| {
        present(cx, "settings-project-reports")
    });
    assert!(!present(cx, "settings-project-garden"));
    click(&shell, "settings-project-reports", cx);
    until(&shell, cx, "its settings", |cx| {
        shell.read_with(cx, |shell, _| {
            shell.selected() == Some(&Selection::ProjectSettings("reports".into()))
                && shell.machine_shown().as_deref() == Some("server")
        })
    });
}

/// The controls of before, each where it is now.
#[gpui_kit::test]
fn every_control_of_today_is_found(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server_on(Machine::of(runner()), runner());
    let (shell, cx) = page(&pc, Reveal::Machines, cx);
    until(&shell, cx, "the server is listed", |cx| {
        present(cx, "member-server")
    });
    until(&shell, cx, "the folder is read", |cx| {
        present(cx, "travelled-folder-name")
    });
    for id in [
        "remote-switch",
        "member-list",
        "member-more-pc",
        "add-machine",
        "travelled-folder-where",
        "machines-details",
    ] {
        assert!(present(cx, id), "{id}");
    }
    // How a device is added: the command where the hub is.
    click(&shell, "add-machine", cx);
    assert_eq!(
        label(cx, "machine-guide-command").as_deref(),
        Some("flottille-hub pair")
    );
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    // The hub, and how each machine is reached.
    assert!(!present(cx, "hub-address"));
    click(&shell, "machines-details", cx);
    assert_eq!(label(cx, "hub-state").as_deref(), Some("reachable"));
    assert_eq!(
        label(cx, "member-link-server").as_deref(),
        Some("Linked through the hub")
    );
    // Turning it off is asked first; the list then folds away, and comes back.
    click(&shell, "remote-switch", cx);
    click(&shell, "member-removal-action", cx);
    until(&shell, cx, "the list folds away", |cx| {
        // Until it answered, the switch takes no press.
        !present(cx, "member-list")
            && !shell.read_with(cx, |shell, cx| shell.machines().read(cx).is_configuring())
    });
    settle(&shell, cx);
    click(&shell, "remote-switch", cx);
    until(&shell, cx, "the list is back", |cx| {
        present(cx, "member-list")
    });

    // Version.
    shell.update_in(cx, |shell, window, cx| {
        shell.open_settings_at(Reveal::Version, window, cx)
    });
    until(&shell, cx, "the version is read", |cx| {
        label(cx, "version-title").is_some_and(|title| title.starts_with("Flottille "))
    });
    settle(&shell, cx);
    for id in [
        "version-check-now",
        "version-channel-line-name",
        "version-check",
        "version-details",
        "check-flottille-again",
        "working-on-flottille",
    ] {
        assert!(present(cx, id), "{id}");
    }
    click(&shell, "version-details", cx);
    assert!(label(cx, "version-build-text").is_some_and(|build| build.contains(" · ")));
}

#[gpui_kit::test]
fn the_updates_look_and_install_by_themselves_or_not(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server_on(Machine::of(runner()), runner());
    let (shell, cx) = page(&pc, Reveal::Version, cx);
    until(&shell, cx, "the version is read", |cx| {
        label(cx, "version-title").is_some_and(|title| title.starts_with("Flottille "))
    });
    let check = || -> Value { pc.user.call("update.show", json!({})).unwrap()["check"].clone() };
    let sets = |cx: &mut VisualTestContext, id: &str, what: &str| {
        click(&shell, id, cx);
        until(&shell, cx, what, |_| check() == what);
        settle(&shell, cx);
    };
    if check() != "never" {
        sets(cx, "version-check", "never");
    }
    // Off, there is nothing to install.
    until(&shell, cx, "the line folds away", |cx| {
        !present(cx, "version-install")
    });
    sets(cx, "version-check", "automatically");
    sets(cx, "version-install", "install");
    sets(cx, "version-install", "automatically");
}

#[gpui_kit::test]
fn a_check_is_made_when_it_is_asked(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server_on(Machine::of(runner()), runner());
    let (shell, cx) = page(&pc, Reveal::Version, cx);
    settle(&shell, cx);
    assert!(!present(cx, "check-flottille-list"));
    click(&shell, "check-flottille-again", cx);
    until(&shell, cx, "what was found", |cx| {
        present(cx, "check-flottille-provider-claude")
            && present(cx, "check-flottille-sandbox-name")
    });
    // One that is off says so, with what mends it.
    assert_eq!(
        label(cx, "check-flottille-provider-codex-said").as_deref(),
        Some("Off")
    );
    assert!(present(cx, "check-flottille-provider-codex-fix"));
    assert!(!present(cx, "check-flottille-provider-claude-fix"));
}

#[gpui_kit::test]
fn what_is_for_who_works_on_flottille_is_folded(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server_on(Machine::of(runner()), runner());
    let (shell, cx) = page(&pc, Reveal::Version, cx);
    let shown = |key: &str| pc.user.call("developer.show", json!({})).unwrap()[key] == true;
    until(&shell, cx, "the version is read", |cx| {
        present(cx, "working-on-flottille")
    });
    assert!(!present(cx, "developer-switch"));

    // The search opens what folds it.
    click(&shell, "settings-search", cx);
    cx.simulate_input("record timings");
    settle(&shell, cx);
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "it unfolds", |cx| present(cx, "timings-switch"));
    until(&shell, cx, "the switches can be pressed", |cx| {
        shell.read_with(cx, |shell, cx| {
            let page = shell.main().read(cx).settings_page().cloned();
            page.is_some_and(|page| page.read(cx).developer().is_some())
        })
    });
    settle(&shell, cx);
    click(&shell, "developer-switch", cx);
    until(&shell, cx, "the log is on", |_| shown("log"));
    until(&shell, cx, "where the log is", |cx| {
        present(cx, "developer-open-folder")
    });
    click(&shell, "timings-switch", cx);
    until(&shell, cx, "the timings are recorded", |_| shown("timings"));
    until(&shell, cx, "their summary can be copied", |cx| {
        present(cx, "timings-copy")
    });
    assert!(present(cx, "findings-export"));
}

#[gpui_kit::test]
fn the_page_of_the_machines_draws_no_frame_at_rest(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server_on(Machine::of(runner()), runner());
    let (shell, cx) = page(&pc, Reveal::Machines, cx);
    until(&shell, cx, "the server is listed", |cx| {
        present(cx, "member-server")
    });
    let mut quiet = 0;
    for _ in 0..3000 {
        step(&shell, cx);
        let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        quiet = if asked == 0 { quiet + 1 } else { 0 };
        if quiet == 80 {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the page never stopped asking for frames");
}

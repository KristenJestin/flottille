//! A machine of another build that speaks the same protocol (#2105, `docs/remote.md`, "The
//! version"): it links, and every page of it the window shows says so above it, which build it runs
//! and which to update, as its row says its build; one of this machine's build says nothing. The
//! server's link says a build of before (`FLOTTILLE_TEST_LINK_HELLO`), the protocol being this
//! one's. On GPUI's test platform in front of two real daemons, each with its own temporary HOME
//! and XDG folders and fake agents, and a hub served in the test on 127.0.0.1. No window opens on a
//! screen.

use crate::remote::{Machine, TestHub, pc_and_server_on};
use crate::window_any_machine::{present, project, runner, settle, step, until, window};

use flottille_window::Shell;
use flottille_window::shell::Selection;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, VisualTestContext};
use serde_json::json;

/// The build the server's link says.
const OLDER: &str = "0.0.1";

/// The pc, and the server of an older build, each with its project: `app` on both, `reports` on the
/// server alone.
fn pc_and_an_older_server() -> (TestHub, Machine, Machine) {
    let hello = json!({"flottille": OLDER, "protocols": [flottille_protocol::PROTOCOL]});
    let server = runner().with_env("FLOTTILLE_TEST_LINK_HELLO", &hello.to_string());
    let (hub, pc, server) = pc_and_server_on(Machine::of(runner()), server);
    project(&pc.user, "app");
    project(&server.user, "app");
    project(&server.user, "reports");
    (hub, pc, server)
}

/// This machine's build, as its daemon says it.
fn this_build(pc: &Machine) -> String {
    pc.remote()["this"]["version"].as_str().unwrap().to_owned()
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = gpui_kit::ElementId::Name(id.to_owned().into());
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn open_reports(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Project("reports".into()), window, cx)
    });
    until(shell, cx, "the server's page of reports", |cx| {
        shell.read_with(cx, |s, cx| {
            s.machine_shown().as_deref() == Some("server")
                && s.main()
                    .read(cx)
                    .project_page()
                    .is_some_and(|page| page.read(cx).name() == "reports")
        })
    });
    settle(shell, cx);
}

#[gpui_kit::test]
fn a_machine_of_an_older_build_says_so_over_its_project_page_and_on_its_row(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (_hub, pc, _server) = pc_and_an_older_server();
    let this = this_build(&pc);
    let (shell, cx) = window(&pc, cx);
    open_reports(&shell, cx);

    // Its whole page, and over it which build it runs and which to update.
    for id in ["project-tabs", "project-work", "project-settings"] {
        assert!(present(cx, id), "{id}");
    }
    until(&shell, cx, "the line of its build", |cx| {
        present(cx, "machine-build")
    });
    assert_eq!(
        label(cx, "machine-build").as_deref(),
        Some(
            format!(
                "server runs Flottille {OLDER}, this machine {this}: what its pages show here may \
                 be missing or hidden. Update it: flottille update on server."
            )
            .as_str()
        )
    );
    // Its row says its build where it says its state.
    let words = shell.read_with(cx, |s, cx| {
        s.machines()
            .read(cx)
            .machines()
            .and_then(|read| read.machine("server"))
            .map(|server| server.state_words())
    });
    assert_eq!(
        words.as_deref(),
        Some(format!("online · older build {OLDER}").as_str())
    );

    // Back on this machine's own page, the line folds away, not at once.
    let full = height(cx, "machine-build-block");
    assert!(full > 0., "drawn: {full}");
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Project("app".into()), window, cx)
    });
    let mut heights = Vec::new();
    for _ in 0..40 {
        step(&shell, cx);
        heights.push(height(cx, "machine-build-block"));
    }
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it folds away: {heights:?}"
    );
    assert_eq!(shell.read_with(cx, |s, _| s.machine_shown()), None);
    assert!(!present(cx, "machine-build"), "said on this machine's page");
}

fn height(cx: &mut VisualTestContext, id: &str) -> f32 {
    let id = gpui_kit::ElementId::Name(id.to_owned().into());
    cx.update(|window, _| {
        window
            .try_find(id)
            .map_or(0., |found| f32::from(found.bounds().size.height))
    })
}

#[gpui_kit::test]
fn a_bot_of_a_machine_of_an_older_build_says_so_over_its_page(cx: &mut gpui_kit::TestAppContext) {
    let (_hub, pc, server) = pc_and_an_older_server();
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full"}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let (shell, cx) = window(&pc, cx);
    until(&shell, cx, "the server's bot", |cx| {
        shell.read_with(cx, |shell, _| {
            shell
                .snapshot()
                .bots
                .iter()
                .any(|bot| bot.id == id && bot.machine.as_deref() == Some("server"))
        })
    });
    shell.update_in(cx, |shell, window, cx| shell.open_bot(&id, window, cx));
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    // What a bot of a build before `tell` says is its work here, hidden: the page says why it may.
    until(&shell, cx, "the line of its build", |cx| {
        present(cx, "machine-build")
    });
    let said = label(cx, "machine-build").unwrap_or_default();
    assert!(
        said.starts_with(&format!("server runs Flottille {OLDER}, this machine ")),
        "{said}"
    );
}

#[gpui_kit::test]
fn a_machine_of_this_build_says_nothing_of_it(cx: &mut gpui_kit::TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(runner()), runner());
    project(&pc.user, "app");
    project(&server.user, "reports");
    assert_eq!(
        pc.remote()["machines"][0]["version"],
        pc.remote()["this"]["version"],
        "the same build"
    );
    let (shell, cx) = window(&pc, cx);
    open_reports(&shell, cx);
    for _ in 0..40 {
        step(&shell, cx);
    }
    assert!(!present(cx, "machine-build"));
}

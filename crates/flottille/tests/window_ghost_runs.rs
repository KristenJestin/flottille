//! The ghost of a session of another machine keeps the runs of its tree (#1974, "Machines are
//! one"): a page opened while that machine is off lists them as they last were, with their states
//! and last lines, read-only and said offline like the session itself; the pilot's rail lists
//! those of a session it leads there (#1907); once the machine is back, the live runs replace
//! them. On GPUI's test platform in front of two real daemons, each with its own temporary HOME
//! and XDG folders, fake agents and no keyring, and a hub served in the test on 127.0.0.1.
//! Throwaway repositories. No window opens on a screen.

use crate::common;
use crate::remote::{Machine, Phone, TestHub, pair, pc_and_server_on};

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::device::Device;
use flottille_window::link::Connect;
use flottille_window::model::elsewhere_id;
use flottille_window::runs::CommandRow;
use flottille_window::session::SessionPage;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// How long a link, a launch or a read of the machines may take.
const WAIT: Duration = Duration::from_secs(60);

/// The title of the session the pilot leads on `server`.
const DOCS: &str = "Write the docs";

/// The last line of the task `build`.
const BUILT: &str = "built 3 pages";

/// A user whose agents are the fake agent, Claude enabled and signed in (its login file only
/// there, never read): asked to BUILD, its session runs the task `build`.
fn runner() -> User {
    let user = User::with_fake_agent()
        .with_env("ANTHROPIC_API_KEY", "")
        .with_env("CLAUDE_CODE_OAUTH_TOKEN", "")
        .with_env("ANTHROPIC_AUTH_TOKEN", "");
    let claude = user.path("home/.claude");
    let user = user.with_env("CLAUDE_CONFIG_DIR", claude.to_str().unwrap());
    user.write_providers("[claude]\nenabled = true\n");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::write(claude.join(".credentials.json"), "{}").unwrap();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user.fake_script(json!({"turns": [
        {"when": "BUILD", "do": [
            {"mcp": {"tool": "run", "arguments": {"task": "build"}}},
            {"say": "Built."}
        ]},
        {"when": "", "do": [{"say": "Done."}]}
    ]}));
    user
}

/// The repository of `app` on `machine`, at `work/app`.
fn make_app(machine: &Machine) {
    let repo = machine.user.path("work/app");
    machine.user.git_init(&repo);
    std::fs::write(repo.join("README.md"), "app\n").unwrap();
    machine.user.git(&repo, &["add", "."]);
    machine
        .user
        .git(&repo, &["commit", "--quiet", "-m", "first"]);
}

/// `pc`'s repository of `app`, cloned where `server`'s is to be: a launch finds the project it
/// runs in by a root commit in common (`travelled::recognise`), which two commits of one content
/// share only when both fell in the same second.
fn clone_app(pc: &Machine, server: &Machine) {
    let repo = server.user.path("work/app");
    let from = pc.user.path("work/app");
    server.user.git(
        &server.user.path(""),
        &[
            "clone",
            "--quiet",
            from.to_str().unwrap(),
            repo.to_str().unwrap(),
        ],
    );
    server.user.git(&repo, &["remote", "remove", "origin"]);
}

/// The project `app` of `machine`, its one repository at `work/app`, its task `build` a command
/// that says one line and ends.
fn register(machine: &Machine) {
    let text = format!(
        "folder = \"{}\"\nworkspaces_root = \"{}\"\nbranch_prefix = \"\"\n\
         [[repositories]]\npath = \".\"\nbase = [\"main\"]\n\
         [tasks.build]\nline = \"echo {BUILT}\"\n",
        machine.user.path("work/app").display(),
        machine.user.path("work/app-work").display()
    );
    machine.user.write_project_file("app", &text);
    machine.user.call("project.list", json!({})).unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A hub, `pc` its first member and `server` a runner paired with it, both with the project
/// `app`, the server's judge allowing; the two linked, `server` offering.
fn pc_and_server() -> (TestHub, Machine, Machine) {
    let server = runner().with_judge(json!([
        {"say": "{\"verdict\": \"allow\", \"reason\": \"It fits the task.\"}"}
    ]));
    let (hub, pc, server) = pc_and_server_on(Machine::of(runner()), server);
    make_app(&pc);
    clone_app(&pc, &server);
    register(&pc);
    register(&server);
    eventually("server offers app", || {
        pc.remote()["machines"].as_array().unwrap().iter().any(|m| {
            m["name"] == "server"
                && m["offers"]["projects"]
                    .as_array()
                    .is_some_and(|projects| projects.iter().any(|p| p["name"] == "app"))
        })
    });
    (hub, pc, server)
}

fn state(machine: &Machine, agent: &str) -> Value {
    machine
        .user
        .call("agent.show", json!({"agent": agent}))
        .unwrap()["agent"]["state"]
        .clone()
}

/// The runs of `machine`, as its daemon lists them, those that ended included.
fn runs(machine: &Machine) -> Vec<Value> {
    machine
        .user
        .call("run.list", json!({"ended": true}))
        .unwrap()["commands"]
        .as_array()
        .unwrap()
        .clone()
}

/// The run of the task `build` on `machine`, once it ended: its id.
fn built(machine: &Machine) -> String {
    eventually("build ended", || {
        runs(machine)
            .iter()
            .any(|run| run["name"] == "build" && run["state"] == "exited")
    });
    runs(machine)
        .into_iter()
        .find(|run| run["name"] == "build")
        .unwrap()["run"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A session the user starts in `app` on `server`, which ran `build` there: its id and the run's.
fn session_built(server: &Machine) -> (String, String) {
    let started = server
        .user
        .call(
            "agent.run",
            json!({"project": "app", "message": "BUILD the pages"}),
        )
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let run = built(server);
    eventually("its turn ends", || state(server, &id) == "idle");
    (id, run)
}

/// The pilot the user starts in `app` on `pc`, its first turn ended: its id and its MCP session.
fn pilot(pc: &Machine) -> (String, Mcp) {
    let opened = pc.user.received_requests("session/new").len();
    let started = pc
        .user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(&pc.user, opened);
    eventually("the pilot's first turn", || state(pc, &id) == "idle");
    (id, Mcp::initialize(&url, &authorization))
}

/// The session the pilot leads on `server`, which ran `build` there: its id and the run's.
fn led_built(server: &Machine, pilot: &Mcp) -> (String, String) {
    let answer = pilot.call(
        "agent_launch",
        json!({"kind": "led", "base": "as it is", "machine": "server", "title": DOCS, "brief": "BUILD the docs."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let at = answer
        .text
        .find("(agent ")
        .unwrap_or_else(|| panic!("no agent in {}", answer.text));
    let led = answer.text[at + 7..at + 19].to_owned();
    let run = built(server);
    eventually("its turn ends", || state(server, &led) == "idle");
    (led, run)
}

/// Waits until `pc`'s ghost of the server's session `session` holds the run `run`.
fn ghost_holds_run(pc: &Machine, session: &str, run: &str) {
    eventually("pc's ghost holds the run", || {
        pc.user
            .call(
                "remote.ghost",
                json!({"machine": "server", "session": session}),
            )
            .is_ok_and(|kept| kept["view"]["runs"].to_string().contains(run))
    });
}

fn off(machine: &Machine) {
    let stopped = machine.user.run(&["daemon", "stop"]);
    assert!(stopped.status.success(), "{}", machine.log());
}

fn on(machine: &Machine) {
    machine.user.status();
}

/// A keyring the test locks and unlocks: locked, it refuses every read, as a locked Secret
/// Service does; unlocked, it holds nothing, and the key is the file of the device's folder.
struct Lockable(Arc<AtomicBool>);

impl flottille_link::Keyring for Lockable {
    fn read(
        &self,
        _attributes: &[(&str, &str)],
    ) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>, flottille_link::KeyringError> {
        if self.0.load(Ordering::SeqCst) {
            return Err(flottille_link::KeyringError::Failed(
                "the keyring is locked".to_owned(),
            ));
        }
        Err(flottille_link::KeyringError::Absent)
    }

    fn store(
        &self,
        _label: &str,
        _attributes: &[(&str, &str)],
        _secret: &[u8],
    ) -> Result<(), flottille_link::KeyringError> {
        Err(flottille_link::KeyringError::Absent)
    }
}

fn window<'a>(
    machine: &Machine,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let device = Device::in_folder(machine.user.path("state/flottille/remote"));
    window_with(machine, device, cx)
}

/// The window of `machine`, its device key read through `device`.
fn window_with<'a>(
    machine: &Machine,
    device: Device,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: machine.user.path("os-release"),
        state_home: machine.user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: Connect = Arc::new(machine.user.connector());
    let device = Some(device);
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1440.), px(800.)));
    (shell, cx)
}

fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + WAIT;
    loop {
        step(shell, cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        step(shell, cx);
    }
}

fn has(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn page_of(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<SessionPage>> {
    shell.read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
}

/// The window of `pc` on the page of `server`'s session `there`, opened from its row.
fn open_there<'a>(
    pc: &Machine,
    there: &str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    &'a mut VisualTestContext,
    Entity<SessionPage>,
) {
    let row = elsewhere_id("server", there);
    let (shell, cx) = window(pc, cx);
    until(&shell, cx, "the row of the session on server", |cx| {
        has(cx, session_id(&row))
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&row), cx));
    until(&shell, cx, "the session's page opens", |cx| {
        page_of(&shell, cx).is_some_and(|page| page.read_with(cx, |page, _| page.id() == there))
    });
    let page = page_of(&shell, cx).unwrap();
    (shell, cx, page)
}

/// The window of `pc` on the pilot's page.
fn open_pilot<'a>(
    pc: &Machine,
    pilot: &str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    &'a mut VisualTestContext,
    Entity<SessionPage>,
) {
    let device = Device::in_folder(pc.user.path("state/flottille/remote"));
    open_pilot_with(pc, pilot, device, cx)
}

/// [`open_pilot`], the device key read through `device`.
fn open_pilot_with<'a>(
    pc: &Machine,
    pilot: &str,
    device: Device,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    &'a mut VisualTestContext,
    Entity<SessionPage>,
) {
    let (shell, cx) = window_with(pc, device, cx);
    let id = pilot.to_owned();
    until(&shell, cx, "the pilot known", |cx| {
        common::known(&shell, &id, cx)
    });
    common::open_here(&shell, pilot, cx);
    until(&shell, cx, "the pilot's page with its tree", |cx| {
        page_of(&shell, cx)
            .is_some_and(|page| page.read_with(cx, |page, _| !page.tree().is_empty()))
    });
    let page = page_of(&shell, cx).unwrap();
    (shell, cx, page)
}

/// Who started `run`, as its row in the page's rail says it.
fn said_by(page: &Entity<SessionPage>, run: &str, cx: &mut VisualTestContext) -> Option<String> {
    page.read_with(cx, |page, cx| page.commands(cx).read(cx).said_by(run))
}

/// The row of `run` the page's rail holds.
fn row(page: &Entity<SessionPage>, run: &str, cx: &mut VisualTestContext) -> Option<CommandRow> {
    page.read_with(cx, |page, cx| {
        page.commands(cx)
            .read(cx)
            .rows()
            .iter()
            .find(|row| row.run == run)
            .cloned()
    })
}

/// Whether the rail and the drawer hold `run` read-only: no Stop or Restart reaches it.
fn held(page: &Entity<SessionPage>, run: &str, cx: &mut VisualTestContext) -> bool {
    page.read_with(cx, |page, cx| {
        page.commands(cx).read(cx).held(run) && page.command_panel().read(cx).held(run)
    })
}

#[gpui_kit::test]
fn a_page_opened_while_its_machine_is_off_lists_its_runs_as_they_last_were(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let (there, build) = session_built(&server);
    ghost_holds_run(&pc, &there, &build);
    off(&server);
    pc.wait_for("server", "offline");

    let (shell, cx, page) = open_there(&pc, &there, cx);
    until(&shell, cx, "the page lists the run as it last was", |cx| {
        row(&page, &build, cx).is_some()
    });
    let listed = row(&page, &build, cx).unwrap();
    assert_eq!(listed.state, "exited", "its state");
    assert_eq!(listed.last_line, BUILT, "its last line");
    settle(&shell, cx);
    // Ended, it is under the section's `N ended`, as on its own machine.
    assert_eq!(label(cx, "rail-runs-ended").as_deref(), Some("1 ended"));
    // The page of a machine that is off takes no change: its runs with it.
    assert!(
        label(cx, "page-held").is_some_and(|said| said.starts_with("server offline since ")),
        "{:?}",
        label(cx, "page-held")
    );
}

#[gpui_kit::test]
fn the_pilot_s_rail_lists_the_runs_of_the_session_it_leads_on_a_machine_that_is_off(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = pilot(&pc);
    let (led, build) = led_built(&server, &mcp);
    ghost_holds_run(&pc, &led, &build);
    off(&server);
    pc.wait_for("server", "offline");

    let (shell, cx, page) = open_pilot(&pc, &pilot, cx);
    until(
        &shell,
        cx,
        "the pilot's rail lists the led session's run",
        |cx| row(&page, &build, cx).is_some(),
    );
    let listed = row(&page, &build, cx).unwrap();
    assert_eq!(listed.state, "exited");
    assert_eq!(listed.last_line, BUILT);
    // Said offline like the session itself, and read-only.
    until(&shell, cx, "the run says its machine is off", |cx| {
        said_by(&page, &build, cx).is_some_and(|said| said.contains("server · offline since "))
    });
    let said = said_by(&page, &build, cx).unwrap();
    assert!(
        said.starts_with(&format!("task build · {DOCS} · ")),
        "{said}"
    );
    assert!(held(&page, &build, cx), "no Stop or Restart reaches it");
}

#[gpui_kit::test]
fn when_the_machine_is_back_the_rows_become_live(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = pilot(&pc);
    let (led, build) = led_built(&server, &mcp);
    ghost_holds_run(&pc, &led, &build);
    off(&server);
    pc.wait_for("server", "offline");
    let (shell, cx, page) = open_pilot(&pc, &pilot, cx);
    until(&shell, cx, "the pilot's rail lists the run, held", |cx| {
        row(&page, &build, cx).is_some() && held(&page, &build, cx)
    });

    on(&server);
    pc.wait_for("server", "online");
    until(&shell, cx, "the run is live again", |cx| {
        !held(&page, &build, cx)
            && said_by(&page, &build, cx).is_some_and(|said| !said.contains("offline"))
    });
    // What the server does to it now shows: it follows that machine live.
    server
        .user
        .call("run.dismiss", json!({"run": build}))
        .unwrap();
    until(&shell, cx, "the dismissed run leaves the rail", |cx| {
        row(&page, &build, cx).is_none()
    });
}

/// The device of `pc`, its keyring locked until the test unlocks it: the window cannot read its
/// key until then.
fn locked_device(pc: &Machine) -> (Device, Arc<AtomicBool>) {
    let locked = Arc::new(AtomicBool::new(true));
    let device = Device::new(
        Arc::new(Lockable(locked.clone())),
        pc.user.path("state/flottille/remote"),
    );
    (device, locked)
}

#[gpui_kit::test]
fn the_bells_read_the_key_then_the_pilot_s_page_makes_its_link_at_once(cx: &mut TestAppContext) {
    let (hub, pc, server) = pc_and_server();
    // A third machine of the user's, a runner, off when the window opens.
    let laptop = Machine::of(runner());
    pair(&hub, &laptop, "laptop", "runner");
    pc.wait_for("laptop", "online");
    off(&laptop);
    pc.wait_for("laptop", "offline");
    let (pilot, mcp) = pilot(&pc);
    let (led, build) = led_built(&server, &mcp);
    ghost_holds_run(&pc, &led, &build);
    off(&server);
    pc.wait_for("server", "offline");

    // The keyring is locked: the page cannot make its link to the launch on the server.
    let (device, locked) = locked_device(&pc);
    let (shell, cx, page) = open_pilot_with(&pc, &pilot, device, cx);
    settle(&shell, cx);
    assert!(row(&page, &build, cx).is_none(), "no link without the key");

    // Unlocked, the laptop comes back: its bell reads the key, and the page makes its link then.
    locked.store(false, Ordering::SeqCst);
    on(&laptop);
    pc.wait_for("laptop", "online");
    until(
        &shell,
        cx,
        "the pilot's rail lists the led session's run",
        |cx| row(&page, &build, cx).is_some(),
    );
    assert!(held(&page, &build, cx), "read-only while the server is off");
}

#[gpui_kit::test]
fn a_page_whose_key_was_refused_makes_its_link_once_the_keyring_is_unlocked(
    cx: &mut TestAppContext,
) {
    let (hub, pc, server) = pc_and_server();
    let (pilot, mcp) = pilot(&pc);
    let (led, build) = led_built(&server, &mcp);
    ghost_holds_run(&pc, &led, &build);
    off(&server);
    pc.wait_for("server", "offline");

    let (device, locked) = locked_device(&pc);
    let (shell, cx, page) = open_pilot_with(&pc, &pilot, device, cx);
    settle(&shell, cx);
    assert!(row(&page, &build, cx).is_none(), "no link without the key");

    // Unlocked, with no other machine on to ring a bell: the next news of the machines, a phone
    // paired, reads the key again for the page.
    locked.store(false, Ordering::SeqCst);
    let _phone = Phone::pair(&hub, "pixel");
    pc.wait_until("the phone is listed", |remote| {
        remote["machines"].to_string().contains("pixel")
    });
    until(
        &shell,
        cx,
        "the pilot's rail lists the led session's run",
        |cx| row(&page, &build, cx).is_some(),
    );
    assert!(held(&page, &build, cx), "read-only while the server is off");
}

//! The scenarios of #1182: every page of the window works on any of the user's machines
//! (`docs/remote.md`, "Requests from another machine's clients", "Roles", "One list of every
//! machine"). Settings, a project's pages and Add project address the machine chosen, every request
//! signed with the device key and carried by this machine's daemon, as a session's are. On GPUI's
//! test platform in front of real daemons, each with its own temporary HOME and XDG folders, fake
//! agents and no keyring, and a hub served in the test on 127.0.0.1. Throwaway repositories. No
//! window opens on a screen.

use crate::common;
use crate::remote::{Machine, TestHub, pair, pc_and_server_on};
use flottille_link::Role;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::device::Device;
use flottille_window::link::Connect;
use flottille_window::shell::Selection;
use flottille_window::tree::project_id;
use gpui_design_system::omarchy::Environment;
use gpui_design_system::seen::{colour, seen};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{Entity, Hsla, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// How long a link, a switch or a read of the machines may take.
const WAIT: Duration = Duration::from_secs(60);

/// A user whose agents are the fake agent, Claude enabled and signed in (its login file only
/// there, never read).
pub fn runner() -> User {
    let user = User::with_fake_agent()
        .with_env("FLOTTILLE_TEST_OFFER_MS", "300")
        .with_env("ANTHROPIC_API_KEY", "")
        .with_env("CLAUDE_CODE_OAUTH_TOKEN", "")
        .with_env("ANTHROPIC_AUTH_TOKEN", "");
    let claude = user.path("home/.claude");
    let user = user.with_env("CLAUDE_CONFIG_DIR", claude.to_str().unwrap());
    user.write_providers("[claude]\nenabled = true\n");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::write(claude.join(".credentials.json"), "{}").unwrap();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// A throwaway repository at `home/<at>` of `user`, one commit on `main`.
fn repository(user: &User, at: &str) -> std::path::PathBuf {
    let folder = user.path(&format!("home/{at}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    folder
}

/// The project `name` of `user`'s machine, its repository at `home/code/<name>`. Its remote is
/// the name's, so that projects of one name on two machines are one shared project (#1410).
pub fn project(user: &User, name: &str) {
    let folder = repository(user, &format!("code/{name}"));
    let remote = format!("https://git.example/acme/{name}.git");
    user.git(&folder, &["remote", "add", "origin", &remote]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A hub, `pc` its first member and `server` a runner, each with the project `app`.
fn pc_and_server() -> (TestHub, Machine, Machine) {
    let (hub, pc, server) = pc_and_server_on(Machine::of(runner()), runner());
    project(&pc.user, "app");
    project(&server.user, "app");
    (hub, pc, server)
}

pub fn window<'a>(
    machine: &Machine,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: machine.user.path("os-release"),
        state_home: machine.user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: Connect = Arc::new(machine.user.connector());
    let device = Some(Device::in_folder(machine.folder()));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1280.), px(2400.)));
    // This machine's own read as well: before it, the shell knows of no project here, and a
    // project the server has too opens on the server (#1421).
    until(&shell, cx, "both machines read", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).read()
                && s.machines()
                    .read(cx)
                    .machines()
                    .and_then(|read| read.machine("server"))
                    .is_some_and(|server| server.online())
        })
    });
    settle(&shell, cx);
    (shell, cx)
}

/// One step of the window as the platform would run it.
pub fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

pub fn until(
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

pub fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        step(shell, cx);
    }
}

fn click_without_settling(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) {
    let _ = shell;
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    cx.update(|window, cx| window.render_frame(cx));
}

pub fn click(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) {
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

pub fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// The colour the window draws the machine `name` in (`None`: this one), as the member list signs
/// it.
fn shade_of(shell: &Entity<Shell>, name: Option<&str>, cx: &mut VisualTestContext) -> Hsla {
    shell.read_with(cx, |s, cx| {
        let read = s
            .machines()
            .read(cx)
            .machines()
            .expect("the machines are read");
        let choice = flottille_window::machines::choices(read)
            .into_iter()
            .find(|choice| choice.name.as_deref() == name)
            .expect("a machine of the list");
        flottille_window::machines::shade(&choice.colour)
    })
}

/// How wide the element `id` is drawn, `None` when it is not drawn at all.
fn width_of(cx: &mut VisualTestContext, id: &str) -> Option<f32> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .map(|found| f32::from(found.bounds().size.width))
    })
}

/// How tall the element `id` is drawn, `None` when it is not drawn at all.
fn height_of(cx: &mut VisualTestContext, id: &str) -> Option<f32> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .map(|found| f32::from(found.bounds().size.height))
    })
}

pub(crate) fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|toast| toast.title().to_owned())
            .collect()
    })
}

/// Settings, open on the tab `tab`.
fn settings(shell: &Entity<Shell>, tab: &str, cx: &mut VisualTestContext) {
    click(shell, "settings", cx);
    until(shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    click(shell, &format!("settings-tabs-{tab}"), cx);
}

/// The Settings page has the daemon's answer about what a control changes. Before it the control
/// is drawn, found and disabled, and a click on it is dropped for good: a wait for the control to
/// be there is not a wait for it to take a click (the answer of another machine comes through the
/// hub, later than the settle).
fn read_by_settings(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    read: impl Fn(&flottille_window::settings::SettingsPage) -> bool,
) {
    until(shell, cx, what, |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .settings_page()
                .is_some_and(|page| read(page.read(cx)))
        })
    });
}

/// The chooser at the top of Settings, on `machine` (`here`: this one): the window then shows it.
fn settings_of(shell: &Entity<Shell>, machine: &str, cx: &mut VisualTestContext) {
    click(shell, "settings-machine", cx);
    click(shell, &format!("settings-machine-{machine}"), cx);
    let shown = (machine != "here").then(|| machine.to_owned());
    until(shell, cx, "the machine chosen is shown", |cx| {
        shell.read_with(cx, |s, _| s.machine_shown()) == shown
    });
    settle(shell, cx);
}

fn developer_on(user: &User) -> bool {
    user.call("developer.show", json!({})).unwrap()["log"] == true
}

fn watched_ticket(user: &User) -> Value {
    user.call("extension.list", json!({})).unwrap()["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "autosubscriptions")
        .map(|part| part["projects"][0]["settings"]["ticket"].clone())
        .unwrap_or(Value::Null)
}

fn listed_projects(user: &User) -> Vec<String> {
    user.call("project.list", json!({})).unwrap()["projects"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|project| project["name"].as_str().map(str::to_owned))
        .collect()
}

fn vault_names(user: &User) -> Vec<String> {
    user.call("vault.list", json!({})).unwrap()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["name"].as_str().map(str::to_owned))
        .collect()
}

#[gpui_kit::test]
fn settings_show_and_change_another_machine_s(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "agents", cx);

    // The chooser says whose settings these are, this machine first, then the runners.
    assert_eq!(
        label(cx, "settings-machine-field").as_deref(),
        Some("Settings of")
    );
    click(&shell, "settings-machine", cx);
    assert!(
        present(cx, "settings-machine-here"),
        "this machine is offered"
    );
    assert_eq!(
        label(cx, "settings-machine-server-label").as_deref(),
        Some("server")
    );
    // Its role and its state are its line, and each machine is marked by its icon and colour:
    // this one's on the chooser, the server's in its row.
    assert!(
        label(cx, "settings-machine-server-detail")
            .is_some_and(|said| said.contains("runner") && said.contains("online")),
        "{:?}",
        label(cx, "settings-machine-server-detail")
    );
    // The kit draws the mark: the icon leads the chooser and each row, in the machine's colour,
    // and the machine chosen has the check.
    assert!(
        !present(cx, "settings-machine-mark"),
        "no mark drawn beside the chooser"
    );
    assert_eq!(
        colour("settings-machine-leading"),
        Some(shade_of(&shell, None, cx)),
        "the chooser's icon"
    );
    assert_eq!(
        colour("settings-machine-here-leading"),
        Some(shade_of(&shell, None, cx))
    );
    assert_eq!(
        colour("settings-machine-server-leading"),
        Some(shade_of(&shell, Some("server"), cx))
    );
    assert_eq!(seen("settings-machine-here-check"), Some(1.0));
    assert_eq!(seen("settings-machine-server-check"), Some(0.0));
    click(&shell, "settings-machine-server", cx);
    until(&shell, cx, "the server is shown", |cx| {
        shell.read_with(cx, |s, _| s.machine_shown()).as_deref() == Some("server")
    });
    settle(&shell, cx);
    // Said once, by the chooser: no path line above the page (#1271).
    assert!(!present(cx, "settings-where"));

    // A change of its General tab is the server's, not this machine's.
    click(&shell, "settings-tabs-general", cx);
    assert!(!developer_on(&server.user));
    until(&shell, cx, "the server's developer mode is read", |cx| {
        present(cx, "developer-switch")
    });
    read_by_settings(
        &shell,
        cx,
        "the server's developer mode is answered",
        |page| page.developer().is_some(),
    );
    click(&shell, "developer-switch", cx);
    eventually("the server's developer mode is on", || {
        developer_on(&server.user)
    });
    assert!(!developer_on(&pc.user), "this machine's is unchanged");

    // Back on this machine: its own.
    settings_of(&shell, "here", cx);
    assert_eq!(shell.read_with(cx, |s, _| s.machine_shown()), None);
}

/// #1248: gh copies its one-time code to the clipboard of the machine it runs on, so the code the
/// dialog shows for another machine's sign-in is the only one the user sees: it is the recent
/// wording's, read from its parentheses.
#[gpui_kit::test]
fn the_code_of_a_recent_gh_is_shown_for_another_machine_s_sign_in(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(runner()),
        runner().with_sign_in_programs(&["gh"]),
    );
    server.user.sign_in_script(
        "gh",
        json!({"signed_in": false,
               "sign_in": {"address": "https://github.com/login/device", "code": "ABCD-1234"}}),
    );
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "agents", cx);
    settings_of(&shell, "server", cx);
    until(&shell, cx, "the server's gh row is read", |cx| {
        label(cx, "sign-in-state-gh").as_deref() == Some("Not signed in")
    });

    settle(&shell, cx);
    click(&shell, "sign-in-gh", cx);

    until(&shell, cx, "the dialog shows the server's code", |cx| {
        label(cx, "sign-in-code").as_deref() == Some("ABCD-1234")
    });
    assert_eq!(
        label(cx, "sign-in-address").as_deref(),
        Some("https://github.com/login/device")
    );
    assert!(
        !server.user.sign_in_record("gh").is_empty(),
        "it is the server's gh that ran"
    );
}

#[gpui_kit::test]
fn the_window_s_own_settings_stay_this_machine_s_and_say_so(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "general", cx);
    assert!(!present(cx, "settings-own"), "said only of another machine");
    settings_of(&shell, "server", cx);
    click(&shell, "settings-tabs-general", cx);

    until(
        &shell,
        cx,
        "the line says what stays this machine's",
        |cx| {
            label(cx, "settings-own")
                .is_some_and(|said| said.starts_with("This window") && said.contains("pc"))
        },
    );
    let theirs = server.user.call("appearance.show", json!({})).unwrap();
    // Off Omarchy, Flottille's own colours are shown already: the shade is what changes. The
    // server's Settings read the window's appearance of this machine for themselves.
    until(&shell, cx, "the appearance is drawn", |cx| {
        present(cx, "appearance-shade-light")
    });
    read_by_settings(&shell, cx, "the appearance is answered", |page| {
        page.appearance_known()
    });
    click(&shell, "appearance-shade-light", cx);
    until(&shell, cx, "this machine keeps the appearance", |_| {
        pc.user.call("appearance.show", json!({})).unwrap()["shade"] == "light"
    });
    assert_eq!(
        server.user.call("appearance.show", json!({})).unwrap(),
        theirs,
        "the server's is not touched"
    );
}

fn do_not_disturb(user: &User) -> bool {
    user.call("notifications.settings", json!({})).unwrap()["do_not_disturb"]["on"] == true
}

fn set_do_not_disturb(user: &User, on: bool) {
    user.call(
        "notifications.set_settings",
        json!({"do_not_disturb": {"on": on}}),
    )
    .unwrap();
}

/// #1003: the bell's Do not disturb is the one of the machine shown, said and turned there.
#[gpui_kit::test]
fn the_bell_s_do_not_disturb_is_the_machine_shown_s(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    set_do_not_disturb(&server.user, true);
    let (shell, cx) = window(&pc, cx);
    let bell = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| s.bell_list().read(cx).do_not_disturb())
    };
    until(&shell, cx, "the bell says this machine's", |cx| {
        bell(&shell, cx) == Some(false)
    });

    // The server's page of the project: the machine shown, Settings closed (it is a modal whose
    // machine is its own).
    shell.update_in(cx, |shell, window, cx| {
        shell.choose_machine_for(Some("server".to_owned()), "app", window, cx)
    });
    until(&shell, cx, "the server's page of app is shown", |cx| {
        shell.read_with(cx, |s, _| s.machine_shown()).as_deref() == Some("server")
    });
    until(&shell, cx, "the bell says the server's", |cx| {
        bell(&shell, cx) == Some(true)
    });

    // Turned off from the bell: on the server, this machine's untouched.
    click(&shell, "bell", cx);
    assert!(
        present(cx, "bell-dnd-switch"),
        "the panel shows Do not disturb"
    );
    click(&shell, "bell-dnd-switch", cx);
    eventually("the server lets it go", || !do_not_disturb(&server.user));
    until(&shell, cx, "the bell says it is off", |cx| {
        bell(&shell, cx) == Some(false)
    });
    assert!(!do_not_disturb(&pc.user), "this machine's is untouched");

    // On again from the bell, then back on this machine: its own again, still off.
    assert!(present(cx, "bell-dnd-switch"), "the panel is still open");
    click(&shell, "bell-dnd-switch", cx);
    eventually("the server holds it again", || do_not_disturb(&server.user));
    until(&shell, cx, "the bell says it is on", |cx| {
        bell(&shell, cx) == Some(true)
    });
    // The panel closed, the chooser is reached.
    if shell.read_with(cx, |s, _| s.bell_open()) {
        shell.update(cx, |s, cx| s.toggle_bell(cx));
        settle(&shell, cx);
    }
    assert!(
        !shell.read_with(cx, |s, _| s.bell_open()),
        "the panel is closed"
    );
    shell.update_in(cx, |shell, window, cx| {
        shell.choose_machine_for(None, "app", window, cx)
    });
    until(&shell, cx, "the bell says this machine's again", |cx| {
        bell(&shell, cx) == Some(false)
    });
    assert!(!do_not_disturb(&pc.user), "this machine's is untouched");
}

/// Where the element `id` is drawn, `None` when it is not drawn at all.
fn bounds_of(cx: &mut VisualTestContext, id: &str) -> Option<gpui_kit::Bounds<gpui_kit::Pixels>> {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id).map(|found| found.bounds()))
}

/// The hub's host gives the server the role `role`; this machine's window reads it.
fn server_role(hub: &TestHub, shell: &Entity<Shell>, role: Role, cx: &mut VisualTestContext) {
    hub.with_hub(|hub| hub.change_role("server", role).unwrap());
    let runs = role == Role::Runner;
    until(shell, cx, "the server's role is read", |cx| {
        shell.read_with(cx, |s, cx| {
            s.machines()
                .read(cx)
                .machines()
                .and_then(|read| read.machine("server"))
                .is_some_and(|server| server.runs() == runs)
        })
    });
}

#[gpui_kit::test]
fn two_machines_put_the_settings_picker_on_the_title_s_line(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "agents", cx);

    // Settings is a modal: its title and the picker are its header (#1145).
    let title = bounds_of(cx, "settings-dialog-title").expect("the title");
    let picker = bounds_of(cx, "settings-machine").expect("the picker");
    // On the title's line: level with the title, after it.
    assert!(
        picker.top() < title.bottom() && picker.bottom() > title.top(),
        "{picker:?} level with {title:?}"
    );
    assert!(picker.left() > title.right(), "{picker:?} after {title:?}");
    // The title is its label: "Settings of" is said to a reader, never written.
    assert_eq!(
        label(cx, "settings-machine-field").as_deref(),
        Some("Settings of")
    );
    assert!(
        !present(cx, "settings-machine-field-label"),
        "no words \"Settings of\" drawn"
    );
    let tabs = bounds_of(cx, "settings-tabs").expect("the tabs");
    assert!(tabs.top() >= picker.bottom(), "the tabs under the header");
}

#[gpui_kit::test]
fn one_machine_leaves_no_settings_picker_and_the_title_in_place(cx: &mut TestAppContext) {
    let (hub, pc, _server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "agents", cx);
    let title = bounds_of(cx, "settings-dialog-title").expect("the title");
    assert!(
        present(cx, "settings-machine-fold"),
        "the picker, in the header"
    );

    // The server only controls now: this machine is the only one that runs agents.
    server_role(&hub, &shell, Role::Controller, cx);
    until(&shell, cx, "the picker is gone", |cx| {
        !present(cx, "settings-machine-fold")
    });
    settle(&shell, cx);
    assert!(!present(cx, "settings-machine"));
    assert!(!present(cx, "settings-machine-field"));
    // The title stays where it starts; it widens into the picker's place.
    assert_eq!(
        bounds_of(cx, "settings-dialog-title").map(|bounds| bounds.origin),
        Some(title.origin)
    );
}

#[gpui_kit::test]
fn the_tabs_and_content_do_not_move_when_the_settings_picker_comes_or_goes(
    cx: &mut TestAppContext,
) {
    let (hub, pc, _server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "agents", cx);
    let tabs = bounds_of(cx, "settings-tabs").expect("the tabs");
    let page = bounds_of(cx, "settings-page").expect("the content");
    let whole = width_of(cx, "settings-machine-fold").expect("the picker's fold");

    // It goes, then comes back: frame by frame, it narrows or widens, and nothing else moves.
    for (role, gone) in [(Role::Controller, true), (Role::Runner, false)] {
        hub.with_hub(|hub| hub.change_role("server", role).unwrap());
        let widths = std::cell::RefCell::new(Vec::new());
        until(&shell, cx, "the picker has folded or unfolded", |cx| {
            assert_eq!(bounds_of(cx, "settings-tabs"), Some(tabs), "the tabs moved");
            assert_eq!(
                bounds_of(cx, "settings-page"),
                Some(page),
                "the content moved"
            );
            let width = width_of(cx, "settings-machine-fold");
            widths.borrow_mut().extend(width);
            match gone {
                true => width.is_none(),
                false => width.is_some_and(|width| (width - whole).abs() < 0.5),
            }
        });
        let widths = widths.into_inner();
        assert!(
            widths
                .iter()
                .any(|width| *width > 1. && *width < whole - 1.),
            "it folds, it does not jump: {widths:?}"
        );
    }
    settle(&shell, cx);
    assert_eq!(bounds_of(cx, "settings-tabs"), Some(tabs));
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn a_project_is_added_on_another_machine_with_its_folder_picked_there(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let folder = repository(&server.user, "code/reports");
    let (shell, cx) = window(&pc, cx);
    shell.update_in(cx, |s, window, cx| s.add_project(window, cx));
    settle(&shell, cx);

    // On which machine first: this one, then the runners, each with its role and state.
    assert_eq!(
        label(cx, "add-project-machine-here").as_deref(),
        Some("pc"),
        "this machine first"
    );
    // Each is marked by its icon in its colour, drawn by the kit.
    assert_eq!(
        colour("add-project-machine-here-leading"),
        Some(shade_of(&shell, None, cx))
    );
    assert_eq!(
        colour("add-project-machine-server-leading"),
        Some(shade_of(&shell, Some("server"), cx))
    );
    click(&shell, "add-project-machine-server", cx);
    // The form's machine: the page behind and its machine stay (#1271).
    until(&shell, cx, "the server is chosen", |cx| {
        shell.read_with(cx, |s, cx| {
            s.add_project_form().read(cx).machine() == Some("server")
        })
    });
    assert_eq!(shell.read_with(cx, |s, _| s.machine_shown()), None);
    click(&shell, "add-project-step-next", cx);
    // The folder is picked in the server's folders, opened one after the other, never typed.
    until(&shell, cx, "the server's home is listed", |cx| {
        present(cx, "add-project-folder-code")
    });
    assert!(
        !present(cx, "add-project-browse"),
        "no dialog of this machine's"
    );
    assert!(!present(cx, "add-project-folder"), "no path typed");
    assert_eq!(label(cx, "add-project-path").as_deref(), Some("server: ~"));
    click(&shell, "add-project-folder-code", cx);
    until(&shell, cx, "its code folder is listed", |cx| {
        present(cx, "add-project-folder-reports")
    });
    assert_eq!(
        label(cx, "add-project-path").as_deref(),
        Some("server: ~/code")
    );
    click(&shell, "add-project-folder-reports", cx);
    until(&shell, cx, "the folder is detected there", |cx| {
        shell.read_with(cx, |s, cx| {
            s.add_project_form()
                .read(cx)
                .detected()
                .is_some_and(|found| found.name == "reports")
        })
    });
    click(&shell, "add-project-next", cx);
    eventually("the project is the server's", || {
        listed_projects(&server.user).contains(&"reports".to_owned())
    });
    assert!(!listed_projects(&pc.user).contains(&"reports".to_owned()));
    let added = server
        .user
        .call("project.show", json!({"name": "reports"}))
        .unwrap();
    assert_eq!(added["folder"], folder.to_str().unwrap());
}

#[gpui_kit::test]
fn a_project_of_another_machine_opens_its_whole_page(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    project(&server.user, "reports");
    server
        .user
        .call(
            "agent.run",
            json!({"project": "reports", "message": "hello"}),
        )
        .unwrap();
    let (shell, cx) = window(&pc, cx);
    until(&shell, cx, "the server's project is a group", |cx| {
        present(cx, &id_text(project_id("reports")))
    });

    click(&shell, &id_text(project_id("reports")), cx);
    until(&shell, cx, "the server shows its page", |cx| {
        shell.read_with(cx, |s, cx| {
            s.machine_shown().as_deref() == Some("server")
                && s.main()
                    .read(cx)
                    .project_page()
                    .is_some_and(|page| page.read(cx).name() == "reports")
        })
    });
    settle(&shell, cx);
    assert!(!present(cx, "project-where"), "no path line (#1271)");
    // Its whole page: its tabs and its work.
    for id in [
        "project-tabs",
        "project-work",
        "project-settings",
        "new-workspace",
    ] {
        assert!(present(cx, id), "{id}");
    }
    let _ = pc;
}

/// The text of an element id that is a name.
fn id_text(id: gpui_kit::ElementId) -> String {
    match id {
        gpui_kit::ElementId::Name(name) => name.to_string(),
        other => panic!("not a name: {other:?}"),
    }
}

#[gpui_kit::test]
fn a_project_setting_of_another_machine_is_changed_there(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    for user in [&pc.user, &server.user] {
        user.call(
            "extension.set",
            json!({"name": "autosubscriptions", "enabled": true}),
        )
        .unwrap();
    }
    let (shell, cx) = window(&pc, cx);
    shell.update_in(cx, |s, window, cx| {
        s.choose_machine(Some("server".to_owned()), window, cx)
    });
    until(&shell, cx, "the server is shown", |cx| {
        shell.read_with(cx, |s, _| s.machine_shown()).as_deref() == Some("server")
    });
    settle(&shell, cx);
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    until(&shell, cx, "the server's settings of app are read", |cx| {
        shell
            .read_with(cx, |s, cx| {
                s.main().read(cx).project_settings_page().cloned()
            })
            .is_some_and(|page| {
                page.read_with(cx, |page, cx| page.is_loaded() && page.has_read(cx))
            })
    });
    settle(&shell, cx);
    assert!(
        !present(cx, "project-settings-where"),
        "no path line (#1271)"
    );
    click(&shell, "project-settings-tabs-features", cx);
    until(&shell, cx, "the subscriptions are a row", |cx| {
        present(cx, "project-features-autosubscriptions")
    });
    click(&shell, "project-features-autosubscriptions", cx);
    until(&shell, cx, "its page is in", |cx| {
        present(cx, "project-autosubscriptions-setting-ticket-closed")
    });
    click(
        &shell,
        "project-autosubscriptions-setting-ticket-closed",
        cx,
    );
    eventually("the server's app hears its ticket closed", || {
        watched_ticket(&server.user) == json!(["closed"])
    });
    assert_ne!(
        watched_ticket(&pc.user),
        json!(["closed"]),
        "this machine's app is unchanged"
    );
}

#[gpui_kit::test]
fn another_machine_s_vault_and_connections_are_managed_from_here(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "vault", cx);
    settings_of(&shell, "server", cx);
    click(&shell, "settings-tabs-vault", cx);
    let section = shell
        .read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .settings_page()
                .map(|page| page.read(cx).vault().clone())
        })
        .unwrap();
    until(&shell, cx, "the server's vault is read", |cx| {
        section.read_with(cx, |s, _| s.entries().is_some())
    });
    click(&shell, "add-vault-entry", cx);
    for (field, text) in [
        (
            flottille_window::vault::VaultSection::name_field
                as fn(&_) -> Option<&Entity<gpui_kit::base::input::InputState>>,
            "tracker",
        ),
        (
            flottille_window::vault::VaultSection::secret_field,
            "s3rver-0nly",
        ),
    ] {
        let field = section.read_with(cx, |s, _| field(s).unwrap().clone());
        cx.update(|window, cx| field.update(cx, |f, cx| f.set_value(text, window, cx)));
    }
    click(&shell, "save-vault-entry", cx);
    eventually("the entry is the server's", || {
        vault_names(&server.user).contains(&"tracker".to_owned())
    });
    assert!(!vault_names(&pc.user).contains(&"tracker".to_owned()));

    // Its connections are the server's, read there.
    click(&shell, "settings-tabs-features", cx);
    let connections = shell
        .read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .settings_page()
                .map(|page| page.read(cx).connections().clone())
        })
        .unwrap();
    // This machine's list was read when the window opened: the server's is read once it is shown.
    until(&shell, cx, "the server's connections are read", |cx| {
        server.log().contains("connection.list asked by pc")
            && connections.read_with(cx, |s, _| s.servers().is_some())
    });
}

#[gpui_kit::test]
fn a_finding_of_another_machine_is_marked_filed_there(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    // An agent of the server reports a finding there: this machine holds none.
    assert!(server.user.run(&["developer", "on"]).status.success());
    let opened = server.user.received_requests("session/new").len();
    server
        .user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = common::mcp::server_of(&server.user, opened);
    let mcp = common::mcp::Mcp::initialize(&url, &authorization);
    crate::window_developer_reports::report(&mcp, "Tickets list answers empty");

    let (shell, cx) = window(&pc, cx);
    // Tall enough for the end of General (Developer mode, its findings) in Settings' modal.
    cx.simulate_resize(size(px(1280.), px(3200.)));
    settings(&shell, "general", cx);
    settings_of(&shell, "server", cx);
    click(&shell, "settings-tabs-general", cx);
    // That machine answers when it can: before the page is at rest, or after, and its findings then
    // unfold. A row is there from the first frame of it, with no height yet to click.
    until(&shell, cx, "the server's finding is listed", |cx| {
        cx.update(|window, _| {
            window
                .try_find("finding-1-more")
                .is_some_and(|more| more.visible())
        })
    });
    settle(&shell, cx);
    click(&shell, "finding-1-more", cx);
    click(&shell, "finding-1-mark-filed", cx);
    until(&shell, cx, "the dialog opens", |cx| {
        present(cx, "finding-filed-modal")
    });
    let address = shell
        .read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .settings_page()
                .map(|page| page.read(cx).filing().read(cx).address().clone())
        })
        .unwrap();
    cx.update(|window, cx| {
        address.update(cx, |field, cx| {
            field.set_value("https://github.com/acme/flottille/issues/1540", window, cx)
        })
    });
    click(&shell, "finding-filed-save", cx);

    // Marked there, through the same method, asked by this machine; nothing of it here.
    let filed = |user: &User| -> Value {
        user.call("developer.reports", json!({})).unwrap()["findings"]
            .as_array()
            .unwrap()
            .first()
            .map_or(Value::Null, |finding| finding["filed"].clone())
    };
    eventually("the server's finding is filed", || {
        filed(&server.user) == "https://github.com/acme/flottille/issues/1540"
    });
    assert!(server.log().contains("developer.report_filed asked by pc"));
    assert_eq!(
        filed(&pc.user),
        Value::Null,
        "this machine holds no finding"
    );
    until(&shell, cx, "the row says where it went", |cx| {
        label(cx, "finding-1-filed").as_deref() == Some("Filed as #1540")
    });
}

#[gpui_kit::test]
fn a_machine_that_is_off_shows_greyed_and_sends_nothing(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "general", cx);
    settings_of(&shell, "server", cx);
    click(&shell, "settings-tabs-general", cx);
    until(&shell, cx, "the server's developer mode is read", |cx| {
        present(cx, "developer-switch")
    });

    assert!(server.user.run(&["daemon", "stop"]).status.success());
    pc.wait_for("server", "offline");
    until(&shell, cx, "the page says the server is off", |cx| {
        label(cx, "page-held").is_some_and(|said| said.starts_with("server offline since "))
    });
    // Greyed, not a daemon that does not answer: no restart is offered for another machine.
    assert!(!present(cx, "not-answering-banner"));
    assert!(present(cx, "page-held-veil"), "the page is greyed");
    let asked = pc.log().matches("asked by").count();
    click(&shell, "developer-switch", cx);
    settle(&shell, cx);
    assert!(
        toasts(&shell, cx)
            .iter()
            .all(|toast| !toast.contains("not")),
        "nothing was sent to be refused: {:?}",
        toasts(&shell, cx)
    );
    assert_eq!(pc.log().matches("asked by").count(), asked);

    // Its project rows in the sidebar are greyed too, and choosing it sends nothing either.
    settings_of(&shell, "here", cx);
    click(&shell, "settings-machine", cx);
    assert!(
        label(cx, "settings-machine-server-detail")
            .is_some_and(|said| said.contains("offline since")),
        "{:?}",
        label(cx, "settings-machine-server-detail")
    );
}

#[gpui_kit::test]
fn a_viewer_s_controls_are_disabled_with_the_reason(cx: &mut TestAppContext) {
    let hub = TestHub::new();
    let server = Machine::of(runner());
    let pc = Machine::of(runner());
    pair(&hub, &server, "server", "runner");
    pair(&hub, &pc, "pc", "viewer");
    pc.wait_for("server", "online");
    project(&server.user, "app");
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "general", cx);
    settings_of(&shell, "server", cx);
    click(&shell, "settings-tabs-general", cx);
    until(&shell, cx, "the reason is said", |cx| {
        label(cx, "page-held").as_deref() == Some("This device may only view server")
    });
    assert!(present(cx, "page-held-veil"), "its controls are disabled");
    click(&shell, "developer-switch", cx);
    settle(&shell, cx);
    assert!(!developer_on(&server.user));
    assert!(
        !server.log().contains("developer.set asked by pc"),
        "nothing was sent"
    );
    // Reading still works: the tabs are not held.
    click(&shell, "settings-tabs-agents", cx);
    assert_eq!(
        shell.read_with(cx, |s, cx| s
            .main()
            .read(cx)
            .settings_page()
            .map(|p| p.read(cx).tab())),
        Some(0)
    );
}

#[gpui_kit::test]
fn every_request_of_a_page_goes_to_its_machine_signed(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    repository(&server.user, "code/reports");
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "agents", cx);
    settings_of(&shell, "server", cx);
    for tab in ["agents", "vault", "general"] {
        click(&shell, &format!("settings-tabs-{tab}"), cx);
    }
    // The server's first read has come: what Settings shows is read from it.
    until(&shell, cx, "the server's developer mode is asked", |_| {
        server.log().contains("developer.show asked by pc")
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    until(&shell, cx, "the server's settings of app are asked", |_| {
        server.log().contains("project.settings asked by pc")
    });
    shell.update_in(cx, |s, window, cx| s.add_project(window, cx));
    until(&shell, cx, "the server's folders are asked", |_| {
        server.log().contains("project.folders asked by pc")
    });

    let log = server.log();
    for method in [
        "provider.list",
        "developer.show",
        "vault.list",
        "project.settings",
        "project.folders",
    ] {
        assert!(
            log.contains(&format!("{method} asked by pc")),
            "{method} was not carried to the server signed:\n{log}"
        );
    }
    // What is the window's own is asked of this machine only.
    assert!(!log.contains("appearance.show asked by pc"), "{log}");
}

/// The page of the project `name`, open on the machine in front.
fn open_project(shell: &Entity<Shell>, name: &str, cx: &mut VisualTestContext) {
    let project = name.to_owned();
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Project(project), window, cx)
    });
    let project = name.to_owned();
    until(shell, cx, "the project's page", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_page()
                .is_some_and(|page| page.read(cx).name() == project)
        })
    });
    settle(shell, cx);
}

/// The server's page of `app` is drawn: what it shows was read of the server.
fn server_page_of_app(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    until(shell, cx, "the server's page of app", |cx| {
        shown(shell, cx).as_deref() == Some("server")
            && shell.read_with(cx, |s, cx| {
                s.main()
                    .read(cx)
                    .project_page()
                    .is_some_and(|page| page.read(cx).name() == "app")
            })
    });
}

fn shown(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    shell.read_with(cx, |s, _| s.machine_shown())
}

#[gpui_kit::test]
fn the_composer_picks_the_machine_among_those_that_have_the_project(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    project(&pc.user, "solo");
    let (shell, cx) = window(&pc, cx);

    // A project on one machine has no picker.
    open_project(&shell, "solo", cx);
    assert!(!present(cx, "machine-picker"), "one machine: no picker");

    // On two, the picker says the machine in front and lists the machines that have the project.
    open_project(&shell, "app", cx);
    until(&shell, cx, "the machine picker", |cx| {
        present(cx, "machine-picker")
    });
    assert_eq!(label(cx, "machine-picker").as_deref(), Some("pc"));
    assert!(
        !present(cx, "machine-picker-mark"),
        "the kit draws the mark"
    );
    assert_eq!(
        colour("machine-picker-leading"),
        Some(shade_of(&shell, None, cx))
    );
    click(&shell, "machine-picker", cx);
    assert_eq!(
        seen("machine-choice-here-check"),
        Some(1.0),
        "the chosen row"
    );
    assert_eq!(seen("machine-choice-server-check"), Some(0.0));
    assert_eq!(
        colour("machine-choice-server-leading"),
        Some(shade_of(&shell, Some("server"), cx))
    );
    assert_eq!(
        label(cx, "machine-choice-here-label").as_deref(),
        Some("pc")
    );
    assert_eq!(
        label(cx, "machine-choice-server-label").as_deref(),
        Some("server")
    );

    // Choosing the server shows its page of the project, the place back on `main`.
    click(&shell, "machine-choice-server", cx);
    until(&shell, cx, "the server's page of the project", |cx| {
        shell.read_with(cx, |s, cx| {
            s.machine_shown().as_deref() == Some("server")
                && s.main()
                    .read(cx)
                    .project_page()
                    .is_some_and(|page| page.read(cx).name() == "app")
        })
    });
    settle(&shell, cx);
    assert_eq!(label(cx, "machine-picker").as_deref(), Some("server"));
    assert_eq!(
        colour("machine-picker-leading"),
        Some(shade_of(&shell, Some("server"), cx)),
        "the button's icon follows the machine chosen"
    );
    assert_eq!(label(cx, "place-picker").as_deref(), Some("main"));
}

#[gpui_kit::test]
fn an_offline_machine_is_disabled_in_the_picker_and_says_since_when(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    open_project(&shell, "app", cx);
    until(&shell, cx, "the machine picker", |cx| {
        present(cx, "machine-picker")
    });
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    pc.wait_for("server", "offline");
    until(&shell, cx, "the picker lists the server as off", |cx| {
        if !present(cx, "machine-choice-server") {
            cx.update(|window, cx| window.click("machine-picker".to_owned(), cx));
        }
        label(cx, "machine-choice-server-detail")
            .is_some_and(|said| said.starts_with("offline since "))
    });
    click(&shell, "machine-choice-server", cx);
    assert_eq!(shown(&shell, cx), None, "an offline machine is not chosen");
}

#[gpui_kit::test]
fn a_chosen_machine_that_goes_off_says_to_pick_another_or_wait(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    open_project(&shell, "app", cx);
    until(&shell, cx, "the machine picker", |cx| {
        present(cx, "machine-picker")
    });
    click(&shell, "machine-picker", cx);
    click(&shell, "machine-choice-server", cx);
    server_page_of_app(&shell, cx);
    settle(&shell, cx);
    assert!(!present(cx, "composer-machine-off"), "online: no notice");

    assert!(server.user.run(&["daemon", "stop"]).status.success());
    pc.wait_for("server", "offline");
    until(&shell, cx, "the notice under the composer", |cx| {
        label(cx, "composer-machine-off").is_some_and(|said| {
            said.starts_with("server is offline since ") && said.contains("pick another")
        })
    });
    // It can be left: this machine is still chosen from the picker.
    click(&shell, "machine-picker", cx);
    click(&shell, "machine-choice-here", cx);
    until(&shell, cx, "this machine is back in front", |cx| {
        shown(&shell, cx).is_none()
    });
    settle(&shell, cx);
    assert!(!present(cx, "composer-machine-off"));
}

#[gpui_kit::test]
fn the_composer_machine_picker_folds_away_when_the_project_is_on_one_machine_only(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    open_project(&shell, "app", cx);
    until(&shell, cx, "the machine picker", |cx| {
        present(cx, "machine-picker")
    });
    settle(&shell, cx);

    // At rest it is drawn whole, not clipped.
    let whole = width_of(cx, "machine-picker-fold").expect("the picker is drawn");
    let picker = width_of(cx, "machine-picker").expect("its button");
    assert!(whole >= picker && whole > 40., "{whole} {picker}");

    // The server drops the project: the picker narrows and fades while it goes, then is gone.
    server
        .user
        .call("project.remove", json!({"name": "app"}))
        .unwrap();
    let drawn = std::cell::RefCell::new(Vec::new());
    until(&shell, cx, "the picker is gone", |cx| {
        match width_of(cx, "machine-picker-fold") {
            Some(width) => {
                drawn.borrow_mut().push(width);
                false
            }
            None => true,
        }
    });
    let drawn = drawn.into_inner();
    assert!(
        drawn.iter().any(|width| *width > 1. && *width < whole - 1.),
        "it narrows before it is gone: {drawn:?}"
    );
    assert!(
        drawn.windows(2).all(|pair| pair[1] <= pair[0] + 0.5),
        "and never widens again: {drawn:?}"
    );
    assert!(!present(cx, "machine-picker"));
    settle(&shell, cx);
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn leaving_an_off_machine_brings_this_machine_s_own_page_of_the_project(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    open_project(&shell, "app", cx);
    until(&shell, cx, "the machine picker", |cx| {
        present(cx, "machine-picker")
    });
    click(&shell, "machine-picker", cx);
    click(&shell, "machine-choice-server", cx);
    server_page_of_app(&shell, cx);
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    pc.wait_for("server", "offline");
    until(&shell, cx, "the notice under the composer", |cx| {
        present(cx, "composer-machine-off")
    });
    settle(&shell, cx);
    let whole = height_of(cx, "composer-machine-off-line").expect("its frame");
    assert!(whole > 10., "{whole}");

    // Leaving the machine brings this machine's own page of the project, a new one that enters
    // (#1271): the server's page, its composer and its notice wait with the server's pages.
    let left = shell.read_with(cx, |s, cx| {
        s.main().read(cx).project_page().cloned().unwrap()
    });
    click_without_settling(&shell, "machine-picker", cx);
    cx.update(|window, cx| window.click("machine-choice-here".to_owned(), cx));
    until(&shell, cx, "this machine's page", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_page()
                .is_some_and(|page| page != &left && page.read(cx).machine().is_none())
        })
    });
    settle(&shell, cx);
    assert!(!present(cx, "composer-machine-off"));
}

/// What is drawn over the fixed header (the title and the tabs) or over the sentence of another
/// machine's page: the sentence is read in what scrolls, so that it passes with it, and what
/// scrolls, cut to its page, never reaches the header.
fn drawn_over_the_header(cx: &mut VisualTestContext) -> Vec<String> {
    let in_page =
        |path: &[gpui_kit::ElementId]| path.iter().any(|id| *id == "settings-page".into());
    cx.update(|window, _| {
        let tabs = window.find("settings-tabs").bounds();
        let page = window.find("settings-page").bounds();
        let own = window.find("settings-own");
        let mut over = Vec::new();
        if !in_page(own.path()) {
            over.push("the sentence stays fixed above what scrolls".to_owned());
        }
        if page.origin.y < tabs.bottom() {
            over.push(format!(
                "the page starts at {:?}, the tabs end at {:?}",
                page.origin.y,
                tabs.bottom()
            ));
        }
        for element in window.elements() {
            if !in_page(element.path()) {
                continue;
            }
            let drawn = element.bounds().intersect(&page);
            if drawn.size.width > px(0.) && drawn.size.height > px(0.) && drawn.intersects(&tabs) {
                over.push(format!("{:?} is drawn at {drawn:?}", element.path().last()));
            }
        }
        over
    })
}

#[gpui_kit::test]
fn settings_content_never_draws_under_the_fixed_line_while_it_scrolls(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    scroll_clear_of_the_own_line(&shell, cx);
}

/// A machine this device may only view holds its page (its ink fades, its controls are held): the
/// held page scrolls clear of the sentence as well.
#[gpui_kit::test]
fn settings_content_of_a_viewed_machine_never_draws_under_the_fixed_line(cx: &mut TestAppContext) {
    let hub = TestHub::new();
    let server = Machine::of(runner());
    let pc = Machine::of(runner());
    pair(&hub, &server, "server", "runner");
    pair(&hub, &pc, "pc", "viewer");
    pc.wait_for("server", "online");
    project(&server.user, "app");
    let (shell, cx) = window(&pc, cx);
    scroll_clear_of_the_own_line(&shell, cx);
}

fn scroll_clear_of_the_own_line(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    settings(shell, "general", cx);
    settings_of(shell, "server", cx);
    for shade in ["light", "dark"] {
        // The window's own shade, set while it is tall enough to reach the control.
        cx.simulate_resize(size(px(1000.), px(2400.)));
        click(shell, "settings-tabs-general", cx);
        settle(shell, cx);
        // A held page takes no click; its shade stays the first one.
        if !present(cx, "page-held-veil") {
            click(shell, &format!("appearance-shade-{shade}"), cx);
        }
        // Short, so that every tab scrolls.
        for width in [1000., 640., 440.] {
            cx.simulate_resize(size(px(width), px(520.)));
            let mut scrolled = false;
            for tab in [
                "agents",
                "approvals",
                "features",
                "vault",
                "machines",
                "general",
            ] {
                // Chosen through the page: in a narrow window the last tabs (General) are
                // scrolled out of the row's view, and a click needs them in sight.
                let entry = flottille_window::settings::SECTIONS
                    .iter()
                    .position(|(key, _)| *key == tab)
                    .expect("a tab of Settings");
                shell.update(cx, |s, cx| {
                    let page = s
                        .main()
                        .read(cx)
                        .settings_page()
                        .cloned()
                        .expect("Settings");
                    page.update(cx, |page, cx| page.choose(entry, cx));
                });
                settle(shell, cx);
                let at = bounds_of(cx, "settings-page").expect("the page").center();
                let before = content_top(cx);
                for turn in 0..8 {
                    assert_eq!(
                        drawn_over_the_header(cx),
                        Vec::<String>::new(),
                        "{tab}, {shade}, {width} px wide, after {turn} turns of the wheel"
                    );
                    cx.simulate_event(gpui_kit::ScrollEvent {
                        position: at,
                        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-120.))),
                        ..Default::default()
                    });
                    settle(shell, cx);
                }
                scrolled |= content_top(cx) < before;
            }
            assert!(scrolled, "the wheel scrolls a tab at {width} px wide");
        }
    }
}

/// Where the first of what the page scrolls is drawn.
fn content_top(cx: &mut VisualTestContext) -> gpui_kit::Pixels {
    cx.update(|window, _| {
        window
            .elements()
            .into_iter()
            .filter(|element| {
                element
                    .path()
                    .iter()
                    .any(|id| *id == "settings-page".into())
            })
            .filter(|element| element.path().last() != Some(&"settings-page".into()))
            .map(|element| element.bounds().origin.y)
            .fold(px(f32::MAX), |least, y| least.min(y))
    })
}

/// #1541: the folder is a path of this computer's file system: another machine's page has no
/// button that would open nothing, or worse a folder of this one that is not its own.
#[gpui_kit::test]
fn another_machines_developer_mode_has_no_open_folder_button(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    assert!(server.user.run(&["developer", "on"]).status.success());
    assert!(pc.user.run(&["developer", "on"]).status.success());
    let (shell, cx) = window(&pc, cx);
    settings(&shell, "general", cx);
    until(&shell, cx, "this machine's folder button shows", |cx| {
        present(cx, "developer-open-folder")
    });

    settings_of(&shell, "server", cx);
    until(&shell, cx, "the server's log path shows", |cx| {
        present(cx, "developer-file")
    });
    settle(&shell, cx);
    assert!(!present(cx, "developer-open-folder"));

    settings_of(&shell, "here", cx);
    until(&shell, cx, "this machine's folder button is back", |cx| {
        present(cx, "developer-open-folder")
    });
}

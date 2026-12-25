//! The scenarios of #1614: from a project's Settings, choosing another machine that has the
//! project shows that machine's Settings of it, loading until they are read and never the empty
//! "No project yet." page; the switch reads the project's settings, not the whole machine; a
//! machine that does not answer is said so. On GPUI's test platform in front of real daemons (a
//! hub, `pc` and `server`, each with its own temporary HOME and XDG folders and fake agents),
//! through a relay that sees, holds or swallows what the window asks the server. Throwaway
//! repositories. No window opens on a screen.

use crate::common;
use crate::remote::{Machine, pc_and_server_on};

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::device::Device;
use flottille_window::link::Connect;
use flottille_window::page::Page;
use flottille_window::shell::Selection;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// How long a link, a read of the machines or a page may take.
const WAIT: Duration = Duration::from_secs(60);
/// The empty page's button: never drawn while the project exists.
const EMPTY_PAGE: &str = "add-first-project";
/// The main area's loading veil.
const VEIL: &str = "main-skeleton";
const APP: &str = "https://git.example/acme/app.git";

/// Stands between the window and `pc`'s daemon, and sees what is asked of the server: each
/// request's method, in order; the methods it holds are sent on once released; silent, nothing
/// asked of the server is sent on.
#[derive(Clone, Default)]
struct Relay {
    asked: Arc<Mutex<Vec<String>>>,
    held: Arc<Mutex<Vec<&'static str>>>,
    silent: Arc<AtomicBool>,
}

impl Relay {
    fn connect(&self, local: Connect) -> Connect {
        let relay = self.clone();
        Arc::new(move || {
            let daemon = local()?;
            let (window, ours) = UnixStream::pair()?;
            let (mut to_daemon, back) = (daemon.try_clone()?, daemon);
            let (from_window, mut to_window) = (ours.try_clone()?, ours);
            let carried = relay.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(&from_window).lines() {
                    let Ok(line) = line else { break };
                    let request: Value = serde_json::from_str(&line).unwrap_or_default();
                    if request["machine"] == "server" {
                        let method = request["signed"]["method"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned();
                        carried.asked.lock().unwrap().push(method.clone());
                        if carried.silent.load(Ordering::SeqCst) {
                            continue;
                        }
                        let deadline = Instant::now() + WAIT;
                        while carried.held.lock().unwrap().contains(&method.as_str())
                            && Instant::now() < deadline
                        {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    }
                    if writeln!(to_daemon, "{line}").is_err() {
                        break;
                    }
                }
                let _ = from_window.shutdown(std::net::Shutdown::Both);
                let _ = to_daemon.shutdown(std::net::Shutdown::Both);
            });
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut &back, &mut to_window);
                let _ = to_window.shutdown(std::net::Shutdown::Both);
                let _ = back.shutdown(std::net::Shutdown::Both);
            });
            Ok(window)
        })
    }

    fn hold(&self, methods: &[&'static str]) {
        self.held.lock().unwrap().extend_from_slice(methods);
    }

    fn release(&self) {
        self.held.lock().unwrap().clear();
    }

    /// What was asked of the server since `from` requests had been.
    fn asked_since(&self, from: usize) -> Vec<String> {
        self.asked.lock().unwrap()[from..].to_vec()
    }

    fn count(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

fn fake_user() -> User {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// The project `name` on `machine`, over a throwaway repository whose remote is `remote`.
fn add(machine: &Machine, name: &str, remote: &str) {
    let user = &machine.user;
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.git(&folder, &["remote", "add", "origin", remote]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

/// A session the user starts in `project` on `machine`, its first turn ended.
fn session(machine: &Machine, project: &str, message: &str) {
    let started = machine
        .user
        .call(
            "agent.start",
            json!({"project": project, "message": message}),
        )
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || {
        machine
            .user
            .call("agent.show", json!({"agent": id}))
            .unwrap()["agent"]["state"]
            == "idle"
    });
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `pc` and `server`, `app` on both (one repository), the server with sessions of its own; the
/// window on `pc` behind `relay`, both machines read, on this machine's Settings of `app` with
/// its switch of machines.
fn on_app_s_settings<'a>(
    relay: &Relay,
    cx: &'a mut TestAppContext,
) -> (
    (crate::remote::TestHub, Machine, Machine),
    Entity<Shell>,
    &'a mut VisualTestContext,
) {
    on_app_s_settings_of(relay, fake_user(), APP, cx)
}

/// `on_app_s_settings`, the server being `server` (a user of its own), `app` on `remote` on both
/// machines (a project is the same on two machines by its remote).
fn on_app_s_settings_of<'a>(
    relay: &Relay,
    server: User,
    remote: &str,
    cx: &'a mut TestAppContext,
) -> (
    (crate::remote::TestHub, Machine, Machine),
    Entity<Shell>,
    &'a mut VisualTestContext,
) {
    let (hub, pc, server) = pc_and_server_on(Machine::of(fake_user()), server);
    add(&pc, "app", remote);
    add(&server, "app", remote);
    session(&server, "app", "Tidy the readme");
    session(&server, "app", "Write the release notes");
    eventually("pc is told the server's projects", || {
        let lists = pc.user.call("remote.sessions", json!({})).unwrap();
        lists["machines"][0]["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|p| p["name"] == "app")
    });
    let env = Environment {
        os_release: pc.user.path("os-release"),
        state_home: pc.user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect = relay.connect(Arc::new(pc.user.connector()));
    let device = Some(Device::in_folder(pc.folder()));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1280.), px(1600.)));
    until(&shell, cx, "the server is known online, with app", |cx| {
        shell.read_with(cx, |s, cx| {
            s.machines().read(cx).machines().is_some_and(|read| {
                read.machine("server").is_some_and(|m| m.online())
                    && read.has_project(Some("server"), "app")
            })
        })
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    until(&shell, cx, "this machine's settings of app", |cx| {
        present(cx, "project-settings-machine") && settings_loaded(&shell, cx)
    });
    settle(&shell, cx);
    ((hub, pc, server), shell, cx)
}

/// One step of the window as the platform runs it: what the links sent, time, then a frame. No
/// step ever shows the empty page: `app` exists on both machines.
fn step(shell: &Entity<Shell>, by: Duration, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(by);
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert!(
        !present(cx, EMPTY_PAGE),
        "the page says there is no project, on {:?} of {:?}",
        shell.read_with(cx, |s, cx| s.main().read(cx).page().clone()),
        shell.read_with(cx, |s, _| s.machine_shown()),
    );
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + WAIT;
    loop {
        step(shell, Duration::from_millis(16), cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        step(shell, Duration::from_millis(16), cx);
    }
}

fn present(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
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

fn shown(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    shell.read_with(cx, |s, _| s.machine_shown())
}

/// The settings of `app` are the page, their forms read.
fn settings_loaded(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |s, cx| {
        s.main().read(cx).page() == &Page::ProjectSettings { name: "app".into() }
            && s.main()
                .read(cx)
                .project_settings_page()
                .is_some_and(|page| page.read(cx).name() == "app" && page.read(cx).is_loaded())
    })
}

/// The switch of the settings' machines, `server` chosen.
fn choose_the_server(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click("project-settings-machine", cx));
    until(shell, cx, "the server is offered", |cx| {
        present(cx, "project-settings-machine-server")
    });
    cx.update(|window, cx| window.click("project-settings-machine-server", cx));
}

/// The server's settings of `app`, shown and read, with nothing loading over them.
fn on_the_server_s_settings(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shown(shell, cx).as_deref() == Some("server")
        && settings_loaded(shell, cx)
        && present(cx, "project-settings-dialog-title")
        && !present(cx, VEIL)
}

#[gpui_kit::test]
fn choosing_another_machine_in_a_project_s_settings_shows_it_loading_never_empty(
    cx: &mut TestAppContext,
) {
    let relay = Relay::default();
    let (_machines, shell, cx) = on_app_s_settings(&relay, cx);
    // The server answers nothing of the project, nor of its projects, for now.
    relay.hold(&["project.settings", "project.list"]);

    choose_the_server(&shell, cx);
    until(&shell, cx, "the server's page in front", |cx| {
        shown(&shell, cx).as_deref() == Some("server")
    });
    // Meanwhile its settings are loading, as such: the page of app, its skeleton where the
    // project's file will be read; never another page.
    for _ in 0..30 {
        step(&shell, Duration::from_millis(16), cx);
        assert_eq!(
            shell.read_with(cx, |s, _| s.selected().cloned()),
            Some(Selection::ProjectSettings("app".into()))
        );
        // Their own skeleton, not the veil over the main area: the page is already there.
        assert!(
            present(cx, "tracker-skeleton"),
            "nothing says the server's settings are loading, on {:?}",
            shell.read_with(cx, |s, cx| s.main().read(cx).page().clone())
        );
        assert!(!present(cx, VEIL), "the main area is veiled");
    }

    relay.release();
    until(&shell, cx, "the server's settings of app", |cx| {
        on_the_server_s_settings(&shell, cx)
    });
    // The skeleton fades out once they are read.
    until(&shell, cx, "the tracker's skeleton fades out", |cx| {
        !present(cx, "tracker-skeleton")
    });
}

#[gpui_kit::test]
fn a_project_s_settings_on_another_machine_open_with_one_read(cx: &mut TestAppContext) {
    let relay = Relay::default();
    let (_machines, shell, cx) = on_app_s_settings(&relay, cx);
    let from = relay.count();

    let clicked = Instant::now();
    choose_the_server(&shell, cx);
    until(&shell, cx, "the server's settings of app", |cx| {
        on_the_server_s_settings(&shell, cx)
    });
    let took = clicked.elapsed();
    let asked = relay.asked_since(from);
    eprintln!(
        "the server's settings of app: {took:?}, {} requests: {asked:?}",
        asked.len()
    );
    // The project's settings once; no link of its own reading the whole server, its projects,
    // sessions and trees, which the page does not show. (The sidebar's "Ended" group reads the
    // server's ended sessions on its own schedule, with an `agent.list` of its own link.)
    assert_eq!(
        asked.iter().filter(|m| *m == "project.settings").count(),
        1,
        "{asked:?}"
    );
    for whole in [
        "events.watch",
        "project.list",
        "agent.trees",
        "agent.show",
        "approval.list",
    ] {
        assert!(
            !asked.iter().any(|m| m == whole),
            "the switch read the server's sessions ({whole}): {asked:?}"
        );
    }
}

#[gpui_kit::test]
fn a_silent_machine_chosen_in_settings_says_so(cx: &mut TestAppContext) {
    let relay = Relay::default();
    let (_machines, shell, cx) = on_app_s_settings(&relay, cx);
    shell.update(cx, |_, _| {
        flottille_window::link::not_answering_after_on_this_thread(Duration::from_secs(2))
    });
    relay.silent.store(true, Ordering::SeqCst);

    choose_the_server(&shell, cx);
    let deadline = Instant::now() + WAIT;
    loop {
        step(&shell, Duration::from_millis(200), cx);
        if label(cx, "machine-not-answering").is_some() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the page never said the server does not answer"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(
        label(cx, "machine-not-answering").as_deref(),
        Some("server does not answer")
    );
    assert_eq!(shown(&shell, cx).as_deref(), Some("server"));
    // It stays said, the page of app behind it, never the empty page.
    for _ in 0..20 {
        step(&shell, Duration::from_millis(100), cx);
        assert!(present(cx, "machine-not-answering"));
    }
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::ProjectSettings("app".into()))
    );
}

/// A throwaway repository at `home/code/<name>` of `machine`.
fn repository(machine: &Machine, name: &str) {
    let user = &machine.user;
    let folder = user.path(&format!("home/code/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "reports\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
}

#[gpui_kit::test]
fn a_project_added_on_another_machine_shows_its_settings_never_empty(cx: &mut TestAppContext) {
    let relay = Relay::default();
    let (machines, shell, cx) = on_app_s_settings(&relay, cx);
    let (_hub, _pc, server) = &machines;
    repository(server, "reports");

    // Add project, the server chosen in it, its folder picked there.
    shell.update_in(cx, |s, window, cx| s.add_project(window, cx));
    settle(&shell, cx);
    cx.update(|window, cx| window.click("add-project-machine-server", cx));
    until(&shell, cx, "the server is chosen", |cx| {
        shell.read_with(cx, |s, cx| {
            s.add_project_form().read(cx).machine() == Some("server")
        })
    });
    cx.update(|window, cx| window.click("add-project-step-next", cx));
    until(&shell, cx, "the server's home is listed", |cx| {
        present(cx, "add-project-folder-code")
    });
    cx.update(|window, cx| window.click("add-project-folder-code", cx));
    until(&shell, cx, "its code folder is listed", |cx| {
        present(cx, "add-project-folder-reports")
    });
    cx.update(|window, cx| window.click("add-project-folder-reports", cx));
    until(&shell, cx, "the folder is detected there", |cx| {
        shell.read_with(cx, |s, cx| {
            s.add_project_form()
                .read(cx)
                .detected()
                .is_some_and(|found| found.name == "reports")
        })
    });
    cx.update(|window, cx| window.click("add-project-next", cx));

    // Its settings, on the server, at once: every step of the window is checked never to draw
    // the empty page (`step`), and the page ends loaded.
    until(&shell, cx, "the server's settings of reports", |cx| {
        shown(&shell, cx).as_deref() == Some("server")
            && shell.read_with(cx, |s, cx| {
                s.main().read(cx).page()
                    == &Page::ProjectSettings {
                        name: "reports".into(),
                    }
                    && s.main()
                        .read(cx)
                        .project_settings_page()
                        .is_some_and(|page| {
                            page.read(cx).name() == "reports" && page.read(cx).is_loaded()
                        })
            })
    });
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::ProjectSettings("reports".into()))
    );
}

#[gpui_kit::test]
fn the_forge_row_of_another_machine_says_its_gh_account(cx: &mut TestAppContext) {
    // Only the server has a `gh`, signed in as `octocat` with a token that has no `workflow`
    // scope, and its repository has workflows: what its Forge row says is what its `gh` says.
    let server = fake_user().with_fake_gh();
    server.gh_script(json!({"user": {"login": "octocat"}, "scopes": ["repo"]}));
    let relay = Relay::default();
    let (machines, shell, cx) =
        on_app_s_settings_of(&relay, server, "https://github.com/acme/app.git", cx);
    let (_hub, _pc, server) = &machines;
    let folder = server.user.path("work/app");
    std::fs::create_dir_all(folder.join(".github/workflows")).unwrap();
    std::fs::write(folder.join(".github/workflows/ci.yml"), "name: ci\n").unwrap();
    server
        .user
        .call(
            "project.set_settings",
            json!({"name": "app", "repositories": [
                {"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}
            ]}),
        )
        .unwrap();

    choose_the_server(&shell, cx);
    until(&shell, cx, "the server's settings of app", |cx| {
        on_the_server_s_settings(&shell, cx)
    });
    until(&shell, cx, "the server's gh is read", |cx| {
        label(cx, "repository-forge-.").is_some_and(|said| said.contains("o***"))
    });
    settle(&shell, cx);

    assert_eq!(
        label(cx, "repository-forge-.").as_deref(),
        Some("GitHub · gh · o***")
    );
    let said = label(cx, "repository-program-.-state").unwrap();
    assert!(
        said.starts_with("gh on server (user ")
            && said.ends_with("lacks the workflow scope: run `gh auth refresh -s workflow` there"),
        "{said}"
    );
}

#[gpui_kit::test]
fn a_save_answered_while_another_machine_is_shown_is_shown_once_back(cx: &mut TestAppContext) {
    let relay = Relay::default();
    let ((_hub, _pc, server), shell, cx) = on_app_s_settings(&relay, cx);
    let checks = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.click("project-settings-tabs-instructions", cx));
        settle(shell, cx);
        shell.read_with(cx, |s, cx| {
            let page = s.main().read(cx).project_settings_page().unwrap();
            page.read(cx).message_checks().clone()
        })
    };
    choose_the_server(&shell, cx);
    until(&shell, cx, "the server's settings of app", |cx| {
        on_the_server_s_settings(&shell, cx)
    });
    let section = checks(&shell, cx);
    relay.hold(&["project.set_message_checks"]);
    cx.update(|window, cx| window.click("message-checks-edit-app", cx));
    section.update_in(cx, |s, window, cx| {
        let field = s.field().unwrap().clone();
        field.update(cx, |f, cx| f.set_value("lint-a {message}", window, cx));
        s.save(cx);
        s.close(cx);
    });
    settle(&shell, cx);

    shell.update_in(cx, |s, window, cx| s.choose_machine(None, window, cx));
    until(&shell, cx, "this machine's settings of app", |cx| {
        shown(&shell, cx).is_none() && settings_loaded(&shell, cx)
    });
    relay.release();
    until(&shell, cx, "the server keeps it", |_| {
        let settings = server
            .user
            .call("project.settings", json!({"name": "app"}))
            .unwrap();
        settings["message_checks"] == json!(["lint-a {message}"])
    });
    // The answer comes here, while the server's page is not in front.
    for _ in 0..50 {
        step(&shell, Duration::from_millis(16), cx);
        std::thread::sleep(Duration::from_millis(10));
    }

    choose_the_server(&shell, cx);
    until(&shell, cx, "the server's settings again", |cx| {
        on_the_server_s_settings(&shell, cx)
    });
    let section = checks(&shell, cx);
    cx.update(|window, cx| window.click("message-checks-edit-app", cx));
    let typed = section.read_with(cx, |s, cx| s.typed(cx).filter(|_| s.is_open()));
    assert_eq!(typed.as_deref(), Some("lint-a {message}"));
}

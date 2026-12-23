//! `flottille open <bot>` (#2320, `docs/cli.md`): the real command in front of the window, open or
//! not, whichever machine the bot runs on. The window is on GPUI's test platform, listening on the
//! real socket of a throwaway user; the window the command starts finds its place held, so that
//! none opens on a screen.

use crate::common;
use crate::remote::{Machine, pc_and_server_on};

use std::os::unix::net::UnixListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_core::paths::Paths;
use flottille_window::Shell;
use flottille_window::instance::{self, Start};
use flottille_window::link::Connect;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

pub(crate) fn paths(user: &User) -> Paths {
    Paths {
        runtime: user.path("runtime/flottille"),
        state: user.path("state/flottille"),
        config: user.path("config/flottille"),
        data: user.path("data/flottille"),
    }
}

/// The window of `user`, started on `page` when one is given.
fn window<'a>(
    user: &User,
    page: Option<&str>,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let mut shell = Shell::new_polled(connect, window, cx);
        if let Some(page) = page {
            shell.reopen(page);
        }
        shell
    });
    cx.simulate_resize(size(px(1280.), px(1600.)));
    (shell, cx)
}

/// The window listens to the commands of its user, as the program's does.
pub(crate) fn listening(user: &User, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let Start::First(instance) = instance::acquire(&paths(user)).unwrap() else {
        panic!("another window is open");
    };
    let shell = shell.clone();
    cx.update(|window, cx| flottille_window::serve_asks(instance, Some(shell), window, cx));
    // What is asked comes from a thread of its own.
    cx.executor().allow_parking();
}

pub(crate) fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(Duration::from_millis(16));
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

/// The name the header of the bot's page in front says.
fn bot_shown(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find("bot-title")
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// A bot named `name`: its id.
fn made(user: &User, name: &str, default: bool) -> String {
    user.call(
        "bot.create",
        json!({"name": name, "look": {"colour": "#4f8cf7"}, "default": default}),
    )
    .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// What `flottille open <named>` said.
pub(crate) fn open(user: &User, named: &str) -> String {
    let output = user.run(&["open", named]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// The page of a `flottille window --open <page>` that names `id`, while it runs.
fn page_started(id: &str) -> Option<String> {
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|process| std::fs::read(process.path().join("cmdline")).ok())
        .find_map(|line| {
            let words: Vec<&str> = std::str::from_utf8(&line).ok()?.split('\0').collect();
            let at = words.iter().position(|word| *word == "--open")?;
            (words[at - 1] == "window" && words[at + 1].ends_with(id))
                .then(|| words[at + 1].to_owned())
        })
}

/// What `flottille open <named>` said with no window open, and the page it started one on, which
/// names `id`: that window finds its place held and leaves, so that none shows.
pub(crate) fn started(user: &User, named: &str, id: &str) -> (String, String) {
    // The place of the one window is held and nobody listens: the window started waits for the
    // one that seems to open.
    let place = std::fs::File::create(paths(user).window_lock()).unwrap();
    place.lock().unwrap();

    let said = open(user, named);

    let deadline = Instant::now() + Duration::from_secs(2);
    let page = loop {
        if let Some(page) = page_started(id) {
            break page;
        }
        assert!(Instant::now() < deadline, "no window was started");
        std::thread::sleep(Duration::from_millis(5));
    };
    // It finds a window open there, and leaves.
    let _listener = UnixListener::bind(paths(user).window_socket()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while page_started(id).is_some() {
        assert!(Instant::now() < deadline, "the window started stays");
        std::thread::sleep(Duration::from_millis(20));
    }
    (said, page)
}

#[gpui_kit::test]
fn open_shows_a_bot_s_page_in_the_open_window(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    made(&user, "Ada", true);
    let grace = made(&user, "Grace", false);
    let (shell, cx) = window(&user, None, cx);
    until(&shell, cx, "the default bot's page", |cx| {
        bot_shown(cx).as_deref() == Some("Ada")
    });
    listening(&user, &shell, cx);

    // By its name, its case aside, then by its id.
    assert_eq!(
        open(&user, "grace"),
        "Asked the window to show Grace's page."
    );
    until(&shell, cx, "Grace's page", |cx| {
        bot_shown(cx).as_deref() == Some("Grace")
    });
    open(&user, "Ada");
    until(&shell, cx, "Ada's page", |cx| {
        bot_shown(cx).as_deref() == Some("Ada")
    });
    open(&user, &grace);
    until(&shell, cx, "Grace's page again", |cx| {
        bot_shown(cx).as_deref() == Some("Grace")
    });
}

#[gpui_kit::test]
fn open_starts_the_window_on_a_bot(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    made(&user, "Ada", true);
    let grace = made(&user, "Grace", false);

    let (said, page) = started(&user, "Grace", &grace);

    assert_eq!(said, "No window was open: started one on Grace's page.");
    assert_eq!(page, format!("bot:{grace}"));

    // Started on that page, it shows the bot, not the default one.
    let (shell, cx) = window(&user, Some(&page), cx);
    until(&shell, cx, "Grace's page", |cx| {
        bot_shown(cx).as_deref() == Some("Grace")
    });
}

#[gpui_kit::test]
fn open_shows_a_bot_of_another_machine(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    made(&pc.user, "Ada", true);
    let grace = made(&server.user, "Grace", false);
    let listed = || pc.user.call("bot.list", json!({})).unwrap()["bots"].clone();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !listed().as_array().unwrap().iter().any(|bot| {
        // Its machine is on, as this one says it.
        bot["id"] == grace && bot["state"] != "offline"
    }) {
        assert!(Instant::now() < deadline, "the pc never lists it");
        std::thread::sleep(Duration::from_millis(50));
    }

    // Started on it, as the command starts the window when none is open.
    let (shell, cx) = crate::window_bots::window_signing(&pc, cx);
    shell.update(cx, |shell, _| shell.reopen(&format!("bot:{grace}")));
    until(&shell, cx, "Grace's page at start", |cx| {
        bot_shown(cx).as_deref() == Some("Grace")
    });

    // Open: the same command as for a bot of this machine, by its name and by its id.
    listening(&pc.user, &shell, cx);
    open(&pc.user, "Ada");
    until(&shell, cx, "Ada's page", |cx| {
        bot_shown(cx).as_deref() == Some("Ada")
    });
    assert_eq!(
        open(&pc.user, "Grace"),
        "Asked the window to show Grace's page."
    );
    until(&shell, cx, "Grace's page", |cx| {
        bot_shown(cx).as_deref() == Some("Grace")
    });
    open(&pc.user, "Ada");
    until(&shell, cx, "Ada's page again", |cx| {
        bot_shown(cx).as_deref() == Some("Ada")
    });
    open(&pc.user, &grace);
    until(&shell, cx, "Grace's page by its id", |cx| {
        bot_shown(cx).as_deref() == Some("Grace")
    });
}

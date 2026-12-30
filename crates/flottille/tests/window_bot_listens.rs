//! What a bot listens to, in the rail of its page (#2549, #2365; `docs/bots.md`, "Its rail"): a
//! third section, open, each subscription folded under its title and its last sign; unfolded, what
//! it listens to, its note, its last events, Pause or Resume, and Remove, which asks first. The same
//! for a bot of another machine. On GPUI's test platform in front of real daemons whose agents are
//! the fake ACP agent, with throwaway users, the programs' events on a private `dbus-daemon` of the
//! test's own. No window opens on a screen.

use crate::common;
use crate::remote::{Machine, NoKeyring, pc_and_server_on};

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::desktop::Bus;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::bot_tasks::AGENTS_HEADING;
use flottille_window::listens::{AREA, HEADING, Listens, REMOVAL, part_id};
use flottille_window::session::SessionPage;
use flottille_window::session_link::SessionUpdate;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

pub(crate) fn user() -> User {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The bot Ada, the default one, once it answered its first message: its id and its MCP session.
pub(crate) fn bot(user: &User) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "ask",
                "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization))
}

fn listen(mcp: &Mcp, asked: Value) {
    let answer = mcp.call("listen", asked);
    assert!(!answer.error, "{}", answer.text);
    assert!(!answer.text.starts_with("refused"), "{}", answer.text);
}

/// The bot follows the practices under 60.
fn practice(mcp: &Mcp) {
    listen(
        mcp,
        json!({"action": "add", "title": "Practice under 60", "program": "app.timer",
            "events": ["Finished"],
            "condition": {"field": "score", "is": "less", "value": 60},
            "note": "Score is out of 100. Read the mistakes with `timer session show`."}),
    );
}

/// The bot follows every event of the backups.
fn backup(mcp: &Mcp) {
    listen(
        mcp,
        json!({"action": "add", "title": "Backup failed", "program": "app.backup",
            "events": "all"}),
    );
}

/// The subscriptions of the user's bots, as the daemon gives them.
fn listens(user: &User) -> Vec<Value> {
    user.call("bot.listens", json!({})).unwrap()["listens"]
        .as_array()
        .unwrap()
        .clone()
}

fn titled(user: &User, title: &str) -> Option<Value> {
    listens(user)
        .into_iter()
        .find(|listen| listen["title"] == title)
}

fn number(user: &User, title: &str) -> u64 {
    titled(user, title).unwrap()["id"].as_u64().unwrap()
}

pub(crate) fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(1200.)));
    (shell, cx)
}

/// The window of the machine `machine`, which signs what it asks of the others as its device.
pub(crate) fn window_signing<'a>(
    machine: &Machine,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let user = &machine.user;
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let device = Some(flottille_window::device::Device::in_folder(
        user.path("state/flottille/remote"),
    ));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1280.), px(1200.)));
    let folder = machine.folder();
    let sign: flottille_window::link::Sign = Arc::new(move |target, request| {
        let key = flottille_link::DeviceKey::load(&NoKeyring, &folder)
            .map_err(|error| std::io::Error::other(error.to_string()))?
            .ok_or_else(|| std::io::Error::other("no device key"))?;
        let signed = flottille_link::Request::sign(
            &key,
            &request.id,
            target,
            &request.method,
            &request.params,
            std::time::SystemTime::now(),
        )
        .map_err(|error| std::io::Error::other(error.to_string()))?;
        serde_json::to_value(signed).map_err(std::io::Error::other)
    });
    shell.update(cx, |shell, _| shell.sign_with(sign));
    (shell, cx)
}

pub(crate) fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

pub(crate) fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        step(shell, cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

pub(crate) fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for _ in 0..80 {
        step(shell, cx);
    }
}

pub(crate) fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn height(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .map_or(0., |found| f32::from(found.bounds().size.height))
    })
}

pub(crate) fn top(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| f32::from(window.find(id).bounds().origin.y))
}

pub(crate) fn label(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn expanded(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<bool> {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).and_then(|found| found.expanded()))
}

pub(crate) fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

fn page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap()
}

fn sign_is(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: u64, said: &str) {
    until(shell, cx, said, |cx| {
        label(cx, part_id(id, "sign")).as_deref() == Some(said)
    });
}

pub(crate) fn toasted(shell: &Entity<Shell>, cx: &mut VisualTestContext, said: &str) {
    until(shell, cx, said, |cx| {
        shell.read_with(cx, |s, cx| {
            let toasts = s.toasts().read(cx).toasts();
            toasts.map(|toast| toast.title()).any(|title| title == said)
        })
    });
}

fn announce(bus: &Bus, name: &str, data: Value) {
    let connection = zbus::blocking::connection::Builder::address(bus.address())
        .unwrap()
        .build()
        .unwrap();
    let data = data.to_string();
    connection
        .emit_signal(None::<&str>, "/app/timer", "app.timer", name, &data)
        .unwrap();
}

#[gpui_kit::test]
fn the_bot_s_page_lists_what_it_listens_to_each_one_folded(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's rail", |cx| {
        present(cx, AGENTS_HEADING)
    });
    settle(&shell, cx);
    assert!(!present(cx, HEADING), "it listens to nothing: no section");

    // The first unfolds the section, the last of the rail.
    practice(&mcp);
    backup(&mcp);
    until(&shell, cx, "both counted", |cx| {
        label(cx, format!("{HEADING}-count")).as_deref() == Some("2")
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, format!("{HEADING}-title")).as_deref(),
        Some("Listens to")
    );
    assert!(top(cx, HEADING) > top(cx, AGENTS_HEADING));
    assert_eq!(expanded(cx, HEADING), Some(true));

    // Each is folded, its title and its last sign on it.
    let (first, second) = (
        number(&user, "Practice under 60"),
        number(&user, "Backup failed"),
    );
    for (id, title) in [(first, "Practice under 60"), (second, "Backup failed")] {
        assert_eq!(expanded(cx, part_id(id, "line")), Some(false));
        assert_eq!(
            label(cx, part_id(id, "line")).unwrap(),
            format!("{title} · Nothing heard yet")
        );
    }
    assert!(top(cx, part_id(first, "line")) < top(cx, part_id(second, "line")));

    // A click unfolds one, over several frames.
    let folded = height(cx, AREA);
    cx.update(|window, cx| window.click(part_id(first, "line"), cx));
    let mut heights = vec![folded];
    for _ in 0..40 {
        step(&shell, cx);
        heights.push(height(cx, AREA));
    }
    let open = *heights.last().unwrap();
    assert!(open > folded + 100., "{heights:?}");
    assert!(
        heights.iter().any(|h| *h > folded + 2. && *h < open - 2.),
        "it unfolds: {heights:?}"
    );
    settle(&shell, cx);
    assert_eq!(expanded(cx, part_id(first, "line")), Some(true));
    assert_eq!(expanded(cx, part_id(second, "line")), Some(false));
    let mut said = |part: &str| label(cx, part_id(first, part));
    assert_eq!(said("what").as_deref(), Some("app.timer · Finished"));
    assert_eq!(said("when").as_deref(), Some("only when score < 60"));
    assert_eq!(
        said("note").as_deref(),
        Some("Score is out of 100. Read the mistakes with timer session show.")
    );
    assert_eq!(said("none").as_deref(), Some("Nothing yet"));

    // Its heading folds the section, as the others.
    click(&shell, cx, HEADING);
    assert_eq!(expanded(cx, HEADING), Some(false));
    assert!(!present(cx, part_id(first, "line")));
}

#[gpui_kit::test]
fn the_bot_s_page_pauses_and_removes_a_subscription(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    practice(&mcp);
    let id = number(&user, "Practice under 60");
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| present(cx, part_id(id, "line")));
    settle(&shell, cx);
    click(&shell, cx, part_id(id, "line"));

    assert_eq!(label(cx, part_id(id, "pause")).as_deref(), Some("Pause"));
    click(&shell, cx, part_id(id, "pause"));
    sign_is(&shell, cx, id, "Paused");
    toasted(&shell, cx, "Paused");
    assert_eq!(titled(&user, "Practice under 60").unwrap()["paused"], true);
    settle(&shell, cx);
    assert_eq!(label(cx, part_id(id, "pause")).as_deref(), Some("Resume"));
    click(&shell, cx, part_id(id, "pause"));
    sign_is(&shell, cx, id, "Nothing heard yet");
    toasted(&shell, cx, "Listening again");
    assert_eq!(titled(&user, "Practice under 60").unwrap()["paused"], false);
    settle(&shell, cx);

    // Remove asks first; Cancel keeps it.
    click(&shell, cx, part_id(id, "remove"));
    assert!(present(cx, format!("{REMOVAL}-action")));
    assert_eq!(listens(&user).len(), 1, "nothing is removed yet");
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert!(!present(cx, format!("{REMOVAL}-action")));
    assert_eq!(listens(&user).len(), 1);

    // Confirmed, the last one folds away with its section.
    click(&shell, cx, part_id(id, "remove"));
    cx.update(|window, cx| window.click(format!("{REMOVAL}-action"), cx));
    until(&shell, cx, "the section gone", |cx| !present(cx, HEADING));
    toasted(&shell, cx, "Removed");
    assert!(listens(&user).is_empty());
    assert!(present(cx, AGENTS_HEADING), "the others stay");
}

#[gpui_kit::test]
fn an_event_held_back_is_said_on_its_row(cx: &mut TestAppContext) {
    let user = user();
    let Some(bus) = Bus::start(&user) else { return };
    let (_, mcp) = bot(&user);
    practice(&mcp);
    let id = number(&user, "Practice under 60");
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| present(cx, part_id(id, "line")));
    settle(&shell, cx);
    click(&shell, cx, part_id(id, "line"));

    eventually("the program heard", || {
        announce(&bus, "Finished", json!({"score": 78}));
        std::thread::sleep(Duration::from_millis(500));
        titled(&user, "Practice under 60").unwrap()["last"] != json!([])
    });

    sign_is(&shell, cx, id, "Now, held back by its condition");
    let last = titled(&user, "Practice under 60").unwrap()["last"][0].clone();
    let row = format!("heard-Finished-{}-1", last["at"]);
    until(&shell, cx, "the event in its list", |cx| {
        present(cx, part_id(id, &format!("{row}-said")))
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, part_id(id, &format!("{row}-said"))).as_deref(),
        Some("score 78, held back")
    );
    assert_eq!(
        label(cx, part_id(id, &format!("{row}-when"))).as_deref(),
        Some("now")
    );
    assert!(!present(cx, part_id(id, "none")));

    // The time moves on by itself.
    flottille_window::shell::move_clock_on_this_thread(Duration::from_secs(2 * 3600));
    sign_is(&shell, cx, id, "2 h ago, held back by its condition");
}

#[gpui_kit::test]
fn a_flood_and_an_event_of_another_machine_are_said(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    backup(&mcp);
    let id = number(&user, "Backup failed");
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| present(cx, part_id(id, "line")));
    settle(&shell, cx);
    click(&shell, cx, part_id(id, "line"));

    // What the daemon would say of it.
    let now = flottille_window::shell::now_ms();
    let mut said = user.call("bot.listens", json!({})).unwrap();
    let minutes = |n: u64| now - n * 60_000;
    said["deaf"] = json!("no session bus");
    said["listens"][0]["last"] = json!([
        {"name": "Progress", "data": "", "value": null, "at": minutes(5), "machine": null,
            "held": "too_many", "count": 41},
        {"name": "Started", "data": "", "value": null, "at": minutes(60), "machine": "server",
            "held": null, "count": 1}
    ]);
    said["listens"][0]["too_many"] = json!({"held_back": 41, "since": minutes(30), "woken": 6});
    said["listens"][0]["lost"] = json!({"count": 9, "since": minutes(20)});
    page(&shell, cx).update(cx, |page, cx| {
        let token = page.token().unwrap();
        page.apply(token, SessionUpdate::BotListens(Listens::of(&said)), cx)
    });
    settle(&shell, cx);

    let mut read = |part: &str| label(cx, part_id(id, part)).unwrap_or_default();
    assert_eq!(read("sign"), "Too many, 5 min ago");
    assert_eq!(read("heard-Progress-many-1-said"), "Progress, 41 held back");
    let started = format!("heard-Started-{}-1", minutes(60));
    assert_eq!(read(&format!("{started}-said")), "Started");
    assert_eq!(read(&format!("{started}-when")), "on server · 1 h ago");
    assert_eq!(
        read("flood"),
        "41 held back in an hour: Ada was woken 6 times."
    );
    let lost = read("lost");
    assert!(lost.starts_with("9 more were lost since "), "{lost}");
    assert_eq!(
        label(cx, "bot-listens-deaf").as_deref(),
        Some(
            "This machine hears no program itself: Ada is woken by what your other machines hear."
        )
    );
}

#[gpui_kit::test]
fn what_a_bot_of_another_machine_listens_to_is_held_from_here(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(user()), user());
    let (ada, mcp) = bot(&server.user);
    practice(&mcp);
    let id = number(&server.user, "Practice under 60");
    let (shell, cx) = window_signing(&pc, cx);
    until(&shell, cx, "the server's bot", |cx| {
        shell.read_with(cx, |shell, _| shell.snapshot().bot(&ada).is_some())
    });
    shell.update_in(cx, |shell, window, cx| shell.open_bot(&ada, window, cx));

    until(&shell, cx, "its row", |cx| present(cx, part_id(id, "line")));
    settle(&shell, cx);
    click(&shell, cx, part_id(id, "line"));
    click(&shell, cx, part_id(id, "pause"));
    sign_is(&shell, cx, id, "Paused");
    assert_eq!(
        titled(&server.user, "Practice under 60").unwrap()["paused"],
        true
    );
    settle(&shell, cx);

    click(&shell, cx, part_id(id, "remove"));
    cx.update(|window, cx| window.click(format!("{REMOVAL}-action"), cx));
    until(&shell, cx, "the section gone", |cx| !present(cx, HEADING));
    toasted(&shell, cx, "Removed");
    assert!(listens(&server.user).is_empty());
}

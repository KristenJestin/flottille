//! The scenarios of #2101: a bot says the machine it runs on, and can be hidden on this machine
//! as a project can (`docs/bots.md`, "In the window"; `docs/design.md` §10, the sidebar). The
//! choice belongs to the machine that hides: it is kept by that machine's daemon, hides nothing
//! on another and sends nothing to the bot's machine, and a question of the bot is never hidden
//! with it. On GPUI's test platform in front of real daemons, each with its own temporary HOME and
//! XDG folders, fake agents, throwaway repositories, and a hub served in the test on 127.0.0.1. No
//! window opens on a screen.

use crate::common;
use crate::remote::{Machine, pc_and_server_on};

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::bots::{
    bot_hide_entry_id, bot_machine_mark_id, bot_menu_id, bot_page_machine_id,
    bot_row_hide_entry_id, bot_row_id, bots_machine_id,
};
use flottille_window::device::Device;
use flottille_window::shell::Selection;
use flottille_window::tree::{by_machine_id, project_id, projects_menu_id};
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::{ClickOptions, TestWindowExt};
use gpui_kit::{
    ElementId, Entity, MouseButton, TestAppContext, VisualTestContext, point, px, size,
};
use serde_json::{Value, json};

/// How long a link, a turn or a read of the machines may take.
const WAIT: Duration = Duration::from_secs(60);
const FRAME: Duration = Duration::from_millis(16);

/// A user whose bot asks a question when told `ship it`, with the project `app`.
fn user() -> User {
    let user = bare();
    add(&user, "app");
    user
}

/// [`user`] before its daemon starts: a machine of two is set up first.
fn bare() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "ship it", "do": [
            {"mcp": {"tool": "ask", "arguments": {"questions": [
                {"question": "Merge the export now?",
                 "options": [{"label": "Merge"}, {"label": "Wait"}]}]}}},
            {"say": "Asked."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// The project `name` over a throwaway repository.
fn add(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

/// The bot `name` made on `user`'s machine: its id.
fn made(user: &User, name: &str, default: bool) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": name, "look": {"colour": "#4f8cf7"}, "default": default}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

/// The bots `user`'s machine hides, by their ids.
fn hidden(user: &User) -> Vec<String> {
    let answer = user.call("bot.hidden", json!({})).unwrap();
    answer["hidden"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .collect()
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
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
    let connect = Arc::new(user.connector());
    let device = Some(Device::in_folder(user.path("state/flottille/remote")));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1280.), px(900.)));
    (shell, cx)
}

fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(FRAME);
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
    for _ in 0..60 {
        step(shell, cx);
    }
}

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn top(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| f32::from(window.try_find(id).unwrap().bounds().origin.y))
}

fn height(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .map_or(0., |found| f32::from(found.bounds().size.height))
    })
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

fn right_click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.click_with_options(
            id,
            ClickOptions::new()
                .with_button(MouseButton::Right)
                .with_offset(point(px(60.), px(10.))),
            cx,
        )
    });
    settle(shell, cx);
}

/// The frame of the bot `id`'s row in its list, which folds and unfolds.
fn item(id: &str) -> ElementId {
    ElementId::Name(format!("bot-item-{id}").into())
}

fn selected(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Selection> {
    shell.read_with(cx, |shell, _| shell.selected().cloned())
}

/// The window on Settings, General, tall enough for the whole of its sections.
fn general_settings(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.simulate_resize(size(px(1280.), px(2400.)));
    cx.update(|window, cx| window.click("settings", cx));
    until(shell, cx, "the settings page", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(shell, cx);
    cx.update(|window, cx| window.click("settings-tabs-general", cx));
    settle(shell, cx);
}

/// The questions of the bot `id` the bell holds, unanswered.
fn bell_questions(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |s, _| {
        s.snapshot()
            .bell
            .iter()
            .filter(|item| item.kind == "question")
            .filter(|item| item.session.as_deref() == Some(id) && !item.resolved)
            .count()
    })
}

/// The pc with the bot Bea, the server with the bot Ada, a project on each: the ids of Bea and
/// Ada, once the pc lists the server's bot.
fn two_machines() -> (crate::remote::TestHub, Machine, Machine, String, String) {
    let (hub, pc, server) = pc_and_server_on(Machine::of(bare()), bare());
    add(&pc.user, "app");
    add(&server.user, "site");
    let bea = made(&pc.user, "Bea", false);
    let ada = made(&server.user, "Ada", false);
    eventually("the pc lists the server's bot", || {
        pc.user.call("bot.list", json!({})).unwrap()["bots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|bot| bot["id"] == ada.as_str())
    });
    (hub, pc, server, bea, ada)
}

#[gpui_kit::test]
fn a_bot_of_another_machine_shows_its_machine_on_its_row_and_header_and_this_machines_has_none(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, _server, bea, ada) = two_machines();
    let (shell, cx) = window(&pc.user, cx);
    until(&shell, cx, "both rows", |cx| {
        present(cx, bot_row_id(&bea)) && present(cx, bot_row_id(&ada))
    });
    until(&shell, cx, "the server's mark on its bot's row", |cx| {
        label(cx, bot_machine_mark_id(&ada)).as_deref() == Some("server · online")
    });
    assert!(
        !present(cx, bot_machine_mark_id(&bea)),
        "a bot of this machine has no mark"
    );

    shell.update_in(cx, |s, window, cx| s.open_bot(&ada, window, cx));
    until(&shell, cx, "the mark in its page's header", |cx| {
        label(cx, bot_page_machine_id(&ada)).as_deref() == Some("server · online")
    });
    shell.update_in(cx, |s, window, cx| s.open_bot(&bea, window, cx));
    until(&shell, cx, "this machine's bot's page", |cx| {
        present(cx, flottille_window::bots::bot_page_avatar_id(&bea))
    });
    settle(&shell, cx);
    assert!(!present(cx, bot_page_machine_id(&bea)));
}

#[gpui_kit::test]
fn with_group_by_machine_the_bots_are_grouped_as_the_projects_are(cx: &mut TestAppContext) {
    let (_hub, pc, _server, bea, ada) = two_machines();
    let (shell, cx) = window(&pc.user, cx);
    until(&shell, cx, "the server's project and both bots", |cx| {
        present(cx, project_id("site")) && present(cx, bot_machine_mark_id(&ada))
    });
    settle(&shell, cx);
    assert!(!present(cx, bots_machine_id("pc")), "no group yet");

    click(&shell, cx, projects_menu_id());
    click(&shell, cx, by_machine_id());
    until(&shell, cx, "a heading per machine", |cx| {
        present(cx, bots_machine_id("pc")) && present(cx, bots_machine_id("server"))
    });
    settle(&shell, cx);
    // This machine first, as the projects' sections are, each bot under its machine.
    let (pc_at, server_at) = (
        top(cx, bots_machine_id("pc")),
        top(cx, bots_machine_id("server")),
    );
    assert!(pc_at < top(cx, bot_row_id(&bea)));
    assert!(top(cx, bot_row_id(&bea)) < server_at);
    assert!(server_at < top(cx, bot_row_id(&ada)));
    // Its heading says the machine: the row repeats nothing, its mark folded away.
    assert!(!present(cx, bot_machine_mark_id(&ada)));

    click(&shell, cx, projects_menu_id());
    click(&shell, cx, by_machine_id());
    until(&shell, cx, "the headings gone and the mark back", |cx| {
        !present(cx, bots_machine_id("server")) && present(cx, bot_machine_mark_id(&ada))
    });
}

#[gpui_kit::test]
fn hide_on_this_machine_folds_the_bots_row_away_and_the_daemon_keeps_it(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| present(cx, bot_row_id(&ada)));
    settle(&shell, cx);
    let full = height(cx, item(&ada));
    assert!(full > 0.);

    right_click(&shell, cx, bot_row_id(&ada));
    assert_eq!(
        label(cx, format!("bot-row-menu-{ada}-hide-label")).as_deref(),
        Some("Hide on this machine")
    );
    cx.update(|window, cx| window.click(bot_row_hide_entry_id(&ada), cx));
    let mut seen = Vec::new();
    for _ in 0..40 {
        step(&shell, cx);
        seen.push(height(cx, item(&ada)));
    }
    assert!(
        seen.iter().any(|h| *h > 0. && *h < full),
        "it folds through its height: {seen:?}"
    );
    assert_eq!(seen.last(), Some(&0.), "it ends folded: {seen:?}");
    assert!(!present(cx, bot_row_id(&ada)));
    assert!(
        !present(cx, "bots-none"),
        "a hidden bot is no reason to say none"
    );
    until(&shell, cx, "this machine's daemon keeps it", |_| {
        hidden(&user) == [ada.clone()]
    });
    // The bot is left as it is.
    let listed = user.call("bot.list", json!({})).unwrap();
    assert!(
        listed["bots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|bot| bot["id"] == ada.as_str())
    );
}

#[gpui_kit::test]
fn hiding_from_the_bots_page_opens_the_next_bots_page(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", true);
    let bea = made(&user, "Bea", false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "Ada's page", |cx| {
        selected(&shell, cx) == Some(Selection::Bot(ada.clone())) && present(cx, "bot-header")
    });
    settle(&shell, cx);

    click(&shell, cx, bot_menu_id());
    assert_eq!(
        label(cx, "bot-menu-hide-label").as_deref(),
        Some("Hide on this machine")
    );
    click(&shell, cx, bot_hide_entry_id());

    assert_eq!(selected(&shell, cx), Some(Selection::Bot(bea.clone())));
    assert!(!present(cx, bot_row_id(&ada)));
    assert!(present(cx, bot_row_id(&bea)));
}

#[gpui_kit::test]
fn hiding_the_only_bot_opens_the_first_projects_page(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "Ada's page", |cx| {
        selected(&shell, cx) == Some(Selection::Bot(ada.clone())) && present(cx, "bot-header")
    });
    settle(&shell, cx);

    shell.update_in(cx, |s, window, cx| s.hide_bot(&ada, window, cx));
    settle(&shell, cx);

    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("app".to_owned()))
    );
}

#[gpui_kit::test]
fn a_question_of_a_hidden_bot_is_still_in_the_bell_and_rings(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", false);
    user.call("bot.hide", json!({"bot": ada})).unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project's row", |cx| {
        present(cx, project_id("app"))
    });
    settle(&shell, cx);
    assert!(!present(cx, bot_row_id(&ada)), "hidden as the window opens");

    user.call("bot.send", json!({"bot": ada, "message": "ship it"}))
        .unwrap();

    until(&shell, cx, "its question in the bell", |cx| {
        bell_questions(&shell, &ada, cx) == 1
    });
    until(&shell, cx, "the badge counts it", |cx| {
        shell.read_with(cx, |s, cx| s.top().read(cx).counts().0) == 1
    });
    assert!(!present(cx, bot_row_id(&ada)), "still hidden");
}

#[gpui_kit::test]
fn a_hidden_bot_comes_back_from_settings(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", false);
    user.call("project.hide", json!({"name": "app"})).unwrap();
    user.call("bot.hide", json!({"bot": ada})).unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the window read", |cx| {
        present(cx, flottille_window::bots::section_id())
    });
    general_settings(&shell, cx);

    assert_eq!(
        label(cx, "hidden-projects-title").as_deref(),
        Some("Hidden")
    );
    // One list for the projects and the bots.
    assert!(present(cx, "hidden-project-row-app"));
    assert!(present(cx, format!("hidden-bot-row-{ada}")));
    assert_eq!(
        label(cx, format!("hidden-bot-show-{ada}")).as_deref(),
        Some("Show")
    );
    click(&shell, cx, format!("hidden-bot-show-{ada}"));

    until(&shell, cx, "its row back in the sidebar", |cx| {
        present(cx, bot_row_id(&ada))
    });
    until(&shell, cx, "its row gone from the list", |cx| {
        !present(cx, format!("hidden-bot-row-{ada}"))
    });
    assert!(present(cx, "hidden-project-row-app"), "the project stays");
    until(&shell, cx, "the daemon shows it", |_| {
        hidden(&user).is_empty()
    });
}

#[gpui_kit::test]
fn a_hidden_bot_is_still_shown_on_another_machine_and_nothing_is_sent_to_its_own(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server, _bea, ada) = two_machines();
    let before: Value = server.user.call("window.get", json!({})).unwrap();
    {
        let (shell, cx) = window(&pc.user, cx);
        until(&shell, cx, "the server's bot on the pc", |cx| {
            present(cx, bot_row_id(&ada))
        });
        settle(&shell, cx);
        shell.update_in(cx, |s, window, cx| s.hide_bot(&ada, window, cx));
        settle(&shell, cx);
        assert!(!present(cx, bot_row_id(&ada)), "hidden on the pc");
        until(&shell, cx, "the pc keeps it", |_| {
            hidden(&pc.user) == [ada.clone()]
        });
    }
    assert!(hidden(&server.user).is_empty(), "the server hides nothing");
    assert_eq!(
        server.user.call("window.get", json!({})).unwrap(),
        before,
        "the server's own state is as it was"
    );
    assert!(
        server.user.call("bot.list", json!({})).unwrap()["bots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|bot| bot["id"] == ada.as_str()),
        "the bot is where it was"
    );
}

#[gpui_kit::test]
fn the_server_s_window_still_shows_a_bot_the_pc_hides(cx: &mut TestAppContext) {
    let (_hub, pc, server, _bea, ada) = two_machines();
    pc.user.call("bot.hide", json!({"bot": ada})).unwrap();
    let (shell, cx) = window(&server.user, cx);
    until(&shell, cx, "its row on the server", |cx| {
        present(cx, bot_row_id(&ada))
    });
    assert_eq!(
        hidden(&pc.user),
        std::slice::from_ref(&ada),
        "the pc keeps its own choice"
    );
}

#[gpui_kit::test]
fn a_hidden_default_bot_does_not_open_at_start(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", true);
    user.call("bot.hide", json!({"bot": ada})).unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project's row", |cx| {
        present(cx, project_id("app"))
    });
    settle(&shell, cx);
    assert_ne!(selected(&shell, cx), Some(Selection::Bot(ada)));
}

/// What the quick switcher lists under `heading`.
fn switcher_titles(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    heading: &str,
) -> Vec<String> {
    let switcher = shell.read_with(cx, |shell, _| shell.switcher().clone());
    switcher.read_with(cx, |switcher, _| {
        switcher
            .said()
            .into_iter()
            .filter(|(said, _)| said == heading)
            .flat_map(|(_, titles)| titles)
            .collect()
    })
}

#[gpui_kit::test]
fn a_bot_hidden_on_this_machine_is_still_found_by_the_quick_switcher_and_its_page_opens(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = made(&user, "Harbourmaster", false);
    user.call("bot.hide", json!({"bot": id})).unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot known, its row hidden", |cx| {
        present(cx, project_id("app"))
            && shell.read_with(cx, |s, _| s.snapshot().bot(&id).is_some())
    });
    settle(&shell, cx);
    assert!(!present(cx, bot_row_id(&id)));

    cx.simulate_keystrokes("ctrl-k");
    settle(&shell, cx);
    cx.simulate_input("harbo");
    settle(&shell, cx);
    assert_eq!(switcher_titles(&shell, cx, "Bots"), ["Harbourmaster"]);
    let switcher = shell.read_with(cx, |shell, _| shell.switcher().clone());
    assert_eq!(
        switcher.read_with(cx, |switcher, _| switcher.marked().map(str::to_owned)),
        Some(flottille_window::shell::switcher::bot_key(&id))
    );
    cx.simulate_keystrokes("enter");
    settle(&shell, cx);

    assert_eq!(selected(&shell, cx), Some(Selection::Bot(id.clone())));
    assert!(present(cx, "bot-header"), "its page is open");
    assert!(!present(cx, bot_row_id(&id)), "and its row is still hidden");
}

#[gpui_kit::test]
fn hiding_or_showing_another_bot_leaves_a_hidden_bot_s_open_page_where_it_is(
    cx: &mut TestAppContext,
) {
    let user = user();
    let ada = made(&user, "Ada", false);
    let bea = made(&user, "Bea", false);
    let cleo = made(&user, "Cleo", false);
    user.call("bot.hide", json!({"bot": ada})).unwrap();
    user.call("bot.hide", json!({"bot": cleo})).unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "Bea's row", |cx| present(cx, bot_row_id(&bea)));
    settle(&shell, cx);
    // Ada's page, opened as a notification or the switcher opens it.
    shell.update_in(cx, |s, window, cx| s.open_bot(&ada, window, cx));
    until(&shell, cx, "Ada's page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);

    shell.update_in(cx, |s, window, cx| s.hide_bot(&bea, window, cx));
    settle(&shell, cx);
    assert_eq!(selected(&shell, cx), Some(Selection::Bot(ada.clone())));
    until(&shell, cx, "the daemon keeps Bea hidden", |_| {
        hidden(&user).len() == 3
    });
    settle(&shell, cx);
    assert_eq!(selected(&shell, cx), Some(Selection::Bot(ada.clone())));

    shell.update_in(cx, |s, window, cx| s.show_bot(&cleo, window, cx));
    until(&shell, cx, "Cleo's row back", |cx| {
        present(cx, bot_row_id(&cleo))
    });
    settle(&shell, cx);
    assert_eq!(selected(&shell, cx), Some(Selection::Bot(ada)));
}

// Review 1 of #2165: one test a point.

/// The bots Settings, General, Hidden lists: each id with the name its row says.
fn hidden_listed(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .settings_page()
            .map(|page| page.read(cx).hidden().read(cx).bots().to_vec())
            .unwrap_or_default()
    })
}

#[gpui_kit::test]
fn settings_names_a_hidden_bot_after_a_restart_and_follows_its_rename(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", false);
    // Hidden before the window opens: what it keeps comes before the bots are read.
    user.call("bot.hide", json!({"bot": ada})).unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bots read", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().bot(&ada).is_some())
    });
    general_settings(&shell, cx);
    until(&shell, cx, "its name, not its id", |cx| {
        hidden_listed(&shell, cx) == [(ada.clone(), "Ada".to_owned())]
    });

    user.call("bot.set", json!({"bot": ada, "name": "Ava"}))
        .unwrap();
    until(&shell, cx, "its new name", |cx| {
        hidden_listed(&shell, cx) == [(ada.clone(), "Ava".to_owned())]
    });
}

#[gpui_kit::test]
fn removing_a_bot_never_opens_a_hidden_bot_s_page(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", true);
    let bea = made(&user, "Bea", false);
    user.call("bot.hide", json!({"bot": bea})).unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "Ada's page", |cx| {
        selected(&shell, cx) == Some(Selection::Bot(ada.clone())) && present(cx, "bot-header")
    });
    settle(&shell, cx);

    let bot = shell.read_with(cx, |s, _| s.snapshot().bot(&ada).cloned().unwrap());
    shell.update_in(cx, |s, _, cx| {
        s.remove_bot(&bot, flottille_window::opening::For::no_form(()), cx)
    });
    until(&shell, cx, "a page after the removal", |cx| {
        selected(&shell, cx) != Some(Selection::Bot(ada.clone()))
    });
    settle(&shell, cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("app".to_owned())),
        "the first project's, never the hidden Bea's"
    );
}

#[gpui_kit::test]
fn the_row_s_machine_mark_is_a_project_s_whole_mark(cx: &mut TestAppContext) {
    let (_hub, pc, _server, _bea, ada) = two_machines();
    let (shell, cx) = window(&pc.user, cx);
    until(&shell, cx, "both marks", |cx| {
        present(cx, bot_machine_mark_id(&ada))
            && present(
                cx,
                flottille_window::tree::project_mark_id("site", "server"),
            )
    });
    settle(&shell, cx);
    let size = |cx: &mut VisualTestContext, id: String| {
        cx.update(|window, _| {
            let found = window
                .try_find(id.clone())
                .unwrap_or_else(|| panic!("{id}"));
            let size = found.bounds().size;
            (f32::from(size.width), f32::from(size.height))
        })
    };
    // The same mark at the same size, its badge whole: at rest nothing cuts it.
    let bot = format!("bot-machine-icon-{ada}");
    let project = "project-mark-site-server".to_owned();
    assert_eq!(size(cx, bot.clone()), size(cx, project.clone()));
    assert_eq!(
        size(cx, format!("{bot}-badge")),
        size(cx, format!("{project}-badge"))
    );
}

#[gpui_kit::test]
fn a_hidden_bot_s_menu_offers_show_on_this_machine(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", false);
    user.call("bot.hide", json!({"bot": ada})).unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot read", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().bot(&ada).is_some())
    });
    shell.update_in(cx, |s, window, cx| s.open_bot(&ada, window, cx));
    until(&shell, cx, "its page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);

    click(&shell, cx, bot_menu_id());
    assert_eq!(
        label(cx, "bot-menu-hide-label").as_deref(),
        Some("Show on this machine")
    );
    click(&shell, cx, bot_hide_entry_id());
    until(&shell, cx, "its row back", |cx| {
        present(cx, bot_row_id(&ada))
    });
    until(&shell, cx, "the daemon shows it", |_| {
        hidden(&user).is_empty()
    });
    assert_eq!(selected(&shell, cx), Some(Selection::Bot(ada)));
    click(&shell, cx, bot_menu_id());
    assert_eq!(
        label(cx, "bot-menu-hide-label").as_deref(),
        Some("Hide on this machine")
    );
}

#[gpui_kit::test]
fn the_page_header_s_mark_follows_its_machine_going_off_and_back(cx: &mut TestAppContext) {
    let (_hub, pc, server, _bea, ada) = two_machines();
    let (shell, cx) = window(&pc.user, cx);
    until(&shell, cx, "the server's bot", |cx| {
        present(cx, bot_row_id(&ada))
    });
    shell.update_in(cx, |s, window, cx| s.open_bot(&ada, window, cx));
    until(&shell, cx, "its mark, online", |cx| {
        label(cx, bot_page_machine_id(&ada)).as_deref() == Some("server · online")
    });

    let stopped = server.user.run(&["daemon", "stop"]);
    assert!(stopped.status.success(), "{}", server.log());
    pc.wait_for("server", "offline");
    until(&shell, cx, "the header's mark says it is off", |cx| {
        label(cx, bot_page_machine_id(&ada))
            .is_some_and(|said| said.starts_with("server · offline"))
            && label(cx, bot_machine_mark_id(&ada))
                .is_some_and(|said| said.starts_with("server · offline"))
    });
    assert!(
        !present(cx, flottille_window::bots::bot_state_id(&ada)),
        "no words: the mark says it"
    );

    server.user.status();
    pc.wait_for("server", "online");
    until(&shell, cx, "back online", |cx| {
        label(cx, bot_page_machine_id(&ada)).as_deref() == Some("server · online")
    });
}

#[gpui_kit::test]
fn removing_a_hidden_bot_takes_it_out_of_the_hidden_list(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| present(cx, bot_row_id(&ada)));
    shell.update_in(cx, |s, window, cx| s.hide_bot(&ada, window, cx));
    until(&shell, cx, "the daemon hides it", |_| {
        hidden(&user) == [ada.clone()]
    });

    let bot = shell.read_with(cx, |s, _| s.snapshot().bot(&ada).cloned().unwrap());
    shell.update_in(cx, |s, _, cx| {
        s.remove_bot(&bot, flottille_window::opening::For::no_form(()), cx)
    });
    until(&shell, cx, "the daemon forgot it", |_| {
        hidden(&user).is_empty()
    });
    until(&shell, cx, "the window too", |cx| {
        shell.read_with(cx, |s, _| s.hidden_bots().is_empty())
    });
}

#[gpui_kit::test]
fn a_hidden_bot_s_question_is_said_in_the_bell(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", false);
    user.call("bot.hide", json!({"bot": ada})).unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project's row", |cx| {
        present(cx, project_id("app"))
    });
    user.call("bot.send", json!({"bot": ada, "message": "ship it"}))
        .unwrap();
    until(&shell, cx, "the bell says its question", |cx| {
        crate::window_notifications::bell_said(&shell, cx)
            .iter()
            .any(|(group, title, why)| {
                [group, title, why]
                    .iter()
                    .any(|said| said.contains("Ada") || said.contains("Merge the export"))
            })
    });
}

#[gpui_kit::test]
fn a_hide_the_daemon_refuses_brings_the_bot_s_row_back(cx: &mut TestAppContext) {
    use std::sync::atomic::{AtomicBool, Ordering};
    let user = user();
    let ada = made(&user, "Ada", false);
    let (down, real) = (Arc::new(AtomicBool::new(false)), user.connector());
    let connect: flottille_window::link::Connect = {
        let down = down.clone();
        Arc::new(move || match down.load(Ordering::SeqCst) {
            true => Err(std::io::Error::other("the daemon is not answering")),
            false => real(),
        })
    };
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let device = Some(Device::in_folder(user.path("state/flottille/remote")));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1280.), px(900.)));
    until(&shell, cx, "its row", |cx| present(cx, bot_row_id(&ada)));
    settle(&shell, cx);
    let full = height(cx, item(&ada));

    down.store(true, Ordering::SeqCst);
    shell.update_in(cx, |s, window, cx| s.hide_bot(&ada, window, cx));
    until(&shell, cx, "the refusal said", |cx| {
        shell.read_with(cx, |s, cx| {
            s.toasts()
                .read(cx)
                .toasts()
                .any(|toast| toast.title() == "Not hidden")
        })
    });
    down.store(false, Ordering::SeqCst);
    settle(&shell, cx);
    assert_eq!(height(cx, item(&ada)), full, "its row is back as it was");
    assert!(shell.read_with(cx, |s, _| !s.is_bot_hidden(&ada)));
    assert!(hidden(&user).is_empty());
}

#[gpui_kit::test]
fn show_unfolds_the_bot_s_row_in_the_sidebar(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", false);
    user.call("bot.hide", json!({"bot": ada})).unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot read", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().bot(&ada).is_some())
    });
    settle(&shell, cx);
    assert!(!present(cx, bot_row_id(&ada)));

    shell.update_in(cx, |s, window, cx| s.show_bot(&ada, window, cx));
    let mut seen = Vec::new();
    for _ in 0..40 {
        step(&shell, cx);
        seen.push(height(cx, item(&ada)));
    }
    let full = *seen.last().unwrap();
    assert!(full > 0., "it ends drawn: {seen:?}");
    assert!(
        seen.iter().any(|h| *h > 0. && *h < full),
        "it unfolds through its height: {seen:?}"
    );
}

#[gpui_kit::test]
fn every_bot_hidden_says_so_in_one_faint_line(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| present(cx, bot_row_id(&ada)));
    settle(&shell, cx);
    assert!(!present(cx, flottille_window::bots::all_hidden_id()));

    shell.update_in(cx, |s, window, cx| s.hide_bot(&ada, window, cx));
    until(&shell, cx, "the line", |cx| {
        label(cx, flottille_window::bots::all_hidden_id()).as_deref()
            == Some("Every bot is hidden on this machine")
    });
    settle(&shell, cx);
    assert!(!present(cx, "bots-none"), "and nothing else");
    assert!(!present(cx, bot_row_id(&ada)));

    shell.update_in(cx, |s, window, cx| s.show_bot(&ada, window, cx));
    until(&shell, cx, "the line folds away", |cx| {
        !present(cx, flottille_window::bots::all_hidden_id())
    });
}

#[gpui_kit::test]
fn two_bots_hidden_one_after_the_other_both_stay_hidden(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", false);
    let bea = made(&user, "Bea", false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "both rows", |cx| {
        present(cx, bot_row_id(&ada)) && present(cx, bot_row_id(&bea))
    });
    settle(&shell, cx);

    // The second asked before the first is answered: the first answer's list, without the
    // second, never shows it again.
    shell.update_in(cx, |s, window, cx| {
        s.hide_bot(&ada, window, cx);
        s.hide_bot(&bea, window, cx);
    });
    until(&shell, cx, "the daemon hides both", |_| {
        hidden(&user).len() == 2
    });
    settle(&shell, cx);
    assert!(!present(cx, bot_row_id(&ada)));
    assert!(!present(cx, bot_row_id(&bea)));
    assert_eq!(shell.read_with(cx, |s, _| s.hidden_bots().len()), 2);
}

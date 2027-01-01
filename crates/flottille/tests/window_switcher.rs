//! The scenarios of #312 and #2691: the search of the list is a quick switcher (Ctrl K) that finds
//! bots, sessions, projects with their workspaces, settings, and actions, all by the keyboard. On GPUI's test platform in front of a real daemon
//! whose agents are the fake ACP agent, with a throwaway user. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::face::seen::seen;
use flottille_window::link::Connect;
use flottille_window::settings::SECTIONS;
use flottille_window::shell::Selection;
use flottille_window::shell::switcher::{
    SWITCHER, Switcher, action_key, bot_key, bot_settings_key, project_key, row_id, session_key,
    setting_key, workspace_key,
};
use flottille_window::state::AgentState;
use flottille_window::state::icon_id;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Focusable as _, Pixels, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": []}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Starts a session whose first message is `message` and waits until its turn ended.
fn start(user: &User, project: &str, message: &str) -> String {
    let answer = user
        .call(
            "agent.start",
            json!({"project": project, "message": message}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    id
}

/// Two projects, a workspace in one of them and two sessions, the second the more recent one.
struct World {
    user: User,
    login: String,
    notes: String,
}

fn world() -> World {
    let user = user();
    project(&user, "app");
    project(&user, "harbor");
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login-fix", "offline": true}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    let login = start(&user, "app", "Fix the login bug");
    std::thread::sleep(Duration::from_millis(20));
    let notes = start(&user, "harbor", "Write the release notes");
    World { user, login, notes }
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
    let connect: Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(800.)));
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

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

/// The window with the tree loaded: both sessions are known.
fn ready<'a>(
    world: &World,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(&world.user, cx);
    let (login, notes) = (world.login.clone(), world.notes.clone());
    until(&shell, cx, "both sessions are in the tree", |cx| {
        cx.update(|window, _| {
            window.try_find(session_id(&login)).is_some()
                && window.try_find(session_id(&notes)).is_some()
        })
    });
    settle(cx);
    (shell, cx)
}

fn switcher(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<Switcher> {
    shell.read_with(cx, |shell, _| shell.switcher().clone())
}

fn is_open(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    let switcher = switcher(shell, cx);
    switcher.read_with(cx, |switcher, _| switcher.is_open())
}

fn field_has_focus(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    let field = switcher(shell, cx).read_with(cx, |switcher, _| switcher.field().clone());
    cx.update(|window, cx| field.read(cx).focus_handle(cx).is_focused(window))
}

fn said(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<(String, Vec<String>)> {
    switcher(shell, cx).read_with(cx, |switcher, _| switcher.said())
}

fn marked(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    switcher(shell, cx).read_with(cx, |switcher, _| switcher.marked().map(str::to_owned))
}

fn open_with_keys(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("ctrl-k");
    settle(cx);
    assert!(is_open(shell, cx), "Ctrl K opens the switcher");
}

/// A frame drawn with no time passing.
fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn titles(said: &[(String, Vec<String>)], group: &str) -> Vec<String> {
    said.iter()
        .find(|(heading, _)| heading == group)
        .map(|(_, titles)| titles.clone())
        .unwrap_or_default()
}

/// How many frames the window still asks for: none at rest.
fn pending_frames(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| window.simulate_next_frame(cx))
}

#[gpui_kit::test]
fn ctrl_k_opens_the_switcher_with_its_field_focused(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    assert!(!is_open(&shell, cx));
    open_with_keys(&shell, cx);
    assert!(field_has_focus(&shell, cx), "typing goes to its field");
    assert!(cx.update(|window, _| window.try_find(SWITCHER).is_some()));
    // Pressed again, it closes: the same key opens and closes.
    cx.simulate_keystrokes("ctrl-k");
    settle(cx);
    assert!(!is_open(&shell, cx));
}

#[gpui_kit::test]
fn a_click_on_the_top_bar_search_opens_the_switcher(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    cx.update(|window, cx| window.click("top-search", cx));
    settle(cx);
    assert!(is_open(&shell, cx));
    assert!(field_has_focus(&shell, cx));
}

#[gpui_kit::test]
fn typing_a_session_s_title_lists_it_and_enter_opens_it(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    open_with_keys(&shell, cx);
    cx.simulate_input("LOGIN bug");
    settle(cx);
    let said = said(&shell, cx);
    assert_eq!(
        titles(&said, "Sessions"),
        ["Fix the login bug"],
        "case does not matter, nor the order in the words: {said:?}"
    );
    assert_eq!(marked(&shell, cx), Some(session_key(&world.login)));
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(!is_open(&shell, cx), "choosing closes it");
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.selected().cloned()),
        Some(Selection::Session(world.login.clone()))
    );
}

#[gpui_kit::test]
fn a_word_with_an_accent_is_found_without_it(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app", "Écrire le résumé de la réunion");
    let world = World {
        user,
        login: id.clone(),
        notes: id,
    };
    let (shell, cx) = ready(&world, cx);
    open_with_keys(&shell, cx);
    cx.simulate_input("resume reunion");
    settle(cx);
    assert_eq!(
        titles(&said(&shell, cx), "Sessions"),
        ["Écrire le résumé de la réunion"]
    );
}

#[gpui_kit::test]
fn the_results_are_bots_sessions_projects_settings_then_the_actions(cx: &mut TestAppContext) {
    let world = world();
    let apple = bot(&world.user, "Apple", "");
    let (shell, cx) = ready(&world, cx);
    bot_listed(&shell, cx, &apple);
    let said = listed(&shell, cx, "app");
    let headings: Vec<&str> = said.iter().map(|(heading, _)| heading.as_str()).collect();
    assert_eq!(
        headings,
        ["Bots", "Sessions", "Projects", "Settings"],
        "{said:?}"
    );
    assert_eq!(titles(&said, "Bots"), ["Apple"]);
    // The session in the project `app`, found by its project; its title has no `app` in it.
    assert_eq!(titles(&said, "Sessions"), ["Fix the login bug"]);
    // The project and its workspace (found by its project's name) are in one group.
    assert_eq!(titles(&said, "Projects"), ["app", "login-fix"]);
    // A subject, a line of another one, and the project's own.
    for wanted in ["Approvals", "Look", "Settings of app"] {
        assert!(
            titles(&said, "Settings")
                .iter()
                .any(|title| title == wanted),
            "{wanted} in {said:?}"
        );
    }
    for heading in headings {
        assert!(
            cx.update(|window, _| window
                .try_find(format!("switcher-heading-{}", heading.to_lowercase()))
                .is_some()),
            "{heading} has its heading"
        );
    }

    // Each says at its right what tells it from another.
    let line = |cx: &mut VisualTestContext, key: String| row_line(cx, &key).unwrap_or_default();
    assert_eq!(line(cx, bot_key(&apple)), "Every project");
    assert_eq!(line(cx, session_key(&world.login)), "You · app");
    assert!(line(cx, project_key("app")).ends_with("/work/app"));
    assert_eq!(
        line(cx, workspace_key("app", "login-fix")),
        "workspace of app"
    );
    assert_eq!(
        line(cx, setting_key("general", "Look")),
        "General",
        "the subject it is in"
    );
    // A project leads with its picture, as its settings do.
    for key in [project_key("app"), action_key("Settings of app")] {
        let picture = format!("switcher-picture-{key}");
        assert!(cx.update(|window, _| window.try_find(picture).is_some()));
    }
    let said = listed(&shell, cx, "new");
    assert_eq!(
        titles(&said, "Actions"),
        ["New session", "New bot", "What's new", "Add a project"]
    );
}

#[gpui_kit::test]
fn choosing_a_project_or_a_workspace_opens_its_page(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    open_with_keys(&shell, cx);
    cx.simulate_input("harbor");
    settle(cx);
    cx.update(|window, cx| window.click(row_id(&project_key("harbor")), cx));
    settle(cx);
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.selected().cloned()),
        Some(Selection::Project("harbor".into()))
    );
    assert!(!is_open(&shell, cx), "a click on a result closes it");

    open_with_keys(&shell, cx);
    cx.simulate_input("login-fix");
    settle(cx);
    cx.update(|window, cx| window.click(row_id(&workspace_key("app", "login-fix")), cx));
    settle(cx);
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.selected().cloned()),
        Some(Selection::Project("app".into())),
        "a workspace shows on its project's page"
    );
}

#[gpui_kit::test]
fn an_action_is_done_when_chosen(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    open_with_keys(&shell, cx);
    cx.simulate_input("add a project");
    settle(cx);
    assert_eq!(marked(&shell, cx), Some(action_key("Add a project")));
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(!is_open(&shell, cx));
    let form = shell.read_with(cx, |shell, _| shell.add_project_form().clone());
    assert!(
        form.read_with(cx, |form, _| form.is_open()),
        "its form is open"
    );

    // A tab of Settings is an action too: it opens on that tab. The form is left first: Ctrl K
    // waits while a dialog is open.
    cx.simulate_keystrokes("escape");
    settle(cx);
    open_with_keys(&shell, cx);
    cx.simulate_input("settings general");
    settle(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.selected().cloned()),
        Some(Selection::Settings)
    );
    let page = shell
        .read_with(cx, |shell, cx| {
            shell.main().read(cx).settings_page().cloned()
        })
        .expect("Settings is open");
    let general = SECTIONS
        .iter()
        .position(|(key, _)| *key == "general")
        .unwrap();
    assert_eq!(
        page.read_with(cx, |page, _| page.tab()),
        general,
        "General is on its tab"
    );
}

#[gpui_kit::test]
fn the_switcher_opens_approvals_with_the_guidance_in_view(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    // A window too short for the judge and its guidance together.
    cx.simulate_resize(size(px(1280.), px(520.)));
    open_with_keys(&shell, cx);
    cx.simulate_input("settings guidance");
    settle(cx);
    assert_eq!(
        marked(&shell, cx),
        Some(setting_key("approvals", "What it is told"))
    );
    cx.simulate_keystrokes("enter");
    settle(cx);
    let page = shell
        .read_with(cx, |shell, cx| {
            shell.main().read(cx).settings_page().cloned()
        })
        .expect("Settings is open");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab()),
        1,
        "the Approvals tab"
    );
    cx.update(|window, _| {
        let text = window.find("judge-guidance-text").bounds();
        assert!(
            text.top() >= px(0.) && text.bottom() <= window.viewport_size().height,
            "the guidance is in view"
        );
    });
}

#[gpui_kit::test]
fn escape_closes_the_switcher_and_gives_the_focus_back(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    let window_focus = shell.read_with(cx, |shell, _| shell.focus_handle());
    cx.update(|window, cx| window.focus(&window_focus, cx));
    open_with_keys(&shell, cx);
    assert!(!cx.update(|window, _| window_focus.is_focused(window)));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!is_open(&shell, cx));
    assert!(
        cx.update(|window, _| window_focus.is_focused(window)),
        "what had the focus has it again"
    );
    assert!(cx.update(|window, _| window.try_find(SWITCHER).is_none()));
}

#[gpui_kit::test]
fn a_click_outside_closes_it(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    open_with_keys(&shell, cx);
    cx.update(|window, cx| window.click(format!("{SWITCHER}-scrim"), cx));
    settle(cx);
    assert!(!is_open(&shell, cx));
}

#[gpui_kit::test]
fn with_nothing_typed_each_group_lists_what_is_there(cx: &mut TestAppContext) {
    let world = world();
    let ada = bot(&world.user, "Ada", "");
    let (shell, cx) = ready(&world, cx);
    bot_listed(&shell, cx, &ada);
    open_with_keys(&shell, cx);
    let said = said(&shell, cx);
    let headings: Vec<&str> = said.iter().map(|(heading, _)| heading.as_str()).collect();
    assert_eq!(
        headings,
        ["Bots", "Sessions", "Projects", "Settings", "Actions"]
    );
    assert_eq!(titles(&said, "Bots"), ["Ada"]);
    assert_eq!(
        titles(&said, "Sessions"),
        ["Write the release notes", "Fix the login bug"],
        "the most recent first"
    );
    // A workspace, a setting of a subject and the settings of one project wait to be asked for.
    assert_eq!(titles(&said, "Projects"), ["app", "harbor"]);
    assert_eq!(
        titles(&said, "Settings"),
        [
            "Settings",
            "General",
            "Projects",
            "Notifications",
            "Bots",
            "Sessions",
            "Reviews",
            "Approvals",
            "Programs",
            "Connections",
            "Vault",
            "Memory",
            "Machines",
            "Usage",
            "Version",
        ]
    );
    assert_eq!(
        titles(&said, "Actions"),
        [
            "New session",
            "Add a project",
            "New bot",
            "Services",
            "What's new"
        ]
    );
    assert_eq!(marked(&shell, cx), Some(bot_key(&ada)), "the first of all");
    assert_eq!(
        row_line(cx, &setting_key("reviews", "")).as_deref(),
        Some("Sessions"),
        "the subject it is in"
    );
}

#[gpui_kit::test]
fn the_arrows_move_the_mark_and_the_pointer_marks_the_row_it_is_on(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    open_with_keys(&shell, cx);
    assert_eq!(marked(&shell, cx), Some(session_key(&world.notes)));
    cx.simulate_keystrokes("down");
    settle(cx);
    assert_eq!(marked(&shell, cx), Some(session_key(&world.login)));
    cx.simulate_keystrokes("down");
    settle(cx);
    assert_eq!(
        marked(&shell, cx),
        Some(project_key("app")),
        "into the next group"
    );
    cx.simulate_keystrokes("up up");
    settle(cx);
    assert_eq!(marked(&shell, cx), Some(session_key(&world.notes)));
    cx.simulate_keystrokes("up");
    settle(cx);
    assert_eq!(
        marked(&shell, cx),
        Some(action_key("What's new")),
        "before the first, the last"
    );
    cx.simulate_keystrokes("down");
    settle(cx);
    assert_eq!(marked(&shell, cx), Some(session_key(&world.notes)));
    cx.simulate_keystrokes("up");
    settle(cx);
    // The field keeps the focus: what is typed still reaches it.
    assert!(field_has_focus(&shell, cx));

    cx.update(|window, cx| window.hover(row_id(&action_key("Add a project")), cx));
    settle(cx);
    assert_eq!(marked(&shell, cx), Some(action_key("Add a project")));
}

#[gpui_kit::test]
fn a_pointer_at_rest_chooses_no_line(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    // Where the second line comes once the switcher is open.
    open_with_keys(&shell, cx);
    let row = row_id(&session_key(&world.login));
    let at = cx.update(|window, _| window.find(row.clone()).bounds().center());
    cx.simulate_keystrokes("escape");
    settle(cx);
    cx.simulate_mouse_move(at, None, gpui_kit::Modifiers::default());
    settle(cx);

    open_with_keys(&shell, cx);
    let notes = Some(session_key(&world.notes));
    assert_eq!(marked(&shell, cx), notes, "the first, not the one under it");
    cx.simulate_keystrokes("down down");
    settle(cx);
    assert_eq!(marked(&shell, cx), Some(project_key("app")));

    // It moves on the same line: that one is chosen.
    let near = at + gpui_kit::point(px(3.), px(0.));
    cx.simulate_mouse_move(near, None, gpui_kit::Modifiers::default());
    settle(cx);
    assert_eq!(marked(&shell, cx), Some(session_key(&world.login)));
}

#[gpui_kit::test]
fn nothing_matching_says_so_and_nothing_is_redrawn_at_rest(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    open_with_keys(&shell, cx);
    cx.simulate_input("zzzzqq");
    settle(cx);
    assert!(said(&shell, cx).is_empty());
    assert_eq!(marked(&shell, cx), None);
    assert!(cx.update(|window, _| window.try_find("switcher-none").is_some()));
    // Enter with nothing marked does nothing.
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(is_open(&shell, cx));
    assert_eq!(pending_frames(cx), 0, "nothing moves at rest");
}

#[gpui_kit::test]
fn the_top_bar_search_is_a_labelled_hoverable_field(cx: &mut TestAppContext) {
    let world = world();
    let (_shell, cx) = ready(&world, cx);
    let search = cx.update(|window, _| window.find("top-search"));
    assert!(
        search.label().is_some_and(|label| label.contains("Search")),
        "{search:?}"
    );
    // Hover fades: the first frames after the pointer arrives still ask for frames.
    cx.update(|window, cx| window.hover("top-search", cx));
    assert!(pending_frames(cx) > 0, "the hover fades in");
    settle(cx);
    assert_eq!(pending_frames(cx), 0);
}

#[gpui_kit::test]
fn closed_from_the_window_with_nothing_focused_the_window_gets_the_focus(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    // What had the focus is gone (a composer whose session left the tree): nothing has it.
    cx.update(|window, cx| window.blur(cx));
    let found = switcher(&shell, cx);
    cx.update(|window, cx| found.update(cx, |switcher, cx| switcher.open(window, cx)));
    settle(cx);
    assert!(is_open(&shell, cx));
    // Ctrl K or the top bar closes it, from inside the shell's own handling of it.
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.toggle_switcher(window, cx)));
    settle(cx);
    assert!(!is_open(&shell, cx));
    let window_focus = shell.read_with(cx, |shell, _| shell.focus_handle());
    assert!(
        cx.update(|window, _| window_focus.is_focused(window)),
        "nothing had it: the window has it"
    );
}

#[gpui_kit::test]
fn escape_gives_the_focus_back_to_the_composer_that_had_it(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open(Selection::Session(world.login.clone()), window, cx)
        })
    });
    settle(cx);
    let composer = shell
        .read_with(cx, |shell, _| shell.reply_of(&world.login).cloned())
        .expect("the session's page has its composer");
    let field = composer.read_with(cx, |composer, _| composer.field().clone());
    let focus = cx.update(|_, cx| field.read(cx).focus_handle(cx));
    cx.update(|window, cx| window.focus(&focus, cx));
    settle(cx);
    // Ctrl K reaches the window from a text field elsewhere.
    open_with_keys(&shell, cx);
    assert!(field_has_focus(&shell, cx));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(
        cx.update(|window, _| focus.is_focused(window)),
        "the composer has the focus again"
    );
}

#[gpui_kit::test]
fn escape_gives_the_focus_to_the_window_when_what_had_it_is_no_longer_drawn(
    cx: &mut TestAppContext,
) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    // A handle that is alive but that no frame draws any more: a composer whose session left the
    // snapshot while the switcher was open still has its handle held by the switcher.
    let gone = cx.update(|_, cx| cx.focus_handle());
    cx.update(|window, cx| window.focus(&gone, cx));
    settle(cx);
    let found = switcher(&shell, cx);
    cx.update(|window, cx| found.update(cx, |switcher, cx| switcher.open(window, cx)));
    settle(cx);
    assert!(is_open(&shell, cx));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!is_open(&shell, cx));
    let window_focus = shell.read_with(cx, |shell, _| shell.focus_handle());
    assert!(
        cx.update(|window, _| window_focus.is_focused(window)),
        "the window has the focus, not the handle nothing draws"
    );
    // Keys still reach the window: Ctrl K opens it again.
    cx.simulate_keystrokes("ctrl-k");
    settle(cx);
    assert!(is_open(&shell, cx), "keys reach the window");
}

#[gpui_kit::test]
fn an_arrow_right_after_typing_scrolls_to_the_marked_row(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    cx.simulate_resize(size(px(1280.), px(420.)));
    settle(cx);
    open_with_keys(&shell, cx);
    cx.simulate_input("settings");
    // No time passes: the two sessions and their heading that left are still folding away, above
    // the results, and still drawn.
    assert!(titles(&said(&shell, cx), "Sessions").is_empty());
    assert!(
        cx.update(|window, _| window
            .try_find(row_id(&session_key(&world.login)))
            .is_some()),
        "a result that left is still drawn"
    );
    // The frame that draws them is the one the arrow's scroll reads the rows' places from.
    draw(cx);
    cx.simulate_keystrokes(&"down ".repeat(15));
    draw(cx);
    // The rows that left fold away while the arrow scrolled, and how far depends on the time that
    // passed: what is read is the place the rows come to at rest, never a place of a frame mixed
    // with the scroll of another.
    settle(cx);
    let last = marked(&shell, cx).expect("a result is marked");
    // The row as the last frame drew it, scroll included.
    let row = cx.update(|window, _| window.find(row_id(&last)).bounds());
    let viewport = switcher(&shell, cx).read_with(cx, |switcher, _| switcher.scroll().bounds());
    assert!(
        row.top() >= viewport.top() && row.bottom() <= viewport.bottom(),
        "the marked row {row:?} is in sight in {viewport:?}"
    );
}

#[gpui_kit::test]
fn the_best_match_is_marked_whatever_its_group(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let one = start(
        &user,
        "app",
        "Set up the staging tests, then investigate why the signup flow times out on slow links",
    );
    let two = start(
        &user,
        "app",
        "Rewrite the session timeout handling so that idle tabs never sign the user out twice",
    );
    let world = World {
        user,
        login: one,
        notes: two,
    };
    let (shell, cx) = ready(&world, cx);
    open_with_keys(&shell, cx);
    cx.simulate_input("settings");
    settle(cx);
    assert_eq!(
        marked(&shell, cx),
        Some(action_key("Settings")),
        "{:?}",
        said(&shell, cx)
    );
    assert!(
        titles(&said(&shell, cx), "Sessions").is_empty(),
        "letters scattered over a long title are no match"
    );
}

#[gpui_kit::test]
fn a_read_of_the_daemon_while_open_keeps_the_order_and_the_mark(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    open_with_keys(&shell, cx);
    let order = titles(&said(&shell, cx), "Sessions");
    assert_eq!(order, ["Write the release notes", "Fix the login bug"]);
    cx.simulate_keystrokes("down");
    settle(cx);
    assert_eq!(marked(&shell, cx), Some(session_key(&world.login)));
    // The older session becomes the most recent one.
    let before = shell.read_with(cx, |shell, _| {
        shell
            .snapshot()
            .sessions
            .iter()
            .find(|s| s.id == world.login)
            .map(|s| s.active_at)
            .unwrap()
    });
    world
        .user
        .call(
            "agent.send",
            json!({"agent": world.login, "message": "and the logout too"}),
        )
        .unwrap();
    let login = world.login.clone();
    until(&shell, cx, "the window reads the new activity", |cx| {
        let shell = shell.clone();
        cx.update(|_, cx| {
            shell
                .read(cx)
                .snapshot()
                .sessions
                .iter()
                .any(|s| s.id == login && s.active_at > before)
        })
    });
    settle(cx);
    assert!(is_open(&shell, cx));
    assert_eq!(
        titles(&said(&shell, cx), "Sessions"),
        order,
        "nothing moves under the pointer"
    );
    assert_eq!(marked(&shell, cx), Some(session_key(&world.login)));
}

#[gpui_kit::test]
fn ctrl_k_does_nothing_while_a_dialog_is_open(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.add_project(window, cx)));
    settle(cx);
    let form = shell.read_with(cx, |shell, _| shell.add_project_form().clone());
    assert!(form.read_with(cx, |form, _| form.is_open()));
    cx.simulate_keystrokes("ctrl-k");
    settle(cx);
    assert!(!is_open(&shell, cx), "the dialog keeps the keys");
    assert!(form.read_with(cx, |form, _| form.is_open()));
}

#[gpui_kit::test]
fn a_project_s_settings_and_the_notifications_settings_are_actions(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    open_with_keys(&shell, cx);
    cx.simulate_input("harbor settings");
    settle(cx);
    assert_eq!(
        marked(&shell, cx),
        Some(action_key("Settings of harbor")),
        "{:?}",
        said(&shell, cx)
    );
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.selected().cloned()),
        Some(Selection::ProjectSettings("harbor".into()))
    );

    // Settings are a dialog: they are left first.
    cx.simulate_keystrokes("escape");
    settle(cx);
    open_with_keys(&shell, cx);
    cx.simulate_input("notifications");
    settle(cx);
    assert_eq!(marked(&shell, cx), Some(setting_key("notifications", "")));
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.selected().cloned()),
        Some(Selection::Settings)
    );
}

#[test]
fn a_workspace_s_key_is_its_own() {
    assert_ne!(
        workspace_key("app-b", "c"),
        workspace_key("app", "b-c"),
        "a dash in a name does not make two keys one"
    );
}

#[gpui_kit::test]
fn the_top_bar_search_moves_when_pressed(cx: &mut TestAppContext) {
    let world = world();
    let (_shell, cx) = ready(&world, cx);
    let bounds = cx.update(|window, _| window.find("top-search").bounds());
    let at = bounds.center();
    cx.simulate_mouse_move(at, None, gpui_kit::Modifiers::default());
    settle(cx);
    cx.simulate_mouse_down(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    assert!(pending_frames(cx) > 0, "the press moves");
    settle(cx);
    cx.simulate_mouse_up(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    // The click opens the switcher, whose rows come in one after another.
    settle(cx);
    settle(cx);
    assert_eq!(pending_frames(cx), 0);
}

#[gpui_kit::test]
fn a_session_s_state_is_the_tree_s_icon_in_its_result(cx: &mut TestAppContext) {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "read the env", "do": [{"mcp": {"tool": "fs_read", "arguments": {"path": ".env"}}}]},
    ]}));
    project(&user, "app");
    let id = start(&user, "app", "Fix the login bug");
    let world = World {
        user,
        login: id.clone(),
        notes: id.clone(),
    };
    let (shell, cx) = ready(&world, cx);
    open_with_keys(&shell, cx);
    let row = row_id(&session_key(&id));
    let icon_in_row = |cx: &mut VisualTestContext| {
        let row = row.clone();
        cx.update(|window, _| {
            window
                .within(row)
                .try_find(icon_id(AgentState::NeedsYou))
                .is_some()
        })
    };
    assert!(!icon_in_row(cx), "at rest: how long ago");
    world
        .user
        .call(
            "agent.send",
            json!({"agent": id, "message": "read the env"}),
        )
        .unwrap();
    until(&shell, cx, "the result shows the state icon", |cx| {
        icon_in_row(cx)
    });
    assert!(is_open(&shell, cx));
}

/// The titles of the sessions the switcher finds for `query`, opened anew so that it reads the
/// tree as it is now.
fn found(shell: &Entity<Shell>, cx: &mut VisualTestContext, query: &str) -> Vec<String> {
    if is_open(shell, cx) {
        cx.simulate_keystrokes("escape");
        settle(cx);
    }
    open_with_keys(shell, cx);
    cx.simulate_input(query);
    settle(cx);
    let mut titles = titles(&said(shell, cx), "Sessions");
    titles.sort();
    titles
}

/// #1893: a routine's run lives in its Routines tab, so the switcher does not find it, unless it
/// needs the user (it asks them something), or the user wrote to it, which makes it theirs.
#[gpui_kit::test]
fn a_routine_s_run_is_found_only_once_it_needs_the_user_or_is_written_to(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user.fake_script(json!({"turns": [
        {"when": "Look through the whole backlog slowly", "do": [{"hold": "release"}]},
        {"when": "Ask me which backlog to read", "do": [
            {"mcp": {"tool": "ask_user", "arguments": {"question": "Which backlog?"}}},
            {"hold": "release"}]},
    ]}));
    project(&user, "app");
    let run = |name: &str, prompt: &str| {
        user.call(
            "routine.add",
            json!({"name": name, "project": "app", "prompt": prompt, "mode": "auto",
                "schedule": "weekdays 08:30"}),
        )
        .unwrap();
        user.call("routine.run", json!({"routine": name})).unwrap();
        let session = || {
            user.call("routine.show", json!({"routine": name})).unwrap()["runs"][0]["session"]
                .as_str()
                .map(str::to_owned)
        };
        eventually("the run's session", || session().is_some());
        session().unwrap()
    };
    let backlog = run("Backlog sweep", "Look through the whole backlog slowly");
    let asking = run("Backlog question", "Ask me which backlog to read");

    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the run that asks is a row", |cx| {
        cx.update(|window, _| window.try_find(session_id(&asking)).is_some())
    });
    settle(cx);
    assert_eq!(
        found(&shell, cx, "backlog"),
        ["Backlog question"],
        "the run that asks the user is found, the other is not"
    );

    user.call(
        "agent.send",
        json!({"agent": backlog, "message": "Also look at the closed ones"}),
    )
    .unwrap();
    until(&shell, cx, "the run written to is a row", |cx| {
        cx.update(|window, _| window.try_find(session_id(&backlog)).is_some())
    });
    settle(cx);
    assert_eq!(
        found(&shell, cx, "backlog"),
        ["Backlog question", "Backlog sweep"],
        "written to, it is the user's"
    );
    std::fs::write(user.path("fake/release"), "").unwrap();
}

/// A bot named `name` made through the daemon, its role `role`: its id.
fn bot(user: &User, name: &str, role: &str) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": name, "look": {"colour": "#4f8cf7"}, "role": role, "default": false}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

fn bot_listed(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    until(shell, cx, "the bot is a row of the sidebar", |cx| {
        cx.update(|window, _| {
            window
                .try_find(flottille_window::bots::bot_row_id(id))
                .is_some()
        })
    });
    settle(cx);
}

/// What the switcher lists for `query`, opened anew.
fn listed(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    query: &str,
) -> Vec<(String, Vec<String>)> {
    if is_open(shell, cx) {
        cx.simulate_keystrokes("escape");
        settle(cx);
    }
    open_with_keys(shell, cx);
    if !query.is_empty() {
        cx.simulate_input(query);
    }
    settle(cx);
    said(shell, cx)
}

fn row_line(cx: &mut VisualTestContext, key: &str) -> Option<String> {
    let id = format!("switcher-row-{key}-line");
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

#[gpui_kit::test]
fn typing_part_of_a_bot_s_name_lists_it_under_bots_and_enter_opens_its_page(
    cx: &mut TestAppContext,
) {
    let world = world();
    let id = bot(&world.user, "Harbourmaster", "");
    let (shell, cx) = ready(&world, cx);
    bot_listed(&shell, cx, &id);

    let said = listed(&shell, cx, "harbo");
    let headings: Vec<&str> = said.iter().map(|(heading, _)| heading.as_str()).collect();
    assert_eq!(
        headings,
        ["Bots", "Sessions", "Projects", "Settings"],
        "{said:?}"
    );
    assert_eq!(titles(&said, "Bots"), ["Harbourmaster"]);
    // Its conversation is no session: only the project's own is one.
    assert_eq!(titles(&said, "Sessions"), ["Write the release notes"]);

    assert_eq!(
        titles(&listed(&shell, cx, "master"), "Bots"),
        ["Harbourmaster"]
    );
    assert_eq!(marked(&shell, cx), Some(bot_key(&id)));
    assert!(
        cx.update(|window, _| window.try_find(format!("switcher-bot-{id}")).is_some()),
        "its look is drawn"
    );
    assert_eq!(pending_frames(cx), 0, "at rest, nothing is drawn");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(!is_open(&shell, cx));
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.selected().cloned()),
        Some(Selection::Bot(id))
    );
}

#[gpui_kit::test]
fn a_bot_is_found_by_its_role_s_first_words(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = bot(
        &user,
        "Ada",
        "Watches the nightly builds and says which one broke, and never merges anything alone, zebra.",
    );
    let (shell, cx) = window(&user, cx);
    bot_listed(&shell, cx, &id);
    assert_eq!(titles(&listed(&shell, cx, "nightly"), "Bots"), ["Ada"]);
    assert!(
        titles(&listed(&shell, cx, "zebra"), "Bots").is_empty(),
        "the end of a role finds nothing"
    );
}

#[gpui_kit::test]
fn a_bot_of_another_machine_is_found_as_this_one_s_and_shows_its_machine(cx: &mut TestAppContext) {
    use crate::remote::{Machine, pc_and_server_on};
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    project(&pc.user, "app");
    project(&server.user, "app");
    let here = bot(&pc.user, "Bo", "Sorts the inbox.");
    let there = bot(&server.user, "Ada", "Watches the nightly builds.");
    let (shell, cx) = crate::window_bots::window_signing(&pc, cx);
    bot_listed(&shell, cx, &here);
    bot_listed(&shell, cx, &there);

    let said = listed(&shell, cx, "ada");
    assert_eq!(titles(&said, "Bots"), ["Ada"]);
    assert!(titles(&said, "Sessions").is_empty(), "{said:?}");
    assert_eq!(
        row_line(cx, &format!("bot-{there}")).as_deref(),
        Some("on server")
    );
    let mark = format!("switcher-machine-{there}");
    assert!(cx.update(|window, _| window.try_find(mark).is_some()));

    // Its role, which this machine's list does not hold, is read from its own.
    until(&shell, cx, "it is found by its role", |cx| {
        titles(&listed(&shell, cx, "nightly"), "Bots") == ["Ada"]
    });

    // This machine's says none.
    assert_eq!(titles(&listed(&shell, cx, "inbox"), "Bots"), ["Bo"]);
    assert_eq!(
        row_line(cx, &format!("bot-{here}")).as_deref(),
        Some("Every project")
    );
    let mark = format!("switcher-machine-{here}");
    assert!(cx.update(|window, _| window.try_find(mark).is_none()));

    listed(&shell, cx, "ada");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.selected().cloned()),
        Some(Selection::Bot(there))
    );
}

#[gpui_kit::test]
fn an_empty_query_lists_a_bot_just_visited(cx: &mut TestAppContext) {
    let world = world();
    let ada = bot(&world.user, "Ada", "");
    let bo = bot(&world.user, "Bo", "");
    let (shell, cx) = ready(&world, cx);
    bot_listed(&shell, cx, &bo);
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Project("app".into()), window, cx)
    });
    settle(cx);
    let mut known = titles(&listed(&shell, cx, ""), "Bots");
    known.sort();
    assert_eq!(known, ["Ada", "Bo"], "both are there before any visit");
    cx.simulate_keystrokes("escape");
    settle(cx);

    for id in [&ada, &bo] {
        std::thread::sleep(Duration::from_millis(20));
        cx.update(|window, cx| window.click(flottille_window::bots::bot_row_id(id), cx));
        settle(cx);
    }
    let said = listed(&shell, cx, "");
    assert_eq!(
        titles(&said, "Bots"),
        ["Bo", "Ada"],
        "the last visited first"
    );
    assert_eq!(
        titles(&said, "Sessions"),
        ["Write the release notes", "Fix the login bug"],
        "a bot is no session"
    );
}

#[gpui_kit::test]
fn a_bot_s_settings_are_an_action_even_with_a_project_s_name(cx: &mut TestAppContext) {
    let user = user();
    // A bot may have a project's name: each has its own settings.
    project(&user, "app");
    let id = bot(&user, "app", "");
    let (shell, cx) = window(&user, cx);
    bot_listed(&shell, cx, &id);

    listed(&shell, cx, "settings of app");
    cx.update(|window, cx| window.click(row_id(&bot_settings_key(&id)), cx));
    until(&shell, cx, "the bot's settings open", |cx| {
        shell.read_with(cx, |shell, cx| {
            shell.bot_settings_dialog().read(cx).bot_id() == Some(id.as_str())
        })
    });
}

#[gpui_kit::test]
fn new_bot_is_an_action(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    listed(&shell, cx, "new bot");
    assert_eq!(marked(&shell, cx), Some(action_key("New bot")));
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(shell.read_with(cx, |shell, cx| shell.new_bot_dialog().read(cx).is_open()));
}

/// The user's pc and server, linked, each with a project.
fn two_machines() -> (
    crate::remote::TestHub,
    crate::remote::Machine,
    crate::remote::Machine,
) {
    let (hub, pc, server) = crate::remote::pc_and_server_on(crate::remote::Machine::of(user()), {
        let server = User::with_fake_agent();
        server.fake_script(json!({"turns": [{"when": "hello", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Done."}}}, {"say": "Done."}]}]}));
        server
    });
    project(&pc.user, "app");
    project(&server.user, "app");
    (hub, pc, server)
}

/// The label of the element `id` drawn inside the element `scope`, none while `scope` itself is
/// not drawn.
fn label_in(
    cx: &mut VisualTestContext,
    scope: &str,
    id: impl Into<gpui_kit::ElementId>,
) -> Option<String> {
    let (scope, id) = (scope.to_owned(), id.into());
    cx.update(|window, _| {
        window.try_find(scope.clone())?;
        window
            .within(scope)
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

#[gpui_kit::test]
fn a_role_that_could_not_be_read_is_asked_again(cx: &mut TestAppContext) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (_hub, pc, server) = two_machines();
    let id = bot(&server.user, "Ada", "Watches the nightly builds.");
    let (shell, cx) = crate::window_bots::window_signing(&pc, cx);
    let refused = Arc::new(AtomicUsize::new(0));
    let count = refused.clone();
    let refuses: flottille_window::link::Sign = Arc::new(move |_, request| {
        if request.method == "bot.show" {
            count.fetch_add(1, Ordering::SeqCst);
        }
        Err(std::io::Error::other("the keyring is locked"))
    });
    shell.update(cx, |shell, _| shell.sign_with(refuses));
    bot_listed(&shell, cx, &id);
    until(&shell, cx, "a read that failed", |_| {
        refused.load(Ordering::SeqCst) > 0
    });
    settle(cx);
    assert!(titles(&listed(&shell, cx, "nightly"), "Bots").is_empty());

    shell.update(cx, |shell, _| {
        shell.sign_with(crate::window_bots::signer(&pc))
    });
    until(&shell, cx, "its role read again", |cx| {
        cx.executor().advance_clock(Duration::from_secs(31));
        titles(&listed(&shell, cx, "nightly"), "Bots") == ["Ada"]
    });
}

#[gpui_kit::test]
fn a_role_changed_on_its_machine_finds_the_bot(cx: &mut TestAppContext) {
    let (_hub, pc, server) = two_machines();
    let id = bot(&server.user, "Ada", "Watches the nightly builds.");
    let (shell, cx) = crate::window_bots::window_signing(&pc, cx);
    bot_listed(&shell, cx, &id);
    until(&shell, cx, "its first role", |cx| {
        titles(&listed(&shell, cx, "nightly"), "Bots") == ["Ada"]
    });
    server
        .user
        .call("bot.set", json!({"bot": id, "role": "Sorts the inbox."}))
        .unwrap();
    until(&shell, cx, "its new role", |cx| {
        titles(&listed(&shell, cx, "inbox"), "Bots") == ["Ada"]
    });
    assert!(titles(&listed(&shell, cx, "nightly"), "Bots").is_empty());
}

#[gpui_kit::test]
fn a_bot_whose_process_is_down_on_a_machine_that_is_on_is_read(cx: &mut TestAppContext) {
    let (_hub, pc, server) = two_machines();
    let id = bot(&server.user, "Ada", "Watches the nightly builds.");
    server
        .user
        .call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    eventually("its turn ends", || {
        let shown = server.user.call("agent.show", json!({"agent": id}));
        shown.is_ok_and(|shown| {
            shown["agent"]["state"] == "idle"
                && shown["events"]
                    .as_array()
                    .is_some_and(|events| events.iter().any(|e| e["name"] == "agent.turn_ended"))
        })
    });
    let pid = server
        .user
        .received()
        .iter()
        .rev()
        .find(|record| record["started"] == true)
        .and_then(|record| record["pid"].as_i64())
        .unwrap();
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    eventually("the bot is offline", || {
        server.user.call("bot.list", json!({})).unwrap()["bots"][0]["state"] == "offline"
    });

    let (shell, cx) = crate::window_bots::window_signing(&pc, cx);
    bot_listed(&shell, cx, &id);
    until(&shell, cx, "it is found by its role", |cx| {
        titles(&listed(&shell, cx, "nightly"), "Bots") == ["Ada"]
    });
}

#[gpui_kit::test]
fn the_mark_of_a_bot_s_machine_follows_it_while_the_switcher_is_open(cx: &mut TestAppContext) {
    let (_hub, pc, server) = two_machines();
    let id = bot(&server.user, "Ada", "");
    let (shell, cx) = crate::window_bots::window_signing(&pc, cx);
    bot_listed(&shell, cx, &id);
    let mark = format!("switcher-machine-{id}");
    let says = |cx: &mut VisualTestContext| {
        let mark = mark.clone();
        cx.update(|window, _| {
            window
                .try_find(mark)
                .and_then(|found| found.label().map(str::to_owned))
        })
    };
    listed(&shell, cx, "ada");
    until(&shell, cx, "the machine is on", |cx| {
        says(cx).as_deref() == Some("server · online")
    });
    let stopped = server.user.run(&["daemon", "stop"]);
    assert!(stopped.status.success(), "{}", server.log());
    until(&shell, cx, "the machine is off", |cx| {
        says(cx).is_some_and(|label| label.starts_with("server · offline"))
    });
    assert!(is_open(&shell, cx));
}

#[gpui_kit::test]
fn a_bot_that_asks_shows_it_on_its_face_in_the_switcher(cx: &mut TestAppContext) {
    let user = user();
    user.fake_script(json!({"turns": [{"when": "ship it", "do": [
        {"mcp": {"tool": "ask", "arguments": {"question": "Merge the export now?"}}},
        {"say": "Asked."}]}]}));
    project(&user, "app");
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"face": {"head": "dome", "colour": "blue"}},
                "default": false}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let (shell, cx) = window(&user, cx);
    bot_listed(&shell, cx, &id);
    listed(&shell, cx, "ada");
    let face = flottille_window::bots::avatar_face_id(&id);
    let scope = format!("switcher-bot-{id}");
    assert_eq!(label_in(cx, &scope, face.clone()).as_deref(), Some("Awake"));

    user.call("bot.send", json!({"bot": id, "message": "ship it"}))
        .unwrap();
    until(&shell, cx, "its face asks in the switcher", |cx| {
        label_in(cx, &scope, face.clone()).as_deref() == Some("Asking a question")
    });
}

#[gpui_kit::test]
fn a_bot_whose_request_waits_after_its_turn_asks_in_the_switcher(cx: &mut TestAppContext) {
    use common::mcp::{Mcp, server_of};
    let user = user();
    user.fake_script(json!({"turns": [{"when": "hello", "do": [{"say": "Hello."}]}]}));
    project(&user, "app");
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"face": {"head": "dome", "colour": "blue"}},
                "mode": "ask", "default": false}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let deadline = Instant::now() + Duration::from_secs(20);
    while user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] != "idle" {
        assert!(Instant::now() < deadline, "the bot's turn never ended");
        std::thread::sleep(Duration::from_millis(25));
    }
    let mcp = Mcp::initialize(&url, &authorization);
    let (shell, cx) = window(&user, cx);
    bot_listed(&shell, cx, &id);

    // In Ask, its launch is held for the user, its turn long over: its face asks.
    let added = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "Fix the login"}),
    );
    let task: u64 = added.text["Task ".len()..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let held = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task, "title": "Login", "brief": "Fix the login."}),
    );
    assert!(held.text.starts_with("Waiting for"), "{}", held.text);
    listed(&shell, cx, "ada");
    let face = flottille_window::bots::avatar_face_id(&id);
    let scope = format!("switcher-bot-{id}");
    until(&shell, cx, "its face asks in the switcher", |cx| {
        label_in(cx, &scope, face.clone()).as_deref() == Some("Asking a question")
    });
}

/// A picture of one colour, as `bot.set` takes it.
fn picture(colour: [u8; 3]) -> String {
    use base64::Engine as _;
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(128, 128, image::Rgb(colour))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    base64::engine::general_purpose::STANDARD.encode(bytes.into_inner())
}

#[gpui_kit::test]
fn a_changed_picture_changes_in_the_switcher_and_the_sidebar(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let look = json!({"picture": true});
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": look, "picture": picture([20, 120, 220]),
                "default": false}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let (shell, cx) = window(&user, cx);
    let drawn = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            (
                shell.switcher().read(cx).picture(&id).map(|p| p.id()),
                shell.bots_section().read(cx).picture(&id).map(|p| p.id()),
            )
        })
    };
    until(&shell, cx, "its picture in both", |cx| {
        let (switcher, sidebar) = drawn(cx);
        switcher.is_some() && switcher == sidebar
    });
    let (first, _) = drawn(cx);
    user.call(
        "bot.set",
        json!({"bot": id, "look": look, "picture": picture([220, 40, 20])}),
    )
    .unwrap();
    until(&shell, cx, "its new picture in both", |cx| {
        let (switcher, sidebar) = drawn(cx);
        switcher.is_some() && switcher != first && switcher == sidebar
    });
}

#[gpui_kit::test]
fn a_name_typed_whole_comes_first_even_when_two_machines_have_a_bot_of_it(cx: &mut TestAppContext) {
    let (_hub, pc, server) = two_machines();
    let notes = start(&pc.user, "app", "Ada's notes");
    let here = bot(&pc.user, "Ada", "");
    let there = bot(&server.user, "Ada", "");
    let (shell, cx) = crate::window_bots::window_signing(&pc, cx);
    bot_listed(&shell, cx, &here);
    bot_listed(&shell, cx, &there);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&notes)).is_some())
    });

    let said = listed(&shell, cx, "ada");
    assert_eq!(titles(&said, "Sessions"), ["Ada's notes"]);
    assert_eq!(titles(&said, "Bots"), ["Ada", "Ada"]);
    assert_eq!(marked(&shell, cx), Some(bot_key(&here)));
    assert_eq!(
        row_line(cx, &bot_key(&here)).as_deref(),
        Some("Every project"),
        "each says its machine"
    );
    assert_eq!(row_line(cx, &bot_key(&there)).as_deref(), Some("on server"));
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.selected().cloned()),
        Some(Selection::Bot(here))
    );

    listed(&shell, cx, "ada");
    cx.simulate_keystrokes("down enter");
    settle(cx);
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.selected().cloned()),
        Some(Selection::Bot(there))
    );
}

fn settings_page(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Entity<flottille_window::settings::SettingsPage> {
    shell
        .read_with(cx, |shell, cx| {
            shell.main().read(cx).settings_page().cloned()
        })
        .expect("Settings is open")
}

/// Closes the settings that are open, from the page of a feature back to its list first.
fn leave(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for _ in 0..3 {
        if matches!(
            selected(shell, cx),
            Some(Selection::Settings | Selection::ProjectSettings(_))
        ) {
            cx.simulate_keystrokes("escape");
            settle(cx);
        }
    }
}

/// Types `query` in the switcher, opened anew from the page, and chooses the marked result.
fn go(shell: &Entity<Shell>, cx: &mut VisualTestContext, query: &str) {
    listed(shell, cx, query);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(!is_open(shell, cx), "{query:?} chose something");
}

fn selected(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Selection> {
    shell.read_with(cx, |shell, _| shell.selected().cloned())
}

/// #2691, the first way to verify: one of each group, with no pointer.
#[gpui_kit::test]
fn all_by_keyboard(cx: &mut TestAppContext) {
    let world = world();
    let ada = bot(&world.user, "Ada", "");
    let (shell, cx) = ready(&world, cx);
    bot_listed(&shell, cx, &ada);

    // With nothing typed: the bot is chosen, a session, a project and a setting are arrows away.
    let down = |cx: &mut VisualTestContext, steps: usize| {
        open_with_keys(&shell, cx);
        cx.simulate_keystrokes(&format!("{}enter", "down ".repeat(steps)));
        settle(cx);
        assert!(!is_open(&shell, cx));
    };
    down(cx, 1);
    let notes = Some(Selection::Session(world.notes.clone()));
    assert_eq!(selected(&shell, cx), notes);
    down(cx, 0);
    assert_eq!(selected(&shell, cx), Some(Selection::Bot(ada)));
    down(cx, 4);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("harbor".into()))
    );
    down(cx, 5);
    assert_eq!(selected(&shell, cx), Some(Selection::Settings));
    leave(&shell, cx);

    // An action, up from the first.
    open_with_keys(&shell, cx);
    cx.simulate_keystrokes("up up enter");
    settle(cx);
    assert_eq!(selected(&shell, cx), Some(Selection::Services));
}

/// #2691, the second way to verify: what the switcher of before listed, by the words of then.
#[gpui_kit::test]
fn what_could_be_reached_from_it_still_can(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    until(&shell, cx, "the parts of Flottille are known", |cx| {
        shell.read_with(cx, |s, cx| s.extensions().read(cx).is_known())
    });
    settle(cx);

    // Each tab of Settings.
    for (tab, (_, name)) in SECTIONS.iter().enumerate() {
        go(&shell, cx, &format!("settings {name}"));
        assert_eq!(selected(&shell, cx), Some(Selection::Settings), "{name}");
        let page = settings_page(&shell, cx);
        assert_eq!(page.read_with(cx, |page, _| page.tab()), tab, "{name}");
        leave(&shell, cx);
    }
    // Each row of Features, on its page.
    for (query, feature) in [
        ("settings review", "review"),
        ("settings connections", "connections"),
        ("settings web", "web"),
        ("settings compaction", "compaction"),
    ] {
        go(&shell, cx, query);
        let page = settings_page(&shell, cx);
        assert_eq!(
            page.read_with(cx, |page, _| page.open_feature().map(str::to_owned)),
            Some(feature.to_owned()),
            "{query}"
        );
        leave(&shell, cx);
    }
    // The actions and the projects' own settings; those of a bot, New bot, Add a project and the
    // judge's guidance have their scenarios above.
    go(&shell, cx, "settings");
    assert_eq!(selected(&shell, cx), Some(Selection::Settings));
    leave(&shell, cx);
    go(&shell, cx, "settings of harbor");
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::ProjectSettings("harbor".into()))
    );
    leave(&shell, cx);
    // A line of Connections has the same name: the page comes first, the line is found besides.
    go(&shell, cx, "services");
    assert_eq!(selected(&shell, cx), Some(Selection::Services));
    listed(&shell, cx, "settings services");
    assert_eq!(
        marked(&shell, cx),
        Some(setting_key("connections", "Services"))
    );
    go(&shell, cx, "login-fix");
    assert_eq!(selected(&shell, cx), Some(Selection::Project("app".into())));
    go(&shell, cx, "release notes");
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Session(world.notes.clone()))
    );
    listed(&shell, cx, "changelog");
    assert_eq!(marked(&shell, cx), Some(action_key("What's new")));
}

fn light(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (Pixels, Pixels) {
    switcher(shell, cx).read_with(cx, |switcher, _| switcher.light())
}

/// The top of the marked line in the list and its height, as the last frame drew it.
fn marked_line(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (Pixels, Pixels) {
    let key = marked(shell, cx).expect("a line is marked");
    let list = switcher(shell, cx).read_with(cx, |switcher, _| {
        switcher
            .scroll()
            .bounds_for_item(0)
            .expect("the list")
            .top()
            + switcher.scroll().offset().y
    });
    let row = cx.update(|window, _| window.find(row_id(&key)).bounds());
    (row.top() - list, row.size.height)
}

fn near(a: (Pixels, Pixels), b: (Pixels, Pixels)) -> bool {
    (a.0 - b.0).abs() < px(1.) && (a.1 - b.1).abs() < px(1.)
}

fn frame(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    draw(cx);
}

#[gpui_kit::test]
fn the_light_slides_from_a_line_to_the_next_and_never_jumps(cx: &mut TestAppContext) {
    let world = world();
    let ada = bot(&world.user, "Ada", "");
    let (shell, cx) = ready(&world, cx);
    bot_listed(&shell, cx, &ada);
    open_with_keys(&shell, cx);
    let first = light(&shell, cx);
    assert!(near(first, marked_line(&shell, cx)), "{first:?}");
    assert_eq!(first.1, px(46.), "a bot's line");

    // One key: it leaves from where it was, and gets there in several frames.
    cx.simulate_keystrokes("down");
    draw(cx);
    let left = light(&shell, cx);
    assert!(near(left, first), "it leaves from {first:?}, not {left:?}");
    let to = marked_line(&shell, cx);
    let mut at = left;
    for _ in 0..3 {
        frame(cx);
        let now = light(&shell, cx);
        assert!(
            now.0 > at.0 && now.0 < to.0,
            "{now:?} between {at:?} and {to:?}"
        );
        at = now;
    }
    // Other keys before it is there: it goes on from where it is.
    cx.simulate_keystrokes("down down");
    draw(cx);
    let turned = light(&shell, cx);
    assert!(near(turned, at), "from {at:?}, not {turned:?}");
    cx.simulate_keystrokes("up up up");
    draw(cx);
    let back = light(&shell, cx);
    assert!(near(back, at), "from {at:?}, not {back:?}");
    settle(cx);
    assert!(near(light(&shell, cx), first), "back on the first");
    assert_eq!(pending_frames(cx), 0, "at rest, nothing is drawn");

    // The pointer moves it as the keys do.
    cx.update(|window, cx| window.hover(row_id(&session_key(&world.notes)), cx));
    draw(cx);
    assert!(near(light(&shell, cx), first), "it leaves from the first");
    settle(cx);
    assert!(near(light(&shell, cx), marked_line(&shell, cx)));

    // What is typed lists others: it is there at once.
    cx.simulate_input("harbor");
    settle(cx);
    assert!(near(light(&shell, cx), marked_line(&shell, cx)));

    // With reduced motion it jumps.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_keystrokes("down");
    draw(cx);
    assert!(near(light(&shell, cx), marked_line(&shell, cx)));
}

#[gpui_kit::test]
fn only_the_face_of_the_chosen_line_lives(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let made = |name: &str| {
        let made = user
            .call(
                "bot.create",
                json!({"name": name, "look": {"face": {"head": "dome", "colour": "blue"}},
                    "default": false}),
            )
            .unwrap();
        made["bot"]["id"].as_str().unwrap().to_owned()
    };
    let bots = [made("Ada"), made("Bo")];
    let (shell, cx) = window(&user, cx);
    for id in &bots {
        bot_listed(&shell, cx, id);
    }
    open_with_keys(&shell, cx);
    // How many frames each face was drawn with its eyes closing, over a minute: the living one of
    // the chosen line, the picture of the other.
    let blinks = |cx: &mut VisualTestContext| {
        let on = marked(&shell, cx);
        let mut closing = [0; 2];
        for _ in 0..1200 {
            cx.executor().advance_clock(Duration::from_millis(50));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
            for (id, closing) in bots.iter().zip(&mut closing) {
                let still = if Some(bot_key(id)) == on {
                    ""
                } else {
                    "-still"
                };
                let blink = seen(format!("bot-face-{id}{still}-blink"));
                let blink = blink.expect("its face is drawn");
                *closing += usize::from(blink > 0.);
            }
        }
        closing
    };
    let on = marked(&shell, cx);
    let first = bots.iter().position(|id| Some(bot_key(id)) == on).unwrap();
    let closing = blinks(cx);
    assert!(closing[first] > 0, "the chosen one lives: {closing:?}");
    assert_eq!(closing[1 - first], 0, "the other is still: {closing:?}");

    cx.simulate_keystrokes("down");
    settle(cx);
    let closing = blinks(cx);
    assert!(closing[1 - first] > 0, "it wakes: {closing:?}");
    assert_eq!(closing[first], 0, "and the first is still: {closing:?}");
}

#[gpui_kit::test]
fn the_switcher_draws_no_frame_at_rest(cx: &mut TestAppContext) {
    let world = world();
    let (shell, cx) = ready(&world, cx);
    open_with_keys(&shell, cx);
    cx.simulate_keystrokes("down");
    settle(cx);
    cx.update(|window, _| window.reset_layout_stats());
    let mut asked = 0;
    for _ in 0..600 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        asked += cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    let drawn = cx.update(|window, _| window.layout_stats().frames);
    assert_eq!((drawn, asked), (0, 0), "(frames drawn, frames asked)");
}

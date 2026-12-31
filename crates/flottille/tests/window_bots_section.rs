//! The Bots section and a bot's page header as the validated prototype draws them (#2042): the
//! heading is the Projects heading with a "+" (New bot), the section never folds, says "No bot
//! yet." while it is empty, and each row holds the bot's avatar in a seat of 42 px over two lines, the mark
//! of its state and how many sessions it launched are open, and its menu on a right click; the
//! page's header holds a 40 px avatar, a Settings button and the "⋯", whose
//! Remove bot… is a danger entry; the results name the bot, and a removal opens the next bot. On
//! GPUI's test platform in front of a real daemon with its own temporary HOME and XDG folders, the
//! fake agent and a throwaway repository. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::bots::{bot_row_id, new_bot_id};
use flottille_window::link::Connect;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::{ClickOptions, TestWindowExt};
use gpui_kit::{
    ElementId, Entity, MouseButton, TestAppContext, VisualTestContext, point, px, size,
};
use serde_json::{Value, json};

/// A user whose fake agent has its script, their daemon not started yet.
fn scripted() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Reading."}, {"hold": "release"}, {"say": "Done."}]},
        // It answers the user with `tell`: no reminder wakes it again.
        {"when": "ponder", "do": [{"think": "Which file first?"}, {"hold": "thought"},
            {"say": "Reading the export."}, {"hold": "release"},
            {"mcp": {"tool": "tell", "arguments": {"text": "Done."}}}, {"say": "Done."}]},
        {"when": "ship it", "do": [
            {"mcp": {"tool": "ask", "arguments": {"questions": [
                {"question": "Merge now?", "options": [{"label": "Merge"}, {"label": "Wait"}]}
            ]}}},
            {"say": "Asked."}]},
        {"when": "Merge", "do": [{"say": "Merging."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn user() -> User {
    let user = scripted();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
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
    cx.simulate_resize(size(px(1280.), px(1600.)));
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
    let deadline = Instant::now() + Duration::from_secs(30);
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

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn bounds(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<(f32, f32, f32, f32)> {
    let id = id.into();
    cx.update(|window, _| {
        window.try_find(id).map(|found| {
            let b = found.bounds();
            (
                f32::from(b.origin.x),
                f32::from(b.origin.y),
                f32::from(b.size.width),
                f32::from(b.size.height),
            )
        })
    })
}

fn height(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> f32 {
    bounds(cx, id).map_or(0., |b| b.3)
}

fn label(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// The label of the element `id` drawn inside the element `scope`.
fn label_in(cx: &mut VisualTestContext, scope: &str, id: impl Into<ElementId>) -> Option<String> {
    let (scope, id) = (scope.to_owned(), id.into());
    cx.update(|window, _| {
        window
            .within(scope)
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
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

/// A bot named `name` made through the daemon: its id.
fn made(user: &User, name: &str, default: bool) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": name, "look": {"colour": "#4f8cf7"}, "default": default}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

fn bots(user: &User) -> Vec<Value> {
    user.call("bot.list", json!({})).unwrap()["bots"]
        .as_array()
        .unwrap()
        .clone()
}

fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|toast| toast.title().to_string())
            .collect()
    })
}

fn row_line(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-line-{id}").into())
}

fn row_avatar(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-avatar-{id}").into())
}

fn page_avatar(id: &str) -> ElementId {
    ElementId::Name(format!("bot-page-avatar-{id}").into())
}

/// The labels of a menu's entries, `<menu>-<entry>-label`, in the order given.
fn entries(cx: &mut VisualTestContext, menu: &str, keys: &[&str]) -> Vec<Option<String>> {
    keys.iter()
        .map(|key| label(cx, format!("{menu}-{key}-label")))
        .collect()
}

const ENTRIES: [&str; 8] = [
    "settings", "notebook", "routines", "memory", "done", "default", "hide", "remove",
];

#[gpui_kit::test]
fn an_empty_bots_section_says_no_bot_yet_and_the_line_folds_away_with_the_first_bot(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the empty section's line", |cx| {
        present(cx, "bots-none")
    });
    settle(&shell, cx);
    assert_eq!(label(cx, "bots-none").as_deref(), Some("No bot yet."));
    let heading = bounds(cx, "bots-heading").expect("the heading");
    let line = bounds(cx, "bots-none").unwrap();
    assert!(line.1 >= heading.1 + heading.3, "under the heading");
    let full = height(cx, "bots-none-block");
    assert!(full > 0.);

    let id = made(&user, "Ada", false);
    until(&shell, cx, "the line starts to go", |cx| {
        height(cx, "bots-none-block") < full
    });
    let mut heights = Vec::new();
    for _ in 0..30 {
        heights.push(height(cx, "bots-none-block"));
        step(&shell, cx);
    }
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it folds through its height: {heights:?}"
    );
    assert!(!present(cx, "bots-none"), "gone once folded");
    assert!(present(cx, bot_row_id(&id)));
}

#[gpui_kit::test]
fn the_bots_heading_is_the_projects_heading_with_a_new_bot_button(cx: &mut TestAppContext) {
    let user = user();
    made(&user, "Ada", false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the heading", |cx| present(cx, "bots-heading"));
    settle(&shell, cx);

    assert_eq!(label(cx, "bots-heading").as_deref(), Some("BOTS"));
    assert_eq!(label(cx, "projects-heading").as_deref(), Some("PROJECTS"));
    let (bots, projects) = (
        bounds(cx, "bots-heading").unwrap(),
        bounds(cx, "projects-heading").unwrap(),
    );
    assert_eq!(
        (bots.0, bots.2, bots.3),
        (projects.0, projects.2, projects.3)
    );
    // Its "+" is an icon button at the heading's right, as Add a project is; no row says New bot.
    let plus = bounds(cx, new_bot_id()).expect("New bot");
    let add = bounds(cx, "add-project").unwrap();
    assert_eq!((plus.2, plus.3), (add.2, add.3), "the same icon button");
    assert_eq!(plus.0 + plus.2, add.0 + add.2, "at the same right edge");
    assert_eq!(label(cx, new_bot_id()).as_deref(), Some("New bot"));
    click(&shell, cx, new_bot_id());
    assert!(shell.read_with(cx, |shell, cx| shell.new_bot_dialog().read(cx).is_open()));
}

#[gpui_kit::test]
fn the_bots_section_does_not_fold(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| present(cx, bot_row_id(&id)));
    settle(&shell, cx);
    let row = height(cx, bot_row_id(&id));

    click(&shell, cx, "bots-heading");

    assert_eq!(height(cx, bot_row_id(&id)), row, "the row stays");
    assert!(!present(cx, "bots-header"), "no foldable heading row");
}

#[gpui_kit::test]
fn a_bots_avatar_has_a_seat_of_42_px_on_its_row_and_40_px_in_its_page_header(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its page", |cx| present(cx, page_avatar(&id)));
    settle(&shell, cx);

    let row = bounds(cx, row_avatar(&id)).expect("the row's avatar");
    assert_eq!((row.2, row.3), (42., 42.));
    let page = bounds(cx, page_avatar(&id)).expect("the header's avatar");
    assert_eq!((page.2, page.3), (40., 40.));
    // The header grows to hold it.
    let header = bounds(cx, "session-header").unwrap();
    assert!(header.3 >= 40. + 16., "{header:?}");
    // The row holds two lines, no higher for it: the seat is in its middle.
    let line = bounds(cx, bot_row_id(&id)).unwrap();
    assert_eq!(line.3, 43.);
    assert_eq!(row.1 - line.1, 0.5, "{row:?} in {line:?}");
}

#[gpui_kit::test]
fn a_bot_at_rest_says_no_state_on_its_row_or_its_header(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);

    // At rest its row has no mark and no second line, its header no word (#2112).
    assert!(!present(cx, flottille_window::bots::bot_state_id(&id)));
    assert!(!present(cx, row_line(&id)));
    assert!(!present(
        cx,
        ElementId::Name(format!("bot-row-{id}-mark").into())
    ));
}

#[gpui_kit::test]
fn the_bots_page_header_has_a_settings_button_before_its_menu(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);

    let gear = bounds(cx, "bot-settings").expect("the Settings button");
    let more = bounds(cx, flottille_window::bots::bot_menu_id()).unwrap();
    assert_eq!(label(cx, "bot-settings").as_deref(), Some("Settings"));
    assert!(gear.0 + gear.2 <= more.0, "before the ⋯");
    assert_eq!(
        (gear.2, gear.3),
        (more.2, more.3),
        "an icon button as the ⋯"
    );

    click(&shell, cx, "bot-settings");
    until(&shell, cx, "its settings", |cx| {
        present(cx, "bot-settings-name")
    });
    assert_eq!(
        shell.read_with(cx, |shell, cx| shell
            .bot_settings_dialog()
            .read(cx)
            .bot_id()
            .map(str::to_owned)),
        Some(id)
    );
}

#[gpui_kit::test]
fn remove_bot_is_a_danger_entry_after_a_line(cx: &mut TestAppContext) {
    let user = user();
    made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);
    click(&shell, cx, flottille_window::bots::bot_menu_id());

    assert_eq!(
        label(cx, "bot-menu-remove-label").as_deref(),
        Some("Remove bot…")
    );
    // Entries follow each other; the danger one comes after a line between them.
    let default = bounds(cx, "bot-menu-default").unwrap();
    let remove = bounds(cx, "bot-menu-remove").unwrap();
    let (notebook, routines) = (
        bounds(cx, "bot-menu-notebook").unwrap(),
        bounds(cx, "bot-menu-routines").unwrap(),
    );
    let gap = routines.1 - (notebook.1 + notebook.3);
    assert!(
        remove.1 - (default.1 + default.3) > gap,
        "a line before Remove bot…: {default:?} {remove:?}"
    );
}

#[gpui_kit::test]
fn a_right_click_on_a_bots_row_opens_its_menu(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| present(cx, bot_row_id(&id)));
    settle(&shell, cx);

    right_click(&shell, cx, bot_row_id(&id));

    let menu = format!("bot-row-menu-{id}");
    assert_eq!(
        entries(cx, &menu, &ENTRIES),
        [
            Some("Settings…".to_owned()),
            Some("Notebook".to_owned()),
            Some("Routines (0)".to_owned()),
            Some("Memory".to_owned()),
            Some("What was done".to_owned()),
            Some("Mark as default".to_owned()),
            Some("Hide on this machine".to_owned()),
            Some("Remove bot…".to_owned()),
        ]
    );
    // The same entries as its page's ⋯, from the same code: Settings… opens its settings.
    click(&shell, cx, format!("{menu}-settings"));
    until(&shell, cx, "its settings", |cx| {
        present(cx, "bot-settings-name")
    });
}

#[gpui_kit::test]
fn the_results_name_the_bot(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the Bots section", |cx| {
        present(cx, new_bot_id())
    });

    click(&shell, cx, new_bot_id());
    click(&shell, cx, "new-bot-name");
    cx.simulate_input("Ada");
    settle(&shell, cx);
    click(&shell, cx, "new-bot-create");
    until(&shell, cx, "made", |cx| {
        toasts(&shell, cx).contains(&"Ada created.".to_owned())
    });
    let id = bots(&user)[0]["id"].as_str().unwrap().to_owned();

    until(&shell, cx, "its page", |cx| present(cx, "bot-header"));
    // The toast leaves before the settings open: it would sit over their Save.
    for _ in 0..400 {
        step(&shell, cx);
    }
    until(&shell, cx, "the toast gone", |cx| {
        toasts(&shell, cx).is_empty()
    });
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(&id, window, cx)
    });
    until(&shell, cx, "the settings", |cx| {
        present(cx, "bot-settings-name")
    });
    let field = shell.read_with(cx, |shell, cx| {
        shell.bot_settings_dialog().read(cx).name_field().clone()
    });
    field.update_in(cx, |field, window, cx| field.set_value("Grace", window, cx));
    settle(&shell, cx);
    click(&shell, cx, "bot-settings-save");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !toasts(&shell, cx).contains(&"Grace saved.".to_owned()) {
        let error = shell.read_with(cx, |s, cx| {
            s.bot_settings_dialog().read(cx).error().map(str::to_owned)
        });
        assert!(
            Instant::now() < deadline,
            "never saved: toasts {:?}, error {error:?}, bots {:?}",
            toasts(&shell, cx),
            bots(&user)
        );
        step(&shell, cx);
    }

    until(&shell, cx, "renamed", |cx| {
        label(cx, "bot-title").as_deref() == Some("Grace")
    });
    settle(&shell, cx);
    click(&shell, cx, flottille_window::bots::bot_menu_id());
    click(&shell, cx, "bot-menu-remove");
    click(&shell, cx, "bot-removal-action");
    until(&shell, cx, "removed", |cx| {
        toasts(&shell, cx).contains(&"Grace removed. Its sessions stay yours.".to_owned())
    });
}

/// Removes the bot whose page is open, through its ⋯ and the confirmation.
fn remove_open_bot(shell: &Entity<Shell>, user: &User, cx: &mut VisualTestContext) {
    let before = bots(user).len();
    click(shell, cx, flottille_window::bots::bot_menu_id());
    click(shell, cx, "bot-menu-remove");
    click(shell, cx, "bot-removal-action");
    let deadline = Instant::now() + Duration::from_secs(20);
    while bots(user).len() == before {
        assert!(Instant::now() < deadline, "the bot never went");
        step(shell, cx);
    }
}

#[gpui_kit::test]
fn after_a_removal_the_next_bots_page_opens(cx: &mut TestAppContext) {
    let user = user();
    let ada = made(&user, "Ada", true);
    made(&user, "Grace", false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "Ada's page", |cx| {
        label(cx, "bot-title").as_deref() == Some("Ada")
    });
    settle(&shell, cx);
    let _ = ada;

    remove_open_bot(&shell, &user, cx);

    until(&shell, cx, "Grace's page", |cx| {
        label(cx, "bot-title").as_deref() == Some("Grace")
    });
}

#[gpui_kit::test]
fn after_removing_the_last_bot_the_first_project_opens(cx: &mut TestAppContext) {
    let user = user();
    made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "Ada's page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);

    remove_open_bot(&shell, &user, cx);

    until(&shell, cx, "the first project's page", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_page()
                .is_some_and(|page| page.read(cx).name() == "app")
        })
    });
}

#[gpui_kit::test]
fn a_bots_row_is_chosen_as_soon_as_its_page_opens(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);

    let chosen = shell.read_with(cx, |shell, cx| {
        shell.bots_section().read(cx).selected().map(str::to_owned)
    });
    assert_eq!(chosen, Some(id));
}

#[gpui_kit::test]
fn a_removal_keeps_the_name_and_the_next_page_it_was_asked_with_across_a_read(
    cx: &mut TestAppContext,
) {
    let user = user();
    let ada = made(&user, "Ada", true);
    made(&user, "Grace", false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "Ada's page", |cx| {
        label(cx, "bot-title").as_deref() == Some("Ada")
    });
    settle(&shell, cx);

    // Asked, then the window reads the bots without Ada before it hears the answer.
    shell.update(cx, |shell, cx| {
        let bot = shell.snapshot().bot(&ada).cloned().unwrap();
        shell.remove_bot(&bot, flottille_window::opening::For::no_form(()), cx);
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    while bots(&user).iter().any(|bot| bot["id"] == ada.as_str()) {
        assert!(Instant::now() < deadline, "Ada never went");
        std::thread::sleep(Duration::from_millis(25));
    }
    std::thread::sleep(Duration::from_millis(500));

    until(&shell, cx, "the toast", |cx| !toasts(&shell, cx).is_empty());
    assert!(
        toasts(&shell, cx).contains(&"Ada removed. Its sessions stay yours.".to_owned()),
        "{:?}",
        toasts(&shell, cx)
    );
    until(&shell, cx, "Grace's page", |cx| {
        label(cx, "bot-title").as_deref() == Some("Grace")
    });
}

/// The width of the element `id` while `arrive` brings its state, then while `leave` takes it:
/// it unfolds through its width, then folds away through it and is gone.
fn comes_and_goes(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    id: ElementId,
    arrive: impl FnOnce(&mut VisualTestContext),
    leave: impl FnOnce(&mut VisualTestContext),
) {
    let width = |cx: &mut VisualTestContext| bounds(cx, id.clone()).map_or(0., |b| b.2);
    assert!(!present(cx, id.clone()), "{id:?} drawn before its state");

    arrive(cx);
    until(shell, cx, "the mark starts to come", |cx| width(cx) > 0.);
    let mut widths = Vec::new();
    for _ in 0..30 {
        widths.push(width(cx));
        step(shell, cx);
    }
    let full = *widths.last().unwrap();
    assert!(full > 0.);
    assert!(
        widths.iter().any(|w| *w > 0. && *w < full),
        "{id:?} unfolds: {widths:?}"
    );

    leave(cx);
    until(shell, cx, "the mark starts to go", |cx| width(cx) < full);
    let mut widths = Vec::new();
    for _ in 0..30 {
        widths.push(width(cx));
        step(shell, cx);
    }
    assert!(
        widths.iter().any(|w| *w > 0. && *w < full),
        "{id:?} folds away: {widths:?}"
    );
    assert!(!present(cx, id.clone()), "{id:?} gone with its state");
}

#[gpui_kit::test]
fn the_rows_spinner_comes_and_goes_with_its_turn(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| present(cx, bot_row_id(&id)));
    settle(&shell, cx);

    comes_and_goes(
        &shell,
        cx,
        ElementId::Name(format!("bot-row-{id}-mark").into()),
        |_| {
            user.call("bot.send", json!({"bot": id, "message": "hello"}))
                .unwrap();
        },
        |_| std::fs::write(user.path("fake").join("release"), "").unwrap(),
    );
}

#[gpui_kit::test]
fn the_rows_needs_you_dot_comes_and_goes_with_its_question(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| present(cx, bot_row_id(&id)));
    settle(&shell, cx);
    comes_and_goes(
        &shell,
        cx,
        ElementId::Name(format!("bot-row-{id}-mark").into()),
        |_| {
            user.call("bot.send", json!({"bot": id, "message": "ship it"}))
                .unwrap();
        },
        |cx| {
            // The question, as its page's conversation shows it: the page reads it apart from the
            // row, which may say it first.
            let asked = |cx: &mut VisualTestContext| {
                shell
                    .read_with(cx, |s, cx| {
                        s.main().read(cx).session_page().map(|page| {
                            page.read(cx)
                                .conversation()
                                .read(cx)
                                .blocks()
                                .iter()
                                .find_map(|block| match block {
                                    flottille_window::conversation::Block::Question {
                                        seq, ..
                                    } => Some(*seq),
                                    _ => None,
                                })
                        })
                    })
                    .flatten()
            };
            until(&shell, cx, "its question on its page", |cx| {
                asked(cx).is_some()
            });
            let ask = asked(cx).unwrap();
            user.call(
                "agent.answer",
                json!({"agent": id, "question": ask, "answers": [{"choices": ["Merge"]}]}),
            )
            .unwrap();
            // Its answer read: at rest, with nothing that waits for the user.
            let deadline = Instant::now() + Duration::from_secs(20);
            while bots(&user)[0]["state"] != "at_rest" {
                assert!(Instant::now() < deadline, "the bot never rested");
                std::thread::sleep(Duration::from_millis(25));
            }
        },
    );
}

#[gpui_kit::test]
fn the_rows_off_ring_comes_and_goes_with_its_machine(cx: &mut TestAppContext) {
    use crate::remote::{Machine, pc_and_server_on};
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    for user in [&pc.user, &server.user] {
        let folder = user.path("work/app");
        user.git_init(&folder);
        std::fs::write(folder.join("README.md"), "app\n").unwrap();
        user.git(&folder, &["add", "README.md"]);
        user.git(&folder, &["commit", "--quiet", "-m", "start"]);
        user.call("project.add", json!({"folder": folder, "name": "app"}))
            .unwrap();
    }
    let id = made(&server.user, "Ada", false);
    let (shell, cx) = window_signing(&pc, cx);
    until(&shell, cx, "the server's bot", |cx| {
        present(cx, bot_row_id(&id))
    });
    settle(&shell, cx);

    comes_and_goes(
        &shell,
        cx,
        ElementId::Name(format!("bot-row-{id}-off").into()),
        |_| {
            let stopped = server.user.run(&["daemon", "stop"]);
            assert!(stopped.status.success(), "{}", server.log());
            pc.wait_for("server", "offline");
        },
        |_| {
            server.user.status();
            pc.wait_for("server", "online");
        },
    );
}

#[gpui_kit::test]
fn a_bot_whose_machine_is_off_says_it_once_by_its_header_s_mark(cx: &mut TestAppContext) {
    use crate::remote::{Machine, pc_and_server_on};
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    for user in [&pc.user, &server.user] {
        let folder = user.path("work/app");
        user.git_init(&folder);
        std::fs::write(folder.join("README.md"), "app\n").unwrap();
        user.git(&folder, &["add", "README.md"]);
        user.git(&folder, &["commit", "--quiet", "-m", "start"]);
        user.call("project.add", json!({"folder": folder, "name": "app"}))
            .unwrap();
    }
    let id = made(&server.user, "Ada", false);
    let (shell, cx) = window_signing(&pc, cx);
    until(&shell, cx, "the server's bot", |cx| {
        present(cx, bot_row_id(&id))
    });
    shell.update_in(cx, |shell, window, cx| shell.open_bot(&id, window, cx));
    until(&shell, cx, "its page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);
    let state = flottille_window::bots::bot_state_id(&id);
    assert!(
        !present(cx, state.clone()),
        "nothing while its machine is on"
    );

    let stopped = server.user.run(&["daemon", "stop"]);
    assert!(stopped.status.success(), "{}", server.log());
    pc.wait_for("server", "offline");
    // The mark's badge says it, its words in its tooltip (#2101): no words in the header.
    let mark = flottille_window::bots::bot_page_machine_id(&id);
    until(
        &shell,
        cx,
        "the header's mark says the machine is off",
        |cx| {
            label_in(cx, "bot-header", mark.clone())
                .is_some_and(|said| said.starts_with("server · offline"))
        },
    );
    settle(&shell, cx);
    assert_eq!(label_in(cx, "bot-header", state.clone()), None, "no word");
    assert_eq!(
        label_in(cx, "bots-section", state.clone()),
        None,
        "no word on its row"
    );
    assert!(
        present(cx, ElementId::Name(format!("bot-row-{id}-off").into())),
        "its ring"
    );
}

/// The window of the pc, signing as its device the requests to its other machines.
fn window_signing<'a>(
    machine: &crate::remote::Machine,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let user = &machine.user;
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: Connect = Arc::new(user.connector());
    let device = Some(flottille_window::device::Device::in_folder(
        user.path("state/flottille/remote"),
    ));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1280.), px(1600.)));
    let folder = machine.folder();
    let sign: flottille_window::link::Sign = Arc::new(move |target, request| {
        let key = flottille_link::DeviceKey::load(&crate::remote::NoKeyring, &folder)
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

#[gpui_kit::test]
fn the_page_avatar_stands_from_the_name_as_the_prototype_s(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its page", |cx| present(cx, page_avatar(&id)));
    settle(&shell, cx);
    let avatar = bounds(cx, page_avatar(&id)).unwrap();
    let title = bounds(cx, "bot-title").unwrap();
    assert_eq!(
        title.0 - (avatar.0 + avatar.2),
        12.,
        "a colour's square, 12 px away"
    );

    // A face's head stands inside its square: its frame comes 4 px closer.
    let set = user.run(&["bot", "set", "Ada", "--look", "face:dome:teal"]);
    assert!(set.status.success());
    until(&shell, cx, "its face", |cx| {
        present(cx, flottille_window::bots::page_face_id(&id))
    });
    settle(&shell, cx);
    let avatar = bounds(cx, page_avatar(&id)).unwrap();
    let title = bounds(cx, "bot-title").unwrap();
    assert_eq!(
        title.0 - (avatar.0 + avatar.2),
        8.,
        "a face's frame, 8 px away"
    );
}

/// The faces of the bot `id` on its row and on its page's header, and the one the
/// switcher draws it with.
fn faces(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) -> [Option<String>; 3] {
    use flottille_window::bots::{face_expression, page_face_id, row_face_id};
    let said = shell.read_with(cx, |shell, _| {
        let bot = shell.snapshot().bot(id)?;
        Some(format!("{:?}", face_expression(bot.expression.as_deref()?)))
    });
    [
        label(cx, row_face_id(id)),
        label(cx, page_face_id(id)),
        said,
    ]
}

/// Follows the bot `id`, its page open, until its faces are `word`, its row and its header the
/// same on every frame; then the machines say news, and its page is left for the bot `other`'s and
/// opened again: it still shows the face its row does.
fn the_same_face(
    shell: &Entity<Shell>,
    (id, other): (&str, &str),
    word: &str,
    cx: &mut VisualTestContext,
) {
    use flottille_window::bots::page_face_id;
    let all = [(); 3].map(|()| Some(word.to_owned()));
    until(shell, cx, word, |cx| {
        let faces = faces(shell, id, cx);
        assert_eq!(
            faces[0], faces[1],
            "its row, its header, on its way to {word}"
        );
        faces == all
    });
    shell.read_with(cx, |shell, cx| {
        let read = shell.machines().read(cx).machines().cloned().expect("read");
        let news = flottille_window::machines::News::Read(Box::new(read));
        shell.send_update(flottille_window::link::Update::Machines(Box::new(news)));
    });
    step(shell, cx);
    assert_eq!(faces(shell, id, cx), all, "after news of the machines");
    for open in [other, id] {
        shell.update_in(cx, |shell, window, cx| shell.open_bot(open, window, cx));
        until(shell, cx, "the page opened", |cx| {
            present(cx, page_face_id(open))
        });
    }
    assert_eq!(faces(shell, id, cx), all, "its page opened again");
}

#[gpui_kit::test]
fn a_bot_s_header_and_its_row_show_the_same_face(cx: &mut TestAppContext) {
    use crate::remote::{Machine, pc_and_server_on};
    use flottille_window::bots::page_face_id;
    let (_hub, pc, server) = pc_and_server_on(Machine::of(scripted()), scripted());
    let face = |user: &User, name: &str| {
        let look = json!({"face": {"head": "egg", "colour": "purple", "mouth": true}});
        let made = user.call("bot.create", json!({"name": name, "look": look}));
        made.unwrap()["bot"]["id"].as_str().unwrap().to_owned()
    };
    let (here, there) = (face(&pc.user, "Ada"), face(&server.user, "Grace"));
    let (shell, cx) = window_signing(&pc, cx);
    for id in [&here, &there] {
        until(&shell, cx, "its row", |cx| present(cx, bot_row_id(id)));
    }
    until(&shell, cx, "the machines read", |cx| {
        shell.read_with(cx, |s, cx| s.machines().read(cx).machines().is_some())
    });

    // One of this machine, then one of another: to work and back to rest.
    for (user, id, other) in [(&pc.user, &here, &there), (&server.user, &there, &here)] {
        shell.update_in(cx, |shell, window, cx| shell.open_bot(id, window, cx));
        until(&shell, cx, "its page", |cx| present(cx, page_face_id(id)));
        the_same_face(&shell, (id, other), "Awake", cx);
        user.call("bot.send", json!({"bot": id, "message": "ponder"}))
            .unwrap();
        the_same_face(&shell, (id, other), "Busy", cx);
        std::fs::write(user.path("fake").join("thought"), "").unwrap();
        std::fs::write(user.path("fake").join("release"), "").unwrap();
        // Its turn over, what it told seen: at rest.
        for _ in 0..400 {
            user.call("notifications.read", json!({"session": id}))
                .unwrap();
            let shown = user.call("bot.show", json!({"bot": id})).unwrap();
            if shown["bot"]["expression"] == "awake" {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        the_same_face(&shell, (id, other), "Awake", cx);
    }
}

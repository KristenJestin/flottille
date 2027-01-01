//! The new-bot dialog and a bot's settings (#2040), as the prototype lays them out: titled
//! sections (Name and look, Role, Scope, Mode, Models, Machine), each field standing apart from
//! the next by the dialog's field gap; the look one choice beside its big preview (its colour,
//! the kind of look and only the chosen kind's control, the faces as tiles); the scope as a
//! switch and chips; the mode as radios; the models through the window's model choice. On GPUI's
//! test platform in front of a real daemon with its own temporary HOME and XDG folders. No window
//! opens on a screen.

use crate::common;
use crate::kit_common::pictured;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::bots::Looks as _;
use flottille_window::face::seen::{picture, seen};
use flottille_window::link::Connect;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Bounds, ElementId, Entity, Pixels, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// The dialog's field gap (`space::LG`).
const GAP: f32 = 16.;

fn user() -> User {
    let user = User::with_fake_providers().with_env("FLOTTILLE_TEST_LIST_MODELS", "1");
    user.provider_script(
        "claude",
        json!({"models": ["fake-small", "fake-large"], "efforts": ["low", "high"],
            "model_rows": {"fake-large": {"description": "For the hard work"}}}),
    );
    user.provider_script("opencode", json!({"models": ["open-small", "open-large"]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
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
    cx.simulate_resize(size(px(1280.), px(2400.)));
    (shell, cx)
}

fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

#[track_caller]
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

fn bounds(cx: &mut VisualTestContext, id: &str) -> Option<Bounds<Pixels>> {
    let id = ElementId::Name(id.to_owned().into());
    cx.update(|window, _| window.try_find(id).map(|found| found.bounds()))
}

/// Drawn, and taller than nothing: not folded away.
fn shown(cx: &mut VisualTestContext, id: &str) -> bool {
    bounds(cx, id).is_some_and(|b| f32::from(b.size.height) > 0.5)
}

fn selected(cx: &mut VisualTestContext, id: &str) -> Option<bool> {
    let id = ElementId::Name(id.to_owned().into());
    cx.update(|window, _| window.try_find(id).and_then(|found| found.selected()))
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = ElementId::Name(id.to_owned().into());
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    let id = ElementId::Name(id.to_owned().into());
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

/// Chooses the model `key` (`<provider>-<model>`) of the choice `id`, and closes its panel.
fn choose_model(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, key: &str) {
    click(shell, cx, &format!("{id}-model"));
    let provider = key.split('-').next().unwrap();
    let side = format!("{id}-provider-{provider}");
    until(shell, cx, "the providers", |cx| shown(cx, &side));
    click(shell, cx, &side);
    let line = format!("{id}-model-{key}");
    until(shell, cx, &line, |cx| shown(cx, &line));
    click(shell, cx, &line);
    cx.simulate_keystrokes("escape");
    settle(shell, cx);
}

/// The space between the bottom of `above` and the top of `below`.
fn gap(cx: &mut VisualTestContext, above: &str, below: &str) -> f32 {
    let a = bounds(cx, above).unwrap_or_else(|| panic!("{above} drawn"));
    let b = bounds(cx, below).unwrap_or_else(|| panic!("{below} drawn"));
    f32::from(b.origin.y) - f32::from(a.origin.y + a.size.height)
}

/// Each of `fields` stands `GAP` under the one before.
fn stand_apart(cx: &mut VisualTestContext, fields: &[&str]) {
    for pair in fields.windows(2) {
        let between = gap(cx, pair[0], pair[1]);
        assert!(
            (between - GAP).abs() < 0.5,
            "{} to {}: {between} px, not the field gap",
            pair[0],
            pair[1]
        );
    }
}

fn open_new_bot(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    until(shell, cx, "the Bots section", |cx| {
        cx.update(|window, _| {
            window
                .try_find(flottille_window::bots::new_bot_id())
                .is_some()
        })
    });
    cx.update(|window, cx| window.click(flottille_window::bots::new_bot_id(), cx));
    settle(shell, cx);
}

fn made(user: &User, name: &str, look: Value) -> String {
    let made = user
        .call("bot.create", json!({"name": name, "look": look}))
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

fn open_settings(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) {
    until(shell, cx, "the bot listed", |cx| {
        cx.update(|window, _| {
            window
                .try_find(flottille_window::bots::bot_row_id(id))
                .is_some()
        })
    });
    settle(shell, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(id, window, cx)
    });
    until(shell, cx, "the settings", |cx| {
        shown(cx, "bot-settings-look")
    });
    settle(shell, cx);
}

/// The kinds of look and the id of each one's control (none for Colour).
const KINDS: [(&str, Option<&str>); 4] = [
    ("colour", None),
    ("face", Some("face")),
    ("icon", Some("icon")),
    ("picture", Some("picture")),
];

/// Only the control of `kind` is shown under the kind's choice in the dialog `scope`.
fn only_control_of(cx: &mut VisualTestContext, scope: &str, kind: &str) {
    assert_eq!(
        selected(cx, &format!("{scope}-look-kind-{kind}")),
        Some(true),
        "{kind} chosen"
    );
    for (other, control) in KINDS {
        let Some(control) = control else { continue };
        let id = format!("{scope}-{control}");
        assert_eq!(shown(cx, &id), other == kind, "{id} shown under {kind}");
    }
}

fn created(user: &User) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let bots = user.call("bot.list", json!({})).unwrap()["bots"].clone();
        if let Some(bot) = bots.as_array().and_then(|bots| bots.first()) {
            let id = bot["id"].as_str().unwrap();
            return user.call("bot.show", json!({"bot": id})).unwrap()["bot"].clone();
        }
        assert!(Instant::now() < deadline, "the bot never made");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn named_ada(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    click(shell, cx, "new-bot-name");
    cx.simulate_input("Ada");
    settle(shell, cx);
}

/// The sections of a dialog, by their ids' ends, are drawn in this order, each with its title.
fn in_sections(cx: &mut VisualTestContext, scope: &str, sections: &[(&str, &str)]) {
    let mut above = f32::MIN;
    for (name, title) in sections {
        let id = format!("{scope}-{name}-section");
        let b = bounds(cx, &format!("{id}-block")).unwrap_or_else(|| panic!("{id} drawn"));
        assert!(f32::from(b.origin.y) > above, "{id} under the one before");
        above = f32::from(b.origin.y);
        assert_eq!(label(cx, &format!("{id}-title")).as_deref(), Some(*title));
        assert!(
            label(cx, &format!("{id}-sentence")).is_some(),
            "{id} says what it is for"
        );
    }
}

#[gpui_kit::test]
fn new_bot_is_laid_out_in_titled_sections(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    in_sections(
        cx,
        "new-bot",
        &[
            ("name-look", "Name and look"),
            ("role", "Role"),
            ("scope", "Scope"),
            ("mode", "Mode"),
            ("models", "Models"),
        ],
    );
}

#[gpui_kit::test]
fn bot_settings_are_laid_out_in_the_same_sections(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", json!({"colour": "#4f8cf7"}));
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    in_sections(
        cx,
        "bot-settings",
        &[
            ("name-look", "Name and look"),
            ("role", "Role"),
            ("scope", "Scope"),
            ("mode", "Mode"),
            ("models", "Models"),
            ("tasks", "Tasks"),
            ("routines", "Routines"),
            ("machine", "Machine"),
        ],
    );
    assert_eq!(
        label(cx, "bot-settings-sentence").as_deref(),
        Some("Changes apply from its next message.")
    );
}

#[gpui_kit::test]
fn new_bot_fields_stand_apart_by_the_field_gap(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    stand_apart(cx, &["new-bot-name", "new-bot-look"]);
    click(&shell, cx, "new-bot-look-kind-face");
    stand_apart(cx, &["new-bot-look-kind", "new-bot-face-field-label"]);
    click(&shell, cx, "new-bot-look-kind-icon");
    stand_apart(cx, &["new-bot-colour", "new-bot-look-kind-field-label"]);
}

#[gpui_kit::test]
fn bot_settings_fields_stand_apart_by_the_field_gap(cx: &mut TestAppContext) {
    let user = user();
    let id = made(
        &user,
        "Ada",
        json!({"icon": {"name": "bell", "colour": "teal"}}),
    );
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    stand_apart(cx, &["bot-settings-name", "bot-settings-look"]);
    stand_apart(
        cx,
        &["bot-settings-colour", "bot-settings-look-kind-field-label"],
    );
    stand_apart(
        cx,
        &["bot-settings-look-kind", "bot-settings-icon-field-label"],
    );
}

#[gpui_kit::test]
fn the_look_is_one_choice_beside_its_big_preview(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    let look = bounds(cx, "new-bot-look").expect("the look");
    for inside in [
        "new-bot-look-preview",
        "new-bot-colour-field-label",
        "new-bot-look-kind-field-label",
    ] {
        let b = bounds(cx, inside).unwrap();
        assert!(look.contains(&b.origin), "{inside} in the look");
    }
    let name = bounds(cx, "new-bot-name").unwrap();
    assert!(!look.contains(&name.origin), "the name above it");
    let preview = bounds(cx, "new-bot-look-preview").unwrap();
    assert!(f32::from(preview.size.width) >= 64., "big: {preview:?}");
    let colour = bounds(cx, "new-bot-colour").unwrap();
    assert!(
        colour.origin.x > preview.origin.x + preview.size.width,
        "beside it"
    );
}

#[gpui_kit::test]
fn each_kind_shows_only_its_control(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    // A new bot is a colour: no control under the kind.
    only_control_of(cx, "new-bot", "colour");
    assert!(shown(cx, "new-bot-colour"), "the swatches, always");
    for kind in ["face", "icon", "picture", "colour"] {
        click(&shell, cx, &format!("new-bot-look-kind-{kind}"));
        only_control_of(cx, "new-bot", kind);
        // A face's colour is one of its grids.
        assert_eq!(
            shown(cx, "new-bot-colour"),
            kind != "face",
            "the swatches under {kind}"
        );
    }
}

#[gpui_kit::test]
fn switching_kind_clears_the_other(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    let dialog = shell.read_with(cx, |shell, _| shell.new_bot_dialog().clone());
    click(&shell, cx, "new-bot-look-kind-face");
    click(&shell, cx, "new-bot-face-head-egg");
    assert!(dialog.update(cx, |d, _| d.look().face) > 0);
    click(&shell, cx, "new-bot-look-kind-icon");
    let look = dialog.update(cx, |d, _| d.look().clone());
    assert_eq!(look.face, 0, "the face cleared");
    assert!(look.icon > 0, "an icon chosen");
    click(&shell, cx, "new-bot-look-kind-colour");
    let look = dialog.update(cx, |d, _| d.look().clone());
    assert_eq!((look.face, look.icon), (0, 0), "a colour alone");
    assert!(look.picture.is_none());
}

#[gpui_kit::test]
fn the_settings_open_on_the_bots_current_kind(cx: &mut TestAppContext) {
    let user = user();
    let icon = made(
        &user,
        "Ada",
        json!({"icon": {"name": "bell", "colour": "teal"}}),
    );
    let face = made(
        &user,
        "Grace",
        json!({"face": {"head": "egg", "colour": "teal"}}),
    );
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &icon, cx);
    only_control_of(cx, "bot-settings", "icon");
    assert_eq!(
        selected(cx, "bot-settings-colour-teal"),
        Some(true),
        "its colour"
    );
    shell.update_in(cx, |shell, _, cx| {
        shell
            .bot_settings_dialog()
            .update(cx, |dialog, cx| dialog.close(cx))
    });
    settle(&shell, cx);
    open_settings(&shell, &face, cx);
    only_control_of(cx, "bot-settings", "face");
    assert_eq!(selected(cx, "bot-settings-face-head-egg"), Some(true));
}

#[gpui_kit::test]
fn the_face_tiles_offer_the_nine_heads_and_the_chosen_one_is_shown_big(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    click(&shell, cx, "new-bot-look-kind-face");
    for head in flottille_window::face::Part::Head.pieces() {
        let tile = format!("new-bot-face-head-{head}");
        let b = bounds(cx, &tile).unwrap_or_else(|| panic!("{tile} drawn"));
        assert!(
            f32::from(b.size.width) >= 32. && f32::from(b.size.height) >= 32.,
            "{tile} readable: {b:?}"
        );
        assert!(
            picture(format!("{tile}-face")).is_some_and(|(look, ..)| look.head.name() == head),
            "{tile} draws its head"
        );
    }
    click(&shell, cx, "new-bot-face-head-tall-pill");
    assert_eq!(
        selected(cx, "new-bot-face-head-tall-pill"),
        Some(true),
        "ringed"
    );
    assert_eq!(selected(cx, "new-bot-face-head-squircle"), Some(false));
    let hero = bounds(cx, "new-bot-face-preview").expect("the chosen face, shown");
    assert!(f32::from(hero.size.width) >= 64., "big: {hero:?}");
    let at = seen("new-bot-face-preview-shape").expect("a head drawn");
    assert_eq!(
        flottille_window::face::Part::Head.pieces()[at as usize],
        "tall-pill"
    );
}

#[gpui_kit::test]
fn an_icon_look_is_made_on_the_bots_colour(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    click(&shell, cx, "new-bot-colour-teal");
    click(&shell, cx, "new-bot-look-kind-icon");
    named_ada(&shell, cx);
    click(&shell, cx, "new-bot-create");
    let bot = created(&user);
    assert_eq!(
        bot["look"]["icon"]["colour"], "teal",
        "the icon on its colour: {bot:#}"
    );
}

#[gpui_kit::test]
fn the_role_says_the_gate_stays_the_users(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", json!({"colour": "#4f8cf7"}));
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    assert_eq!(
        label(cx, "new-bot-role-field-hint").as_deref(),
        Some(flottille_window::bots::GATE_STAYS_YOURS)
    );
    shell.update_in(cx, |shell, _, cx| {
        shell
            .new_bot_dialog()
            .update(cx, |dialog, cx| dialog.close(cx))
    });
    settle(&shell, cx);
    open_settings(&shell, &id, cx);
    assert_eq!(
        label(cx, "bot-settings-role-field-hint").as_deref(),
        Some(flottille_window::bots::GATE_STAYS_YOURS)
    );
}

#[gpui_kit::test]
fn the_scope_switch_off_unfolds_the_projects_as_chips_sent_at_creation(cx: &mut TestAppContext) {
    let user = user();
    let folder = user.path("work/site");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "site\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "site"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    assert_eq!(
        selected(cx, "new-bot-scope-all"),
        Some(true),
        "all, at first"
    );
    assert!(!shown(cx, "new-bot-scope-list"), "no projects while all");
    click(&shell, cx, "new-bot-scope-all");
    assert!(shown(cx, "new-bot-scope-list"), "the projects unfold");
    // Never none: switched off, it covers the first project.
    until(&shell, cx, "the first project ticked", |cx| {
        shown(cx, "new-bot-scope-projects-chip-app")
    });
    let search = shell.read_with(cx, |shell, cx| {
        shell.new_bot_dialog().read(cx).scope_search().clone()
    });
    open_picker(&shell, &search, cx);
    until(&shell, cx, "site offered", |cx| {
        shown(cx, "new-bot-scope-projects-item-site")
    });
    assert_eq!(
        pictured(cx, "new-bot-scope-projects-item-site-leading").as_deref(),
        Some("project:site")
    );
    click(&shell, cx, "new-bot-scope-projects-item-site");
    assert_eq!(
        pictured(cx, "new-bot-scope-projects-chip-site-leading").as_deref(),
        Some("project:site")
    );
    assert!(shown(cx, "new-bot-scope-projects-chip-site"), "a chip");
    assert!(!shown(cx, "new-bot-scope-home"), "no line of a home");
    assert!(!shown(cx, "new-bot-home"), "no Home project field");
    // A click outside the menu closes it, and does no more.
    click(&shell, cx, "new-bot-dialog-title");
    // Any of them can be left out, while one stays.
    click(&shell, cx, "new-bot-scope-projects-chip-app-remove");
    until(&shell, cx, "app left out", |cx| {
        !shown(cx, "new-bot-scope-projects-chip-app")
    });
    named_ada(&shell, cx);
    click(&shell, cx, "new-bot-create");
    let bot = created(&user);
    assert_eq!(bot["scope"], json!(["site"]), "the chips alone: {bot:#}");
    assert!(bot.get("home").is_none(), "{bot:#}");
}

#[gpui_kit::test]
fn the_mode_is_radios_on_the_mode_of_new_sessions_sent_at_creation(cx: &mut TestAppContext) {
    let user = user();
    user.call("provider.set_new_session_mode", json!({"mode": "ask"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the mode of new sessions read", |cx| {
        shell.read_with(cx, |shell, _| {
            shell.providers().new_session_mode.as_deref() == Some("ask")
        })
    });
    open_new_bot(&shell, cx);
    assert_eq!(
        selected(cx, "new-bot-mode-ask"),
        Some(true),
        "as new sessions"
    );
    for mode in ["ask", "auto", "full"] {
        assert!(
            shown(cx, &format!("new-bot-mode-{mode}")),
            "{mode}, with its line"
        );
    }
    click(&shell, cx, "new-bot-mode-full");
    named_ada(&shell, cx);
    click(&shell, cx, "new-bot-create");
    assert_eq!(created(&user)["mode"], "full");
}

#[gpui_kit::test]
fn the_models_are_chosen_with_the_model_choice_and_say_what_the_default_is(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    until(&shell, cx, "the models known", |cx| {
        label(cx, "new-bot-bot-model-model").is_some_and(|said| said.contains("fake-small"))
    });
    // Left alone, the model that runs is said by its name, marked.
    for picker in ["new-bot-bot-model-model", "new-bot-sessions-model-model"] {
        assert_eq!(
            label(cx, picker).as_deref(),
            Some("Claude · fake-small · Low"),
            "{picker}"
        );
    }
    choose_model(&shell, cx, "new-bot-bot-model", "claude-fake-large");
    named_ada(&shell, cx);
    click(&shell, cx, "new-bot-create");
    let bot = created(&user);
    assert_eq!(bot["models"]["bot"], "fake-large", "{bot:#}");
    assert_eq!(bot["models"]["sessions"], Value::Null, "its default");
}

#[gpui_kit::test]
fn the_settings_change_the_bots_own_model(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", json!({"colour": "#4f8cf7"}));
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    until(&shell, cx, "the models known", |cx| {
        label(cx, "bot-settings-bot-model-model").is_some_and(|said| said.contains("fake-small"))
    });
    for picker in [
        "bot-settings-bot-model-model",
        "bot-settings-sessions-model-model",
        "bot-settings-helpers-model-model",
    ] {
        assert!(shown(cx, picker), "{picker}");
    }
    choose_model(&shell, cx, "bot-settings-bot-model", "claude-fake-large");
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "its model kept", |_| {
        user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["models"]["bot"] == "fake-large"
    });
}

#[gpui_kit::test]
fn the_settings_choose_the_bots_account_beside_its_model(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", json!({"colour": "#4f8cf7"}));
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    let picker = "bot-settings-bot-model-model";
    let word = "bot-settings-bot-model-account";
    until(&shell, cx, "the models known", |cx| {
        label(cx, picker).is_some_and(|said| said.contains("fake-small"))
    });
    click(&shell, cx, picker);
    assert!(!shown(cx, word), "one account: nothing is said of it");
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);

    for name in ["work", "spare"] {
        let folder = user.path(&format!("claude-{name}"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(".credentials.json"), "{}").unwrap();
        user.call(
            "provider.add_account",
            json!({"provider": "claude", "name": name, "folder": folder}),
        )
        .unwrap();
    }
    std::fs::remove_file(user.path("claude-spare/.credentials.json")).unwrap();
    let first = user.path("home/.claude");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::write(first.join(".credentials.json"), "{}").unwrap();
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(&id, window, cx)
    });
    settle(&shell, cx);
    none_overlaps(cx, &[picker, "bot-settings-sessions-model-model"]);
    click(&shell, cx, picker);
    until(&shell, cx, "the accounts", |cx| shown(cx, word));
    assert_eq!(label(cx, word).as_deref(), Some("First account"));
    click(&shell, cx, word);
    // One signed out says so, and is not taken.
    let spare = "bot-settings-bot-model-account-spare";
    assert_eq!(
        label(cx, &format!("{spare}-line")).as_deref(),
        Some("Not signed in")
    );
    click(&shell, cx, spare);
    assert!(shown(cx, spare), "still on the accounts");
    click(&shell, cx, "bot-settings-bot-model-account-work");
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert!(label(cx, picker).unwrap().ends_with(" · work"));
    assert_eq!(
        label(cx, "bot-settings-change").as_deref(),
        Some("It goes on there with its next turn, at once when something waits.")
    );
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "its account kept", |_| {
        user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["account"] == "work"
    });
}

#[gpui_kit::test]
fn a_new_bot_runs_on_the_account_chosen_with_its_model(cx: &mut TestAppContext) {
    let user = user();
    let first = user.path("home/.claude");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::write(first.join(".credentials.json"), "{}").unwrap();
    let folder = user.path("claude-work");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(".credentials.json"), "{}").unwrap();
    user.call(
        "provider.add_account",
        json!({"provider": "claude", "name": "work", "folder": folder}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    until(&shell, cx, "the models known", |cx| {
        label(cx, "new-bot-bot-model-model").is_some_and(|said| said.contains("fake-small"))
    });
    click(&shell, cx, "new-bot-bot-model-model");
    click(&shell, cx, "new-bot-bot-model-account");
    click(&shell, cx, "new-bot-bot-model-account-work");
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    named_ada(&shell, cx);
    click(&shell, cx, "new-bot-create");
    let id = created(&user)["id"].as_str().unwrap().to_owned();
    until(&shell, cx, "it is given its account", |_| {
        user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["account"] == "work"
    });
}

/// Each of `ids`, in the order the dialog draws them, starts under the bottom of the one before:
/// nothing overlaps.
fn none_overlaps(cx: &mut VisualTestContext, ids: &[&str]) {
    for pair in ids.windows(2) {
        let a = bounds(cx, pair[0]).unwrap_or_else(|| panic!("{} drawn", pair[0]));
        let b = bounds(cx, pair[1]).unwrap_or_else(|| panic!("{} drawn", pair[1]));
        assert!(
            f32::from(b.origin.y) >= f32::from(a.origin.y + a.size.height) - 0.5,
            "{} ({a:?}) overlaps {} ({b:?})",
            pair[1],
            pair[0]
        );
    }
}

#[gpui_kit::test]
fn nothing_in_the_settings_overlaps_the_routines_line_least_of_all(cx: &mut TestAppContext) {
    let user = user();
    let id = made(
        &user,
        "Ada",
        json!({"face": {"head": "eared", "colour": "blue"}}),
    );
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    none_overlaps(
        cx,
        &[
            "bot-settings-name-look-section-title",
            "bot-settings-name",
            "bot-settings-look",
            "bot-settings-role-section-title",
            "bot-settings-role",
            "bot-settings-scope-section-title",
            "bot-settings-scope-field",
            "bot-settings-mode-section-title",
            "bot-settings-mode",
            "bot-settings-models-section-title",
            "bot-settings-bot-model-model",
            "bot-settings-helpers-model-model",
            "bot-settings-tasks-section-title",
            "bot-settings-stale-days",
            "bot-settings-compaction-section-title",
            "bot-settings-ceiling",
            "bot-settings-others-section-title",
            "bot-settings-talks",
            "bot-settings-routines-section-title",
            "bot-settings-routines-none",
            "bot-settings-machine-section-title",
            "bot-settings-machine",
        ],
    );
    none_overlaps(
        cx,
        &[
            "bot-settings-look-kind-field-label",
            "bot-settings-look-kind",
            "bot-settings-face-field-label",
            "bot-settings-face",
        ],
    );
}

#[gpui_kit::test]
fn the_settings_body_scrolls_to_its_last_section_above_the_buttons(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", json!({"colour": "#4f8cf7"}));
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(1280.), px(800.)));
    open_settings(&shell, &id, cx);
    let save = bounds(cx, "bot-settings-save").expect("the buttons");
    let body = bounds(cx, "bot-settings-name-look-section-block").unwrap();
    for _ in 0..12 {
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: body.center(),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-400.))),
            ..Default::default()
        });
        step(&shell, cx);
    }
    settle(&shell, cx);
    let last = bounds(cx, "bot-settings-machine-section-block").unwrap();
    assert!(
        last.origin.y + last.size.height <= save.origin.y,
        "the last section ({last:?}) in sight above the buttons ({save:?})"
    );
    assert_eq!(
        bounds(cx, "bot-settings-save"),
        Some(save),
        "the buttons stay"
    );
}

#[gpui_kit::test]
fn the_days_before_a_task_counts_as_not_moving_are_a_short_list(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", json!({"colour": "#4f8cf7"}));
    user.call("bot.set", json!({"bot": id, "stale_days": 10}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    assert_eq!(
        label(cx, "bot-settings-stale-days").as_deref(),
        Some("10 days"),
        "a value kept that is not in the list, as itself"
    );
    click(&shell, cx, "bot-settings-stale-days");
    let offered: Vec<u32> = (1..=30)
        .filter(|days| shown(cx, &format!("bot-settings-stale-days-{days}")))
        .collect();
    assert_eq!(offered, [1, 2, 3, 5, 7, 10, 14, 30]);
    click(&shell, cx, "bot-settings-stale-days-7");
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "seven days kept", |_| {
        user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["stale_days"] == 7
    });
}

#[gpui_kit::test]
fn the_bots_ceiling_is_chosen_in_its_settings(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", json!({"colour": "#4f8cf7"}));
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    assert_eq!(
        label(cx, "bot-settings-ceiling-field-label").as_deref(),
        Some("Compacts past")
    );
    assert_eq!(
        label(cx, "bot-settings-ceiling").as_deref(),
        Some("120,000 tokens"),
        "its default"
    );
    click(&shell, cx, "bot-settings-ceiling");
    let offered: Vec<u64> = [20_000, 60_000, 80_000, 120_000, 150_000, 200_000, 400_000]
        .into_iter()
        .filter(|tokens| shown(cx, &format!("bot-settings-ceiling-{tokens}")))
        .collect();
    assert_eq!(offered, [20_000, 60_000, 80_000, 120_000, 200_000, 400_000]);
    click(&shell, cx, "bot-settings-ceiling-200000");
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "the ceiling kept", |_| {
        user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["ceiling"] == 200_000
    });
}

#[gpui_kit::test]
fn a_bot_is_set_apart_from_the_others_in_its_settings(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", json!({"colour": "#4f8cf7"}));
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    assert_eq!(
        label(cx, "bot-settings-talks").as_deref(),
        Some("Talks with your other bots")
    );
    click(&shell, cx, "bot-settings-talks");
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "set apart", |_| {
        user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["apart"] == true
    });
    settle(&shell, cx);

    // Read again when they open, and undone the same way.
    open_settings(&shell, &id, cx);
    click(&shell, cx, "bot-settings-talks");
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "among the others again", |_| {
        user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["apart"] == false
    });
}

#[gpui_kit::test]
fn a_ceiling_set_elsewhere_is_shown_as_itself(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", json!({"colour": "#4f8cf7"}));
    user.call("bot.set", json!({"bot": id, "ceiling": 150_000}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    assert_eq!(
        label(cx, "bot-settings-ceiling").as_deref(),
        Some("150,000 tokens")
    );
}

/// Focuses the field `search` of a picker of chips: the caret coming to it opens its menu.
fn open_picker(
    shell: &Entity<Shell>,
    search: &Entity<gpui_kit::base::input::InputState>,
    cx: &mut VisualTestContext,
) {
    let search = search.clone();
    cx.update(|window, cx| window.blur(cx));
    settle(shell, cx);
    cx.update(|window, cx| {
        let focus = gpui_kit::Focusable::focus_handle(search.read(cx), cx);
        window.focus(&focus, cx);
    });
    settle(shell, cx);
}

#[gpui_kit::test]
fn the_efforts_chosen_with_the_models_are_sent(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    click(&shell, cx, "new-bot-bot-model-model");
    until(&shell, cx, "the efforts known", |cx| {
        shown(cx, "new-bot-bot-model-effort")
    });
    click(&shell, cx, "new-bot-bot-model-effort-high");
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    named_ada(&shell, cx);
    click(&shell, cx, "new-bot-create");
    let bot = created(&user);
    assert_eq!(bot["models"]["bot_effort"], "high", "{bot:#}");
}

#[gpui_kit::test]
fn the_icons_are_a_row_of_tiles_and_a_click_picks_one(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    click(&shell, cx, "new-bot-look-kind-icon");
    let first = bounds(cx, "new-bot-icon-terminal").expect("a tile");
    let second = bounds(cx, "new-bot-icon-service").expect("another");
    assert_eq!(first.origin.y, second.origin.y, "in one row");
    click(&shell, cx, "new-bot-icon-bell");
    assert_eq!(selected(cx, "new-bot-icon-bell"), Some(true), "ringed");
    named_ada(&shell, cx);
    click(&shell, cx, "new-bot-create");
    assert_eq!(created(&user)["look"]["icon"]["name"], "bell");
}

#[gpui_kit::test]
fn the_name_is_as_wide_as_the_role(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    let name = bounds(cx, "new-bot-name").unwrap();
    let role = bounds(cx, "new-bot-role").unwrap();
    assert_eq!(name.size.width, role.size.width);
}

#[gpui_kit::test]
fn a_section_holds_its_title_sentence_and_first_field_close(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    let between = |cx: &mut VisualTestContext, a: &str, b: &str| gap(cx, a, b);
    assert!(
        between(
            cx,
            "new-bot-name-look-section-title",
            "new-bot-name-look-section-sentence"
        ) <= 4.5,
        "the sentence right under the title"
    );
    let first = between(
        cx,
        "new-bot-name-look-section-sentence",
        "new-bot-name-field-label",
    );
    assert!(
        (first - 12.).abs() < 0.5,
        "the first field 12 px under: {first}"
    );
}

#[gpui_kit::test]
fn the_mode_is_the_kits_rows_of_a_choice(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    for mode in ["ask", "auto", "full"] {
        assert!(
            label(cx, &format!("new-bot-mode-{mode}-line")).is_some(),
            "{mode} says what it means"
        );
    }
    click(&shell, cx, "new-bot-mode-ask");
    assert_eq!(selected(cx, "new-bot-mode-ask"), Some(true));
    assert_eq!(selected(cx, "new-bot-mode-auto"), Some(false));
}

/// New sessions set to `provider`.
fn new_sessions_on(user: &User, provider: &str) {
    user.call("provider.set_new_session", json!({"provider": provider}))
        .unwrap();
}

#[gpui_kit::test]
fn the_settings_offer_every_provider_and_show_the_bots_own_while_new_sessions_are_on_another(
    cx: &mut TestAppContext,
) {
    let user = user();
    new_sessions_on(&user, "claude");
    let id = made(&user, "Ada", json!({"colour": "#4f8cf7"}));
    new_sessions_on(&user, "opencode");
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    let pickers = ["bot", "sessions", "helpers"].map(|of| format!("bot-settings-{of}-model-model"));
    for picker in &pickers {
        until(&shell, cx, "its own provider's model", |cx| {
            label(cx, picker).as_deref() == Some("Claude · fake-small · Low")
        });
    }
    for picker in &pickers {
        let id = picker.strip_suffix("-model").unwrap();
        choose_model(&shell, cx, id, "claude-fake-large");
        choose_model(&shell, cx, id, "claude-fake-small");
        choose_model(&shell, cx, id, "opencode-open-large");
        let said = label(cx, picker).unwrap();
        assert!(said.starts_with("OpenCode · open-large"), "{said}");
    }
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "its providers kept", |_| {
        let bot = user.call("bot.show", json!({"bot": id})).unwrap();
        let models = &bot["bot"]["models"];
        ["bot", "sessions", "helpers"]
            .iter()
            .all(|of| models[*of] == "open-large" && models[format!("{of}_provider")] == "opencode")
    });
}

/// The models `bot.show` says of the bot `id` for its sessions: each with what it is for.
fn sessions_models(user: &User, id: &str) -> Vec<(String, String)> {
    let bot = user.call("bot.show", json!({"bot": id})).unwrap();
    let lines = bot["bot"]["models"]["sessions_models"].as_array().unwrap();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    lines
        .iter()
        .map(|line| (text(&line["model"]), text(&line["for"])))
        .collect()
}

/// Saves the settings, once the dialog closed on its answer: opened again, it is another opening.
#[track_caller]
fn saved(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    click(shell, cx, "bot-settings-save");
    until(shell, cx, "the settings closed", |cx| {
        let refused = label(cx, "bot-settings-error").filter(|_| shown(cx, "bot-settings-error"));
        assert_eq!(refused, None, "the settings refused");
        !shell.read_with(cx, |shell, cx| {
            shell.bot_settings_dialog().read(cx).is_open()
        })
    });
    // The toast that says it leaves, once the pointer is not over it: it comes over the buttons of a
    // dialog as tall as the window.
    cx.simulate_mouse_move(gpui_kit::point(px(1.), px(1.)), None, Default::default());
    settle(shell, cx);
    cx.executor().advance_clock(Duration::from_secs(5));
    settle(shell, cx);
}

#[gpui_kit::test]
fn a_model_is_added_its_words_changed_moved_first_and_removed(cx: &mut TestAppContext) {
    let user = user();
    new_sessions_on(&user, "claude");
    let id = made(&user, "Ada", json!({"colour": "#4f8cf7"}));
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    let row = "bot-settings-sessions-model";
    let rule = format!("{row}-rule");
    until(&shell, cx, "the models known", |cx| {
        label(cx, &format!("{row}-model")).is_some_and(|said| said.contains("fake-small"))
    });
    settle(&shell, cx);
    assert_eq!(
        label(cx, &rule).as_deref(),
        Some("Any model. It takes the one it wants, and does not ask.")
    );
    assert!(!shown(cx, &format!("{row}-for")), "none is chosen");

    // Added, it unfolds: the one that applied is the first, and what its provider says is written.
    let add = ElementId::Name(format!("{row}-add").into());
    let second = format!("{row}-1");
    cx.update(|window, cx| window.click(add, cx));
    let mut heights = Vec::new();
    for _ in 0..40 {
        step(&shell, cx);
        let item = bounds(cx, &format!("{second}-item"));
        heights.push(item.map_or(0., |item| f32::from(item.size.height)));
    }
    let full = *heights.last().unwrap();
    assert!(
        heights.iter().any(|h| *h > 0.5 && *h < full - 0.5),
        "{heights:?}"
    );
    let said = label(cx, &format!("{second}-model")).unwrap();
    assert!(said.starts_with("Claude · fake-large"), "{said}");
    assert_eq!(
        label(cx, &rule).as_deref(),
        Some("It picks among these by the task, and asks you for any other.")
    );
    // Its words are the user's to change.
    click(&shell, cx, &format!("{row}-for"));
    cx.simulate_input("small tasks");
    settle(&shell, cx);
    saved(&shell, cx);
    let line = |model: &str, words: &str| (model.to_owned(), words.to_owned());
    let small = line("fake-small", "small tasks");
    let large = line("fake-large", "For the hard work");
    until(&shell, cx, "the list kept", |_| {
        sessions_models(&user, &id) == [small.clone(), large.clone()]
    });

    // The second is the usual one.
    open_settings(&shell, &id, cx);
    click(&shell, cx, &format!("{second}-first"));
    let top = |cx: &mut VisualTestContext, id: &str| f32::from(bounds(cx, id).unwrap().origin.y);
    let (first, then) = (format!("{second}-model"), format!("{row}-model"));
    assert!(top(cx, &first) < top(cx, &then));
    saved(&shell, cx);
    until(&shell, cx, "moved first", |_| {
        sessions_models(&user, &id) == [large.clone(), small.clone()]
    });

    // Removed: one, then none.
    open_settings(&shell, &id, cx);
    click(&shell, cx, &format!("{second}-remove"));
    assert!(!shown(cx, &format!("{second}-model")), "folded away");
    assert_eq!(
        label(cx, &rule).as_deref(),
        Some("It uses this one, and asks you for any other.")
    );
    click(&shell, cx, &format!("{row}-remove"));
    saved(&shell, cx);
    until(&shell, cx, "none left", |_| {
        sessions_models(&user, &id).is_empty()
    });
}

#[gpui_kit::test]
fn a_model_another_row_has_is_greyed_in_a_row_s_panel(cx: &mut TestAppContext) {
    let user = user();
    new_sessions_on(&user, "claude");
    let id = made(&user, "Ada", json!({"colour": "#4f8cf7"}));
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    let row = "bot-settings-sessions-model";
    let second = format!("{row}-1");
    until(&shell, cx, "the models known", |cx| {
        label(cx, &format!("{row}-model")).is_some_and(|said| said.contains("fake-small"))
    });
    click(&shell, cx, &format!("{row}-add"));

    click(&shell, cx, &format!("{second}-model"));
    let (small, large) = (
        format!("{second}-model-claude-fake-small"),
        format!("{second}-model-claude-fake-large"),
    );
    until(&shell, cx, "the models", |cx| shown(cx, &small));
    assert_eq!(
        label(cx, &format!("{small}-taken")).as_deref(),
        Some("In the list")
    );
    assert!(!shown(cx, &format!("{large}-taken")), "its own");
    click(&shell, cx, &small);
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    let said = label(cx, &format!("{second}-model")).unwrap();
    assert!(said.starts_with("Claude · fake-large"), "{said}");

    // Gone from the other row, it can be chosen.
    click(&shell, cx, &format!("{row}-remove"));
    choose_model(&shell, cx, &second, "claude-fake-small");
    let said = label(cx, &format!("{second}-model")).unwrap();
    assert!(said.starts_with("Claude · fake-small"), "{said}");
}

#[gpui_kit::test]
fn the_helpers_follow_the_sessions_have_their_own_models_or_any(cx: &mut TestAppContext) {
    let user = user();
    new_sessions_on(&user, "claude");
    let id = made(&user, "Ada", json!({"colour": "#4f8cf7"}));
    let (shell, cx) = window(&user, cx);
    let kept = || {
        let bot = user.call("bot.show", json!({"bot": id})).unwrap();
        let models = &bot["bot"]["models"];
        let own = models["helpers_models"].as_array().unwrap().len();
        (models["helpers_as_sessions"] == true, own)
    };
    let choice = |name: &str| format!("bot-settings-helpers-models-{name}");
    let picker = "bot-settings-helpers-model-model";
    for (name, state) in [
        ("as-sessions", (true, 0)),
        ("own", (false, 1)),
        ("any", (false, 0)),
    ] {
        open_settings(&shell, &id, cx);
        until(&shell, cx, "the models known", |cx| {
            let model = "bot-settings-sessions-model-model";
            label(cx, model).is_some_and(|said| said.contains("fake-small"))
        });
        click(&shell, cx, &choice(name));
        assert_eq!(selected(cx, &choice(name)), Some(true), "{name}");
        assert_eq!(shown(cx, picker), name != "as-sessions", "{name}");
        saved(&shell, cx);
        until(&shell, cx, name, |_| kept() == state);
    }
}

#[gpui_kit::test]
fn a_new_bot_is_made_on_the_provider_chosen_with_its_model(cx: &mut TestAppContext) {
    let user = user();
    new_sessions_on(&user, "claude");
    let (shell, cx) = window(&user, cx);
    open_new_bot(&shell, cx);
    until(&shell, cx, "the models known", |cx| {
        label(cx, "new-bot-bot-model-model").is_some_and(|said| said.contains("fake-small"))
    });
    choose_model(&shell, cx, "new-bot-bot-model", "opencode-open-large");
    // Its sessions, left alone, follow it.
    let said = label(cx, "new-bot-sessions-model-model").unwrap();
    assert!(said.starts_with("OpenCode · open-small"), "{said}");
    named_ada(&shell, cx);
    click(&shell, cx, "new-bot-create");
    let models = created(&user)["models"].clone();
    assert_eq!(models["bot_provider"], "opencode", "{models:#}");
    assert_eq!(models["bot"], "open-large", "{models:#}");
    assert_eq!(models["sessions_provider"], Value::Null, "{models:#}");
}

#[gpui_kit::test]
fn what_a_change_of_model_does_is_said_under_the_choice_while_it_differs(cx: &mut TestAppContext) {
    let user = user();
    new_sessions_on(&user, "claude");
    let id = made(&user, "Ada", json!({"colour": "#4f8cf7"}));
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    let picker = "bot-settings-bot-model-model";
    until(&shell, cx, "the models known", |cx| {
        label(cx, picker).is_some_and(|said| said.contains("fake-small"))
    });
    let line = "bot-settings-change";
    let block = "bot-settings-change-block";
    assert!(!shown(cx, line), "nothing changes");

    // It unfolds, and folds away, a part of its height at a time.
    let height = |cx: &mut VisualTestContext| {
        bounds(cx, block).map_or(0., |block| f32::from(block.size.height))
    };
    let choose = |cx: &mut VisualTestContext, model: &str| {
        click(&shell, cx, picker);
        let provider = model.split('-').next().unwrap();
        let side = format!("bot-settings-bot-model-provider-{provider}");
        click(&shell, cx, &side);
        let option = format!("{picker}-{model}");
        until(&shell, cx, &option, |cx| shown(cx, &option));
        cx.update(|window, cx| window.click(ElementId::Name(option.into()), cx));
        cx.simulate_keystrokes("escape");
        let mut heights = Vec::new();
        for _ in 0..60 {
            step(&shell, cx);
            heights.push(height(cx));
        }
        heights
    };
    let opened = choose(cx, "claude-fake-large");
    let full = *opened.last().unwrap();
    assert!(full > 1., "{opened:?}");
    assert!(
        opened.iter().any(|h| *h > 0.5 && *h < full - 0.5),
        "it unfolds: {opened:?}"
    );
    assert_eq!(
        label(cx, line).as_deref(),
        Some("Taken with its next turn. Its conversation goes on.")
    );
    choose(cx, "opencode-open-small");
    assert_eq!(
        label(cx, line).as_deref(),
        Some(
            "It moves to OpenCode with its next turn: same memory and tasks, starting from a \
             summary of the conversation."
        )
    );
    let closed = choose(cx, "claude-fake-small");
    assert!(!shown(cx, line), "what it runs on: {closed:?}");
    assert!(
        closed
            .windows(2)
            .any(|pair| pair[1] > 0.5 && pair[1] < pair[0]),
        "it folds away: {closed:?}"
    );
}

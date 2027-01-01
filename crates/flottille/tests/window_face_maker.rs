//! The maker of a bot's face (#2458, #2696, `docs/bots.md`, "Choosing a face"), in New bot and in a bot's
//! settings: eight families, one shown at a time, each tile the whole bot with one piece changed; the
//! hat a role suggests first; "Keep"; "Surprise me", unlike the bots of every machine. On GPUI's test platform in front of a
//! real daemon, or two with their hub, each with its own temporary HOME and XDG folders. No window
//! opens on a screen.

use crate::common;
use crate::remote::{Machine, NoKeyring, eventually, pc_and_server_on};

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use common::User;
use flottille_link::{DeviceKey, Request};
use flottille_window::Shell;
use flottille_window::bots::Looks as _;
use flottille_window::device::Device;
use flottille_window::face::seen::{families_drawn, picture, pictures_drawn, seen};
use flottille_window::face::{
    Beard, Eyes, Glasses, Hair, HairColour, Mark, Outfit, Part, Spacing, Style, Temper, Top,
};
use flottille_window::face_words::{nothing_left, piece};
use flottille_window::link::{Connect, Sign};
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, Bounds, ElementId, Entity, Pixels, TestAppContext, VisualTestContext, px, size,
};
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_providers().with_env("FLOTTILLE_TEST_LIST_MODELS", "1");
    user.provider_script(
        "claude",
        json!({"models": ["fake-small", "fake-large"], "efforts": ["low", "high"]}),
    );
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
    // Under the root the real window has, which moves the focus on Tab.
    let mut built = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(|cx| Shell::new_polled(connect, window, cx));
        built = Some(shell.clone());
        gpui_kit::base::Root::new(shell, window, cx)
    });
    let shell = built.unwrap();
    cx.simulate_resize(size(px(1280.), px(2400.)));
    (shell, cx)
}

/// A user whose daemon does not run yet: a [`Machine`] turns remote on first.
fn fresh() -> User {
    let user = User::with_fake_providers();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// How this test's window signs, as the device of `machine`.
fn signing(machine: &Machine) -> Sign {
    let folder = machine.folder();
    Arc::new(move |target, request| {
        let key = DeviceKey::load(&NoKeyring, &folder)
            .map_err(|error| std::io::Error::other(error.to_string()))?
            .ok_or_else(|| std::io::Error::other("no device key"))?;
        let signed = Request::sign(
            &key,
            &request.id,
            target,
            &request.method,
            &request.params,
            SystemTime::now(),
        )
        .map_err(|error| std::io::Error::other(error.to_string()))?;
        serde_json::to_value(signed).map_err(std::io::Error::other)
    })
}

/// The window of `machine`, which signs as its device.
fn window_of<'a>(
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
    shell.update(cx, |shell, _| shell.sign_with(signing(machine)));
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
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Ada");
    settle(shell, cx);
}

/// A face with nothing worn, nothing of it kept: New bot draws one by chance.
const PLAIN: Style = Style {
    eyes: Eyes::Round,
    top: Top::None,
    mark: Mark::None,
    spacing: Spacing::Normal,
    lashes: false,
    brows: false,
    hair: Hair::None,
    hair_colour: HairColour::Brown,
    glasses: Glasses::None,
    beard: Beard::None,
    outfit: Outfit::None,
    temper: Some(Temper::Calm),
};

/// New bot, what makes its face unfolded, on a plain one.
fn open_on_a_face(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    open_new_bot(shell, cx);
    let dialog = shell.read_with(cx, |shell, _| shell.new_bot_dialog().clone());
    dialog.update(cx, |dialog, cx| {
        dialog.look().style = PLAIN;
        cx.notify();
    });
    change_its_face(shell, cx, "new-bot");
}

fn change_its_face(shell: &Entity<Shell>, cx: &mut VisualTestContext, scope: &str) {
    click(shell, cx, &format!("{scope}-face-change"));
}

/// The family the part `part` is chosen in, by its key.
fn family_of(part: &str) -> &str {
    match part {
        "spacing" | "lashes" | "brows" => "eyes",
        "hair_colour" => "hair",
        "glasses" | "beard" => "mark",
        family => family,
    }
}

/// The family `family` shown in the form `scope`.
fn show(shell: &Entity<Shell>, cx: &mut VisualTestContext, scope: &str, family: &str) {
    if !shown(cx, &format!("{scope}-face-{family}-grid")) {
        let family = if family == "mark" { "on-face" } else { family };
        click(shell, cx, &format!("{scope}-face-family-{family}"));
    }
}

/// The option `<part>-<piece>` in the form `scope`, clicked in its family.
fn choose(shell: &Entity<Shell>, cx: &mut VisualTestContext, scope: &str, option: &str) {
    let part = option.split('-').next().unwrap();
    show(shell, cx, scope, family_of(part));
    click(shell, cx, &format!("{scope}-face-{option}"));
}

fn face(bot: &Value) -> Value {
    bot["look"]["face"].clone()
}

const CHOSEN: [&str; 11] = [
    "head-egg",
    "colour-orange",
    "eyes-half",
    "top-cook",
    "mark-whiskers",
    "temper-shy",
    "spacing-wide",
    "hair-curls",
    "hair_colour-red",
    "glasses-round",
    "outfit-apron",
];

fn chosen_face() -> Value {
    json!({"head": "egg", "colour": "orange", "eyes": "half", "top": "cook", "mark": "whiskers",
        "temper": "shy", "mouth": true, "spacing": "wide", "hair": "curls", "hair_colour": "red",
        "glasses": "round", "outfit": "apron"})
}

fn make_ada(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for option in CHOSEN {
        choose(shell, cx, "new-bot", option);
        assert_eq!(
            selected(cx, &format!("new-bot-face-{option}")),
            Some(true),
            "{option} ringed"
        );
    }
    named_ada(shell, cx);
    click(shell, cx, "new-bot-create");
}

#[gpui_kit::test]
fn a_bot_is_made_with_the_face_chosen(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_on_a_face(&shell, cx);
    let plain = seen("new-bot-face-preview-outlines").expect("the large face");
    make_ada(&shell, cx);
    assert!(
        seen("new-bot-face-preview-outlines").unwrap() > plain,
        "the large face wears what is chosen"
    );
    assert_eq!(face(&created(&user)), chosen_face());
}

#[gpui_kit::test]
fn a_bot_is_made_with_the_face_chosen_on_another_machine(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(fresh()), fresh());
    let (shell, cx) = window_of(&pc, cx);
    open_on_a_face(&shell, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell
            .new_bot_dialog()
            .update(cx, |dialog, cx| dialog.choose_machine("server", window, cx))
    });
    make_ada(&shell, cx);
    until(&shell, cx, "the bot made there", |_| {
        let bots = server.user.call("bot.list", json!({})).unwrap();
        bots["bots"][0]["name"] == "Ada"
    });
    assert_eq!(face(&created(&server.user)), chosen_face());
    eventually("the pc draws it whole", || {
        let bots = pc.user.call("bot.list", json!({})).unwrap();
        face(&bots["bots"][0]) == chosen_face()
    });
}

#[gpui_kit::test]
fn eight_families_each_tile_the_whole_bot_with_one_piece_changed(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_on_a_face(&shell, cx);
    for option in [
        "head-dome",
        "colour-teal",
        "eyes-half",
        "top-cook",
        "glasses-round",
        "outfit-apron",
    ] {
        choose(&shell, cx, "new-bot", option);
    }
    let whole = being(&shell, cx).style;
    let mut families = 0;
    for part in Part::ALL {
        let family = family_of(part.key());
        families += usize::from(family == part.key());
        show(&shell, cx, "new-bot", family);
        for (at, name) in part.pieces().into_iter().enumerate() {
            let id = format!("new-bot-face-{}-{name}", part.key());
            assert_eq!(label(cx, &id).as_deref(), Some(piece(part, name)), "{id}");
            // A colour is shown alone.
            if matches!(part, Part::Colour | Part::HairColour) {
                assert!(shown(cx, &id), "{id}");
                continue;
            }
            let (look, builds, _) =
                picture(format!("{id}-face")).unwrap_or_else(|| panic!("{id} drawn"));
            assert_eq!(part.given(look, at), look, "{id} has its piece");
            if part != Part::Head {
                assert_eq!(look.head.name(), "dome", "{id}");
            }
            let teal = Part::Colour.pieces().iter().position(|n| *n == "teal");
            assert_eq!(Part::Colour.chosen(&look), teal, "{id}");
            // All it wears is on it, but what would hide the piece.
            let over_eyes = family == "eyes";
            if part != Part::Top {
                let hat = [Top::Cook, Top::None][usize::from(part == Part::Hair)];
                assert_eq!(look.style.top, hat, "{id}");
            }
            if part != Part::Glasses {
                let glasses = [whole.glasses, Glasses::None][usize::from(over_eyes)];
                assert_eq!(look.style.glasses, glasses, "{id}");
            }
            if part != Part::Outfit {
                assert_eq!(look.style.outfit, Outfit::Apron, "{id}");
            }
            assert!(builds <= 6, "{id}: {builds}");
        }
    }
    assert_eq!(families, 8);
}

#[gpui_kit::test]
fn the_tempers_have_larger_tiles_with_their_names_gloomy_among_them(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_on_a_face(&shell, cx);
    let side = |cx: &mut VisualTestContext, id: &str| f32::from(bounds(cx, id).unwrap().size.width);
    let head = side(cx, "new-bot-face-head-egg");
    choose(&shell, cx, "new-bot", "temper-gloomy");
    assert!(side(cx, "new-bot-face-temper-gloomy") > head + 30.);
    assert_eq!(
        label(cx, "new-bot-face-temper-gloomy").as_deref(),
        Some("Gloomy")
    );
    named_ada(&shell, cx);
    click(&shell, cx, "new-bot-create");
    assert_eq!(face(&created(&user))["temper"], "gloomy");
}

fn write(shell: &Entity<Shell>, cx: &mut VisualTestContext, role: &str) {
    click(shell, cx, "new-bot-role");
    cx.update(|window, cx| window.press("ctrl-a", cx));
    cx.simulate_input(role);
    settle(shell, cx);
}

/// Whether the option `a` is drawn before `b`.
fn before(cx: &mut VisualTestContext, a: &str, b: &str) -> bool {
    let [a, b] = [a, b].map(|id| {
        bounds(cx, id)
            .unwrap_or_else(|| panic!("{id} drawn"))
            .origin
    });
    (a.y, a.x) < (b.y, b.x)
}

#[gpui_kit::test]
fn the_hat_of_the_role_comes_first_as_the_role_is_written(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_on_a_face(&shell, cx);
    show(&shell, cx, "new-bot", "top");
    let (none, cook) = ("new-bot-face-top-none", "new-bot-face-top-cook");
    assert!(before(cx, none, cook), "nothing suggested yet");
    write(&shell, cx, "Keeps the recipes");
    assert!(before(cx, cook, none), "the cook's hat first");
    assert!(
        bounds(cx, "new-bot-face-top-cook-hint").is_some(),
        "Suggested"
    );
    assert_eq!(selected(cx, none), Some(true), "it is not put on by itself");
    assert_eq!(
        label(cx, "new-bot-hat").as_deref(),
        Some("Chef's hat, for this work?"),
        "offered under its name too"
    );
    write(&shell, cx, "Watches over the household budget");
    let banker = "new-bot-face-top-banker";
    assert!(before(cx, banker, none) && before(cx, none, cook));
    assert!(bounds(cx, "new-bot-face-top-cook-hint").is_none());
    write(&shell, cx, "Answers");
    assert!(before(cx, none, banker), "in its own place again");
}

/// The face being chosen in New bot, as it is sent.
fn being(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> flottille_window::bots::LookChoice {
    let dialog = shell.read_with(cx, |shell, _| shell.new_bot_dialog().clone());
    dialog.update(cx, |dialog, _| dialog.look().clone())
}

#[gpui_kit::test]
fn surprise_me_keeps_what_is_locked_and_makes_no_twin_of_a_bot_of_another_machine(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(fresh()), fresh());
    made(&server.user, "Grace", json!({"face": chosen_face()}));
    let (shell, cx) = window_of(&pc, cx);
    until(&shell, cx, "the server's bot listed whole", |cx| {
        shell.read_with(cx, |shell, cx| {
            shell.bots_section().read(cx).bots().iter().any(|bot| {
                matches!(&bot.look, flottille_window::model::BotLook::Face { style, .. }
                    if style.top == Top::Cook)
            })
        })
    });
    open_on_a_face(&shell, cx);
    // All of it but its head and its temper is chosen, and locked: they are not enough to tell the
    // two apart.
    let told = |option: &&str| !option.starts_with("head") && !option.starts_with("temper");
    // What is chosen keeps its whole family.
    for option in CHOSEN.iter().filter(|option| told(option)) {
        choose(&shell, cx, "new-bot", option);
    }
    let was = being(&shell, cx);
    click(&shell, cx, "new-bot-face-surprise");
    assert_eq!(
        label(cx, "new-bot-face-nothing-left").as_deref(),
        Some(nothing_left())
    );
    assert!(shown(cx, "new-bot-face-nothing-left"));
    assert_eq!(being(&shell, cx).style, was.style);

    // Its colour let go: another face each time, with the rest as it was.
    show(&shell, cx, "new-bot", "colour");
    click(&shell, cx, "new-bot-face-colour-lock");
    assert!(!shown(cx, "new-bot-face-nothing-left"), "folded away");
    let mut seen = vec![was.clone()];
    for _ in 0..8 {
        click(&shell, cx, "new-bot-face-surprise");
        let now = being(&shell, cx);
        assert_eq!(
            (now.style.eyes, now.style.top, now.style.mark),
            (was.style.eyes, was.style.top, was.style.mark),
        );
        assert_ne!(now.colour, was.colour, "Grace's colour would make a twin");
        assert!(!seen.contains(&now), "never the same twice");
        seen.push(now);
    }
}

#[gpui_kit::test]
fn a_choice_made_by_hand_locks_itself(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Grace", json!({"face": chosen_face()}));
    let (shell, cx) = window(&user, cx);
    open_on_a_face(&shell, cx);
    // What "Keep" has on, in New bot and in the settings.
    let keeps = |cx: &mut VisualTestContext, scope: &str, family: &str| {
        let part = Part::of(family).unwrap();
        let (new, set) = shell.read_with(cx, |shell, _| {
            (
                shell.new_bot_dialog().clone(),
                shell.bot_settings_dialog().clone(),
            )
        });
        match scope {
            "new-bot" => new.update(cx, |dialog, _| dialog.look().locked.has(part)),
            _ => set.update(cx, |dialog, _| dialog.look().locked.has(part)),
        }
    };
    assert!(!keeps(cx, "new-bot", "eyes"), "nothing is kept at first");
    choose(&shell, cx, "new-bot", "eyes-sleepy");
    assert!(keeps(cx, "new-bot", "eyes"));
    assert!(!keeps(cx, "new-bot", "mark"));
    show(&shell, cx, "new-bot", "eyes");
    click(&shell, cx, "new-bot-face-eyes-lock");
    assert!(!keeps(cx, "new-bot", "eyes"), "let go");
    shell.update(cx, |shell, cx| {
        shell
            .new_bot_dialog()
            .update(cx, |dialog, cx| dialog.close(cx))
    });
    settle(&shell, cx);

    // In a bot's settings, the head and the colour it is known by start locked.
    open_settings(&shell, &id, cx);
    change_its_face(&shell, cx, "bot-settings");
    for family in Part::ALL.map(Part::key) {
        if family_of(family) == family {
            let known_by = ["head", "colour"].contains(&family);
            assert_eq!(keeps(cx, "bot-settings", family), known_by, "{family}");
        }
    }
    click(&shell, cx, "bot-settings-face-surprise");
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "another face saved", |_| {
        face(&created(&user)) != chosen_face()
    });
    let now = face(&created(&user));
    for kept in ["head", "colour", "mouth"] {
        assert_eq!(now[kept], chosen_face()[kept], "{now}");
    }
}

#[gpui_kit::test]
fn the_arrows_go_through_a_grid_as_through_a_group_of_choices(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_on_a_face(&shell, cx);
    choose(&shell, cx, "new-bot", "temper-calm");
    let press = |cx: &mut VisualTestContext, key: &str| {
        cx.update(|window, cx| window.press(key, cx));
        settle(&shell, cx);
        being(&shell, cx).style.temper.unwrap()
    };
    choose(&shell, cx, "new-bot", "temper-lively");
    assert_eq!(press(cx, "right"), Temper::Dreamy);
    assert_eq!(press(cx, "left"), Temper::Lively);
    assert_eq!(press(cx, "end"), Temper::Gloomy);
    assert_eq!(press(cx, "right"), Temper::Calm, "round");
    // The next stop is another control: the grid is one.
    cx.update(|window, cx| window.press("tab", cx));
    settle(&shell, cx);
    assert_eq!(press(cx, "right"), Temper::Calm);
}

#[gpui_kit::test]
fn a_temper_under_the_pointer_shows_its_habits(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_on_a_face(&shell, cx);
    show(&shell, cx, "new-bot", "temper");
    let grumpy = "new-bot-face-temper-grumpy";
    assert!(
        bounds(cx, &format!("{grumpy}-live")).is_none(),
        "a picture at rest"
    );
    let at = bounds(cx, grumpy).unwrap().center();
    cx.simulate_mouse_move(at, None, gpui_kit::Modifiers::default());
    // Counted from its first drawing: its first act is drawn by chance, and one that glances then
    // holds has done most of its moves by the time the face is wholly there.
    until(&shell, cx, "it lives", |_| {
        seen(format!("{grumpy}-live-builds")).is_some()
    });
    let builds = seen(format!("{grumpy}-live-builds")).unwrap();
    settle(&shell, cx);
    assert!(bounds(cx, &format!("{grumpy}-live")).is_some(), "it lives");
    assert_eq!(
        label(cx, "new-bot-face-temper-said").as_deref(),
        Some("Grumpy")
    );
    settle(&shell, cx);
    settle(&shell, cx);
    assert!(
        seen(format!("{grumpy}-live-builds")).unwrap() > builds + 5.0,
        "it acts at once"
    );
}

#[gpui_kit::test]
fn the_grids_cost_no_frame_at_rest_and_nothing_once_closed(cx: &mut TestAppContext) {
    let user = user();
    for (name, colour) in [
        ("Ada", "teal"),
        ("Bea", "red"),
        ("Cy", "blue"),
        ("Di", "grey"),
    ] {
        made(
            &user,
            name,
            json!({"face": {"head": "dome", "colour": colour, "temper": "calm"}}),
        );
    }
    let (shell, cx) = window(&user, cx);
    open_on_a_face(&shell, cx);
    // The caret of the name draws frames of its own.
    cx.update(|window, cx| window.blur(cx));
    let drawn = |_: &mut VisualTestContext| (pictures_drawn(), families_drawn());
    // What the daemon answers late has come: nothing was drawn again for two seconds of the window's
    // clock, and one of real time.
    let (mut open, mut quiet, mut since) = (drawn(cx), 0, Instant::now());
    let began = Instant::now();
    while quiet < 125 || since.elapsed() < Duration::from_secs(1) {
        assert!(began.elapsed() < Duration::from_secs(30), "never quiet");
        step(&shell, cx);
        std::thread::sleep(Duration::from_millis(2));
        quiet += 1;
        if drawn(cx) != open {
            (open, quiet, since) = (drawn(cx), 0, Instant::now());
        }
    }
    assert!(open.0 > 0 && open.1 > 0);
    let builds = |cx: &mut VisualTestContext| -> f32 {
        let rows = shell.read_with(cx, |shell, cx| {
            let bots = shell.bots_section().read(cx).bots();
            bots.iter()
                .map(|bot| format!("bot-row-face-{}-builds", bot.id))
                .collect::<Vec<_>>()
        });
        rows.into_iter()
            .chain(["new-bot-face-preview-builds".to_owned()])
            .filter_map(seen)
            .sum()
    };
    let first = builds(cx);
    cx.update(|window, _| window.reset_layout_stats());
    // Each face moves when its chance says: ten seconds of them, more while few did.
    for frame in 0..2500 {
        if frame >= 625 && builds(cx) - first > 10. {
            break;
        }
        step(&shell, cx);
    }
    let frames = cx.update(|window, _| window.layout_stats().frames) as f32;
    let moved = builds(cx) - first;
    assert!(moved > 10., "the faces live: {moved}");
    assert!(
        frames * 2. <= moved * 3.,
        "{frames} frames for {moved} moves of the faces"
    );
    // Not for a face that moves: once in about a hundred frames GPUI Fast draws what scrolls anew,
    // the dialog's body here.
    // One family alone is there, of one grid.
    let whole = (drawn(cx).1 - open.1) as usize;
    assert!(
        whole <= 3,
        "the grids drawn {whole} times in {frames} frames"
    );

    shell.update(cx, |shell, cx| {
        shell
            .new_bot_dialog()
            .update(cx, |dialog, cx| dialog.close(cx))
    });
    settle(&shell, cx);
    settle(&shell, cx);
    let closed = drawn(cx);
    let preview = seen("new-bot-face-preview-builds");
    shell.update(cx, |shell, cx| {
        shell.new_bot_dialog().update(cx, |_, cx| cx.notify())
    });
    settle(&shell, cx);
    assert_eq!(drawn(cx), closed, "nothing of the grids once closed");
    assert_eq!(
        seen("new-bot-face-preview-builds"),
        preview,
        "nor the large face"
    );
}

#[gpui_kit::test]
fn the_name_chosen_stands_on_its_title_s_line_and_every_grid_has_the_same_gaps(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_on_a_face(&shell, cx);
    let mut gaps = Vec::new();
    for family in Part::ALL {
        let id = |part: &str| format!("new-bot-face-{}-{part}", family.key());
        show(&shell, cx, "new-bot", family_of(family.key()));
        // The main grid of a family is named by the choice over it.
        if family_of(family.key()) != family.key() {
            let title = bounds(cx, &id("family-label")).expect("its title");
            let name = bounds(cx, &id("said")).expect("the name of what is chosen");
            assert!(
                (f32::from(title.bottom()) - f32::from(name.bottom())).abs() < 0.5,
                "{}: {title:?} and {name:?}",
                family.key()
            );
        }
        if family == Part::Temper {
            continue;
        }
        let mut tops: Vec<f32> = Vec::new();
        for option in family.pieces() {
            let top = f32::from(bounds(cx, &id(option)).expect("an option").top());
            if tops.last() != Some(&top) {
                tops.push(top);
            }
        }
        gaps.extend(tops.windows(2).map(|rows| rows[1] - rows[0]));
    }
    assert!(gaps.len() > 1, "{gaps:?}");
    assert!(
        gaps.iter().all(|gap| (gap - gaps[0]).abs() < 0.5),
        "{gaps:?}"
    );
}

#[gpui_kit::test]
fn the_grids_stay_inside_a_small_window_and_a_tall_one(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_on_a_face(&shell, cx);
    for family in Part::ALL {
        cx.simulate_resize(size(px(1280.), px(2400.)));
        settle(&shell, cx);
        show(&shell, cx, "new-bot", family_of(family.key()));
        for (width, height) in [(480., 900.), (800., 600.), (1280., 2400.)] {
            cx.simulate_resize(size(px(width), px(height)));
            settle(&shell, cx);
            let dialog = bounds(cx, "new-bot-dialog").expect("the dialog");
            for name in family.pieces() {
                let id = format!("new-bot-face-{}-{name}", family.key());
                let b = bounds(cx, &id).unwrap_or_else(|| panic!("{id} at {width}"));
                assert!(
                    b.left() >= dialog.left() && b.right() <= dialog.right(),
                    "{id} in {width} px: {b:?} in {dialog:?}"
                );
            }
        }
    }
}

#[gpui_kit::test]
fn a_bot_that_is_a_face_again_wears_what_it_wore(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Grace", json!({"face": chosen_face()}));
    user.call("bot.set", json!({"bot": id, "look": {"colour": "#4f8cf7"}}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    change_its_face(&shell, cx, "bot-settings");
    click(&shell, cx, "bot-settings-look-kind-face");
    show(&shell, cx, "bot-settings", "top");
    assert_eq!(selected(cx, "bot-settings-face-top-cook"), Some(true));
    show(&shell, cx, "bot-settings", "temper");
    assert_eq!(selected(cx, "bot-settings-face-temper-shy"), Some(true));
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "a face again", |_| {
        let face = face(&created(&user));
        face["top"] == "cook" && face["temper"] == "shy" && face["eyes"] == "half"
    });
}

#[gpui_kit::test]
fn a_machine_that_keeps_a_part_of_the_face_only_is_said(cx: &mut TestAppContext) {
    let before = fresh().with_env("FLOTTILLE_TEST_PLAIN_FACES", "1");
    let (_hub, pc, server) = pc_and_server_on(Machine::of(fresh()), before);
    let (shell, cx) = window_of(&pc, cx);
    open_on_a_face(&shell, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell
            .new_bot_dialog()
            .update(cx, |dialog, cx| dialog.choose_machine("server", window, cx))
    });
    make_ada(&shell, cx);
    let said = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            shell.toasts().read(cx).toasts().any(|toast| {
                toast.second_line() == Some("Update Flottille on server to keep the rest of it.")
            })
        })
    };
    until(&shell, cx, "what was not kept, said", said);
    assert_eq!(
        face(&created(&server.user)),
        json!({"head": "egg", "colour": "orange", "mouth": true})
    );
}

#[gpui_kit::test]
fn a_face_looked_away_from_keeps_its_head(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Grace", json!({"face": chosen_face()}));
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    change_its_face(&shell, cx, "bot-settings");
    click(&shell, cx, "bot-settings-look-kind-icon");
    click(&shell, cx, "bot-settings-look-kind-face");
    assert_eq!(selected(cx, "bot-settings-face-head-egg"), Some(true));
}

#[gpui_kit::test]
fn a_hat_saved_takes_back_nothing_changed_elsewhere(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Grace", json!({"face": chosen_face()}));
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    user.call(
        "bot.set",
        json!({"bot": id, "look": {"face": {"head": "dome", "colour": "red"}}}),
    )
    .unwrap();
    change_its_face(&shell, cx, "bot-settings");
    choose(&shell, cx, "bot-settings", "top-cat");
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "the hat saved", |_| {
        face(&created(&user))["top"] == "cat"
    });
    let now = face(&created(&user));
    assert_eq!(
        (&now["head"], &now["colour"]),
        (&json!("dome"), &json!("red"))
    );
    assert!(
        now["mouth"].is_null(),
        "its mouth, taken off elsewhere: {now}"
    );
}

#[gpui_kit::test]
fn the_option_the_arrows_choose_comes_in_sight(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_on_a_face(&shell, cx);
    show(&shell, cx, "new-bot", "top");
    for (width, height) in [(1280., 640.), (480., 560.)] {
        cx.simulate_resize(size(px(width), px(height)));
        settle(&shell, cx);
        for _ in 0..60 {
            if on_the_hats(cx) {
                break;
            }
            cx.update(|window, cx| window.press("tab", cx));
            settle(&shell, cx);
        }
        assert!(on_the_hats(cx), "the Tab key reaches the grid");
        for (key, option) in [("end", Top::Sprout), ("home", Top::None)] {
            cx.update(|window, cx| window.press(key, cx));
            settle(&shell, cx);
            let option = bounds(cx, &format!("new-bot-face-top-{}", option.name())).unwrap();
            let above = bounds(cx, "new-bot-dialog-title").unwrap().bottom();
            let below = bounds(cx, "new-bot-create").unwrap().top();
            assert!(
                option.top() >= above && option.bottom() <= below,
                "{key} in {width} by {height}: {option:?} between {above:?} and {below:?}"
            );
        }
    }
}

/// Whether the grid of what is on the head has the focus.
fn on_the_hats(cx: &mut VisualTestContext) -> bool {
    let grid = ElementId::Name("new-bot-face-top-grid".into());
    cx.update(|window, _| window.try_find(grid).and_then(|grid| grid.focused())) == Some(true)
}

#[gpui_kit::test]
fn a_colour_being_picked_draws_the_options_again_once_it_rests(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_on_a_face(&shell, cx);
    show(&shell, cx, "new-bot", "eyes");
    let builds = || picture("new-bot-face-eyes-half-face").unwrap().1;
    let first = builds();
    let dialog = shell.read_with(cx, |shell, _| shell.new_bot_dialog().clone());
    let mut shades = Vec::new();
    for at in 0..12 {
        let picked = gpui_kit::hsla(at as f32 / 12., 0.8, 0.6, 1.);
        dialog.update(cx, |dialog, cx| {
            dialog.act(flottille_window::face_maker::Act::Picked(picked), cx)
        });
        step(&shell, cx);
        step(&shell, cx);
        assert_eq!(builds(), first, "the options wait");
        shades.push(flottille_window::face::seen::colour(
            "new-bot-face-preview-head",
        ));
    }
    shades.dedup();
    assert!(shades.len() > 8, "the large face follows: {}", shades.len());
    settle(&shell, cx);
    assert_eq!(builds(), first + 1, "once it rests, once");
}

#[gpui_kit::test]
fn a_piece_taken_off_in_the_settings_is_gone(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Grace", json!({"face": chosen_face()}));
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    change_its_face(&shell, cx, "bot-settings");
    choose(&shell, cx, "bot-settings", "hair-none");
    choose(&shell, cx, "bot-settings", "spacing-normal");
    click(&shell, cx, "bot-settings-save");
    let mut look = chosen_face();
    look["hair"] = "none".into();
    look["spacing"] = "normal".into();
    until(&shell, cx, "its hair taken off", |_| {
        face(&created(&user)) == look
    });
}

#[gpui_kit::test]
fn a_part_not_kept_is_said_with_the_settings_closed(cx: &mut TestAppContext) {
    let before = fresh().with_env("FLOTTILLE_TEST_PLAIN_FACES", "1");
    let (_hub, pc, server) = pc_and_server_on(Machine::of(fresh()), before);
    let id = made(
        &server.user,
        "Grace",
        json!({"face": {"head": "egg", "colour": "teal"}}),
    );
    let (shell, cx) = window_of(&pc, cx);
    open_settings(&shell, &id, cx);
    change_its_face(&shell, cx, "bot-settings");
    choose(&shell, cx, "bot-settings", "top-cat");
    let save = ElementId::Name("bot-settings-save".into());
    cx.update(|window, cx| window.click(save, cx));
    shell.update(cx, |shell, cx| {
        shell
            .bot_settings_dialog()
            .update(cx, |dialog, cx| dialog.close(cx))
    });
    until(&shell, cx, "what was not kept, said", |cx| {
        shell.read_with(cx, |shell, cx| {
            shell.toasts().read(cx).toasts().any(|toast| {
                toast.second_line() == Some("Update Flottille on server to keep the rest of it.")
            })
        })
    });
}

#[gpui_kit::test]
fn a_form_that_changes_a_face_keeps_the_pieces_the_window_does_not_draw(cx: &mut TestAppContext) {
    let user = user();
    let mut look = chosen_face();
    // A head and eyes of before.
    look["eyes"] = "iris".into();
    look["head"] = "bean".into();
    let id = made(&user, "Grace", json!({"face": look}));
    let (shell, cx) = window(&user, cx);
    open_settings(&shell, &id, cx);
    change_its_face(&shell, cx, "bot-settings");
    // Drawn as the new head nearest to it, as in its row.
    assert_eq!(selected(cx, "bot-settings-face-head-pill"), Some(true));
    choose(&shell, cx, "bot-settings", "top-cap");
    click(&shell, cx, "bot-settings-save");
    look["top"] = "cap".into();
    until(&shell, cx, "the hat changed alone", |_| {
        face(&created(&user)) == look
    });
}

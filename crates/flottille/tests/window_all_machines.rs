//! The scenarios of #1330 in the window: Settings of All machines (`docs/remote.md`, "Settings for
//! all machines"). The picker on the title's line offers All machines first; there, About you edits
//! the values every machine uses, signed with the device key; on a machine, About you says once
//! that it follows them, a field changed there is that machine's own (its edge, its mark naming the
//! machine and Use all machines' value), and a block of the machine alone says "This machine
//! only.". Without a hub, Settings is as it was. On GPUI's test platform in front of real
//! daemons, each with its own temporary HOME and XDG folders and no keyring, a hub served in the
//! test on 127.0.0.1. No window opens on a screen; the people are invented.

use crate::remote::{Machine, NoKeyring, pc_and_server_on};
use crate::window_any_machine::{click, present, runner, settle, step, toasts, until, window};

use flottille_window::device::Device;
use flottille_window::link::Connect;
use gpui_design_system::omarchy::Environment;
use gpui_kit::{px, size};

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use flottille_link::{DeviceKey, Request};
use flottille_window::Shell;
use flottille_window::about::{AboutEditor, USE_ALL};
use flottille_window::link::Sign;
use flottille_window::settings::MACHINE_ONLY_LINE;
use flottille_window::shared_mark::{ALL, THIS};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

const SAM: &str = "Sam";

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

fn about(machine: &Machine) -> Value {
    machine.user.call("about.show", json!({})).unwrap()
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Settings, its General tab.
fn general(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    click(shell, "settings", cx);
    until(shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    click(shell, "settings-subject-general", cx);
}

/// The About you of the page shown.
fn editor(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<AboutEditor> {
    shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .settings_page()
            .expect("the settings page")
            .read(cx)
            .about()
            .clone()
    })
}

/// The picker on `key`: `all`, `here` or a machine's name.
fn choose(shell: &Entity<Shell>, key: &str, cx: &mut VisualTestContext) {
    click(shell, "settings-machine", cx);
    click(shell, &format!("settings-machine-{key}"), cx);
    settle(shell, cx);
}

/// Opens About you's dialog and types `text` as the name: nothing is typed on the page.
fn type_name(
    shell: &Entity<Shell>,
    editor: &Entity<AboutEditor>,
    text: &str,
    cx: &mut VisualTestContext,
) {
    click(shell, "about-edit", cx);
    let field = editor.read_with(cx, |e, _| e.name_field().cloned().unwrap());
    cx.update(|window, cx| field.update(cx, |state, cx| state.set_value(text, window, cx)));
}

/// The window of a machine with no hub.
fn window_alone<'a>(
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
    until(&shell, cx, "this machine is read", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).read())
    });
    settle(&shell, cx);
    (shell, cx)
}

fn pc_and_server() -> (crate::remote::TestHub, Machine, Machine) {
    pc_and_server_on(Machine::of(runner()), runner())
}

#[gpui_kit::test]
fn the_picker_offers_all_machines_first_with_only_what_is_shared(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    general(&shell, cx);

    click(&shell, "settings-machine", cx);
    assert_eq!(
        label(cx, "settings-machine-all-label").as_deref(),
        Some("All machines")
    );
    let top = |cx: &mut VisualTestContext, id: &str| {
        let id = id.to_owned();
        cx.update(|window, _| window.try_find(id).map(|found| found.bounds().origin.y))
    };
    assert!(
        top(cx, "settings-machine-all") < top(cx, "settings-machine-here"),
        "All machines comes first"
    );
    click(&shell, "settings-machine-all", cx);
    settle(&shell, cx);

    // The picker says it, on the title's line; only the subject of what is shared, only About you.
    assert_eq!(
        label(cx, "settings-machine-field").as_deref(),
        Some("Settings of")
    );
    assert!(present(cx, "about-title"));
    assert!(
        !present(cx, "settings-subject-sessions"),
        "no subject of a machine's own"
    );
    assert!(
        !present(cx, "appearance-title"),
        "no section of a machine's own"
    );
    assert!(!present(cx, "about-shared"), "All machines follows nothing");
    // Back on this machine: its whole Settings.
    choose(&shell, "here", cx);
    assert!(present(cx, "settings-subject-sessions"));
}

#[gpui_kit::test]
fn a_value_saved_on_all_machines_reaches_every_machine(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    shell.update(cx, |s, _| s.sign_with(signing(&pc)));
    general(&shell, cx);
    choose(&shell, "all", cx);
    let editor = editor(&shell, cx);
    until(&shell, cx, "the values of all machines are read", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some_and(|s| s.all.is_some()))
    });

    type_name(&shell, &editor, SAM, cx);
    settle(&shell, cx);
    click(&shell, "about-save", cx);

    eventually("the server has the name of all machines", || {
        about(&server)["name"] == SAM
    });
    assert_eq!(about(&pc)["own"], json!([]));
    assert_eq!(about(&server)["own"], json!([]));
}

#[gpui_kit::test]
fn a_value_saved_with_the_hub_out_of_reach_says_it_waits_for_it(cx: &mut TestAppContext) {
    let (mut hub, pc, _server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    shell.update(cx, |s, _| s.sign_with(signing(&pc)));
    general(&shell, cx);
    choose(&shell, "all", cx);
    let editor = editor(&shell, cx);
    until(&shell, cx, "the values of all machines are read", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some_and(|s| s.all.is_some()))
    });
    hub.stop();
    pc.wait_until("the hub is out of reach", |remote| {
        remote["hub"]["state"] == "unreachable"
    });

    type_name(&shell, &editor, SAM, cx);
    settle(&shell, cx);
    click(&shell, "about-save", cx);

    until(&shell, cx, "the save is said", |cx| {
        !toasts(&shell, cx).is_empty()
    });
    let said = toasts(&shell, cx);
    assert_eq!(said, ["About you saved on this machine"], "{said:?}");
    assert_eq!(about(&pc)["all"]["name"], SAM);
}

#[gpui_kit::test]
fn all_machines_is_left_by_any_way_of_choosing_a_machine(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    general(&shell, cx);
    choose(&shell, "all", cx);
    assert!(
        !present(cx, "settings-subject-sessions"),
        "All machines is shown"
    );

    // The server chosen another way than the picker, then this machine again.
    shell.update_in(cx, |s, window, cx| {
        s.choose_machine(Some("server".to_owned()), window, cx)
    });
    settle(&shell, cx);
    until(&shell, cx, "the server is shown", |cx| {
        shell.read_with(cx, |s, _| s.machine_shown().as_deref() == Some("server"))
    });
    shell.update_in(cx, |s, window, cx| s.choose_machine(None, window, cx));
    settle(&shell, cx);

    assert!(
        present(cx, "settings-subject-sessions"),
        "this machine's whole Settings, not All machines"
    );
}

#[gpui_kit::test]
fn each_field_of_a_machine_says_it_shows_all_machines_value(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    general(&shell, cx);
    until(&shell, cx, "About you is read", |cx| {
        present(cx, "about-name-mark-tag")
    });
    settle(&shell, cx);

    for key in ["name", "pronouns", "notes"] {
        assert_eq!(
            label(cx, &format!("about-{key}-mark-tag")).as_deref(),
            Some(ALL),
            "{key}"
        );
        assert!(!present(cx, &format!("about-{key}-reset")), "{key}");
    }
    // The mark says it, so the section does not say it again.
    assert!(!present(cx, "about-shared"));
    assert_eq!(
        label(cx, "settings-only-developer").as_deref(),
        Some(MACHINE_ONLY_LINE)
    );
    // What every machine may share says nothing of the kind.
    assert!(!present(cx, "settings-only-about"));
}

#[gpui_kit::test]
fn a_field_changed_on_a_machine_is_its_own_until_it_uses_all_machines_value(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    general(&shell, cx);
    choose(&shell, "server", cx);
    let editor = editor(&shell, cx);
    until(&shell, cx, "the server's About you is read", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some_and(|s| s.all.is_some()))
    });
    settle(&shell, cx);
    assert_eq!(label(cx, "about-name-mark-tag").as_deref(), Some(ALL));
    // Where the inputs are drawn before the mark changes: it never moves them.
    let tops = |cx: &mut VisualTestContext| {
        ["about-name-box", "about-pronouns-box", "about-notes-box"].map(|id| top(cx, id).expect(id))
    };
    let at_rest = tops(cx);

    type_name(&shell, &editor, "Samuel", cx);
    settle(&shell, cx);
    // Not `click`: it settles 40 frames, and the way back may unfold inside them, before a frame
    // is sampled. The tag's right edge is followed from the click on, every frame: it is what the
    // way back pushes, whatever width the tag's word has.
    cx.update(|window, cx| window.click("about-save".to_owned(), cx));
    let right = |cx: &mut VisualTestContext| span(cx, "about-name-mark-tag").expect("the tag").1;
    let mut rights = vec![right(cx)];
    // The page is another machine's, seen from pc's window: the mark names it, since "This
    // machine" would read as pc.
    let deadline = Instant::now() + Duration::from_secs(60);
    while label(cx, "about-name-mark-tag").as_deref() != Some("server") {
        assert!(Instant::now() < deadline, "the mark never changed");
        step(&shell, cx);
        rights.push(right(cx));
        std::thread::sleep(Duration::from_millis(25));
    }
    // The way back unfolds beside the tag as the word changes: the tag slides left through
    // in-between positions instead of jumping, and ends where the way back leaves it.
    for _ in 0..40 {
        step(&shell, cx);
        rights.push(right(cx));
        std::thread::sleep(Duration::from_millis(25));
    }
    settle(&shell, cx);
    let ended = right(cx);
    let first = rights[0];
    assert!(ended < first, "the tag did not move: {first} to {ended}");
    assert!(
        rights
            .iter()
            .any(|at| ended + 1.0 < *at && *at < first - 1.0),
        "the tag jumped to its place: {rights:?}"
    );
    assert!(
        rights.windows(2).all(|pair| pair[1] <= pair[0] + 0.5),
        "the tag went back and forth: {rights:?}"
    );
    let (back_left, back_right) = span(cx, "about-name-reset").expect("the way back");
    let (_, tag_right) = span(cx, "about-name-mark-tag").expect("the tag");
    let (_, line_right) = span(cx, "about-name-box").expect("the field");
    assert!(tag_right <= back_left, "the way back is over the tag");
    assert!(
        (back_right - line_right).abs() < 1.5,
        "the way back is not at the line's end: {back_right} against {line_right}"
    );
    assert_eq!(label(cx, "about-name-reset").as_deref(), Some(USE_ALL));
    assert_eq!(about(&server)["own"], json!(["name"]));
    // Only the field changed is the server's own.
    assert_eq!(label(cx, "about-pronouns-mark-tag").as_deref(), Some(ALL));
    assert!(!present(cx, "about-pronouns-reset"));
    assert_eq!(tops(cx), at_rest, "the mark pushed a field");

    cx.update(|window, cx| window.click("about-name-reset".to_owned(), cx));
    until(&shell, cx, "the name follows all machines again", |cx| {
        label(cx, "about-name-mark-tag").as_deref() == Some(ALL)
    });
    settle(&shell, cx);
    assert!(!present(cx, "about-name-reset"), "the way back went");
    assert_eq!(tops(cx), at_rest, "the way back pushed a field");
    assert_eq!(about(&server)["own"], json!([]));
    assert_eq!(about(&server)["name"], about(&server)["all"]["name"]);
}

/// The left and right edges of the element `id`.
fn span(cx: &mut VisualTestContext, id: &str) -> Option<(f32, f32)> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window.try_find(id).map(|found| {
            let bounds = found.bounds();
            (
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.x + bounds.size.width),
            )
        })
    })
}

/// Where the element `id` is drawn, from the top.
fn top(cx: &mut VisualTestContext, id: &str) -> Option<f32> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .map(|found| f32::from(found.bounds().origin.y))
    })
}

#[gpui_kit::test]
fn on_the_windows_own_page_the_mark_of_a_changed_field_says_this_machine(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    general(&shell, cx);
    let editor = editor(&shell, cx);
    until(&shell, cx, "pc's About you is read", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some_and(|s| s.all.is_some()))
    });
    settle(&shell, cx);
    assert_eq!(label(cx, "about-name-mark-tag").as_deref(), Some(ALL));

    type_name(&shell, &editor, "Samuel", cx);
    settle(&shell, cx);
    click(&shell, "about-save", cx);
    until(&shell, cx, "the mark says it is this machine's", |cx| {
        label(cx, "about-name-mark-tag").as_deref() == Some(THIS)
    });
    assert_eq!(about(&pc)["own"], json!(["name"]));
}

#[gpui_kit::test]
fn a_long_label_and_the_mark_never_overlap_in_a_narrow_window(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = pc_and_server();
    let (shell, cx) = window(&pc, cx);
    general(&shell, cx);
    choose(&shell, "server", cx);
    let editor = editor(&shell, cx);
    until(&shell, cx, "the server's About you is read", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some_and(|s| s.all.is_some()))
    });
    cx.simulate_resize(size(px(360.), px(2400.)));
    settle(&shell, cx);

    let keys = ["name", "pronouns", "notes"];
    // The column is too narrow for the longest label, the mark and the way back side by side:
    // without that, nothing here could overlap.
    let (box_left, box_right) = span(cx, "about-notes-box").expect("the field");
    assert!(
        box_right - box_left < 400.0,
        "the column is not narrow: {}",
        box_right - box_left
    );
    let apart = |cx: &mut VisualTestContext, state: &str| {
        for key in keys {
            let (_, text_right) = span(cx, &format!("about-{key}-label-text")).expect(key);
            let (tag_left, tag_right) = span(cx, &format!("about-{key}-mark-tag")).expect(key);
            assert!(
                text_right <= tag_left + 0.5,
                "{state}: the label of {key} runs under its mark: {text_right} over {tag_left}"
            );
            let (_, box_right) = span(cx, &format!("about-{key}-box")).expect(key);
            assert!(
                tag_right <= box_right + 0.5,
                "{state}: the mark of {key} leaves the field: {tag_right} over {box_right}"
            );
        }
    };
    apart(cx, "at rest");

    type_name(&shell, &editor, "Samuel", cx);
    settle(&shell, cx);
    click(&shell, "about-save", cx);
    until(&shell, cx, "the name is the server's own", |cx| {
        present(cx, "about-name-reset")
    });
    settle(&shell, cx);
    apart(cx, "with the way back");
    let (back_left, back_right) = span(cx, "about-name-reset").expect("the way back");
    let (_, box_right) = span(cx, "about-name-box").expect("the field");
    assert!(back_left < back_right && back_right <= box_right + 0.5);
}

#[gpui_kit::test]
fn without_a_hub_settings_is_as_it_was(cx: &mut TestAppContext) {
    let user = runner();
    let machine = Machine { user };
    let (shell, cx) = window_alone(&machine, cx);
    general(&shell, cx);
    let editor = editor(&shell, cx);
    until(&shell, cx, "About you is read", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some())
    });
    settle(&shell, cx);

    assert!(!present(cx, "about-name-mark"), "no mark without a hub");
    assert!(!present(cx, "about-name-mark-tag"));
    assert!(!present(cx, "about-shared"));
    assert!(!present(cx, "settings-only-developer"));
    assert!(!present(cx, "settings-machine"), "no picker");
}

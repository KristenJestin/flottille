//! Notifications, in the page of the settings (#2700): what rings, one list for each kind, how loud,
//! and when nothing does (`docs/reference/gpui.md`, "A subject of the settings"). On GPUI's test
//! platform in front of a real daemon in temporary folders, its sounds played by a fake program. No
//! window opens on a screen.

use crate::common::{User, desktop};
use crate::window_any_machine::{click, present, runner, settle, until};

use std::sync::Arc;

use flottille_core::notification_settings::{SOUND_KINDS, local_time, morning_of};
use flottille_window::Shell;
use flottille_window::settings::frame::SettingsAsPage;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn settings_of(user: &User) -> Value {
    user.call("notifications.settings", json!({})).unwrap()
}

/// A window whose settings are the page, open on Notifications.
fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| {
        flottille_window::init_with(env, cx);
        cx.set_global(SettingsAsPage(true));
    });
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1440.), px(1600.)));
    until(&shell, cx, "the daemon is read", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).read())
    });
    click(&shell, "settings", cx);
    click(&shell, "settings-subject-notifications", cx);
    until(&shell, cx, "what rings is read", |cx| {
        present(cx, "notify-first")
    });
    settle(&shell, cx);
    (shell, cx)
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// Chooses `key` in the list `select`, its options filtered by `words` when it is a long one.
fn choose(shell: &Entity<Shell>, select: &str, words: &str, key: &str, cx: &mut VisualTestContext) {
    click(shell, select, cx);
    if !words.is_empty() {
        let words = words.to_owned();
        cx.update(|window, cx| window.input(&words, cx));
        settle(shell, cx);
    }
    click(shell, &format!("{select}-{key}"), cx);
}

fn until_settings(
    shell: &Entity<Shell>,
    user: &User,
    what: &str,
    cx: &mut VisualTestContext,
    check: impl Fn(&Value) -> bool,
) {
    until(shell, cx, what, |_| check(&settings_of(user)));
    settle(shell, cx);
}

#[gpui_kit::test]
fn each_of_the_twelve_kinds_has_one_list_for_its_sound_and_whether_it_is_said(
    cx: &mut TestAppContext,
) {
    let user = runner();
    let played = desktop::with_fake_audio(&user);
    let (shell, cx) = window(&user, cx);
    for kind in SOUND_KINDS {
        assert!(present(cx, &format!("notify-{kind}-heard")), "{kind}");
    }
    // What rings nothing has no sound to listen to.
    assert!(present(cx, "notify-report-listen"));
    assert!(!present(cx, "notify-routine-listen"));

    choose(&shell, "notify-routine-heard", "Marimba", "marimba", cx);
    until_settings(&shell, &user, "the routine rings", cx, |said| {
        said["kinds"]["routine"] == "ring" && said["sound"]["own"]["routine"] == "marimba"
    });
    until(&shell, cx, "it is heard once", |_| {
        desktop::played(&played) == ["marimba"]
    });
    assert!(present(cx, "notify-routine-listen"));

    choose(&shell, "notify-routine-heard", "No sound", "silent", cx);
    until_settings(&shell, &user, "it has no sound", cx, |said| {
        said["kinds"]["routine"] == "ring" && said["sound"]["kinds"]["routine"] == false
    });
    choose(&shell, "notify-routine-heard", "No message", "kept", cx);
    until_settings(&shell, &user, "it is kept only", cx, |said| {
        said["kinds"]["routine"] == "centre"
    });
    choose(&shell, "notify-routine-heard", "Nothing", "off", cx);
    until_settings(&shell, &user, "it is not kept", cx, |said| {
        said["kinds"]["routine"] == "off"
    });

    // What waits for the user is always kept.
    click(&shell, "notify-request-heard", cx);
    assert!(present(cx, "notify-request-heard-kept"));
    assert!(!present(cx, "notify-request-heard-off"));
}

#[gpui_kit::test]
fn the_end_of_a_session_and_a_bot_s_message_are_chosen_apart(cx: &mut TestAppContext) {
    let user = runner();
    let (shell, cx) = window(&user, cx);

    choose(&shell, "notify-report-heard", "No message", "kept", cx);

    until_settings(&shell, &user, "the reports no longer ring", cx, |said| {
        said["kinds"]["report"] == "centre"
    });
    assert_eq!(settings_of(&user)["kinds"]["told"], "ring");
}

#[gpui_kit::test]
fn listening_to_a_kind_plays_it_and_changes_nothing(cx: &mut TestAppContext) {
    let user = runner();
    let played = desktop::with_fake_audio(&user);
    let before = settings_of(&user);
    let (shell, cx) = window(&user, cx);

    click(&shell, "notify-question-listen", cx);

    until(&shell, cx, "its sound plays", |_| {
        desktop::played(&played) == ["question"]
    });
    assert_eq!(settings_of(&user), before);
}

#[gpui_kit::test]
fn nothing_rings_until_the_morning_of_a_day_chosen(cx: &mut TestAppContext) {
    let user = runner();
    let (shell, cx) = window(&user, cx);
    assert_eq!(
        label(cx, "notify-dnd-hint").as_deref(),
        Some("Everything below rings")
    );
    assert!(!present(cx, "notify-day"));

    choose(&shell, "notify-dnd", "", "day", cx);
    assert!(present(cx, "notify-day"), "the day is asked");
    assert_eq!(
        settings_of(&user)["do_not_disturb"]["on"],
        false,
        "nothing is held until a day is chosen"
    );
    let today = jiff::Zoned::now().date();
    let day = today.saturating_add(jiff::Span::new().days(10));
    if day.month() != today.month() {
        click(&shell, "notify-day-after", cx);
    }
    click(&shell, &format!("notify-day-{day}"), cx);

    let until_then = morning_of(&day.to_string()).unwrap();
    assert_eq!(local_time(until_then).minute, 8 * 60);
    until_settings(&shell, &user, "it holds until that day", cx, |said| {
        said["do_not_disturb"] == json!({"on": true, "until": until_then})
    });
    let said = label(cx, "notify-dnd-hint").unwrap();
    assert!(said.ends_with(", 08:00"), "{said}");

    choose(&shell, "notify-dnd", "", "off", cx);
    until_settings(&shell, &user, "it is over", cx, |said| {
        said["do_not_disturb"]["on"] == false
    });
    assert!(!present(cx, "notify-day"));
}

#[gpui_kit::test]
fn the_quiet_hours_unfold_under_their_switch(cx: &mut TestAppContext) {
    let user = runner();
    let (shell, cx) = window(&user, cx);
    assert!(!present(cx, "notify-quiet-from"));

    click(&shell, "notify-quiet", cx);
    until_settings(&shell, &user, "they are on", cx, |said| {
        said["quiet"]["on"] == true
    });
    // By the arrows, two above the 22:00 chosen: the list shows only some of the hours.
    click(&shell, "notify-quiet-from", cx);
    cx.simulate_keystrokes("up up enter");
    settle(&shell, cx);
    click(&shell, "notify-quiet-days-sun", cx);

    until_settings(
        &shell,
        &user,
        "they start at 21:00 but on Sundays",
        cx,
        |said| {
            said["quiet"]["from"] == "21:00"
                && said["quiet"]["days"] == json!(["mon", "tue", "wed", "thu", "fri", "sat"])
        },
    );
}

#[gpui_kit::test]
fn what_a_version_of_before_kept_is_shown_as_it_rings(cx: &mut TestAppContext) {
    let user = runner();
    let folder = user.path("config/flottille");
    std::fs::create_dir_all(&folder).unwrap();
    let kept = "[kinds]\nfailure = \"centre\"\nroutine = \"off\"\n\n[sound]\non = true\nvolume = 40\n\n[sound.kinds]\nreport = false\n\n[quiet]\non = true\nfrom = \"22:10\"\nto = \"07:00\"\ndays = [\"mon\"]\n";
    let sounds = "choice = \"celesta\"\n\n[own]\nrequest = \"bell\"\n";
    std::fs::write(folder.join("notifications.toml"), kept).unwrap();
    std::fs::write(folder.join("notification-sounds.toml"), sounds).unwrap();

    let (_, cx) = window(&user, cx);

    for (kind, says) in [
        ("request", "Bell"),
        ("question", "Celesta"),
        ("failure", "No message"),
        ("routine", "Nothing at all"),
        ("report", "No sound"),
        // It has done as the reports until now.
        ("told", "No sound"),
    ] {
        let said = label(cx, &format!("notify-{kind}-heard")).unwrap_or_default();
        assert!(said.contains(says), "{kind}: {said:?} is not {says:?}");
    }
    assert!(present(cx, "notify-quiet-from"));
    // Shown, not written again.
    let now = std::fs::read_to_string(folder.join("notifications.toml")).unwrap();
    assert_eq!(now, kept);
}

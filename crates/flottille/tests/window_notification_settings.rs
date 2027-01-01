//! What rings, chosen in the window (#1003): the Notifications tab of Settings (what each kind
//! does, its sound, the volume, the quiet hours, Do not disturb) and the Notifications tab of a
//! project (its own level for each kind). Each control carries its
//! label, a choice is the daemon's and a change made elsewhere is followed, and what moves is
//! animated. On GPUI's test platform in front of a real daemon in temporary folders. No window
//! opens on a screen.

use crate::common;
use crate::window_notifications::{
    eventually, has, label, project, rect, session, settle, until, user, window,
};

use common::{User, desktop};
use flottille_core::notification_settings::{KINDS, SOUNDS, label as kind_label};
use flottille_window::Shell;
use flottille_window::project_settings::ProjectSettingsPage;
use flottille_window::settings::SettingsPage;
use flottille_window::shell::Selection;
use gpui_design_system::motion::PANEL;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn click(id: &str, cx: &mut VisualTestContext) {
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

fn settings_of(user: &User) -> Value {
    user.call("notifications.settings", json!({})).unwrap()
}

/// Settings on its Notifications tab, once the page knows what rings.
fn open_tab(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SettingsPage> {
    // The tab is long: tall enough that every control is on screen, as a click needs.
    cx.simulate_resize(size(px(1440.), px(2800.)));
    cx.update(|window, cx| window.click("settings", cx));
    until(shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned())
        .unwrap();
    until(shell, cx, "the tab is there", |cx| {
        has("settings-subject-notifications", cx)
    });
    click("settings-subject-notifications", cx);
    until(shell, cx, "the page knows what rings", |cx| {
        let view = page.read_with(cx, |p, _| p.notifications().clone());
        view.read_with(cx, |view, _| view.shown().is_some())
    });
    settle(cx);
    page
}

/// A project's settings on its Notifications tab, once it knows what rings.
fn open_project_tab(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Entity<ProjectSettingsPage> {
    cx.simulate_resize(size(px(1440.), px(2800.)));
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    until(shell, cx, "the project's settings are read", |cx| {
        shell
            .read_with(cx, |s, cx| {
                s.main().read(cx).project_settings_page().cloned()
            })
            .is_some_and(|page| page.read_with(cx, |page, _| page.name() == "app"))
    });
    let page = shell
        .read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
        .unwrap();
    click("project-settings-subject-overview", cx);
    until(shell, cx, "the project knows what rings", |cx| {
        let view = page.read_with(cx, |p, _| p.notifications().clone());
        view.read_with(cx, |view, _| view.shown().is_some())
    });
    settle(cx);
    page
}

#[gpui_kit::test]
fn the_notifications_tab_names_each_kind_and_what_it_does_and_a_request_has_no_off(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_tab(&shell, cx);

    for kind in KINDS {
        assert_eq!(
            label(format!("notify-kind-{kind}-field-label"), cx).as_deref(),
            Some(kind_label(kind)),
            "{kind}"
        );
        for level in ["ring", "centre"] {
            assert!(
                has(format!("notify-kind-{kind}-{level}"), cx),
                "{kind} {level}"
            );
        }
        // Each switch says whose sound it is, not "Sound" alone.
        assert_eq!(
            label(format!("notify-kind-{kind}-sound-label"), cx),
            Some(format!("{} sound", kind_label(kind))),
            "{kind}"
        );
    }
    // The window has no centre: that level is said by what it does.
    assert_eq!(
        label("notify-kind-report-centre", cx).as_deref(),
        Some("No ring")
    );
    // What waits for the user can be lowered to no ring, never turned off.
    for kind in ["request", "question", "vault"] {
        assert!(!has(format!("notify-kind-{kind}-off"), cx), "{kind}");
    }
    assert!(has("notify-kind-report-off", cx));
    for section in ["dnd", "kinds", "sound", "quiet"] {
        assert!(
            has(format!("notifications-{section}-title"), cx),
            "{section}"
        );
    }
    assert_eq!(
        label("notify-sound-switch-label", cx).as_deref(),
        Some("Sound")
    );
    assert_eq!(
        label("notify-quiet-switch-label", cx).as_deref(),
        Some("Quiet hours")
    );
    assert_eq!(
        label("notify-volume-field-label", cx).as_deref(),
        Some("Volume")
    );
}

/// Whether `outer` holds `inner`.
fn holds(outer: &str, inner: &str, cx: &mut VisualTestContext) -> bool {
    assert!(has(outer.to_owned(), cx), "{outer} is not drawn");
    assert!(has(inner.to_owned(), cx), "{inner} is not drawn");
    let (outer, inner) = (rect(outer.to_owned(), cx), rect(inner.to_owned(), cx));
    outer.origin.y <= inner.origin.y
        && inner.origin.y + inner.size.height <= outer.origin.y + outer.size.height + px(0.5)
}

#[gpui_kit::test]
fn each_section_s_skeleton_fades_into_what_the_daemon_said(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    let (shell, cx) = window(&user, cx);
    open_tab(&shell, cx);

    // The controls are drawn where the skeleton waited, by what fades the one into the other.
    for section in ["dnd", "kinds", "sound", "quiet"] {
        let waiting = format!("notify-{section}-waiting");
        assert!(has(waiting.clone(), cx), "{section}");
        assert!(
            holds(&waiting, &format!("notify-{section}"), cx),
            "{section}"
        );
    }
    open_project_tab(&shell, cx);
    assert!(holds("notify-project-waiting", "notify-project", cx));
}

#[gpui_kit::test]
fn a_file_that_cannot_be_read_is_said_in_the_tab_and_the_controls_unfold_once_fixed(
    cx: &mut TestAppContext,
) {
    let user = user();
    let file = user.path("config/flottille/notifications.toml");
    std::fs::write(&file, "[kinds\nreport = ").unwrap();
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(1440.), px(2800.)));
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the tab is there", |cx| {
        has("settings-subject-notifications", cx)
    });
    click("settings-subject-notifications", cx);
    until(&shell, cx, "the tab says why", |cx| {
        has("notify-kinds-problem", cx)
    });
    settle(cx);
    // Why comes and goes with its block, in place of the skeleton.
    let why = label("notify-kinds-problem", cx).unwrap_or_default();
    assert!(why.contains("notifications.toml"), "{why}");
    assert!(holds(
        "notify-kinds-problem-block",
        "notify-kinds-problem",
        cx
    ));
    assert!(!has("notify-kinds-skeleton", cx), "no skeleton beside why");

    // Fixed, the line folds away and the controls unfold.
    std::fs::remove_file(&file).unwrap();
    user.call(
        "notifications.set_settings",
        json!({"kinds": {"report": "ring"}}),
    )
    .unwrap();
    until(&shell, cx, "the tab knows what rings", |cx| {
        let page = shell
            .read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned())
            .unwrap();
        let view = page.read_with(cx, |p, _| p.notifications().clone());
        view.read_with(cx, |view, _| view.shown().is_some())
    });
    // The controls come in the block that unfolds them (the kit's `presence`), the line gone.
    // `until` does not move the clock: the line's fold ends in `settle`.
    until(&shell, cx, "the controls are shown", |cx| {
        has("notify-kinds", cx)
    });
    settle(cx);
    assert!(holds("notify-kinds-content", "notify-kinds", cx));
    assert!(!has("notify-kinds-problem", cx), "folded away");
}

#[gpui_kit::test]
fn a_choice_in_the_tab_is_the_daemon_s_and_the_tab_says_what_it_keeps(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    let page = open_tab(&shell, cx);

    click("notify-kind-report-centre", cx);
    until(&shell, cx, "the daemon keeps it", |_| {
        settings_of(&user)["kinds"]["report"] == "centre"
    });
    let view = page.read_with(cx, |p, _| p.notifications().clone());
    until(&shell, cx, "the tab shows it", |cx| {
        view.read_with(cx, |view, _| {
            view.shown()
                .is_some_and(|shown| shown.level("report") == "centre")
        })
    });

    click("notify-kind-report-sound", cx);
    until(&shell, cx, "the daemon keeps the kind's sound", |_| {
        settings_of(&user)["sound"]["kinds"]["report"] == false
    });

    click("notify-volume", cx);
    click("notify-volume-50", cx);
    until(&shell, cx, "the daemon keeps the volume", |_| {
        settings_of(&user)["sound"]["volume"] == 50
    });

    click("notify-sound-switch", cx);
    until(&shell, cx, "the daemon keeps the sound off", |_| {
        settings_of(&user)["sound"]["on"] == false
    });
    // The file is the user's: what the window chose is in it.
    let text = std::fs::read_to_string(user.path("config/flottille/notifications.toml")).unwrap();
    assert!(text.contains("volume = 50"), "{text}");
}

/// Types where the caret is: in the search field of the list just opened.
fn types(text: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.input(text, cx));
    settle(cx);
}

/// Opens the list of sounds `select`, types `words` and picks `sound`.
fn pick(select: &str, words: &str, sound: &str, cx: &mut VisualTestContext) {
    click(select, cx);
    types(words, cx);
    click(&format!("{select}-{sound}"), cx);
}

#[gpui_kit::test]
fn the_sound_select_offers_the_default_then_each_sound_by_group_and_none(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_tab(&shell, cx);

    assert_eq!(
        label("notify-sound-choice-field-label", cx).as_deref(),
        Some("Default sound")
    );
    assert_eq!(
        label("notify-sound-choice", cx).as_deref(),
        Some("A sound for each kind")
    );
    click("notify-sound-choice", cx);
    let singles = SOUNDS.iter().map(|(name, _)| *name);
    let mut last = px(0.);
    for sound in ["default"].into_iter().chain(singles).chain(["none"]) {
        let id = format!("notify-sound-choice-{sound}");
        assert!(has(id.clone(), cx), "{sound}");
        let top = rect(id, cx).top();
        assert!(top > last, "{sound} is after the one before");
        last = top;
    }
    let groups: Vec<_> = (1..=7)
        .filter_map(|n| label(format!("notify-sound-choice-group-{n}"), cx))
        .collect();
    assert_eq!(
        groups,
        [
            "For a message",
            "For a question",
            "For good news",
            "For trouble",
            "Other"
        ]
    );
    // This desktop has no notification server: its own sound is not offered.
    assert!(!has("notify-sound-choice-desktop", cx));
}

#[gpui_kit::test]
fn the_sound_section_says_whose_sounds_they_are_and_under_which_licence(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_tab(&shell, cx);

    let credits = label("notify-sound-credits", cx).unwrap_or_default();

    for said in ["WoodenBeaver", "Mads Rosendahl", "CC BY-SA 3.0", "CC0"] {
        assert!(credits.contains(said), "{said}: {credits}");
    }
}

#[gpui_kit::test]
fn typing_in_a_list_of_sounds_filters_it(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_tab(&shell, cx);

    click("notify-sound-choice", cx);
    types("trouble", cx);
    for sound in ["error", "warning", "battery-low", "going-down", "celesta"] {
        assert!(has(format!("notify-sound-choice-{sound}"), cx), "{sound}");
    }
    for sound in ["default", "message", "bell", "none"] {
        assert!(!has(format!("notify-sound-choice-{sound}"), cx), "{sound}");
    }
    types(" error", cx);
    assert!(has("notify-sound-choice-error", cx));
    assert!(!has("notify-sound-choice-warning", cx));

    // A kind's own list is the same, but for the default of each kind: a kind has one sound.
    cx.update(|window, cx| window.press("escape", cx));
    cx.update(|window, cx| window.press("escape", cx));
    settle(cx);
    click("notify-own-request", cx);
    assert!(has("notify-own-request-default", cx));
    assert!(has("notify-own-request-message", cx));
    types("trouble", cx);
    assert!(has("notify-own-request-celesta", cx));
    assert!(!has("notify-own-request-default", cx));
}

#[gpui_kit::test]
fn choosing_the_default_plays_it_once_and_stores_it(cx: &mut TestAppContext) {
    let user = user();
    let played = desktop::with_fake_audio(&user);
    user.call(
        "notifications.set_settings",
        json!({"sound": {"choice": "celesta"}}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    open_tab(&shell, cx);
    until(&shell, cx, "the tab shows it", |cx| {
        label("notify-sound-choice", cx).as_deref() == Some("Celesta")
    });

    pick("notify-sound-choice", "each kind", "default", cx);

    until(&shell, cx, "the daemon keeps the default", |_| {
        settings_of(&user)["sound"]["choice"] == "default"
    });
    eventually("it plays", || !desktop::played(&played).is_empty());
    assert_eq!(desktop::played(&played), ["message"]);
    until(&shell, cx, "the tab shows it", |cx| {
        label("notify-sound-choice", cx).as_deref() == Some("A sound for each kind")
    });
}

#[gpui_kit::test]
fn choosing_a_sound_plays_it_once_at_the_set_volume_and_stores_it(cx: &mut TestAppContext) {
    let user = user();
    let played = desktop::with_fake_audio(&user);
    let (shell, cx) = window(&user, cx);
    let page = open_tab(&shell, cx);
    click("notify-volume", cx);
    click("notify-volume-50", cx);
    until(&shell, cx, "the daemon keeps the volume", |_| {
        settings_of(&user)["sound"]["volume"] == 50
    });
    assert!(desktop::played(&played).is_empty());

    pick("notify-sound-choice", "celesta", "celesta", cx);

    until(&shell, cx, "the daemon keeps the sound", |_| {
        settings_of(&user)["sound"]["choice"] == "celesta"
    });
    eventually("it plays", || !desktop::played(&played).is_empty());
    assert_eq!(desktop::played(&played), ["celesta 0.5"]);
    let view = page.read_with(cx, |p, _| p.notifications().clone());
    until(&shell, cx, "the tab shows it", |cx| {
        view.read_with(cx, |view, _| {
            view.shown().is_some_and(|shown| shown.choice == "celesta")
        })
    });
}

#[gpui_kit::test]
fn a_kind_given_its_own_sound_in_the_tab_rings_with_it(cx: &mut TestAppContext) {
    let user = user();
    let played = desktop::with_fake_audio(&user);
    project(&user);
    let (_, mcp) = user.end_unsaid(|| session(&user, "hello"));
    let (shell, cx) = window(&user, cx);
    open_tab(&shell, cx);
    // Same as the default until one is chosen, for a bot's message too.
    for kind in ["request", "told"] {
        assert_eq!(
            label(format!("notify-own-{kind}"), cx).as_deref(),
            Some("Same as the default"),
            "{kind}"
        );
    }

    pick("notify-own-request", "dutdut", "dutdut", cx);
    until(&shell, cx, "the daemon keeps it", |_| {
        settings_of(&user)["sound"]["own"]["request"] == "dutdut"
    });
    eventually("its preview", || desktop::played(&played) == ["dutdut"]);

    mcp.call("fs_read", json!({"path": ".env"}));
    eventually("the request rings with it", || {
        desktop::played(&played) == ["dutdut", "dutdut"]
    });
}

#[gpui_kit::test]
fn a_kind_s_own_sound_is_right_under_its_switch_and_names_it_once(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_tab(&shell, cx);

    let switch = rect("notify-kind-request-sound", cx);
    let own = rect("notify-own-request", cx);
    let level = rect("notify-kind-request", cx);
    let apart = level.center().y - switch.center().y;
    assert!(apart.abs() <= px(1.), "on one line: {level:?} {switch:?}");
    assert!(own.top() >= switch.bottom(), "under it: {switch:?} {own:?}");
    assert!(
        own.top() - switch.bottom() < px(48.),
        "right under it: {switch:?} {own:?}"
    );
    assert_eq!(own.left(), switch.left(), "{switch:?} {own:?}");
    assert!(own.bottom() <= rect("notify-kind-question-field-label", cx).top());
    // The switch says whose sound it is; what unfolds under it does not say it again.
    assert_eq!(
        label("notify-kind-request-sound-label", cx).as_deref(),
        Some("Request sound")
    );
    assert_eq!(
        label("notify-own-request-field-label", cx).as_deref(),
        Some("Plays")
    );
    // A bot's message rings with the reports: its sound is under theirs.
    assert!(rect("notify-own-told", cx).top() >= rect("notify-own-report", cx).bottom());
    assert!(
        rect("notify-own-told", cx).bottom() <= rect("notify-kind-failure-field-label", cx).top()
    );
    assert_eq!(
        label("notify-own-told-field-label", cx).as_deref(),
        Some("A bot's message plays")
    );
}

#[gpui_kit::test]
fn with_the_desktop_s_own_sound_the_volume_folds_into_a_line(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_tab(&shell, cx);
    let open = rect("notify-volume-block", cx).size.height;
    assert!(!has("notify-desktop-volume", cx));

    user.call(
        "notifications.set_settings",
        json!({"sound": {"choice": "desktop"}}),
    )
    .unwrap();
    until(&shell, cx, "it starts to fold", |cx| {
        cx.executor().advance_clock(PANEL / 6);
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        !has("notify-volume-block", cx) || rect("notify-volume-block", cx).size.height < open
    });
    assert!(has("notify-volume-block", cx), "part of the way");
    settle(cx);
    assert!(!has("notify-volume", cx), "folded away");
    let line = label("notify-desktop-volume", cx).unwrap_or_default();
    assert!(line.contains("the desktop's volume"), "{line}");

    // A kind with a sound of Flottille's still has a volume to choose.
    user.call(
        "notifications.set_settings",
        json!({"sound": {"own": {"request": "warning"}}}),
    )
    .unwrap();
    until(&shell, cx, "the volume is back", |cx| {
        has("notify-volume", cx)
    });
    assert!(has("notify-desktop-volume", cx));
}

#[gpui_kit::test]
fn a_kind_s_own_sound_folds_away_with_its_switch(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_tab(&shell, cx);
    let open = rect("notify-own-failure-block", cx).size.height;

    cx.update(|window, cx| window.click("notify-kind-failure-sound", cx));
    until(&shell, cx, "the daemon keeps it off", |_| {
        settings_of(&user)["sound"]["kinds"]["failure"] == false
    });
    // It is not gone at once: it folds.
    until(&shell, cx, "it starts to fold", |cx| {
        cx.executor().advance_clock(PANEL / 6);
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        !has("notify-own-failure-block", cx)
            || rect("notify-own-failure-block", cx).size.height < open
    });
    assert!(has("notify-own-failure-block", cx), "part of the way");
    settle(cx);
    assert!(!has("notify-own-failure", cx), "folded away");
    assert!(has("notify-own-request", cx), "the others stay");
}

#[gpui_kit::test]
fn a_kind_s_own_sound_is_offered_once_the_kind_rings(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    let (shell, cx) = window(&user, cx);
    open_tab(&shell, cx);
    // Kept in the centre alone: there is nothing to hear.
    for kind in ["ticket", "paused"] {
        assert!(!has(format!("notify-own-{kind}"), cx), "{kind}");
    }

    click("notify-kind-ticket-ring", cx);
    until(&shell, cx, "it unfolds", |cx| has("notify-own-ticket", cx));

    // Ringing in one project is enough.
    user.call(
        "notifications.set_settings",
        json!({"project": "app", "kinds": {"paused": "ring"}}),
    )
    .unwrap();
    until(&shell, cx, "it unfolds too", |cx| {
        has("notify-own-paused", cx)
    });
}

#[gpui_kit::test]
fn a_change_from_the_command_line_is_followed_by_the_tab(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    let page = open_tab(&shell, cx);
    let view = page.read_with(cx, |p, _| p.notifications().clone());

    let output = user.run(&["notifications", "settings", "--kind", "ticket=off"]);
    assert!(output.status.success());

    until(&shell, cx, "the tab follows", |cx| {
        view.read_with(cx, |view, _| {
            view.shown()
                .is_some_and(|shown| shown.level("ticket") == "off")
        })
    });
}

#[gpui_kit::test]
fn the_quiet_hours_unfold_under_their_switch_and_the_days_and_times_are_chosen(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_tab(&shell, cx);
    assert!(!has("notify-quiet-range-block", cx), "off: no range");

    cx.update(|window, cx| window.click("notify-quiet-switch", cx));
    until(&shell, cx, "the daemon keeps it on", |_| {
        settings_of(&user)["quiet"]["on"] == true
    });
    // The range is not there at its full height at once: it unfolds.
    until(&shell, cx, "the range starts to unfold", |cx| {
        has("notify-quiet-range-block", cx)
    });
    let start = rect("notify-quiet-range-block", cx).size.height;
    cx.executor().advance_clock(PANEL / 3);
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let part = rect("notify-quiet-range-block", cx).size.height;
    settle(cx);
    let open = rect("notify-quiet-range-block", cx).size.height;
    assert!(start < part && part < open, "{start:?} {part:?} {open:?}");
    for id in [
        "notify-quiet-from-field-label",
        "notify-quiet-to-field-label",
        "notify-quiet-days-field-label",
    ] {
        assert!(has(id, cx), "{id}");
    }
    assert_eq!(
        label("notify-quiet-from-field-label", cx).as_deref(),
        Some("From")
    );

    click("notify-quiet-day-sat", cx);
    until(&shell, cx, "the daemon keeps the days", |_| {
        let days = settings_of(&user)["quiet"]["days"].clone();
        days.as_array()
            .is_some_and(|days| days.len() == 6 && !days.iter().any(|day| day == "sat"))
    });
    click("notify-quiet-from", cx);
    click("notify-quiet-from-21:00", cx);
    until(&shell, cx, "the daemon keeps the start", |_| {
        settings_of(&user)["quiet"]["from"] == "21:00"
    });

    // Off again: the range folds away.
    click("notify-quiet-switch", cx);
    until(&shell, cx, "the daemon keeps it off", |_| {
        settings_of(&user)["quiet"]["on"] == false
    });
    settle(cx);
    assert!(!has("notify-quiet-range-block", cx), "folded away");
}

#[gpui_kit::test]
fn a_refused_choice_is_a_toast_and_the_tab_keeps_what_the_daemon_said(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    let page = open_tab(&shell, cx);
    // The only day left cannot be taken off: the daemon refuses a range with no day.
    user.call(
        "notifications.set_settings",
        json!({"quiet": {"on": true, "days": ["mon"]}}),
    )
    .unwrap();
    until(&shell, cx, "the tab shows one day", |cx| {
        let view = page.read_with(cx, |p, _| p.notifications().clone());
        view.read_with(cx, |view, _| {
            view.shown()
                .is_some_and(|shown| shown.quiet_days == ["mon"])
        })
    });
    settle(cx);

    cx.update(|window, cx| window.click("notify-quiet-day-mon", cx));
    until(&shell, cx, "a toast says it was refused", |cx| {
        has("toast-1", cx)
    });

    assert_eq!(settings_of(&user)["quiet"]["days"], json!(["mon"]));
}

#[gpui_kit::test]
fn a_project_has_its_own_level_for_each_kind_and_follows_the_default_until_it_sets_one(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user);
    let (shell, cx) = window(&user, cx);
    let page = open_project_tab(&shell, cx);

    assert_eq!(
        label("notifications-project-title", cx).as_deref(),
        Some("Notifications")
    );
    for kind in KINDS {
        assert_eq!(
            label(format!("notify-project-{kind}-field-label"), cx).as_deref(),
            Some(kind_label(kind)),
            "{kind}"
        );
    }
    // It follows the defaults, and says what they are.
    let follows = label("notify-project-report", cx).unwrap_or_default();
    assert!(follows.starts_with("As Settings"), "{follows}");

    click("notify-project-report", cx);
    assert_eq!(
        label("notify-project-report-centre", cx).as_deref(),
        Some("No ring")
    );
    click("notify-project-report-centre", cx);
    until(&shell, cx, "the daemon keeps the project's own", |_| {
        settings_of(&user)["projects"]["app"]["report"] == "centre"
    });
    // The default is untouched: the project's own wins for it alone.
    assert_eq!(settings_of(&user)["kinds"]["report"], "ring");
    let view = page.read_with(cx, |p, _| p.notifications().clone());
    until(&shell, cx, "the section shows it", |cx| {
        view.read_with(cx, |view, _| {
            view.shown()
                .is_some_and(|shown| shown.own("app", "report") == Some("centre"))
        })
    });

    // Following the default again removes what it set.
    click("notify-project-report", cx);
    click("notify-project-report-default", cx);
    until(&shell, cx, "the daemon forgets it", |_| {
        settings_of(&user)["projects"] == json!({})
    });
}

#[gpui_kit::test]
fn settings_turns_do_not_disturb_on_for_an_hour_and_off_and_the_ring_follows_at_once(
    cx: &mut TestAppContext,
) {
    let user = user().without_reports();
    let played = desktop::with_fake_audio(&user);
    project(&user);
    let (_, mcp) = session(&user, "hello");
    let (shell, cx) = window(&user, cx);
    let page = open_tab(&shell, cx);
    let on = |cx: &mut VisualTestContext| {
        page.read_with(cx, |p, cx| {
            p.notifications().read(cx).shown().map(|shown| shown.dnd_on)
        })
    };
    assert_eq!(
        label("notify-dnd-switch-label", cx).as_deref(),
        Some("Do not disturb")
    );
    // It says how long before it is on, and not once it is.
    assert!(has("notify-dnd-how-field-label", cx));
    click("notify-dnd-how", cx);
    click("notify-dnd-how-one-hour", cx);

    click("notify-dnd-switch", cx);
    until(&shell, cx, "the daemon holds it", |_| {
        settings_of(&user)["do_not_disturb"]["on"] == true
    });
    let said = settings_of(&user);
    let until_ms = said["do_not_disturb"]["until"].as_u64().unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    assert!(
        until_ms > now + 3_000_000 && until_ms <= now + 3_700_000,
        "an hour: {until_ms} from {now}"
    );
    until(&shell, cx, "the tab says it is on", |cx| {
        on(cx) == Some(true)
    });
    settle(cx);
    assert!(
        !has("notify-dnd-how-field-label", cx),
        "on: the length folded away"
    );
    let line = label("notify-dnd-line", cx).unwrap_or_default();
    assert!(line.starts_with("Until "), "{line}");

    // A request held now rings nothing: it is kept, and heard by nobody.
    mcp.call("fs_read", json!({"path": ".env"}));
    eventually("the request is kept", || {
        user.call("notifications.list", json!({})).unwrap()["unread"]["needs_you"] == 1
    });
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(desktop::played(&played).is_empty(), "nothing rings");

    click("notify-dnd-switch", cx);
    until(&shell, cx, "the daemon lets it go", |_| {
        settings_of(&user)["do_not_disturb"]["on"] == false
    });
    until(&shell, cx, "the tab says it is off", |cx| {
        on(cx) == Some(false)
    });
    settle(cx);
    assert!(
        has("notify-dnd-how-field-label", cx),
        "off: the length is offered"
    );
    mcp.call("fs_read", json!({"path": "config/.env"}));
    eventually("the next one rings", || {
        !desktop::played(&played).is_empty()
    });
}

#[gpui_kit::test]
fn a_sound_of_before_in_the_settings_is_shown_as_the_default(cx: &mut TestAppContext) {
    let user = user();
    let folder = user.path("config/flottille");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("notification-sounds.toml"),
        "choice = \"minimal\"\n\n[own]\nrequest = \"zen-info\"\n",
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    open_tab(&shell, cx);

    assert_eq!(
        label("notify-sound-choice", cx).as_deref(),
        Some("A sound for each kind")
    );
    assert_eq!(
        label("notify-own-request", cx).as_deref(),
        Some("Same as the default")
    );
}

#[test]
fn what_another_machine_of_before_says_is_shown_as_the_default() {
    use flottille_window::notification_settings::Shown;
    // The answer of a Flottille that still had the families: its names are not this one's.
    let before = json!({
        "kinds": {"request": "ring"},
        "sound": {"on": true, "volume": 60, "choice": "cinematic",
                  "own": {"request": "kenney-drop-002", "report": "none", "told": "bell"},
                  "kinds": {}, "desktop": false},
    });

    let shown = Shown::of(&before);

    assert_eq!(shown.choice, "default");
    // What it does not know is not an own sound; what it knows is.
    assert_eq!(
        shown.sound_own,
        [("told".to_owned(), "bell".to_owned())]
            .into_iter()
            .collect()
    );
    assert_eq!(shown.volume, 60);
}

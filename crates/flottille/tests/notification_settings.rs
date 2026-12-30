//! What rings, and when (#1003): the user's settings by kind and by project, the sound, the quiet
//! hours and Do not disturb, kept in `notifications.toml` and read by the daemon at every ring. A
//! private `dbus-daemon` with a fake notification server on it, a fake audio sink and the fake
//! ACP agent: never the machine's bus, nor its sound.

use crate::common;
use crate::desktop_notifications::{project, root};

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::desktop::{self, Bus, Notifications};
use common::mcp::{Answer, Mcp};
use serde_json::{Value, json};

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A user with a private bus, a notification server on it, a fake audio sink and a root session
/// of `app` with its first turn done; `None` when this machine has no `dbus-daemon`.
struct Desk {
    user: User,
    _bus: Bus,
    server: Notifications,
    played: PathBuf,
    mcp: Mcp,
}

fn desk(user: User) -> Option<Desk> {
    let bus = Bus::start(&user)?;
    let server = Notifications::start(&bus, &["actions", "body"]);
    let played = desktop::with_fake_audio(&user);
    project(&user);
    let (_, mcp) = root(&user, "hello");
    Some(Desk {
        user,
        _bus: bus,
        server,
        played,
        mcp,
    })
}

fn held_number(answer: Answer) -> u64 {
    assert!(!answer.error, "{}", answer.text);
    answer
        .text
        .split_once("request #")
        .unwrap_or_else(|| panic!("not held: {}", answer.text))
        .1
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

/// A request the gate holds for the user.
fn held(mcp: &Mcp) -> u64 {
    held_number(mcp.call("fs_read", json!({"path": ".env"})))
}

/// A report of the root session to the user.
fn report(mcp: &Mcp) {
    let answer = mcp.call("report", json!({"text": "Login fixed."}));
    assert!(!answer.error, "{}", answer.text);
}

fn rows(user: &User) -> Vec<Value> {
    user.call("notifications.list", json!({})).unwrap()["notifications"]
        .as_array()
        .unwrap()
        .clone()
}

fn kinds(user: &User) -> Vec<String> {
    rows(user)
        .iter()
        .map(|row| row["kind"].as_str().unwrap().to_owned())
        .collect()
}

fn set(user: &User, params: Value) -> Value {
    user.call("notifications.set_settings", params).unwrap()
}

fn refused(user: &User, params: Value) -> (String, String) {
    user.call("notifications.set_settings", params)
        .expect_err("the settings were refused")
}

fn settings(user: &User) -> Value {
    user.call("notifications.settings", json!({})).unwrap()
}

fn config(user: &User) -> PathBuf {
    user.path("config/flottille/notifications.toml")
}

/// The time of the day of the daemon's clock, in a test build: the quiet hours read it.
fn at(user: User, time: &str) -> User {
    user.with_env("FLOTTILLE_TEST_LOCAL_TIME", time)
}

#[test]
fn the_settings_say_what_rings_until_the_user_chooses_otherwise() {
    let user = User::with_fake_agent();

    let said = settings(&user);

    for kind in ["request", "question", "report", "failure"] {
        assert_eq!(said["kinds"][kind], "ring", "{kind}: {said}");
    }
    for kind in [
        "pull_request",
        "ticket",
        "paused",
        "vault",
        "daemon",
        "routine",
    ] {
        assert_eq!(said["kinds"][kind], "centre", "{kind}: {said}");
    }
    assert_eq!(said["sound"]["on"], true, "{said}");
    assert_eq!(said["sound"]["volume"], 100, "{said}");
    assert_eq!(said["sound"]["kinds"]["report"], true, "{said}");
    assert_eq!(said["sound"]["choice"], "default", "{said}");
    assert_eq!(said["sound"]["own"], json!({}), "{said}");
    assert_eq!(said["quiet"]["on"], false, "{said}");
    assert_eq!(said["do_not_disturb"]["on"], false, "{said}");
    assert_eq!(said["muted"], false, "{said}");
    assert_eq!(said["projects"], json!({}), "{said}");
    assert!(!config(&user).exists(), "nothing is written until a choice");
}

#[test]
fn a_choice_is_kept_in_the_configuration_folder_and_told_to_the_clients() {
    let user = User::with_fake_agent();
    let watch = user.watch(&[]);

    let said = set(
        &user,
        json!({"kinds": {"report": "centre", "ticket": "off"},
            "sound": {"on": true, "volume": 40, "kinds": {"report": false}},
            "quiet": {"on": true, "from": "22:00", "to": "08:00", "days": ["mon", "tue"]}}),
    );

    assert_eq!(said["kinds"]["report"], "centre", "{said}");
    assert_eq!(said["kinds"]["ticket"], "off", "{said}");
    assert_eq!(said["sound"]["volume"], 40, "{said}");
    assert_eq!(said["sound"]["kinds"]["report"], false, "{said}");
    assert_eq!(said["quiet"]["from"], "22:00", "{said}");
    assert_eq!(said["quiet"]["days"], json!(["mon", "tue"]), "{said}");
    let seen = watch.until(|event| event["name"] == "notifications.settings_changed");
    assert_eq!(seen.last().unwrap()["data"]["kinds"]["report"], "centre");
    // Another client reads the same; and the file is the one the user can edit by hand.
    assert_eq!(settings(&user), said);
    let text = std::fs::read_to_string(config(&user)).unwrap();
    assert!(text.contains("volume = 40"), "{text}");
    assert!(text.contains("report = \"centre\""), "{text}");
    // A choice that follows the default is not written: the default may change.
    set(&user, json!({"kinds": {"report": "default"}}));
    let text = std::fs::read_to_string(config(&user)).unwrap();
    assert!(!text.contains("report = \"centre\""), "{text}");
    assert_eq!(settings(&user)["kinds"]["report"], "ring");
}

#[test]
fn a_choice_that_makes_no_sense_is_refused_and_nothing_is_kept() {
    let user = User::with_fake_agent();
    project(&user);
    let bad = [
        json!({"kinds": {"nonsense": "ring"}}),
        json!({"kinds": {"report": "loud"}}),
        json!({"sound": {"volume": 101}}),
        json!({"sound": {"kinds": {"nonsense": true}}}),
        json!({"sound": {"choice": "foghorn"}}),
        json!({"sound": {"own": {"report": "foghorn"}}}),
        json!({"sound": {"own": {"report": "none"}}}),
        json!({"sound": {"own": {"nonsense": "bell"}}}),
        // A family of before is no longer a sound, nor is a sound of before chosen.
        json!({"sound": {"own": {"report": "foghorn-info"}}}),
        json!({"sound": {"choice": "soft-chime"}}),
        json!({"quiet": {"from": "25:00"}}),
        json!({"quiet": {"from": "22:00", "to": "22:00"}}),
        json!({"quiet": {"days": ["someday"]}}),
        json!({"quiet": {"days": []}}),
        json!({"project": "nope", "kinds": {"report": "ring"}}),
        json!({"unknown": true}),
        json!({}),
    ];
    for params in bad {
        let (code, _) = refused(&user, params.clone());
        assert_eq!(code, "invalid-params", "{params}");
    }
    assert!(!config(&user).exists());
}

#[test]
fn a_kind_set_to_centre_only_rings_no_desktop_notification() {
    let Some(desk) = desk(User::with_fake_agent()) else {
        return;
    };
    set(&desk.user, json!({"kinds": {"report": "centre"}}));

    report(&desk.mcp);
    let number = held(&desk.mcp);

    // The daemon follows the centre in order: the request ringing says the report was seen and
    // left alone, in the desktop and in the sound alike. It is kept in the centre.
    let told = desk.server.wait_for(1);
    assert_eq!(told[0].summary, format!("Request #{number} waits for you"));
    eventually("the sound", || !desktop::played(&desk.played).is_empty());
    assert_eq!(desktop::played(&desk.played), ["double-tap"]);
    assert_eq!(desk.server.notified().len(), 1);
    assert_eq!(kinds(&desk.user), ["report", "request"]);
}

#[test]
fn a_kind_set_to_off_leaves_nothing_in_the_centre() {
    let Some(desk) = desk(User::with_fake_agent()) else {
        return;
    };
    set(&desk.user, json!({"kinds": {"report": "off"}}));

    report(&desk.mcp);
    held(&desk.mcp);

    desk.server.wait_for(1);
    assert_eq!(kinds(&desk.user), ["request"]);
    assert_eq!(desk.server.notified().len(), 1);
}

#[test]
fn a_request_cannot_be_turned_off() {
    let Some(desk) = desk(User::with_fake_agent()) else {
        return;
    };

    for params in [
        json!({"kinds": {"request": "off"}}),
        json!({"kinds": {"question": "off"}}),
        json!({"project": "app", "kinds": {"request": "off"}}),
    ] {
        let (code, message) = refused(&desk.user, params);
        assert_eq!(code, "invalid-params");
        assert!(message.contains("needs you"), "{message}");
    }
    assert!(!config(&desk.user).exists());
    // Only its ringing can be lowered: it stays in the centre, silent.
    set(&desk.user, json!({"kinds": {"request": "centre"}}));
    let number = held(&desk.mcp);
    // The daemon follows the centre in order, by the settings it finds then: the report ringing says
    // that the request was seen, and left alone, before they change.
    report(&desk.mcp);
    let told = desk.server.wait_for(1);
    assert_eq!(told[0].hint("x-flottille-kind"), Some("report"), "{told:?}");
    set(&desk.user, json!({"kinds": {"request": "default"}}));
    let second = held(&desk.mcp);

    let told = desk.server.wait_for(2);
    assert_eq!(told[1].summary, format!("Request #{second} waits for you"));
    assert_eq!(desk.server.notified().len(), 2);
    let titles: Vec<String> = rows(&desk.user)
        .iter()
        .filter(|row| row["kind"] == "request")
        .map(|row| row["title"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        titles,
        [
            format!("Request #{number} waits for you"),
            format!("Request #{second} waits for you")
        ]
    );
}

#[test]
fn a_file_that_turns_a_request_off_is_refused_and_the_request_still_rings() {
    let user = User::with_fake_agent();
    std::fs::write(config(&user), "[kinds]\nrequest = \"off\"\n").unwrap();
    let Some(desk) = desk(user) else {
        return;
    };

    let (code, message) = desk
        .user
        .call("notifications.settings", json!({}))
        .unwrap_err();
    assert_eq!(code, "invalid-config");
    assert!(message.contains("notifications.toml"), "{message}");
    held(&desk.mcp);

    desk.server.wait_for(1);
}

#[test]
fn a_project_s_own_levels_are_its_kinds_in_the_file() {
    let user = User::with_fake_agent();
    project(&user);
    // As `docs/projects.md` says it: `[projects.<name>.kinds]`, written by hand.
    std::fs::write(
        config(&user),
        "[kinds]\nreport = \"centre\"\n\n[projects.app.kinds]\nreport = \"ring\"\n",
    )
    .unwrap();

    let said = settings(&user);
    assert_eq!(said["projects"]["app"]["report"], "ring", "{said}");
    assert_eq!(said["kinds"]["report"], "centre", "{said}");

    // And the daemon writes it so.
    set(
        &user,
        json!({"project": "app", "kinds": {"ticket": "centre"}}),
    );
    let text = std::fs::read_to_string(config(&user)).unwrap();
    assert!(text.contains("[projects.app.kinds]"), "{text}");
}

#[test]
fn a_file_that_cannot_be_read_is_said_in_the_log_and_in_settings() {
    let user = User::with_fake_agent();
    std::fs::write(config(&user), "[kinds\nreport = ").unwrap();
    let Some(desk) = desk(user) else {
        return;
    };

    // Settings says it, with the file.
    let (code, message) = desk
        .user
        .call("notifications.settings", json!({}))
        .unwrap_err();
    assert_eq!(code, "invalid-config");
    assert!(message.contains("notifications.toml"), "{message}");
    // A ring follows the defaults, and the log says why, once.
    held(&desk.mcp);
    held(&desk.mcp);
    desk.server.wait_for(2);
    eventually("the log said it", || {
        desktop::daemon_log(&desk.user).contains("notifications.toml")
    });
    let log = desktop::daemon_log(&desk.user);
    assert_eq!(log.matches("notifications.toml").count(), 1, "{log}");
}

#[test]
fn a_kind_without_sound_rings_silently() {
    let Some(desk) = desk(User::with_fake_agent()) else {
        return;
    };
    set(&desk.user, json!({"sound": {"kinds": {"request": false}}}));

    held(&desk.mcp);
    report(&desk.mcp);

    // The request rings, on the desktop, with no sound; the report's is the only one played.
    desk.server.wait_for(2);
    eventually("the report's sound", || {
        !desktop::played(&desk.played).is_empty()
    });
    assert_eq!(desktop::played(&desk.played), ["complete"]);
}

#[test]
fn the_sound_is_off_or_as_loud_as_the_user_says() {
    let Some(desk) = desk(User::with_fake_agent()) else {
        return;
    };
    set(&desk.user, json!({"sound": {"volume": 50}}));
    held(&desk.mcp);
    desk.server.wait_for(1);
    eventually("the sound", || !desktop::played(&desk.played).is_empty());
    assert_eq!(desktop::played(&desk.played), ["double-tap 0.5"]);

    set(&desk.user, json!({"sound": {"on": false}}));
    report(&desk.mcp);

    desk.server.wait_for(2);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(desktop::played(&desk.played), ["double-tap 0.5"]);
}

/// A desk whose notification server plays sounds itself, or not.
fn desk_that_sounds() -> Option<Desk> {
    let user = User::with_fake_agent();
    let bus = Bus::start(&user)?;
    let server = Notifications::start(&bus, &["actions", "body", "sound"]);
    let played = desktop::with_fake_audio(&user);
    project(&user);
    let (_, mcp) = root(&user, "hello");
    eventually("the daemon knows the desktop's sound", || {
        settings(&user)["sound"]["desktop"] == true
    });
    Some(Desk {
        user,
        _bus: bus,
        server,
        played,
        mcp,
    })
}

const SOUND_HINT: &str = "sound-name";

/// Past what the daemon takes the desktop's own sound to last (`sounds.rs`).
const DESKTOP_LASTS: Duration = Duration::from_millis(2_200);

fn sounds_file(user: &User) -> PathBuf {
    user.path("config/flottille/notification-sounds.toml")
}

#[test]
fn the_sounds_are_kept_where_0_7_1_does_not_look_and_only_once_chosen() {
    let user = User::with_fake_agent();
    // Another setting writes no sound.
    set(&user, json!({"sound": {"volume": 40}}));
    assert!(!sounds_file(&user).exists());

    set(
        &user,
        json!({"sound": {"choice": "celesta", "own": {"request": "bell"}}}),
    );

    // 0.7.1 refuses the whole file for a key of `[sound]` that it does not know.
    let text = std::fs::read_to_string(config(&user)).unwrap();
    for word in ["choice", "own", "celesta", "bell"] {
        assert!(!text.contains(word), "{word}: {text}");
    }
    assert!(text.contains("volume = 40"), "{text}");
    let sounds = std::fs::read_to_string(sounds_file(&user)).unwrap();
    assert!(sounds.contains("choice = \"celesta\""), "{sounds}");
    assert!(sounds.contains("request = \"bell\""), "{sounds}");
}

#[test]
fn a_sound_this_version_does_not_know_rings_as_the_default() {
    let Some(desk) = desk(User::with_fake_agent()) else {
        return;
    };
    set(&desk.user, json!({"kinds": {"ticket": "ring"}}));
    std::fs::write(sounds_file(&desk.user), "choice = \"foghorn\"\n").unwrap();

    let said = settings(&desk.user);
    assert_eq!(said["sound"]["choice"], "default", "{said}");
    assert_eq!(said["kinds"]["ticket"], "ring", "{said}");
    held(&desk.mcp);
    eventually("the default", || {
        desktop::played(&desk.played) == ["double-tap"]
    });

    // A file that cannot be read costs the sounds alone: what was chosen to ring still does.
    std::fs::write(sounds_file(&desk.user), "choice = ").unwrap();
    set_kinds_by_hand(&desk.user);
    report(&desk.mcp);
    held(&desk.mcp);
    eventually("the request still rings", || {
        desktop::played(&desk.played).len() == 2
    });
    let told = desk.server.wait_for(2);
    assert!(
        told.iter().all(|one| one.summary.starts_with("Request")),
        "the report was chosen for the centre: {told:?}"
    );
}

#[test]
fn a_sound_of_before_sent_by_an_older_machine_is_read_as_the_default_and_never_refused() {
    let user = User::with_fake_agent();
    set(
        &user,
        json!({"sound": {"choice": "celesta", "own": {"request": "bell"}}}),
    );

    // An older window or phone says a family, or a sound of a family, as it knew them.
    let said = set(
        &user,
        json!({"sound": {"choice": "minimal", "own": {"request": "zen-info"}}}),
    );
    assert_eq!(said["sound"]["choice"], "default", "{said}");
    assert_eq!(said["sound"]["own"], json!({}), "{said}");

    let said = set(
        &user,
        json!({"sound": {"choice": "celesta", "own": {"report": "kenney-drop-002"}}}),
    );
    assert_eq!(said["sound"]["choice"], "celesta", "{said}");
    assert_eq!(said["sound"]["own"], json!({}), "{said}");
}

#[test]
fn what_an_older_version_kept_is_read_as_the_default_and_left_in_its_file() {
    let user = User::with_fake_agent();
    set(&user, json!({"sound": {"volume": 40}}));
    std::fs::write(
        sounds_file(&user),
        "choice = \"cinematic\"\n\n[own]\nrequest = \"zen-info\"\nreport = \"bell\"\n",
    )
    .unwrap();

    let said = settings(&user);

    assert_eq!(said["sound"]["choice"], "default", "{said}");
    assert_eq!(said["sound"]["own"], json!({"report": "bell"}), "{said}");
    // Another choice leaves what the older version wrote to the older version.
    let said = set(&user, json!({"sound": {"own": {"report": "default"}}}));
    assert_eq!(said["sound"]["own"], json!({}), "{said}");
    let sounds = std::fs::read_to_string(sounds_file(&user)).unwrap();
    assert!(
        sounds.contains("cinematic") && sounds.contains("zen-info"),
        "{sounds}"
    );
}

/// The reports for the centre alone, written in the file as the user does.
fn set_kinds_by_hand(user: &User) {
    std::fs::write(config(user), "[kinds]\nreport = \"centre\"\n").unwrap();
}

#[test]
fn the_desktop_s_own_sound_plays_one_at_a_time() {
    let Some(desk) = desk_that_sounds() else {
        return;
    };
    set(
        &desk.user,
        json!({"sound": {"choice": "desktop", "own": {"report": "bright"}}}),
    );

    // A burst: each is shown, the first alone has the desktop's sound.
    held(&desk.mcp);
    held(&desk.mcp);
    report(&desk.mcp);
    let told = desk.server.wait_for(3);
    let hinted: Vec<bool> = told
        .iter()
        .map(|one| one.hints.contains_key(SOUND_HINT))
        .collect();
    assert_eq!(hinted, [true, false, false], "{told:?}");
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        desktop::played(&desk.played).is_empty(),
        "nor one of Flottille's over it"
    );

    // It has ended: the next has it again.
    std::thread::sleep(DESKTOP_LASTS);
    held(&desk.mcp);
    let told = desk.server.wait_for(4);
    assert!(told[3].hints.contains_key(SOUND_HINT), "{:?}", told[3]);
}

#[test]
fn with_the_default_a_request_and_a_report_ring_differently() {
    let Some(desk) = desk(User::with_fake_agent()) else {
        return;
    };
    set(&desk.user, json!({"sound": {"choice": "celesta"}}));
    set(&desk.user, json!({"sound": {"choice": "default"}}));

    held(&desk.mcp);
    eventually("the request's own", || {
        desktop::played(&desk.played) == ["double-tap"]
    });
    report(&desk.mcp);
    eventually("the report's own", || {
        desktop::played(&desk.played) == ["double-tap", "complete"]
    });
}

#[test]
fn the_default_chosen_with_a_preview_plays_the_message() {
    let user = User::with_fake_agent();
    let played = desktop::with_fake_audio(&user);

    let said = set(
        &user,
        json!({"sound": {"choice": "default", "preview": true}}),
    );

    assert_eq!(said["sound"]["choice"], "default", "{said}");
    eventually("its message", || desktop::played(&played) == ["message"]);
}

#[test]
fn a_kind_set_back_to_the_default_is_heard_as_it_now_rings() {
    let user = User::with_fake_agent();
    let played = desktop::with_fake_audio(&user);
    set(&user, json!({"sound": {"own": {"report": "bell"}}}));

    set(
        &user,
        json!({"sound": {"own": {"report": "default"}, "preview": true}}),
    );

    eventually("the default sound of a report", || {
        desktop::played(&played) == ["complete"]
    });
}

#[test]
fn a_kind_with_its_own_sound_rings_with_it_and_the_others_with_the_default() {
    let Some(desk) = desk(User::with_fake_agent()) else {
        return;
    };
    let said = set(
        &desk.user,
        json!({"sound": {"choice": "marimba", "own": {"request": "bright"}}}),
    );
    assert_eq!(said["sound"]["own"], json!({"request": "bright"}), "{said}");

    held(&desk.mcp);
    eventually("the request's own", || {
        desktop::played(&desk.played) == ["bright"]
    });
    report(&desk.mcp);
    eventually("the default for the report", || {
        desktop::played(&desk.played) == ["bright", "marimba"]
    });

    // The default again: its own is forgotten.
    let said = set(
        &desk.user,
        json!({"sound": {"own": {"request": "default"}}}),
    );
    assert_eq!(said["sound"]["own"], json!({}), "{said}");
}

#[test]
fn none_rings_silently() {
    let Some(desk) = desk(User::with_fake_agent()) else {
        return;
    };
    set(
        &desk.user,
        json!({"sound": {"choice": "none", "own": {"report": "bell"}}}),
    );

    held(&desk.mcp);
    desk.server.wait_for(1);
    report(&desk.mcp);

    // The request showed with no sound; the report has one of its own.
    desk.server.wait_for(2);
    eventually("the report's own", || {
        !desktop::played(&desk.played).is_empty()
    });
    assert_eq!(desktop::played(&desk.played), ["bell"]);
}

#[test]
fn each_of_the_24_sounds_can_be_chosen_and_is_the_one_that_plays() {
    let user = User::with_fake_agent();
    let played = desktop::with_fake_audio(&user);
    let names: Vec<&str> = flottille_core::notification_settings::SOUNDS
        .iter()
        .map(|(name, _)| *name)
        .collect();
    assert_eq!(names.len(), 24);

    for (at, name) in names.iter().enumerate() {
        let said = set(&user, json!({"sound": {"choice": name, "preview": true}}));
        assert_eq!(said["sound"]["choice"], *name, "{said}");
        eventually(name, || desktop::played(&played).len() == at + 1);
    }

    assert_eq!(desktop::played(&played), names);
}

#[test]
fn a_sound_chosen_with_a_preview_plays_once_at_the_set_volume() {
    let user = User::with_fake_agent();
    let played = desktop::with_fake_audio(&user);
    set(&user, json!({"sound": {"choice": "default", "volume": 50}}));
    assert!(
        desktop::played(&played).is_empty(),
        "no preview is asked for"
    );

    set(
        &user,
        json!({"sound": {"choice": "celesta", "preview": true}}),
    );
    eventually("the preview", || {
        desktop::played(&played) == ["celesta 0.5"]
    });
    // A kind's own is what is heard, and Do not disturb does not mute what was just asked for.
    set(&user, json!({"do_not_disturb": {"on": true}}));
    set(
        &user,
        json!({"sound": {"own": {"report": "pop"}, "preview": true}}),
    );
    eventually("the kind's preview", || {
        desktop::played(&played) == ["celesta 0.5", "pop 0.5"]
    });
    // Nothing to hear.
    set(&user, json!({"sound": {"choice": "none", "preview": true}}));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(desktop::played(&played).len(), 2);
}

#[test]
fn the_desktop_s_own_sound_is_the_one_its_server_plays() {
    let Some(desk) = desk_that_sounds() else {
        return;
    };
    set(
        &desk.user,
        json!({"sound": {"choice": "desktop", "own": {"report": "bright"}}}),
    );

    held(&desk.mcp);
    let told = desk.server.wait_for(1);
    assert!(told[0].hints.contains_key(SOUND_HINT), "{:?}", told[0]);
    assert!(desktop::played(&desk.played).is_empty(), "one sound, its");

    // Another kind's own is Flottille's, and the desktop plays none beside it. The desktop's has
    // ended: one sound at a time.
    std::thread::sleep(DESKTOP_LASTS);
    report(&desk.mcp);
    let told = desk.server.wait_for(2);
    assert!(!told[1].hints.contains_key(SOUND_HINT), "{:?}", told[1]);
    eventually("the report's own", || {
        desktop::played(&desk.played) == ["bright"]
    });

    // Its preview is a notification that does not stay.
    set(
        &desk.user,
        json!({"sound": {"choice": "desktop", "preview": true}}),
    );
    let told = desk.server.wait_for(3);
    assert!(told[2].hints.contains_key(SOUND_HINT), "{:?}", told[2]);
    assert!(told[2].hints.contains_key("transient"), "{:?}", told[2]);
}

#[test]
fn the_desktop_s_own_sound_is_the_default_where_the_desktop_plays_none() {
    // This server says no `sound`: it is not offered, and a file that asks for it still rings.
    let Some(desk) = desk(User::with_fake_agent()) else {
        return;
    };
    let said = set(&desk.user, json!({"sound": {"choice": "desktop"}}));
    assert_eq!(said["sound"]["desktop"], false, "{said}");

    held(&desk.mcp);

    let told = desk.server.wait_for(1);
    assert!(!told[0].hints.contains_key(SOUND_HINT), "{:?}", told[0]);
    eventually("the request's own", || {
        desktop::played(&desk.played) == ["double-tap"]
    });
}

#[test]
fn with_a_window_focused_the_desktop_s_own_sound_is_the_default() {
    let Some(desk) = desk_that_sounds() else {
        return;
    };
    set(&desk.user, json!({"sound": {"choice": "desktop"}}));
    let _window = desktop::Window::open(&desk.user, true, None);

    held(&desk.mcp);

    // The toast is the window's: the desktop is told nothing, so it plays nothing.
    eventually("the request's own", || {
        desktop::played(&desk.played) == ["double-tap"]
    });
    assert!(desk.server.notified().is_empty());
}

#[test]
fn a_project_s_own_setting_wins_over_the_default() {
    let Some(desk) = desk(User::with_fake_agent()) else {
        return;
    };
    // The default says the reports are for the centre; the project's own says they ring.
    set(&desk.user, json!({"kinds": {"report": "centre"}}));
    let said = set(
        &desk.user,
        json!({"project": "app", "kinds": {"report": "ring"}}),
    );
    assert_eq!(said["projects"]["app"]["report"], "ring", "{said}");
    assert_eq!(said["kinds"]["report"], "centre", "{said}");

    report(&desk.mcp);

    let told = desk.server.wait_for(1);
    assert_eq!(told[0].summary, "Reported");

    // It follows the default again: the next report does not ring.
    let said = set(
        &desk.user,
        json!({"project": "app", "kinds": {"report": "default"}}),
    );
    assert_eq!(said["projects"], json!({}), "{said}");
    report(&desk.mcp);
    let number = held(&desk.mcp);
    let told = desk.server.wait_for(2);
    assert_eq!(told[1].summary, format!("Request #{number} waits for you"));
    assert_eq!(desk.server.notified().len(), 2);
}

#[test]
fn quiet_hours_hold_the_rings_and_say_how_many_waited() {
    let user = at(User::with_fake_agent(), "Fri 23:30");
    let Some(desk) = desk(user) else {
        return;
    };
    let said = set(
        &desk.user,
        json!({"quiet": {"on": true, "from": "22:00", "to": "08:00"}}),
    );
    assert_eq!(said["muted"], true, "{said}");

    held(&desk.mcp);
    held(&desk.mcp);
    report(&desk.mcp);

    // Inside the range nothing rings, and everything is in the centre.
    eventually("the three rows", || rows(&desk.user).len() == 3);
    std::thread::sleep(Duration::from_millis(300));
    assert!(desk.server.notified().is_empty());
    assert!(desktop::played(&desk.played).is_empty());

    // The range ends (here: the user turns it off): the first ring says how many waited.
    let said = set(&desk.user, json!({"quiet": {"on": false}}));
    assert_eq!(said["muted"], false, "{said}");
    held(&desk.mcp);
    let told = desk.server.wait_for(1);
    assert!(told[0].body.contains("3 new while quiet"), "{:?}", told[0]);
    // Said once: the next ring does not repeat it.
    held(&desk.mcp);
    let told = desk.server.wait_for(2);
    assert!(!told[1].body.contains("while quiet"), "{:?}", told[1]);
}

#[test]
fn quiet_hours_are_the_days_the_user_chose_and_the_hours_of_their_clock() {
    // Saturday 07:00: inside 22:00-08:00 only as Friday night's end.
    let user = at(User::with_fake_agent(), "Sat 07:00");
    let range =
        |days: Value| json!({"quiet": {"on": true, "from": "22:00", "to": "08:00", "days": days}});

    assert_eq!(set(&user, range(json!(["fri"])))["muted"], true);
    assert_eq!(set(&user, range(json!(["sat"])))["muted"], false);
    assert_eq!(
        set(
            &user,
            json!({"quiet": {"days": ["fri", "sat"], "from": "08:00", "to": "20:00"}})
        )["muted"],
        false
    );
    // The same day, a range that does not cross midnight.
    assert_eq!(
        set(
            &user,
            json!({"quiet": {"days": ["sat"], "from": "06:00", "to": "08:00"}})
        )["muted"],
        true
    );
}

#[test]
fn do_not_disturb_for_an_hour_ends_by_itself() {
    let Some(desk) = desk(User::with_fake_agent()) else {
        return;
    };
    let until = now_ms() + 2_500;
    let said = set(
        &desk.user,
        json!({"do_not_disturb": {"on": true, "until": until}}),
    );
    assert_eq!(said["do_not_disturb"]["on"], true, "{said}");
    assert_eq!(said["do_not_disturb"]["until"], until, "{said}");
    assert_eq!(said["muted"], true, "{said}");

    held(&desk.mcp);
    eventually("the row", || rows(&desk.user).len() == 1);
    assert!(desk.server.notified().is_empty());

    // Nobody turned it off: its time is over.
    eventually("the end of it", || settings(&desk.user)["muted"] == false);
    assert_eq!(settings(&desk.user)["do_not_disturb"]["on"], false);
    held(&desk.mcp);
    let told = desk.server.wait_for(1);
    assert!(told[0].body.contains("1 new while quiet"), "{:?}", told[0]);
}

#[test]
fn do_not_disturb_until_turned_off_holds_every_ring() {
    let Some(desk) = desk(User::with_fake_agent()) else {
        return;
    };
    set(&desk.user, json!({"do_not_disturb": {"on": true}}));

    held(&desk.mcp);
    eventually("the row", || rows(&desk.user).len() == 1);
    std::thread::sleep(Duration::from_millis(300));
    assert!(desk.server.notified().is_empty());
    assert!(desktop::played(&desk.played).is_empty());

    let said = set(&desk.user, json!({"do_not_disturb": {"on": false}}));
    assert_eq!(said["muted"], false, "{said}");
    report(&desk.mcp);
    let told = desk.server.wait_for(1);
    assert!(told[0].body.contains("1 new while quiet"), "{:?}", told[0]);
}

#[test]
fn an_agent_cannot_change_the_notification_settings() {
    let user = User::with_fake_agent();
    project(&user);
    let (id, mcp) = root(&user, "hello");
    user.run(&["agent", "mode", &id, "full"]);

    // No tool of the agent's reaches them, and no action of a tool the agent has.
    let names = mcp.names();
    assert!(
        names.iter().all(|name| !name.contains("notification")),
        "{names:?}"
    );
    let called = mcp.call(
        "notifications",
        json!({"action": "set_settings", "kinds": {"report": "off"}}),
    );
    assert!(called.error, "{}", called.text);
    let project_tool = mcp.call(
        "project",
        json!({"action": "set_settings", "notifications": {"report": "off"}}),
    );
    assert!(project_tool.error, "{}", project_tool.text);
    assert!(!config(&user).exists());
    assert_eq!(settings(&user)["kinds"]["report"], "ring");
}

#[test]
fn the_command_line_reads_and_sets_them() {
    let user = User::with_fake_agent();
    project(&user);

    let output = user.run(&[
        "notifications",
        "settings",
        "--kind",
        "report=centre",
        "--sound-kind",
        "failure=off",
        "--sound-kind",
        "report=dutdut",
        "--sound",
        "celesta",
        "--volume",
        "70",
        "--quiet",
        "22:00-08:00",
        "--days",
        "mon,tue,wed",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let said: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(said["kinds"]["report"], "centre", "{said}");
    assert_eq!(said["sound"]["kinds"]["failure"], false, "{said}");
    assert_eq!(said["sound"]["volume"], 70, "{said}");
    assert_eq!(said["sound"]["choice"], "celesta", "{said}");
    assert_eq!(said["sound"]["own"], json!({"report": "dutdut"}), "{said}");
    assert_eq!(said["quiet"]["on"], true, "{said}");
    assert_eq!(said["quiet"]["to"], "08:00", "{said}");
    assert_eq!(
        said["quiet"]["days"],
        json!(["mon", "tue", "wed"]),
        "{said}"
    );

    let output = user.run(&[
        "notifications",
        "settings",
        "--project",
        "app",
        "--kind",
        "ticket=ring",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = user.run(&["notifications", "settings", "--dnd", "1h"]);
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("Do not disturb"), "{text}");

    let output = user.run(&["notifications", "settings"]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("Report"), "{text}");
    assert!(text.contains("centre only"), "{text}");
    assert!(text.contains("22:00–08:00"), "{text}");
    assert!(text.contains("Sound: on, Celesta, volume 70"), "{text}");
    assert!(text.contains("Sound of Report: Dutdut"), "{text}");
    assert!(text.contains("app: ticket rings"), "{text}");
    let said = settings(&user);
    assert_eq!(said["do_not_disturb"]["on"], true, "{said}");
    assert!(said["do_not_disturb"]["until"].is_number(), "{said}");

    let output = user.run(&["notifications", "settings", "--kind", "request=off"]);
    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("needs you"), "{said}");
}

#[test]
fn a_removed_project_takes_what_rings_with_it() {
    let user = User::with_fake_agent();
    project(&user);
    set(
        &user,
        json!({"project": "app", "kinds": {"report": "centre"}}),
    );
    assert_eq!(settings(&user)["projects"]["app"]["report"], "centre");

    user.call("project.remove", json!({"name": "app"})).unwrap();

    let said = settings(&user);
    assert!(said["projects"].get("app").is_none(), "{said}");
    let text = std::fs::read_to_string(config(&user)).unwrap_or_default();
    assert!(!text.contains("projects.app"), "{text}");
    // A new project of the same name starts at the default (its folder was never touched).
    user.call(
        "project.add",
        json!({"folder": user.path("work/app"), "name": "app"}),
    )
    .unwrap();
    let said = settings(&user);
    assert!(said["projects"].get("app").is_none(), "{said}");
}

#[test]
fn what_was_kept_quiet_survives_a_restart() {
    let user = at(User::with_fake_agent(), "Fri 23:30");
    let Some(desk) = desk(user) else {
        return;
    };
    set(
        &desk.user,
        json!({"quiet": {"on": true, "from": "22:00", "to": "08:00"}}),
    );
    held(&desk.mcp);
    held(&desk.mcp);
    eventually("the two rows", || rows(&desk.user).len() == 2);
    std::thread::sleep(Duration::from_millis(300));

    assert!(desk.user.run(&["daemon", "stop"]).status.success());
    // The agent of before went with the daemon: a root of the new one.
    let (_, mcp) = root(&desk.user, "hello again");
    set(&desk.user, json!({"quiet": {"on": false}}));
    held(&mcp);

    let told = desk.server.wait_for(1);
    assert!(told[0].body.contains("2 new while quiet"), "{:?}", told[0]);
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

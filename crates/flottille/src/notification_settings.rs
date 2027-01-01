//! What rings, and when (#1003, `docs/protocol.md`, "The notification settings methods"): the
//! user's choices by kind and by project, the sound, the quiet hours and Do not disturb, in
//! `notifications.toml` of the configuration folder, read at every ring so that a change applies
//! at once and a file edited by hand is what the daemon follows.
//!
//! No tool of an agent reaches them, and no proposal path: an agent that could lower what rings
//! could silence the user's own gate.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use flottille_core::notification_settings::{
    DAYS, Level, LocalTime, SOUND_KINDS, Settings, Sounds, local_time, may_be_off, minute_of,
};
use flottille_core::paths::Paths;
use flottille_core::store::now_ms;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::projects::Failure;
use crate::providers;

/// What a file of the settings says; the defaults when there is none.
fn read_file<T: Default>(
    file: &std::path::Path,
    parse: impl Fn(&str) -> Result<T, String>,
) -> Result<T, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => parse(&text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            Err(format!("{name}: {error}"))
        }
    }
}

/// What `notifications.toml` and `notification-sounds.toml` say.
pub fn read(paths: &Paths) -> Result<Settings, String> {
    let mut settings = read_file(&paths.notifications(), Settings::parse)?;
    settings.take(read_file(&paths.notification_sounds(), Sounds::parse)?);
    Ok(settings)
}

/// What the daemon follows: a file that cannot be read is the defaults', which ring what needs the
/// user. It is never silent: the log says why once for each reason, and `notifications.settings`
/// answers it to Settings.
pub fn load(paths: &Paths) -> Settings {
    static SAID: Mutex<Option<String>> = Mutex::new(None);
    // A file of sounds that cannot be read costs the sounds alone, never what rings.
    let (mut settings, mut why) = match read_file(&paths.notifications(), Settings::parse) {
        Ok(settings) => (settings, None),
        Err(why) => (Settings::default(), Some(why)),
    };
    match read_file(&paths.notification_sounds(), Sounds::parse) {
        Ok(sounds) => settings.take(sounds),
        Err(sounds) => why = why.or(Some(sounds)),
    }
    let mut said = SAID.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(why) = &why
        && said.as_ref() != Some(why)
    {
        eprintln!("flottille daemon: {why}: the defaults ring until it is fixed");
    }
    *said = why;
    settings
}

/// The user's clock. In a test build `FLOTTILLE_TEST_LOCAL_TIME` (`Fri 23:30`) says what it
/// reads; a release build reads nothing of the environment.
pub fn local_now(now: u64) -> LocalTime {
    cfg!(debug_assertions)
        .then(|| std::env::var("FLOTTILLE_TEST_LOCAL_TIME").ok())
        .flatten()
        .and_then(|text| {
            let (day, time) = text.split_once(' ')?;
            Some(LocalTime {
                day: DAYS.iter().position(|d| day.eq_ignore_ascii_case(d))?,
                minute: minute_of(time)?,
            })
        })
        .unwrap_or_else(|| local_time(now))
}

/// Whether nothing may ring now: Do not disturb, or inside the quiet hours.
pub fn muted(settings: &Settings) -> bool {
    let now = now_ms();
    settings.muted(now, local_now(now))
}

/// The settings as the protocol says them: every kind with what it does, so that no client keeps
/// its own list of defaults.
fn said(daemon: &Daemon, settings: &Settings) -> Value {
    let now = now_ms();
    let kinds: BTreeMap<&str, &str> = SOUND_KINDS
        .iter()
        .map(|kind| (*kind, settings.level(kind, None).word()))
        .collect();
    let sounds: BTreeMap<&str, bool> = SOUND_KINDS
        .iter()
        .map(|kind| (*kind, settings.sounds_for(kind)))
        .collect();
    json!({
        "kinds": kinds,
        "sound": {
            "on": settings.sound.on,
            "volume": settings.sound.volume,
            "choice": settings.chosen.choice(),
            "kinds": sounds,
            "own": settings.chosen.own(),
            "desktop": daemon.rings.desktop_sounds(),
        },
        "quiet": {
            "on": settings.quiet.on,
            "from": settings.quiet.from,
            "to": settings.quiet.to,
            "days": settings.quiet.days,
        },
        "do_not_disturb": {
            "on": settings.do_not_disturb.holds(now),
            "until": settings.do_not_disturb.until,
        },
        "projects": settings
            .projects
            .iter()
            .map(|(project, own)| (project.as_str(), &own.kinds))
            .collect::<BTreeMap<_, _>>(),
        "muted": settings.muted(now, local_now(now)),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    project: Option<String>,
    /// Kind by level: `ring`, `centre`, `off`, or `default` for what the defaults say.
    kinds: Option<BTreeMap<String, String>>,
    sound: Option<SoundSet>,
    quiet: Option<QuietSet>,
    do_not_disturb: Option<DndSet>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SoundSet {
    on: Option<bool>,
    volume: Option<u64>,
    choice: Option<String>,
    kinds: Option<BTreeMap<String, bool>>,
    /// Kind by sound, or `default` for the sound of every kind.
    own: Option<BTreeMap<String, String>>,
    /// Plays once what was chosen: a kind's own, else the sound of every kind.
    #[serde(default)]
    preview: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuietSet {
    on: Option<bool>,
    from: Option<String>,
    to: Option<String>,
    days: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DndSet {
    on: Option<bool>,
    until: Option<u64>,
}

fn invalid(message: impl Into<String>) -> Failure {
    Failure::new("invalid-params", message)
}

/// `settings` with what `set` changes; nothing is kept here, the caller writes the file once the
/// whole of it is checked. Answers the sound to play once and the kind it was chosen for (empty for
/// every kind), when a preview is asked for.
fn apply(
    daemon: &Daemon,
    settings: &mut Settings,
    set: Set,
) -> Result<Option<(String, String)>, Failure> {
    let Set {
        project,
        kinds,
        sound,
        quiet,
        do_not_disturb,
    } = set;
    if kinds.is_none() && sound.is_none() && quiet.is_none() && do_not_disturb.is_none() {
        return Err(invalid(
            "give kinds, sound, quiet or do_not_disturb to change",
        ));
    }
    if let Some(project) = &project {
        if kinds.is_none() || sound.is_some() || quiet.is_some() || do_not_disturb.is_some() {
            return Err(invalid(
                "a project has its own `kinds` only: the sound, the quiet hours and Do not \
                 disturb are for every project",
            ));
        }
        crate::projects::load_project(daemon, project)
            .map_err(|_| invalid(format!("there is no project {project}")))?;
    }
    for (kind, word) in kinds.into_iter().flatten() {
        if !SOUND_KINDS.contains(&kind.as_str()) {
            return Err(invalid(format!(
                "{kind} is not a kind of notification: {}",
                SOUND_KINDS.join(", ")
            )));
        }
        let level = match word.as_str() {
            "default" => None,
            word => Some(Level::from_word(word).ok_or_else(|| {
                invalid(format!(
                    "{word} is not what a kind does: ring, centre, off or default"
                ))
            })?),
        };
        if level == Some(Level::Off) && !may_be_off(&kind) {
            return Err(invalid(format!(
                "a {} needs you, so it cannot be off; only its ringing can be lowered to centre",
                kind.replace('_', " ")
            )));
        }
        match (&project, level) {
            (None, Some(level)) => {
                settings.kinds.insert(kind, level);
            }
            (None, None) => {
                settings.kinds.remove(&kind);
            }
            (Some(project), Some(level)) => {
                settings
                    .projects
                    .entry(project.clone())
                    .or_default()
                    .kinds
                    .insert(kind, level);
            }
            (Some(project), None) => {
                if let Some(own) = settings.projects.get_mut(project) {
                    own.kinds.remove(&kind);
                    if own.kinds.is_empty() {
                        settings.projects.remove(project);
                    }
                }
            }
        }
    }
    let mut preview = None;
    if let Some(sound) = sound {
        if let Some(on) = sound.on {
            settings.sound.on = on;
        }
        if let Some(volume) = sound.volume {
            settings.sound.volume = u8::try_from(volume)
                .ok()
                .filter(|volume| *volume <= 100)
                .ok_or_else(|| invalid("the volume is from 0 to 100"))?;
        }
        for (kind, on) in sound.kinds.into_iter().flatten() {
            if !SOUND_KINDS.contains(&kind.as_str()) {
                return Err(invalid(format!("{kind} is not a kind of notification")));
            }
            // A bot's message says it even when it is on: it would follow the reports else.
            match on && kind != "told" {
                true => settings.sound.kinds.remove(&kind),
                false => settings.sound.kinds.insert(kind, on),
            };
        }
        if let Some(choice) = sound.choice {
            settings.chosen.choose(&choice).map_err(invalid)?;
        }
        let mut heard = None;
        for (kind, own) in sound.own.into_iter().flatten() {
            let own = Some(own).filter(|own| own != "default");
            settings
                .chosen
                .choose_own(&kind, own.as_deref())
                .map_err(invalid)?;
            // A kind back to the default is heard as it now rings.
            heard = heard.or_else(|| {
                // A sound of before is the default, and is heard as such.
                let sound = match settings.chosen.own().get(kind.as_str()) {
                    Some(sound) => (*sound).to_owned(),
                    None => settings.chosen.choice().to_owned(),
                };
                Some((sound, kind))
            });
        }
        preview = sound
            .preview
            .then(|| heard.unwrap_or_else(|| (settings.chosen.choice().to_owned(), String::new())));
    }
    if let Some(quiet) = quiet {
        if let Some(on) = quiet.on {
            settings.quiet.on = on;
        }
        if let Some(from) = quiet.from {
            settings.quiet.from = from;
        }
        if let Some(to) = quiet.to {
            settings.quiet.to = to;
        }
        if let Some(days) = quiet.days {
            // In the week's order, each once.
            settings.quiet.days = DAYS
                .iter()
                .filter(|day| days.iter().any(|chosen| chosen == *day))
                .map(|day| (*day).to_owned())
                .collect();
            if let Some(unknown) = days.iter().find(|day| !DAYS.contains(&day.as_str())) {
                return Err(invalid(format!(
                    "{unknown} is not a day: {}",
                    DAYS.join(", ")
                )));
            }
        }
    }
    if let Some(dnd) = do_not_disturb {
        let on = dnd.on.unwrap_or(dnd.until.is_some());
        settings.do_not_disturb.on = on;
        settings.do_not_disturb.until = dnd.until.filter(|_| on);
    }
    settings.check().map_err(invalid)?;
    Ok(preview)
}

/// Writes `settings` to the file and tells the clients, answering what they now say.
fn save(daemon: &Daemon, settings: &Settings) -> Result<Value, Failure> {
    let paths = &daemon.paths;
    let text = settings.to_toml().map_err(invalid)?;
    std::fs::create_dir_all(&paths.config)
        .map_err(|e| Failure::new("unavailable", format!("{}: {e}", paths.config.display())))?;
    // The sounds' file is written once one was chosen, or something for a bot's message.
    let sounds = settings.sounds_file();
    if read_file(&paths.notification_sounds(), Sounds::parse).as_ref() != Ok(&sounds) {
        let text = sounds.to_toml().map_err(invalid)?;
        providers::write_in_place(&paths.notification_sounds(), &text)
            .map_err(|e| Failure::new("unavailable", format!("notification-sounds.toml: {e}")))?;
    }
    providers::write_in_place(&paths.notifications(), &text)
        .map_err(|e| Failure::new("unavailable", format!("notifications.toml: {e}")))?;
    let answer = said(daemon, settings);
    daemon
        .emit("notifications.settings_changed", answer.clone())
        .map_err(|error| Failure::new("unavailable", error.to_string()))?;
    Ok(answer)
}

/// A removed project takes its own levels with it: the project is its name, so a new one of that
/// name would otherwise inherit them. A file that cannot be read is left as it is, the user's to
/// fix; a removal is never failed for it.
pub fn forget_project(daemon: &Daemon, name: &str) {
    let _one = daemon
        .rings
        .settings_lock()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Ok(mut settings) = read(&daemon.paths) else {
        return;
    };
    if settings.projects.remove(name).is_none() {
        return;
    }
    if let Err(failure) = save(daemon, &settings) {
        eprintln!(
            "flottille daemon: the levels of the removed project {name} stay: {}",
            failure.message
        );
    }
}

/// Answers a `notifications.settings` or `notifications.set_settings` request of the user.
pub fn call(daemon: &Arc<Daemon>, method: &str, params: Value) -> Result<Value, Failure> {
    let paths = &daemon.paths;
    match method {
        "notifications.settings" => {
            let settings = read(paths).map_err(|e| Failure::new("invalid-config", e))?;
            Ok(said(daemon, &settings))
        }
        "notifications.set_settings" => {
            let set: Set = serde_json::from_value(params)?;
            // One change at a time: each reads the file the last wrote.
            let _one = daemon
                .rings
                .settings_lock()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut settings = read(paths).map_err(|e| Failure::new("invalid-config", e))?;
            let preview = apply(daemon, &mut settings, set)?;
            let answer = save(daemon, &settings)?;
            if let Some((sound, kind)) = preview {
                crate::rings::preview(daemon, &sound, &kind, settings.volume());
            }
            Ok(answer)
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

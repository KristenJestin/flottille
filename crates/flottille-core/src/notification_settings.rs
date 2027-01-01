//! What rings, and when (`docs/design.md` §10, §11): the user's settings for the notification
//! centre's kinds, by project, the sound, the quiet hours and Do not disturb, as
//! `notifications.toml` of the configuration folder keeps them.
//!
//! A notification is kept in the centre, rings there and on the desktop, or is not kept at all,
//! by its kind and its project; the daemon asks `Settings::level` for each row, and `muted`
//! whether anything may ring now. Nothing here reads a file or the clock but `local_time`: the
//! daemon does, so that a test chooses what it reads.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::notification::NEEDS_YOU;

/// The kinds of the centre, in the order a client lists them. A row's own kind maps to one of them
/// (`kind_of`). What the user chooses for is `SOUND_KINDS`, these and a bot's message.
pub const KINDS: &[&str] = &[
    "request",
    "question",
    "report",
    "failure",
    "pull_request",
    "ticket",
    "paused",
    "vault",
    "daemon",
    "routine",
    "incident",
];

/// Every sound Flottille ships (`assets/sounds/<name>.wav`), grouped by what it suits best (see
/// `group_label`): what the settings call each, and what a client does.
pub const SOUNDS: [(&str, &str); 24] = [
    ("message", "Message"),
    ("soft", "Soft"),
    ("toast", "Toast"),
    ("ping", "Ping"),
    ("instant", "Instant"),
    ("letter", "Letter"),
    ("question", "Question"),
    ("double-tap", "Double tap"),
    ("dutdut", "Dutdut"),
    ("bell", "Bell"),
    ("marimba", "Marimba"),
    ("pop", "Pop"),
    ("vibraphone", "Vibraphone"),
    ("triad", "Triad"),
    ("complete", "Complete"),
    ("plugged-in", "Plugged in"),
    ("going-up", "Going up"),
    ("bright", "Bright"),
    ("chime", "Chime"),
    ("error", "Error"),
    ("warning", "Warning"),
    ("battery-low", "Battery low"),
    ("going-down", "Going down"),
    ("celesta", "Celesta"),
];

/// What a sound is chosen as for every kind that has none of its own: each kind rings with its
/// default sound (`default_for`). A name of before (a family of sounds, a sound that is no more)
/// is read as this.
pub const DEFAULT_SOUND: &str = "default";

/// What a client calls the group a sound of `SOUNDS` is listed in: what it suits best.
pub fn group_label(sound: &str) -> &'static str {
    match sound {
        "message" | "soft" | "toast" | "ping" | "instant" | "letter" => "For a message",
        "question" | "double-tap" | "dutdut" | "bell" => "For a question",
        "error" | "warning" | "battery-low" | "going-down" | "celesta" => "For trouble",
        _ => "For good news",
    }
}

/// Whether `name` is one of the sounds of before, the families' (`zen`, `minimal`, `cinematic`,
/// `zen-mention`…) and Kenney's (`kenney-drop-002`…): an older Flottille still names them, and one
/// that does is read as the default, never refused.
pub fn is_of_before(name: &str) -> bool {
    ["zen", "minimal", "cinematic", "kenney"]
        .iter()
        .any(|before| {
            name.strip_prefix(before)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        })
}

/// The sound a notification of `row_kind` rings with until the user chooses another. The kinds
/// the user is not rung for by default (a routine, a pull request, a ticket, a pause, a
/// service, the daemon) have one for the day they are.
pub fn default_for(row_kind: &str) -> &'static str {
    match sound_kind_of(row_kind) {
        "told" => "message",
        "question" => "question",
        "request" => "double-tap",
        "vault" => "ping",
        "report" => "complete",
        "failure" | "incident" => "error",
        "routine" => "marimba",
        "pull_request" => "chime",
        "ticket" => "soft",
        "paused" | "daemon" => "warning",
        _ => "message",
    }
}

/// The one sound `choice` is for a notification of `row_kind`: the default of the kind for
/// `DEFAULT_SOUND`.
pub fn sound_for<'a>(choice: &'a str, row_kind: &str) -> &'a str {
    match choice {
        DEFAULT_SOUND => default_for(row_kind),
        choice => choice,
    }
}

/// The desktop's own sound, played by its notification server.
pub const DESKTOP_SOUND: &str = "desktop";

/// No sound: what rings is only seen.
pub const NO_SOUND: &str = "none";

/// What the user chooses a level and a sound for: each kind, and a bot's message, which does as a
/// report until something is chosen for it alone.
pub const SOUND_KINDS: &[&str] = &[
    "request",
    "question",
    "told",
    "report",
    "failure",
    "pull_request",
    "ticket",
    "paused",
    "vault",
    "daemon",
    "routine",
    "incident",
];

/// What a client calls a sound; `None` for what is none.
pub fn sound_label(sound: &str) -> Option<&'static str> {
    match sound {
        DESKTOP_SOUND => Some("The desktop's own"),
        NO_SOUND => Some("None"),
        name => SOUNDS
            .iter()
            .find(|(sound, _)| *sound == name)
            .map(|(_, label)| *label),
    }
}

/// The days, Monday first: the order of `Quiet::days`.
pub const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// What a kind does when it comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Kept in the centre, and rings: the desktop's notification or the window's toast, and a
    /// sound.
    Ring,
    /// Kept in the centre, nothing more.
    Centre,
    /// Not kept at all.
    Off,
}

impl Level {
    pub fn word(self) -> &'static str {
        match self {
            Level::Ring => "ring",
            Level::Centre => "centre",
            Level::Off => "off",
        }
    }

    pub fn from_word(word: &str) -> Option<Level> {
        match word {
            "ring" => Some(Level::Ring),
            "centre" => Some(Level::Centre),
            "off" => Some(Level::Off),
            _ => None,
        }
    }
}

/// What a client calls a kind: a request, a pause, what the daemon says of itself.
pub fn label(kind: &str) -> &'static str {
    match kind {
        "request" => "Request",
        "question" => "Question",
        "report" => "Report",
        "told" => "Bot's message",
        "failure" => "Failure",
        "pull_request" => "Pull request",
        "ticket" => "Ticket",
        "paused" => "Pause",
        "vault" => "Vault ask",
        "daemon" => "Daemon",
        "routine" => "Routine",
        "incident" => "Incident",
        _ => "Other",
    }
}

/// The kind of settings a row of the centre is of: what the daemon says of itself is one kind.
/// A kind no setting names (an extension's) is its own and has the default.
pub fn kind_of(row_kind: &str) -> &str {
    match row_kind {
        "unchecked" | "put_back" | "dropped" | "limit" => "daemon",
        // What stops the sessions of an account is told as a failure of theirs is.
        "usage_limit" => "failure",
        // What a bot tells the user is a result, as a session's report is.
        "told" => "report",
        other => other,
    }
}

/// The kind of sound (`SOUND_KINDS`) a row of the centre has: a bot's message sounds apart from the
/// reports it is one of.
fn sound_kind_of(row_kind: &str) -> &str {
    match row_kind {
        "told" => "told",
        other => kind_of(other),
    }
}

/// What a kind does until the user chooses: what needs them or tells them of a result rings, the
/// rest is kept in the centre.
pub fn default_level(kind: &str) -> Level {
    match kind {
        "request" | "question" | "report" | "failure" => Level::Ring,
        _ => Level::Centre,
    }
}

/// Whether a kind may be Off: not what waits for the user, whose ringing alone can be lowered.
pub fn may_be_off(kind: &str) -> bool {
    !NEEDS_YOU.contains(&kind)
}

/// The sound, globally and by kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SoundSettings {
    pub on: bool,
    /// From 0 to 100.
    pub volume: u8,
    /// The kinds that ring without a sound (`false`); the others follow `on`. A bot's message does as
    /// a report does, unless it is here too.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub kinds: BTreeMap<String, bool>,
}

impl Default for SoundSettings {
    fn default() -> Self {
        SoundSettings {
            on: true,
            volume: 100,
            kinds: BTreeMap::new(),
        }
    }
}

/// Which sounds the user chose, as `notification-sounds.toml` keeps them. A name this version does
/// not know (another version's) is kept, and read as the default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sounds {
    /// The sound of every kind that has none of its own: `DEFAULT_SOUND`, one of `SOUNDS`, the
    /// desktop's or none.
    #[serde(skip_serializing_if = "Option::is_none")]
    choice: Option<String>,
    /// The sound of a kind (`SOUND_KINDS`) that has its own; the others have `choice`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    own: BTreeMap<String, String>,
    /// What a bot's message does, apart from the reports. Kept here and not with the other kinds:
    /// 0.7.1 refuses the whole of `notifications.toml` for a kind it does not know.
    #[serde(skip_serializing_if = "is_default")]
    told: Told,
}

/// What is chosen for a bot's message alone, as `notification-sounds.toml` keeps it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Told {
    #[serde(skip_serializing_if = "Option::is_none")]
    level: Option<Level>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sound: Option<bool>,
    /// Each project's own level for it.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    projects: BTreeMap<String, Level>,
}

/// The kind of a bot's message.
const TOLD: &str = "told";

const SOUNDS_FILE: &str = "notification-sounds.toml";

impl Sounds {
    pub fn parse(text: &str) -> Result<Sounds, String> {
        toml::from_str(text).map_err(|error| format!("{SOUNDS_FILE}: {}", error.message()))
    }

    pub fn to_toml(&self) -> Result<String, String> {
        toml::to_string_pretty(self).map_err(|error| format!("{SOUNDS_FILE}: {error}"))
    }

    /// The sound of every kind that has none of its own.
    pub fn choice(&self) -> &str {
        self.choice
            .as_deref()
            .filter(|sound| *sound == DEFAULT_SOUND || sound_label(sound).is_some())
            .unwrap_or(DEFAULT_SOUND)
    }

    /// The sound of each kind that has its own.
    pub fn own(&self) -> BTreeMap<&str, &str> {
        self.own
            .iter()
            .filter(|(kind, sound)| check_own(kind, sound).is_ok())
            .map(|(kind, sound)| (kind.as_str(), sound.as_str()))
            .collect()
    }

    /// Chooses the sound of every kind that has none of its own. A sound of before is the default.
    pub fn choose(&mut self, sound: &str) -> Result<(), String> {
        let sound = if is_of_before(sound) {
            DEFAULT_SOUND
        } else {
            sound
        };
        if sound != DEFAULT_SOUND && sound_label(sound).is_none() {
            return Err(format!(
                "{sound} is not a sound: {DEFAULT_SOUND}, a sound ({}), {DESKTOP_SOUND} or {NO_SOUND}",
                SOUNDS.map(|(name, _)| name).join(", ")
            ));
        }
        self.choice = Some(sound.to_owned());
        Ok(())
    }

    /// Chooses the sound of a kind, `None` for the one of every kind, which a sound of before is.
    pub fn choose_own(&mut self, kind: &str, sound: Option<&str>) -> Result<(), String> {
        let sound = sound.filter(|sound| !is_of_before(sound));
        check_own(kind, sound.unwrap_or(DESKTOP_SOUND))?;
        match sound {
            Some(sound) => self.own.insert(kind.to_owned(), sound.to_owned()),
            None => self.own.remove(kind),
        };
        Ok(())
    }
}

/// Whether `kind` can have `sound` of its own: one sound, `DEFAULT_SOUND` being for every kind. A kind
/// with no sound is `SoundSettings::kinds`' to say: it is said once.
fn check_own(kind: &str, sound: &str) -> Result<(), String> {
    if !SOUND_KINDS.contains(&kind) {
        return Err(format!("{kind} is not a kind of notification"));
    }
    if sound == NO_SOUND || sound == DEFAULT_SOUND || sound_label(sound).is_none() {
        return Err(format!(
            "{sound} is not a sound of a kind: {}, {DESKTOP_SOUND} or default",
            SOUNDS.map(|(name, _)| name).join(", ")
        ));
    }
    Ok(())
}

/// A daily range in which nothing rings, on the days it starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Quiet {
    pub on: bool,
    /// `HH:MM`, on the user's clock.
    pub from: String,
    pub to: String,
    /// The days the range starts on, in `DAYS` order: Friday's 22:00–08:00 ends on Saturday
    /// morning.
    pub days: Vec<String>,
}

impl Default for Quiet {
    fn default() -> Self {
        Quiet {
            on: false,
            from: "22:00".into(),
            to: "08:00".into(),
            days: DAYS.iter().map(|day| (*day).to_owned()).collect(),
        }
    }
}

/// Do not disturb: until the user turns it off, or until a moment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DoNotDisturb {
    pub on: bool,
    /// When it ends by itself, in milliseconds since the epoch; none for until turned off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
}

impl DoNotDisturb {
    /// Whether it holds at `now`: a time that is over is no longer on, nobody has to turn it off.
    pub fn holds(&self, now: u64) -> bool {
        self.on && self.until.is_none_or(|until| now < until)
    }
}

/// A moment on the user's clock: the day of the week, Monday as 0, and the minute of the day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub day: usize,
    pub minute: u32,
}

/// `at` (milliseconds since the epoch) on the machine's clock, in its time zone.
pub fn local_time(at: u64) -> LocalTime {
    let Ok(at) = jiff::Timestamp::from_second((at / 1000) as i64) else {
        return LocalTime { day: 0, minute: 0 };
    };
    let local = at.to_zoned(jiff::tz::TimeZone::system());
    LocalTime {
        day: local.weekday().to_monday_zero_offset() as usize,
        minute: local.hour() as u32 * 60 + local.minute() as u32,
    }
}

/// The day `at` is on the user's clock: `2027-01-08`.
pub fn local_day(at: u64) -> String {
    let at = jiff::Timestamp::from_second((at / 1000) as i64).unwrap_or_default();
    at.to_zoned(jiff::tz::TimeZone::system()).date().to_string()
}

/// When "until tomorrow" ends, the morning the user's day begins: the next 08:00 on their clock.
pub fn next_morning(now: u64) -> u64 {
    const MORNING: u32 = 8 * 60;
    const DAY: u32 = 24 * 60;
    let minute = local_time(now).minute;
    let wait = match (MORNING + DAY - minute) % DAY {
        0 => DAY,
        wait => wait,
    };
    // From the start of the minute: seconds are not part of the clock a user reads.
    now - now % 60_000 + u64::from(wait) * 60_000
}

/// `HH:MM` as the minute of the day.
pub fn minute_of(time: &str) -> Option<u32> {
    let (hours, minutes) = time.split_once(':')?;
    let two = |part: &str| {
        (part.len() == 2 && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse::<u32>().ok())
            .flatten()
    };
    let (hours, minutes) = (two(hours)?, two(minutes)?);
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

impl Quiet {
    /// Whether the range holds at `at`.
    pub fn holds(&self, at: LocalTime) -> bool {
        let (Some(from), Some(to)) = (minute_of(&self.from), minute_of(&self.to)) else {
            return false;
        };
        let starts_on = |day: usize| self.days.iter().any(|d| d == DAYS[day % 7]);
        if !self.on {
            false
        } else if from < to {
            starts_on(at.day) && (from..to).contains(&at.minute)
        } else {
            // Across midnight: the evening belongs to the day it started on, the morning to the
            // day before.
            (at.minute >= from && starts_on(at.day)) || (at.minute < to && starts_on(at.day + 6))
        }
    }
}

/// When Do not disturb that holds until the day `date` (`2027-01-08`) ends: that morning, 08:00 on
/// the user's clock. `None` for what is no day.
pub fn morning_of(date: &str) -> Option<u64> {
    let day: jiff::civil::Date = date.parse().ok()?;
    let morning = day
        .at(8, 0, 0, 0)
        .to_zoned(jiff::tz::TimeZone::system())
        .ok()?;
    u64::try_from(morning.timestamp().as_millisecond()).ok()
}

/// What `notifications.toml` says: only what the user chose, the rest is the defaults.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// The levels the user chose, by kind; a kind not here has its default.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub kinds: BTreeMap<String, Level>,
    #[serde(skip_serializing_if = "is_default")]
    pub sound: SoundSettings,
    /// Which sounds, from a file of their own (`Sounds`).
    #[serde(skip)]
    pub chosen: Sounds,
    #[serde(skip_serializing_if = "is_default")]
    pub quiet: Quiet,
    #[serde(skip_serializing_if = "is_default")]
    pub do_not_disturb: DoNotDisturb,
    /// Each project's own levels: what is there wins over `kinds`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub projects: BTreeMap<String, ProjectLevels>,
}

/// What a project sets itself, `[projects.<name>.kinds]` (`docs/projects.md`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectLevels {
    pub kinds: BTreeMap<String, Level>,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

const FILE: &str = "notifications.toml";

impl Settings {
    /// Reads the text of `notifications.toml` and checks it.
    pub fn parse(text: &str) -> Result<Settings, String> {
        let settings: Settings =
            toml::from_str(text).map_err(|error| format!("{FILE}: {}", error.message()))?;
        settings.check()?;
        Ok(settings)
    }

    /// The text of the file: what differs from the defaults, but what is chosen for a bot's message,
    /// which `sounds_file` keeps.
    pub fn to_toml(&self) -> Result<String, String> {
        let mut kept = self.clone();
        kept.kinds.remove(TOLD);
        kept.sound.kinds.remove(TOLD);
        kept.projects.retain(|_, own| {
            own.kinds.remove(TOLD);
            !own.kinds.is_empty()
        });
        toml::to_string_pretty(&kept).map_err(|error| format!("{FILE}: {error}"))
    }

    /// What `notification-sounds.toml` keeps: the sounds, and what is chosen for a bot's message.
    pub fn sounds_file(&self) -> Sounds {
        let projects = self.projects.iter();
        Sounds {
            told: Told {
                level: self.kinds.get(TOLD).copied(),
                sound: self.sound.kinds.get(TOLD).copied(),
                projects: projects
                    .filter_map(|(name, own)| Some((name.clone(), *own.kinds.get(TOLD)?)))
                    .collect(),
            },
            ..self.chosen.clone()
        }
    }

    /// Takes what `notification-sounds.toml` says.
    pub fn take(&mut self, mut sounds: Sounds) {
        let told = std::mem::take(&mut sounds.told);
        let kind = || TOLD.to_owned();
        self.kinds.extend(told.level.map(|level| (kind(), level)));
        (self.sound.kinds).extend(told.sound.map(|on| (kind(), on)));
        for (project, level) in told.projects {
            let own = self.projects.entry(project).or_default();
            own.kinds.insert(kind(), level);
        }
        self.chosen = sounds;
    }

    /// Whether the settings can be kept: each kind known, a kind that waits for the user never
    /// Off, a volume from 0 to 100, a range that is a range, days that are days.
    pub fn check(&self) -> Result<(), String> {
        let levels = |what: &str, levels: &BTreeMap<String, Level>| {
            for (kind, level) in levels {
                if !SOUND_KINDS.contains(&kind.as_str()) {
                    return Err(format!("{FILE}: {what}{kind}: not a kind of notification"));
                }
                if *level == Level::Off && !may_be_off(kind) {
                    return Err(format!(
                        "{FILE}: {what}{kind}: a {} needs you, so it cannot be off; only its \
                         ringing can be lowered to centre",
                        kind.replace('_', " ")
                    ));
                }
            }
            Ok(())
        };
        levels("kinds.", &self.kinds)?;
        for (project, own) in &self.projects {
            levels(&format!("projects.{project}.kinds."), &own.kinds)?;
        }
        if self.sound.volume > 100 {
            return Err(format!("{FILE}: sound.volume: from 0 to 100"));
        }
        if let Some(kind) = self
            .sound
            .kinds
            .keys()
            .find(|kind| !SOUND_KINDS.contains(&kind.as_str()))
        {
            return Err(format!(
                "{FILE}: sound.kinds.{kind}: not a kind of notification"
            ));
        }
        let (from, to) = (minute_of(&self.quiet.from), minute_of(&self.quiet.to));
        match (from, to) {
            (Some(from), Some(to)) if from == to => {
                return Err(format!("{FILE}: quiet: from and to are the same time"));
            }
            (Some(_), Some(_)) => {}
            _ => {
                return Err(format!(
                    "{FILE}: quiet: times are HH:MM, from 00:00 to 23:59"
                ));
            }
        }
        if self.quiet.days.is_empty()
            || self
                .quiet
                .days
                .iter()
                .any(|day| !DAYS.contains(&day.as_str()))
        {
            return Err(format!(
                "{FILE}: quiet.days: one or more of {}",
                DAYS.join(", ")
            ));
        }
        Ok(())
    }

    /// What a notification of `row_kind` in `project` does.
    pub fn level(&self, row_kind: &str, project: Option<&str>) -> Level {
        let kind = kind_of(row_kind);
        let own = project.and_then(|project| self.projects.get(project));
        // What is chosen for a bot's message alone, else what is for the reports it is one of.
        let chosen = |kind: &str| {
            own.and_then(|own| own.kinds.get(kind))
                .or_else(|| self.kinds.get(kind))
        };
        let level = chosen(sound_kind_of(row_kind))
            .or_else(|| chosen(kind))
            .copied()
            .unwrap_or_else(|| default_level(kind));
        // A file edited by hand is checked when it is read; this is what holds if it was not.
        match level {
            Level::Off if !may_be_off(kind) => Level::Centre,
            level => level,
        }
    }

    /// Whether a notification of `row_kind` rings with a sound.
    pub fn sounds(&self, row_kind: &str) -> bool {
        self.sound.on && self.sounds_for(row_kind)
    }

    /// Whether `row_kind` has a sound while there are some.
    pub fn sounds_for(&self, row_kind: &str) -> bool {
        let kinds = &self.sound.kinds;
        kinds
            .get(sound_kind_of(row_kind))
            .or_else(|| kinds.get(kind_of(row_kind)))
            .copied()
            .unwrap_or(true)
    }

    /// The one sound a notification of `row_kind` rings with (never `DEFAULT_SOUND`), `None` when it
    /// rings silently.
    pub fn sound_of(&self, row_kind: &str) -> Option<&str> {
        let kind = sound_kind_of(row_kind);
        let own = self.chosen.own.get(kind).map(String::as_str);
        let sound = own
            .filter(|sound| check_own(kind, sound).is_ok())
            .unwrap_or_else(|| sound_for(self.chosen.choice(), kind));
        (self.sounds(row_kind) && self.sound.volume > 0 && sound != NO_SOUND).then_some(sound)
    }

    /// The volume sounds play at, from 0 to 1.
    pub fn volume(&self) -> f32 {
        f32::from(self.sound.volume) / 100.0
    }

    /// Whether nothing may ring now: Do not disturb, or inside the quiet hours.
    pub fn muted(&self, now: u64, local: LocalTime) -> bool {
        self.do_not_disturb.holds(now) || self.quiet.holds(local)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_user_did_not_choose_is_the_default() {
        let settings = Settings::default();
        for kind in ["request", "question", "report", "failure"] {
            assert_eq!(settings.level(kind, None), Level::Ring, "{kind}");
        }
        for kind in ["pull_request", "ticket", "paused", "vault", "routine", "x"] {
            assert_eq!(settings.level(kind, None), Level::Centre, "{kind}");
        }
        for row in ["unchecked", "put_back", "dropped", "limit"] {
            assert_eq!(settings.level(row, None), Level::Centre, "{row}");
        }
        assert_eq!(settings.level("usage_limit", None), Level::Ring);
        assert!(settings.sounds("report"));
        assert_eq!(settings.volume(), 1.0);
        assert_eq!(settings.to_toml().unwrap(), "");
    }

    #[test]
    fn a_project_s_own_level_wins_over_the_default_and_the_users() {
        let settings = Settings::parse(
            "[kinds]\nreport = \"centre\"\n\n[projects.app.kinds]\nreport = \"ring\"\nticket = \"off\"\n",
        )
        .unwrap();
        assert_eq!(settings.level("report", Some("app")), Level::Ring);
        assert_eq!(settings.level("report", Some("web")), Level::Centre);
        assert_eq!(settings.level("report", None), Level::Centre);
        assert_eq!(settings.level("ticket", Some("app")), Level::Off);
        assert_eq!(settings.level("ticket", Some("web")), Level::Centre);
    }

    #[test]
    fn what_waits_for_the_user_cannot_be_off_but_can_be_centre_only() {
        for kind in ["request", "question", "vault"] {
            let refused = Settings::parse(&format!("[kinds]\n{kind} = \"off\"\n")).unwrap_err();
            assert!(refused.contains("needs you"), "{refused}");
            let refused =
                Settings::parse(&format!("[projects.app.kinds]\n{kind} = \"off\"\n")).unwrap_err();
            assert!(refused.contains("needs you"), "{refused}");
        }
        let settings = Settings::parse("[kinds]\nrequest = \"centre\"\n").unwrap();
        assert_eq!(settings.level("request", None), Level::Centre);
        // Not checked, and still never off.
        let mut loose = Settings::default();
        loose.kinds.insert("request".into(), Level::Off);
        assert_eq!(loose.level("request", None), Level::Centre);
    }

    #[test]
    fn a_bot_s_message_does_as_a_report_until_it_is_chosen_for() {
        let settings =
            Settings::parse("[kinds]\nreport = \"centre\"\n\n[sound.kinds]\nreport = false\n")
                .unwrap();
        assert_eq!(settings.level("told", None), Level::Centre);
        assert!(!settings.sounds("told"));

        let settings = Settings::parse(
            "[kinds]\nreport = \"centre\"\ntold = \"ring\"\n\n[sound.kinds]\nreport = false\ntold = true\n",
        )
        .unwrap();
        assert_eq!(settings.level("told", None), Level::Ring);
        assert!(settings.sounds("told"));
        assert_eq!(settings.level("report", None), Level::Centre);
        assert!(!settings.sounds("report"));
    }

    #[test]
    fn a_day_do_not_disturb_ends_on_is_its_morning() {
        let morning = morning_of("2027-01-08").unwrap();
        assert_eq!(
            local_time(morning),
            LocalTime {
                day: 4,
                minute: 8 * 60
            }
        );
        for wrong in ["", "tomorrow", "2027-02-30", "08/01/2027"] {
            assert_eq!(morning_of(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_text_that_is_not_what_the_file_says_is_refused_with_its_key() {
        for (text, said) in [
            ("[kinds]\nnonsense = \"ring\"\n", "kinds.nonsense"),
            ("[kinds]\nreport = \"loud\"\n", "loud"),
            ("[sound]\nvolume = 101\n", "sound.volume"),
            ("[sound.kinds]\nnonsense = false\n", "sound.kinds.nonsense"),
            ("[quiet]\nfrom = \"25:00\"\n", "quiet"),
            ("[quiet]\nfrom = \"9:00\"\n", "quiet"),
            ("[quiet]\nfrom = \"10:00\"\nto = \"10:00\"\n", "same time"),
            ("[quiet]\ndays = [\"someday\"]\n", "quiet.days"),
            ("[quiet]\ndays = []\n", "quiet.days"),
            ("other = 1\n", "other"),
        ] {
            let refused = Settings::parse(text).unwrap_err();
            assert!(refused.starts_with("notifications.toml: "), "{refused}");
            assert!(refused.contains(said), "{text}: {refused}");
        }
    }

    #[test]
    fn the_file_keeps_what_differs_from_the_defaults_and_reads_back() {
        let mut settings = Settings::default();
        settings.kinds.insert("report".into(), Level::Centre);
        settings.sound.volume = 40;
        settings.sound.kinds.insert("report".into(), false);
        settings.quiet.on = true;
        settings.quiet.days = vec!["mon".into(), "fri".into()];
        settings.do_not_disturb = DoNotDisturb {
            on: true,
            until: Some(5),
        };
        settings.projects.insert(
            "app".into(),
            ProjectLevels {
                kinds: BTreeMap::from([("ticket".into(), Level::Ring)]),
            },
        );

        let text = settings.to_toml().unwrap();

        assert_eq!(Settings::parse(&text).unwrap(), settings, "{text}");
        assert!(!text.contains("ticket = \"centre\""), "{text}");
    }

    #[test]
    fn a_sound_is_off_by_kind_or_for_all() {
        let mut settings = Settings::default();
        settings.sound.kinds.insert("report".into(), false);
        assert!(!settings.sounds("report"));
        assert!(settings.sounds("request"));
        settings.sound.on = false;
        assert!(!settings.sounds("request"));
        settings.sound.on = true;
        settings.sound.volume = 25;
        assert_eq!(settings.volume(), 0.25);
    }

    const POP: &str = "pop";
    const BELL: &str = "bell";

    #[test]
    fn each_kind_rings_with_its_own_default_sound() {
        for (row_kind, sound) in [
            ("told", "message"),
            ("question", "question"),
            ("request", "double-tap"),
            ("vault", "ping"),
            ("report", "complete"),
            ("failure", "error"),
            ("usage_limit", "error"),
            ("incident", "error"),
            ("routine", "marimba"),
            ("pull_request", "chime"),
            ("ticket", "soft"),
            ("paused", "warning"),
            ("daemon", "warning"),
            ("unchecked", "warning"),
            ("put_back", "warning"),
            ("dropped", "warning"),
            ("x", "message"),
        ] {
            assert_eq!(
                Settings::default().sound_of(row_kind),
                Some(sound),
                "{row_kind}"
            );
        }
        for kind in SOUND_KINDS {
            assert!(
                SOUNDS.iter().any(|(name, _)| *name == default_for(kind)),
                "{kind}"
            );
        }
    }

    #[test]
    fn a_sound_chosen_alone_rings_for_every_kind_but_those_with_their_own() {
        let mut settings = Settings::default();
        settings.chosen.choose("celesta").unwrap();
        for kind in SOUND_KINDS {
            assert_eq!(settings.sound_of(kind), Some("celesta"), "{kind}");
        }
        settings.chosen.choose(DEFAULT_SOUND).unwrap();
        settings.chosen.choose_own("report", Some(POP)).unwrap();
        assert_eq!(settings.sound_of("report"), Some(POP));
        assert_eq!(settings.sound_of("request"), Some("double-tap"));
        // A kind has one sound: the default of each kind is for all of them.
        assert!(
            settings
                .chosen
                .choose_own("report", Some(DEFAULT_SOUND))
                .is_err()
        );
    }

    #[test]
    fn a_family_or_a_sound_of_before_is_the_default_and_is_kept() {
        for old in [
            "zen",
            "minimal",
            "cinematic",
            "zen-mention",
            "minimal-info",
            "cinematic-error",
            "kenney-drop-002",
            "soft-chime",
            "glass",
            "tick",
        ] {
            let text = format!("choice = \"{old}\"\n\n[own]\nreport = \"{old}\"\n");
            let settings = Settings {
                chosen: Sounds::parse(&text).unwrap(),
                ..Settings::default()
            };
            assert_eq!(settings.chosen.choice(), DEFAULT_SOUND, "{old}");
            assert_eq!(settings.sound_of("report"), Some("complete"), "{old}");
            assert_eq!(settings.sound_of("request"), Some("double-tap"), "{old}");
            assert!(settings.chosen.own().is_empty(), "{old}");
            assert_eq!(settings.chosen.to_toml().unwrap(), text);
        }
    }

    #[test]
    fn a_kind_rings_with_its_own_sound_or_the_default_and_none_is_silent() {
        let mut settings = Settings::default();
        settings.chosen.choose(NO_SOUND).unwrap();
        settings.chosen.choose_own("told", Some(POP)).unwrap();
        settings.chosen.choose_own("daemon", Some(BELL)).unwrap();
        assert_eq!(settings.sound_of("request"), None);
        assert_eq!(settings.sound_of("unchecked"), Some(BELL));
        // A bot's message has a sound apart from a session's report, and its silence.
        assert_eq!(settings.sound_of("told"), Some(POP));
        assert_eq!(settings.sound_of("report"), None);
        settings.sound.kinds.insert("report".into(), false);
        assert_eq!(settings.sound_of("told"), None);
        settings.sound.kinds.clear();
        settings.sound.volume = 0;
        assert_eq!(settings.sound_of("told"), None);
    }

    /// `notifications.toml` as 0.7.1 reads it: any other key is refused, and every setting of the
    /// file with it.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    struct File071 {
        #[serde(default)]
        kinds: BTreeMap<String, Level>,
        #[serde(default)]
        sound: Sound071,
        #[serde(default)]
        quiet: Quiet,
        #[serde(default)]
        do_not_disturb: DoNotDisturb,
        #[serde(default)]
        projects: BTreeMap<String, ProjectLevels>,
    }

    #[derive(Default, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    #[allow(dead_code)]
    struct Sound071 {
        on: bool,
        volume: u8,
        kinds: BTreeMap<String, bool>,
    }

    #[test]
    fn the_file_written_after_a_choice_of_sounds_is_still_read_by_0_7_1() {
        let mut settings = Settings::default();
        settings.kinds.insert("ticket".into(), Level::Ring);
        settings.sound.volume = 40;
        settings.sound.kinds.insert("report".into(), false);
        settings.chosen.choose("celesta").unwrap();
        settings.chosen.choose_own("request", Some(POP)).unwrap();

        let old: File071 = toml::from_str(&settings.to_toml().unwrap()).unwrap();

        assert_eq!(old.kinds["ticket"], Level::Ring);
        assert_eq!(old.sound.volume, 40);
        // The sounds are in their own file, and read back from it.
        let text = settings.chosen.to_toml().unwrap();
        assert_eq!(Sounds::parse(&text).unwrap(), settings.chosen, "{text}");
        assert_eq!(Sounds::default().to_toml().unwrap(), "");
    }

    #[test]
    fn what_is_chosen_for_a_bot_s_message_is_kept_where_0_7_1_does_not_look() {
        let mut settings = Settings::default();
        settings.kinds.insert("told".into(), Level::Centre);
        settings.kinds.insert("ticket".into(), Level::Ring);
        settings.sound.kinds.insert("told".into(), true);
        let own = ProjectLevels {
            kinds: BTreeMap::from([("told".into(), Level::Ring)]),
        };
        settings.projects.insert("site".into(), own);
        settings.chosen.choose_own("told", Some(POP)).unwrap();

        // 0.7.1 refuses a kind it does not know, and the whole file with it.
        let text = settings.to_toml().unwrap();
        assert!(!text.contains("told") && !text.contains("site"), "{text}");
        let old: File071 = toml::from_str(&text).unwrap();
        assert_eq!(old.kinds["ticket"], Level::Ring);

        let mut read = Settings::parse(&text).unwrap();
        let sounds = settings.sounds_file().to_toml().unwrap();
        read.take(Sounds::parse(&sounds).unwrap());
        assert_eq!(read, settings, "{sounds}");
    }

    #[test]
    fn a_sound_of_before_sent_by_an_older_machine_is_the_default_and_never_an_error() {
        let mut settings = Settings::default();
        settings.chosen.choose_own("request", Some(BELL)).unwrap();
        for old in [
            "zen",
            "minimal",
            "cinematic",
            "zen-mention",
            "kenney-drop-002",
        ] {
            settings.chosen.choose("celesta").unwrap();
            settings.chosen.choose(old).unwrap();
            assert_eq!(settings.chosen.choice(), DEFAULT_SOUND, "{old}");
            settings.chosen.choose_own("request", Some(BELL)).unwrap();
            settings.chosen.choose_own("request", Some(old)).unwrap();
            assert_eq!(settings.sound_of("request"), Some("double-tap"), "{old}");
            assert!(settings.chosen.own().is_empty(), "{old}");
        }
        // What is no name of before is still refused.
        for other in ["foghorn", "zenith", "minimalist", "kenneys"] {
            assert!(settings.chosen.choose(other).is_err(), "{other}");
        }
    }

    #[test]
    fn a_sound_of_another_version_is_the_default_and_is_kept() {
        let text = "choice = \"foghorn\"\n\n[own]\nreport = \"harp\"\nrequest = \"bell\"\n";
        let mut settings = Settings {
            chosen: Sounds::parse(text).unwrap(),
            ..Settings::default()
        };
        assert_eq!(settings.sound_of("question"), Some("question"));
        assert_eq!(settings.sound_of("report"), Some("complete"));
        assert_eq!(settings.sound_of("request"), Some(BELL));
        assert_eq!(settings.chosen.own(), BTreeMap::from([("request", BELL)]));
        // Another choice leaves them to the version that knows them.
        settings.chosen.choose_own("request", None).unwrap();
        let text = settings.chosen.to_toml().unwrap();
        assert!(text.contains("foghorn") && text.contains("harp"), "{text}");
        // Choosing one is strict.
        assert!(settings.chosen.choose("harp").is_err());
        assert!(settings.chosen.choose_own("report", Some("harp")).is_err());
        assert!(
            settings
                .chosen
                .choose_own("report", Some(NO_SOUND))
                .is_err()
        );
        assert!(settings.chosen.choose_own("nonsense", Some(BELL)).is_err());
    }

    #[test]
    fn each_kind_can_have_a_sound_and_each_sound_has_a_label_and_a_group() {
        for kind in KINDS {
            assert!(SOUND_KINDS.contains(kind), "{kind}");
        }
        for kind in SOUND_KINDS {
            assert_ne!(label(kind), "Other", "{kind}");
        }
        assert_eq!(sound_label("double-tap"), Some("Double tap"));
        assert_eq!(sound_label(DEFAULT_SOUND), None);
        assert_eq!(sound_label("zen"), None);
        assert_eq!(sound_label("foghorn"), None);
        assert_eq!(group_label("message"), "For a message");
        assert_eq!(group_label("dutdut"), "For a question");
        assert_eq!(group_label("triad"), "For good news");
        assert_eq!(group_label("celesta"), "For trouble");
    }

    fn quiet(from: &str, to: &str, days: &[&str]) -> Quiet {
        Quiet {
            on: true,
            from: from.into(),
            to: to.into(),
            days: days.iter().map(|day| (*day).to_owned()).collect(),
        }
    }

    fn at(day: usize, hours: u32, minutes: u32) -> LocalTime {
        LocalTime {
            day,
            minute: hours * 60 + minutes,
        }
    }

    #[test]
    fn a_range_across_midnight_holds_the_evening_and_the_morning_after() {
        let nights = quiet("22:00", "08:00", &["fri"]);
        assert!(nights.holds(at(4, 23, 30)), "Friday 23:30");
        assert!(nights.holds(at(4, 22, 0)), "Friday 22:00");
        assert!(nights.holds(at(5, 7, 59)), "Saturday 07:59");
        assert!(!nights.holds(at(5, 8, 0)), "Saturday 08:00");
        assert!(!nights.holds(at(4, 21, 59)), "Friday 21:59");
        assert!(
            !nights.holds(at(4, 7, 0)),
            "Friday morning belongs to Thursday"
        );
        assert!(!nights.holds(at(5, 23, 0)), "Saturday night is not chosen");
        // Sunday night into Monday morning wraps the week.
        assert!(quiet("22:00", "08:00", &["sun"]).holds(at(0, 7, 0)));
    }

    #[test]
    fn a_range_inside_a_day_holds_on_its_days_only() {
        let lunch = quiet("12:00", "14:00", &["mon", "tue"]);
        assert!(lunch.holds(at(0, 12, 0)));
        assert!(lunch.holds(at(1, 13, 59)));
        assert!(!lunch.holds(at(1, 14, 0)));
        assert!(!lunch.holds(at(2, 13, 0)));
        let mut off = lunch;
        off.on = false;
        assert!(!off.holds(at(0, 13, 0)));
    }

    #[test]
    fn do_not_disturb_holds_until_its_time_is_over() {
        let until = DoNotDisturb {
            on: true,
            until: Some(1000),
        };
        assert!(until.holds(999));
        assert!(!until.holds(1000));
        let forever = DoNotDisturb {
            on: true,
            until: None,
        };
        assert!(forever.holds(u64::MAX - 1));
        assert!(!DoNotDisturb::default().holds(0));
    }

    #[test]
    fn a_time_of_the_day_is_two_digits_a_colon_and_two_digits() {
        assert_eq!(minute_of("00:00"), Some(0));
        assert_eq!(minute_of("23:59"), Some(1439));
        for bad in ["24:00", "12:60", "9:00", "12:5", "ab:cd", "1200", ""] {
            assert_eq!(minute_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn tomorrow_ends_at_the_next_morning_on_the_clock_within_a_day() {
        let now = 1_700_000_123_456;
        let end = next_morning(now);
        assert!(end > now && end - now <= 24 * 3_600_000, "{now} {end}");
        assert_eq!(local_time(end).minute, 8 * 60);
    }

    #[test]
    fn the_local_time_is_a_day_and_a_minute() {
        let now = local_time(1_700_000_000_000);
        assert!(now.day < 7 && now.minute < 1440, "{now:?}");
    }
}

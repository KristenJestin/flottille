//! What rings, and when, chosen in the window (`docs/design.md` §10 and §11, #1003): the
//! Notifications of Settings (Do not disturb, what each kind does, its sound, the volume, the
//! quiet hours) and what rings in a project, its settings' Overview (its own level for each kind). The window writes nothing itself: a choice is the daemon's
//! (`notifications.set_settings`), and what is drawn is what the daemon says next
//! (`notifications.settings`), so that a change made anywhere, the command line included, is seen
//! at once (`notifications.settings_changed`).
//!
//! One view holds what the daemon said and sends the choices; the sections are drawn by functions
//! of it, so that each enters on its own in its page (`docs/reference/gpui.md`, "Motion").

use std::collections::BTreeMap;

use flottille_core::notification_settings::{
    DAYS, DEFAULT_SOUND, DESKTOP_SOUND, NO_SOUND, SOUND_KINDS, group_label, kind_of, may_be_off,
    next_morning, sound_for, sound_label,
};
use gpui_design_system::{
    Segmented, Skeleton, Toast, awaiting, palette, presence, presence_of, space, toast,
};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, TestSupportExt as _, div, px,
};
use serde_json::{Value, json};

use crate::a11y::Told as _;
use crate::actions::Command;
use crate::commands::{ShellOf, perform_later};
use crate::design::{Scale as _, radius};
use crate::sentences::say;

/// The volumes the select offers; the daemon's own, when it is another, is added.
pub const VOLUMES: [u64; 4] = [25, 50, 75, 100];

const HOUR_MS: u64 = 3_600_000;

/// What `notifications.settings` says, as the window draws it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// What each kind does by default: `ring`, `centre` or `off`.
    pub kinds: BTreeMap<String, String>,
    pub sound_on: bool,
    pub volume: u64,
    /// The sound of every kind that has none of its own.
    pub choice: String,
    /// The sound of each kind that has its own.
    pub sound_own: BTreeMap<String, String>,
    /// Whether the desktop has a sound of its own to play.
    pub desktop_sounds: bool,
    /// Whether each kind rings with its sound.
    pub sound_kinds: BTreeMap<String, bool>,
    pub quiet_on: bool,
    pub quiet_from: String,
    pub quiet_to: String,
    pub quiet_days: Vec<String>,
    /// Whether Do not disturb holds now, and when it ends by itself.
    pub dnd_on: bool,
    pub dnd_until: Option<u64>,
    /// What each project sets itself, by project and kind.
    pub projects: BTreeMap<String, BTreeMap<String, String>>,
    /// Whether nothing rings now: Do not disturb, or the quiet hours.
    pub muted: bool,
}

impl Shown {
    pub fn of(value: &Value) -> Shown {
        let words = |value: &Value| -> BTreeMap<String, String> {
            value
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(kind, word)| Some((kind.clone(), word.as_str()?.to_owned())))
                .collect()
        };
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        Shown {
            kinds: words(&value["kinds"]),
            sound_on: value["sound"]["on"] == true,
            volume: value["sound"]["volume"].as_u64().unwrap_or(100),
            // A name of before, or of another machine's version, is the default.
            choice: value["sound"]["choice"]
                .as_str()
                .filter(|choice| *choice == DEFAULT_SOUND || sound_label(choice).is_some())
                .unwrap_or(DEFAULT_SOUND)
                .to_owned(),
            sound_own: words(&value["sound"]["own"])
                .into_iter()
                .filter(|(_, sound)| sound_label(sound).is_some() && sound != NO_SOUND)
                .collect(),
            desktop_sounds: value["sound"]["desktop"] == true,
            sound_kinds: value["sound"]["kinds"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(kind, on)| (kind.clone(), *on != false))
                .collect(),
            quiet_on: value["quiet"]["on"] == true,
            quiet_from: text(&value["quiet"]["from"]),
            quiet_to: text(&value["quiet"]["to"]),
            quiet_days: value["quiet"]["days"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|day| day.as_str().map(str::to_owned))
                .collect(),
            dnd_on: value["do_not_disturb"]["on"] == true,
            dnd_until: value["do_not_disturb"]["until"].as_u64(),
            projects: value["projects"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(project, own)| (project.clone(), words(own)))
                .collect(),
            muted: value["muted"] == true,
        }
    }

    /// What a kind does by default, `centre` for a kind the daemon did not say; a daemon of before
    /// says none for a bot's message, which is a report there.
    pub fn level(&self, kind: &str) -> &str {
        self.kinds
            .get(kind)
            .or_else(|| self.kinds.get(kind_of(kind)))
            .map_or("centre", String::as_str)
    }

    /// What a project sets for a kind itself, if it does.
    pub fn own(&self, project: &str, kind: &str) -> Option<&str> {
        self.projects.get(project)?.get(kind).map(String::as_str)
    }

    /// Whether a kind rings with its sound.
    pub fn sounds(&self, kind: &str) -> bool {
        self.sound_kinds
            .get(kind)
            .or_else(|| self.sound_kinds.get(kind_of(kind)))
            .copied()
            .unwrap_or(true)
    }

    /// What a kind does when it comes, in one word: its sound, else [`SILENT`], [`KEPT`] or [`OFF`].
    pub fn heard_as(&self, kind: &str) -> &str {
        match self.level(kind) {
            "ring" => {}
            "off" => return OFF,
            _ => return KEPT,
        }
        let own = self.sound_own.get(kind).map(String::as_str);
        let sound = own.unwrap_or_else(|| sound_for(&self.choice, kind));
        match self.sound_on && self.sounds(kind) && sound != NO_SOUND {
            true => sound,
            false => SILENT,
        }
    }

    /// What is asked of the daemon for `kind` to do `heard`, a word of [`Self::heard_as`]. The
    /// other kinds go on as they are: with the sound off for all, only this one has one again, and a
    /// bot's message, which does as a report until it is chosen for, keeps what it does.
    pub fn hears(&self, kind: &str, heard: &str) -> Value {
        let mut kinds = BTreeMap::new();
        let mut sounds = BTreeMap::new();
        // A daemon of before knows no level of its own for a bot's message.
        if kind == "report" && self.kinds.contains_key("told") {
            kinds.insert("told", self.level("told"));
            sounds.insert("told", self.sounds("told"));
        }
        let mut patch = json!({});
        match heard {
            OFF => _ = kinds.insert(kind, "off"),
            KEPT => _ = kinds.insert(kind, "centre"),
            SILENT => {
                kinds.insert(kind, "ring");
                sounds.insert(kind, false);
            }
            sound => {
                kinds.insert(kind, "ring");
                if !self.sound_on {
                    sounds.extend(SOUND_KINDS.iter().map(|kind| (*kind, false)));
                    patch["sound"]["on"] = true.into();
                }
                sounds.insert(kind, true);
                patch["sound"]["own"] = json!({kind: sound});
                patch["sound"]["preview"] = true.into();
            }
        }
        patch["kinds"] = json!(kinds);
        if !sounds.is_empty() {
            patch["sound"]["kinds"] = json!(sounds);
        }
        patch
    }

    /// The choice of [`Dnd`] that holds at `now`.
    pub fn dnd(&self, now: u64) -> Dnd {
        match self.dnd_until {
            _ if !self.dnd_on => Dnd::Off,
            None => Dnd::UntilOff,
            // It is over, and the daemon was not asked since.
            Some(until) if until <= now => Dnd::Off,
            Some(until) if until == next_morning(now) => Dnd::Tomorrow,
            Some(until) if until <= now + HOUR_MS => Dnd::Hour,
            Some(_) => Dnd::Day,
        }
    }

    /// What is said under Do not disturb.
    pub fn dnd_line(&self, at: impl Fn(u64) -> (u32, u32)) -> String {
        match (self.dnd_on, self.dnd_until) {
            (true, Some(until)) => {
                let (hours, minutes) = at(until);
                say!(
                    "settings.notifications.dnd.until",
                    time = format!("{hours:02}:{minutes:02}")
                )
            }
            (true, None) => say!("settings.notifications.dnd.until_you").to_owned(),
            (false, _) => say!("settings.notifications.dnd.off").to_owned(),
        }
    }
}

/// What a kind does when it rings with no sound, when it is only kept, and when it is not even kept:
/// the words of [`Shown::heard_as`] beside the names of the sounds.
pub const SILENT: &str = "silent";
pub const KEPT: &str = "kept";
pub const OFF: &str = "off";

/// How long Do not disturb lasts, as the page of the settings offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dnd {
    Off,
    Hour,
    Tomorrow,
    /// Until the morning of a day: a holiday.
    Day,
    UntilOff,
}

/// The words of a level.
pub fn words_of(level: &str) -> &'static str {
    match level {
        "ring" => say!("settings.notifications.levels.ring"),
        "centre" => say!("settings.notifications.levels.no_ring"),
        _ => say!("common.is_off"),
    }
}

/// `HH:MM` at every half hour, and `current` when it is another.
pub fn times(current: &str) -> Vec<String> {
    let mut times: Vec<String> = (0..48)
        .map(|half| format!("{:02}:{:02}", half / 2, half % 2 * 30))
        .collect();
    if !current.is_empty() && !times.iter().any(|time| time == current) {
        times.push(current.to_owned());
        times.sort();
    }
    times
}

/// The volumes to choose from, and the daemon's when it is another.
pub fn volumes(current: u64) -> Vec<u64> {
    let mut volumes = VOLUMES.to_vec();
    if !volumes.contains(&current) {
        volumes.push(current);
        volumes.sort_unstable();
    }
    volumes
}

/// What Do not disturb is asked to be when it is turned on or off, at `now`: with no end,
/// for an hour (1), or until tomorrow morning (2).
pub fn dnd_patch(on: bool, how: usize, now: u64) -> Value {
    match (on, how) {
        (false, _) => json!({"do_not_disturb": {"on": false}}),
        (true, 1) => json!({"do_not_disturb": {"on": true, "until": now + HOUR_MS}}),
        (true, 2) => json!({"do_not_disturb": {"on": true, "until": next_morning(now)}}),
        (true, _) => json!({"do_not_disturb": {"on": true}}),
    }
}

/// The view that holds what the daemon said and sends the choices: the settings', or one
/// project's.
pub struct NotificationSettings {
    shell: ShellOf,
    /// The project whose own levels it sets; every project's defaults when none.
    project: Option<String>,
    shown: Option<Shown>,
    /// Why the daemon could not say them.
    problem: Option<SharedString>,
    /// The page of the settings asks which day Do not disturb ends on.
    pub(crate) choosing_day: bool,
}

impl NotificationSettings {
    pub fn new(shell: ShellOf, project: Option<String>) -> Self {
        Self {
            shell,
            project,
            shown: None,
            problem: None,
            choosing_day: false,
        }
    }

    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    pub fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// Asks the daemon.
    pub fn read(&self, cx: &mut Context<Self>) {
        perform_later(&self.shell, Command::NotificationSettingsRead, cx);
    }

    /// The daemon's answer to a read or a choice: what it keeps now. A choice it refused is a
    /// toast, and the controls stay as the daemon last said them.
    pub fn answered(&mut self, said: Result<Shown, String>, written: bool, cx: &mut Context<Self>) {
        match said {
            Ok(shown) => {
                self.shown = Some(shown);
                self.problem = None;
            }
            Err(why) if written => toast(
                Toast::failure(say!("settings.notifications.not_changed")).detail(why),
                cx,
            ),
            Err(why) if self.shown.is_none() => self.problem = Some(why.into()),
            Err(_) => {}
        }
        cx.notify();
    }

    fn write(&self, params: Value, cx: &mut Context<Self>) {
        perform_later(&self.shell, Command::NotificationSettingsSet { params }, cx);
    }

    /// What a kind does, here: the default's, or this project's own (`default` follows the
    /// default again).
    pub fn set_kind(&mut self, kind: &str, word: &str, cx: &mut Context<Self>) {
        let params = match &self.project {
            Some(project) => json!({"project": project, "kinds": {kind: word}}),
            None => json!({"kinds": {kind: word}}),
        };
        self.write(params, cx);
    }

    /// The sound of a kind, or `default` for the one of every kind, heard once.
    pub fn set_own_sound(&mut self, kind: &str, sound: &str, cx: &mut Context<Self>) {
        self.write(
            json!({"sound": {"own": {kind: sound}, "preview": true}}),
            cx,
        );
    }

    /// What a kind does when it comes, a word of [`Shown::heard_as`]; a sound is heard once.
    pub fn set_heard(&mut self, kind: &str, heard: &str, cx: &mut Context<Self>) {
        if let Some(shown) = &self.shown {
            self.write(shown.hears(kind, heard), cx);
        }
    }

    /// Plays once what `kind` rings with, and changes nothing: its own sound is chosen again, or the
    /// default's when it has none.
    pub fn listen(&mut self, kind: &str, cx: &mut Context<Self>) {
        let own = (self.shown.as_ref()).and_then(|shown| shown.sound_own.get(kind));
        let own = own.map_or(DEFAULT_SOUND, String::as_str).to_owned();
        self.set_own_sound(kind, &own, cx);
    }

    /// How loud every sound is, heard once.
    pub fn set_volume_heard(&mut self, volume: u64, cx: &mut Context<Self>) {
        self.write(json!({"sound": {"volume": volume, "preview": true}}), cx);
    }

    /// Do not disturb for one of [`Dnd`]; a day is asked first, and chosen by [`Self::set_dnd_day`].
    pub fn set_dnd(&mut self, dnd: Dnd, cx: &mut Context<Self>) {
        self.choosing_day = dnd == Dnd::Day;
        let now = crate::shell::now_ms();
        match dnd {
            Dnd::Off => self.write(dnd_patch(false, 0, now), cx),
            Dnd::Hour => self.write(dnd_patch(true, 1, now), cx),
            Dnd::Tomorrow => self.write(dnd_patch(true, 2, now), cx),
            Dnd::UntilOff => self.write(dnd_patch(true, 0, now), cx),
            Dnd::Day => {}
        }
        cx.notify();
    }

    /// Do not disturb until `until`, the morning of the day chosen.
    pub fn set_dnd_day(&mut self, until: u64, cx: &mut Context<Self>) {
        self.choosing_day = false;
        self.write(json!({"do_not_disturb": {"on": true, "until": until}}), cx);
        cx.notify();
    }

    pub fn set_quiet_on(&mut self, on: bool, cx: &mut Context<Self>) {
        self.write(json!({"quiet": {"on": on}}), cx);
    }

    /// The start (`from`) or the end of the range.
    pub fn set_quiet_time(&mut self, from: bool, time: &str, cx: &mut Context<Self>) {
        let key = if from { "from" } else { "to" };
        self.write(json!({"quiet": {key: time}}), cx);
    }

    /// A day the range starts on, added or taken off.
    pub fn set_quiet_day(&mut self, day: &str, on: bool, cx: &mut Context<Self>) {
        let Some(shown) = &self.shown else {
            return;
        };
        let days: Vec<&str> = DAYS
            .iter()
            .copied()
            .filter(|each| match *each == day {
                true => on,
                false => shown.quiet_days.iter().any(|chosen| chosen == each),
            })
            .collect();
        self.write(json!({"quiet": {"days": days}}), cx);
    }
}

fn id(part: impl AsRef<str>) -> ElementId {
    ElementId::Name(format!("notify-{}", part.as_ref()).into())
}

/// A section's controls once the daemon said them: its skeleton fades into them, and when the
/// daemon cannot say them, the skeleton folds away and why unfolds in their place. Controls that
/// come after such a line unfold in turn.
pub(crate) fn waiting(
    section: &'static str,
    view: &NotificationSettings,
    content: impl IntoElement,
    cx: &App,
) -> gpui_kit::AnyElement {
    let p = palette(cx);
    let problem = view.problem.clone().filter(|_| view.shown.is_none());
    div()
        .flex()
        .flex_col()
        .child(presence_of(
            id(format!("{section}-problem-block")),
            problem.clone(),
            move |why| {
                div()
                    .id(id(format!("{section}-problem")))
                    .reads(why.clone())
                    .text_detail()
                    .text_color(p.fail)
                    .child(why)
                    .test_support()
                    .into_any_element()
            },
        ))
        .child(awaiting(
            id(format!("{section}-waiting")),
            view.shown.is_none() && problem.is_none(),
            Skeleton::new(id(format!("{section}-skeleton"))).h(px(96.)),
            presence(
                id(format!("{section}-content")),
                view.shown.is_some(),
                content,
            ),
        ))
        .into_any_element()
}

/// How a kind rings in a project, a line of its settings: as every project, or its own level.
pub(crate) fn project_line(
    view: &Entity<NotificationSettings>,
    kind: &str,
    shell: &crate::commands::ShellOf,
    cx: &App,
) -> AnyElement {
    let read = view.read(cx);
    let (Some(shown), Some(project)) = (&read.shown, read.project()) else {
        return div().into_any_element();
    };
    let Some((name, place)) = crate::settings::subjects::notifications::kind(kind) else {
        return div().into_any_element();
    };
    let levels = project_levels(kind);
    let said = |level: &str| {
        let found = levels.iter().find(|(key, _)| *key == level);
        found.map_or("", |(_, words)| *words)
    };
    let everywhere = shown.level(kind);
    let own = shown.own(project, kind);
    let now = own.unwrap_or(everywhere);
    let at = levels.iter().position(|(key, _)| *key == now);
    let keys: Vec<&'static str> = levels.iter().map(|(key, _)| *key).collect();
    let (chooses, follows) = (view.downgrade(), view.downgrade());
    let (chosen, followed) = (kind.to_owned(), kind.to_owned());
    let id = format!("notify-project-{kind}");
    let control = Segmented::new(
        ElementId::Name(id.clone().into()),
        name(),
        levels.clone(),
        at.unwrap_or_default(),
    )
    .on_choose(move |at, _, cx| {
        chooses
            .update(cx, |this, cx| this.set_kind(&chosen, keys[at], cx))
            .ok();
    });
    let at = crate::settings::Reveal::Line("notifications", place);
    crate::settings::own::Own::new(id, name(), own.is_some(), said(everywhere))
        .base(shell, at)
        .on_follow(move |_, cx| {
            follows
                .update(cx, |this, cx| this.set_kind(&followed, "default", cx))
                .ok();
        })
        .line(control, cx)
        .into_any_element()
}

/// The levels of a kind in a project, in a word each.
fn project_levels(kind: &str) -> Vec<(&'static str, &'static str)> {
    let ring = say!("project_settings.overview.ring");
    let silent = say!("project_settings.overview.silent");
    let mut levels = vec![("ring", ring), ("centre", silent)];
    if may_be_off(kind) {
        levels.push(("off", say!("common.is_off")));
    }
    levels
}

/// A day as the page says it.
pub fn day_label(day: &str) -> &'static str {
    match day {
        "mon" => say!("days.mon"),
        "tue" => say!("days.tue"),
        "wed" => say!("days.wed"),
        "thu" => say!("days.thu"),
        "fri" => say!("days.fri"),
        "sat" => say!("days.sat"),
        _ => say!("days.sun"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the daemon says before anything is chosen, with what `change` makes of it.
    fn shown(change: impl FnOnce(&mut Shown)) -> Shown {
        let level = |kind: &&str| match *kind {
            "request" | "question" | "report" | "told" | "failure" => "ring",
            _ => "centre",
        };
        let mut shown = Shown {
            kinds: (SOUND_KINDS.iter())
                .map(|kind| ((*kind).to_owned(), level(kind).to_owned()))
                .collect(),
            sound_on: true,
            volume: 100,
            choice: DEFAULT_SOUND.into(),
            ..Shown::default()
        };
        change(&mut shown);
        shown
    }

    #[test]
    fn a_kind_says_its_sound_or_that_it_has_none_or_no_message() {
        let now = shown(|_| {});
        assert_eq!(now.heard_as("told"), "message");
        assert_eq!(now.heard_as("report"), "complete");
        assert_eq!(now.heard_as("routine"), KEPT);

        // What a version of before kept: one sound for all, one of its own, a kind off, one silent.
        let before = shown(|shown| {
            shown.choice = "celesta".into();
            shown.sound_own.insert("request".into(), "bell".into());
            shown.kinds.insert("routine".into(), "off".into());
            shown.sound_kinds.insert("failure".into(), false);
        });
        assert_eq!(before.heard_as("question"), "celesta");
        assert_eq!(before.heard_as("request"), "bell");
        assert_eq!(before.heard_as("routine"), OFF);
        assert_eq!(before.heard_as("failure"), SILENT);
        assert_eq!(
            shown(|shown| shown.sound_on = false).heard_as("request"),
            SILENT
        );
        assert_eq!(
            shown(|shown| shown.choice = NO_SOUND.into()).heard_as("request"),
            SILENT
        );
    }

    #[test]
    fn one_kind_chosen_leaves_the_others_as_they_are() {
        let now = shown(|_| {});
        assert_eq!(
            now.hears("routine", "chime"),
            json!({"kinds": {"routine": "ring"},
                "sound": {"own": {"routine": "chime"}, "kinds": {"routine": true}, "preview": true}})
        );
        assert_eq!(
            now.hears("routine", OFF),
            json!({"kinds": {"routine": "off"}})
        );
        assert_eq!(
            now.hears("request", SILENT),
            json!({"kinds": {"request": "ring"}, "sound": {"kinds": {"request": false}}})
        );
        // A bot's message is a report until it is chosen for: it is, as the reports change.
        assert_eq!(
            now.hears("report", KEPT),
            json!({"kinds": {"report": "centre", "told": "ring"}, "sound": {"kinds": {"told": true}}})
        );
        // No sound for any: the one chosen is the only one that has one.
        let silent = shown(|shown| shown.sound_on = false);
        let asked = silent.hears("request", "bell");
        assert_eq!(asked["sound"]["on"], true);
        for kind in SOUND_KINDS {
            assert_eq!(asked["sound"]["kinds"][*kind], *kind == "request", "{kind}");
        }
    }

    #[test]
    fn a_daemon_of_before_is_never_asked_for_a_level_of_a_bot_s_message() {
        let before = shown(|shown| _ = shown.kinds.remove("told"));
        assert_eq!(before.level("told"), "ring");
        assert_eq!(
            before.hears("report", KEPT),
            json!({"kinds": {"report": "centre"}})
        );
    }

    #[test]
    fn do_not_disturb_says_which_of_its_choices_holds() {
        let now = 1_800_000_000_000;
        let held = |on: bool, until: Option<u64>| {
            shown(|shown| {
                shown.dnd_on = on;
                shown.dnd_until = until;
            })
            .dnd(now)
        };
        assert_eq!(held(false, None), Dnd::Off);
        assert_eq!(held(true, None), Dnd::UntilOff);
        assert_eq!(held(true, Some(next_morning(now))), Dnd::Tomorrow);
        assert_eq!(
            held(true, Some(next_morning(now) + 4 * 24 * HOUR_MS)),
            Dnd::Day
        );
        assert_eq!(held(true, Some(now + HOUR_MS / 2)), Dnd::Hour);
        // Over, though nobody turned it off.
        assert_eq!(held(true, Some(now - 1)), Dnd::Off);
    }
}

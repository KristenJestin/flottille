//! What rings, and when, chosen in the window (`docs/design.md` §10 and §11, #1003): the
//! Notifications tab of Settings (Do not disturb, what each kind does, its sound, the volume, the
//! quiet hours) and the Notifications tab of a project (its own level for each kind). The window writes nothing itself: a choice is the daemon's
//! (`notifications.set_settings`), and what is drawn is what the daemon says next
//! (`notifications.settings`), so that a change made anywhere, the command line included, is seen
//! at once (`notifications.settings_changed`).
//!
//! One view holds what the daemon said and sends the choices; the sections are drawn by functions
//! of it, so that each enters on its own in its page (`docs/reference/gpui.md`, "Motion").

use std::collections::BTreeMap;

use flottille_core::notification_settings::{
    DAYS, DEFAULT_SOUND, DESKTOP_SOUND, KINDS, NO_SOUND, SOUNDS, group_label, kind_of, label,
    may_be_off, next_morning, sound_label,
};
use gpui_design_system::{
    CheckState, Checkbox, Field, Section, Segmented, Select, SelectOption, Skeleton, Switch, Toast,
    awaiting, changing, palette, presence, presence_of, space, toast,
};
use gpui_kit::{
    App, Context, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, WeakEntity, div, px,
};
use serde_json::{Value, json};

use crate::a11y::Told as _;
use crate::actions::Command;
use crate::commands::{ShellOf, perform_later};
use crate::design::{Scale as _, radius};
use crate::sentences::say;

/// The column of the kinds' switches and of the sounds under them.
const SOUND_COLUMN: gpui_kit::Pixels = px(220.);

/// The height of a switch of one line, as the kit draws it.
const SWITCH_LINE: gpui_kit::Pixels = px(32.);

/// The volumes the select offers; the daemon's own, when it is another, is added.
pub const VOLUMES: [u64; 4] = [25, 50, 75, 100];

/// How long Do not disturb lasts once it is turned on: the choices of its select.
pub fn how_long() -> [(&'static str, &'static str); 3] {
    [
        ("until-off", say!("settings.notifications.dnd.until_off")),
        ("one-hour", say!("settings.notifications.dnd.one_hour")),
        ("tomorrow", say!("settings.notifications.dnd.tomorrow")),
    ]
}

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

    /// What a kind does by default, `centre` for a kind the daemon did not say.
    pub fn level(&self, kind: &str) -> &str {
        self.kinds.get(kind).map_or("centre", String::as_str)
    }

    /// What a project sets for a kind itself, if it does.
    pub fn own(&self, project: &str, kind: &str) -> Option<&str> {
        self.projects.get(project)?.get(kind).map(String::as_str)
    }

    /// Whether a kind rings with its sound.
    pub fn sounds(&self, kind: &str) -> bool {
        self.sound_kinds.get(kind).copied().unwrap_or(true)
    }

    /// Whether a kind of `SOUND_KINDS` is ever heard: it rings, by default or in a project, and
    /// with a sound. A bot's message rings and is silent with the reports.
    fn heard(&self, kind: &str) -> bool {
        let kind = kind_of(kind);
        let rings = self.level(kind) == "ring"
            || self
                .projects
                .values()
                .any(|own| own.get(kind).is_some_and(|level| level == "ring"));
        self.sound_on && self.sounds(kind) && rings
    }

    /// Whether a kind rings with a sound of its own that is Flottille's, which the volume is for
    /// even when the others have the desktop's.
    fn has_own_volume(&self) -> bool {
        self.sound_own
            .iter()
            .any(|(kind, sound)| sound != DESKTOP_SOUND && self.heard(kind))
    }

    /// The single sounds to choose from: Flottille's, and the desktop's own where it has one, or where
    /// it is the one chosen (`current`).
    fn sounds_for(&self, current: Option<&str>) -> Vec<&'static str> {
        let mut sounds: Vec<&'static str> = SOUNDS.iter().map(|(name, _)| *name).collect();
        if self.desktop_sounds || current == Some(DESKTOP_SOUND) {
            sounds.push(DESKTOP_SOUND);
        }
        sounds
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

/// The words of a level.
pub fn words_of(level: &str) -> &'static str {
    match level {
        "ring" => say!("settings.notifications.levels.ring"),
        "centre" => say!("settings.notifications.levels.no_ring"),
        _ => say!("common.is_off"),
    }
}

/// The options of a kind's level: Off is not one of what waits for the user.
fn levels_of(kind: &str) -> Vec<(&'static str, &'static str)> {
    let mut levels = vec![("ring", words_of("ring")), ("centre", words_of("centre"))];
    if may_be_off(kind) {
        levels.push(("off", words_of("off")));
    }
    levels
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

/// What Do not disturb is asked to be when it is turned on or off, for the choice `how` of
/// [`how_long`], at `now`.
pub fn dnd_patch(on: bool, how: usize, now: u64) -> Value {
    match (on, how) {
        (false, _) => json!({"do_not_disturb": {"on": false}}),
        (true, 1) => json!({"do_not_disturb": {"on": true, "until": now + HOUR_MS}}),
        (true, 2) => json!({"do_not_disturb": {"on": true, "until": next_morning(now)}}),
        (true, _) => json!({"do_not_disturb": {"on": true}}),
    }
}

/// The view that holds what the daemon said and sends the choices: the Settings tab's, or one
/// project's.
pub struct NotificationSettings {
    shell: ShellOf,
    /// The project whose own levels it sets; every project's defaults when none.
    project: Option<String>,
    shown: Option<Shown>,
    /// Why the daemon could not say them.
    problem: Option<SharedString>,
    /// How long Do not disturb lasts when it is turned on: the choice of [`how_long`].
    how_long: usize,
}

impl NotificationSettings {
    pub fn new(shell: ShellOf, project: Option<String>) -> Self {
        Self {
            shell,
            project,
            shown: None,
            problem: None,
            how_long: 0,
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

    pub fn set_sound_on(&mut self, on: bool, cx: &mut Context<Self>) {
        self.write(json!({"sound": {"on": on}}), cx);
    }

    pub fn set_volume(&mut self, volume: u64, cx: &mut Context<Self>) {
        self.write(json!({"sound": {"volume": volume}}), cx);
    }

    pub fn set_sound_kind(&mut self, kind: &str, on: bool, cx: &mut Context<Self>) {
        self.write(json!({"sound": {"kinds": {kind: on}}}), cx);
    }

    /// The sound of every kind that has none of its own, a family or one sound, heard once.
    pub fn set_sound(&mut self, sound: &str, cx: &mut Context<Self>) {
        self.write(json!({"sound": {"choice": sound, "preview": true}}), cx);
    }

    /// The sound of a kind, or `default` for the one of every kind, heard once.
    pub fn set_own_sound(&mut self, kind: &str, sound: &str, cx: &mut Context<Self>) {
        self.write(
            json!({"sound": {"own": {kind: sound}, "preview": true}}),
            cx,
        );
    }

    /// Do not disturb, turned on for the length chosen, or off.
    pub fn set_do_not_disturb(&mut self, on: bool, cx: &mut Context<Self>) {
        self.write(dnd_patch(on, self.how_long, crate::shell::now_ms()), cx);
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

/// A card of the page's look.
fn card(name: &str, cx: &App) -> impl ParentElement + IntoElement {
    let p = palette(cx);
    div()
        .id(id(name))
        .p(space::LG)
        .flex()
        .flex_col()
        .gap(space::MD)
        .rounded(radius::CARD)
        .bg(p.card)
        .border_1()
        .border_color(p.card)
        .test_support()
}

/// A section's controls once the daemon said them: its skeleton fades into them, and when the
/// daemon cannot say them, the skeleton folds away and why unfolds in their place. Controls that
/// come after such a line unfold in turn.
fn waiting(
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

/// What each kind does, and whether it rings with its sound: one row a kind.
pub fn kinds_section(
    view: &NotificationSettings,
    this: WeakEntity<NotificationSettings>,
    cx: &App,
) -> Section {
    let mut rows = div().flex().flex_col().gap(space::LG);
    if let Some(shown) = &view.shown {
        for kind in KINDS {
            let levels = levels_of(kind);
            let chosen = levels
                .iter()
                .position(|(key, _)| *key == shown.level(kind))
                .unwrap_or(1);
            let (on_level, on_sound) = (this.clone(), this.clone());
            let keys: Vec<&'static str> = levels.iter().map(|(key, _)| *key).collect();
            let level = Segmented::new(id(format!("kind-{kind}")), label(kind), levels, chosen)
                .on_choose(move |index, _, cx| {
                    let (kind, word) = (*kind, keys[index]);
                    on_level
                        .update(cx, |this, cx| this.set_kind(kind, word, cx))
                        .ok();
                });
            let sound = Switch::new(
                id(format!("kind-{kind}-sound")),
                shown.sounds(kind),
                say!("settings.notifications.kinds.sound", kind = label(kind)),
            )
            .disabled(!shown.sound_on)
            .on_click(move |_, _, cx| {
                on_sound
                    .update(cx, |this, cx| {
                        let on = this.shown().is_none_or(|shown| !shown.sounds(kind));
                        this.set_sound_kind(kind, on, cx)
                    })
                    .ok();
            });
            rows = rows.child(Field::new(
                id(format!("kind-{kind}-field")),
                label(kind),
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(space::LG)
                    // On the switch's line, whatever unfolds under the switch.
                    .child(div().h(SWITCH_LINE).flex().items_center().child(level))
                    .child(
                        div()
                            .w(SOUND_COLUMN)
                            .flex_none()
                            .flex()
                            .flex_col()
                            .child(sound)
                            .child(own_sound(
                                shown,
                                this.clone(),
                                kind,
                                say!("settings.notifications.kinds.plays"),
                            ))
                            // A bot's message rings with the reports, and may sound apart.
                            .children((*kind == "report").then(|| {
                                own_sound(
                                    shown,
                                    this.clone(),
                                    "told",
                                    say!("settings.notifications.kinds.told_plays"),
                                )
                            })),
                    ),
            ));
        }
    }
    Section::new(
        "notifications-kinds",
        say!("settings.notifications.kinds.title"),
    )
    .sentence(say!("settings.notifications.kinds.sentence"))
    .child(waiting("kinds", view, card("kinds", cx).child(rows), cx))
}

/// A line that explains, fainter than what it is about.
fn hint_line(name: &str, line: &'static str, cx: &App) -> impl IntoElement + use<> {
    div()
        .id(id(name))
        .reads(line)
        .text_detail()
        .text_color(palette(cx).faint)
        .child(line)
        .test_support()
}

/// The own sound of `kind`, under the switch of the kind it rings with: it folds away while the
/// kind is never heard.
fn own_sound(
    shown: &Shown,
    this: WeakEntity<NotificationSettings>,
    kind: &'static str,
    words: &'static str,
) -> impl IntoElement + use<> {
    let own = shown.sound_own.get(kind).map(String::as_str);
    let mut keys = vec!["default"];
    keys.extend(shown.sounds_for(own));
    let select = sound_select(
        format!("own-{kind}"),
        keys,
        own,
        say!("settings.notifications.sound.same"),
        move |sound, cx| {
            this.update(cx, |this, cx| this.set_own_sound(kind, sound, cx))
                .ok();
        },
    );
    presence(
        id(format!("own-{kind}-block")),
        shown.heard(kind),
        Field::new(id(format!("own-{kind}-field")), words, select),
    )
    .space(space::SM)
}

/// The group a sound is listed in; none for what follows the sound of every kind.
fn group_of(key: &str) -> Option<&'static str> {
    match key {
        "default" => None,
        DESKTOP_SOUND | NO_SOUND => Some(say!("settings.notifications.sound.others")),
        key => Some(group_label(key)),
    }
}

/// A select of sounds: `keys`, of which `chosen` is the one now, each said by its label in its
/// group, `default` by `default_label`. The list is long: what is typed filters it.
fn sound_select(
    name: String,
    keys: Vec<&'static str>,
    chosen: Option<&str>,
    default_label: &'static str,
    on_choose: impl Fn(&'static str, &mut App) + 'static,
) -> Select {
    let options: Vec<_> = keys
        .iter()
        .map(|key| {
            let option = SelectOption::new(*key, sound_label(key).unwrap_or(default_label));
            match group_of(key) {
                Some(group) => option.group(group),
                None => option,
            }
        })
        .collect();
    let at = chosen
        .and_then(|chosen| keys.iter().position(|key| *key == chosen))
        .unwrap_or(0);
    Select::new(id(name), options, at)
        .searchable(say!("settings.notifications.sound.search"))
        .on_choose(move |index, _, cx| on_choose(keys[index], cx))
}

/// The sound for every kind: on or off, which one, and how loud where that is
/// Flottille's to say.
pub fn sound_section(
    view: &NotificationSettings,
    this: WeakEntity<NotificationSettings>,
    cx: &App,
) -> Section {
    let mut body = card("sound", cx);
    if let Some(shown) = &view.shown {
        let (on_switch, on_volume, on_sound) = (this.clone(), this.clone(), this.clone());
        let mut keys = vec![DEFAULT_SOUND];
        keys.extend(shown.sounds_for(Some(&shown.choice)));
        keys.push(NO_SOUND);
        let sound = sound_select(
            "sound-choice".into(),
            keys,
            Some(&shown.choice),
            say!("settings.notifications.sound.each_kind"),
            move |sound, cx| {
                on_sound
                    .update(cx, |this, cx| this.set_sound(sound, cx))
                    .ok();
            },
        )
        .disabled(!shown.sound_on);
        let volumes = volumes(shown.volume);
        let options = volumes.iter().map(|volume| {
            SelectOption::new(
                SharedString::from(volume.to_string()),
                SharedString::from(format!("{volume} %")),
            )
        });
        let chosen = volumes
            .iter()
            .position(|volume| *volume == shown.volume)
            .unwrap_or(0);
        let picked = volumes.clone();
        let select = Select::new(id("volume"), options, chosen)
            .disabled(!shown.sound_on)
            .on_choose(move |index, _, cx| {
                let volume = picked[index];
                on_volume
                    .update(cx, |this, cx| this.set_volume(volume, cx))
                    .ok();
            });
        body = body
            .child(
                Switch::new(
                    id("sound-switch"),
                    shown.sound_on,
                    say!("settings.notifications.sound.title"),
                )
                .hint(say!("settings.notifications.sound.hint"))
                .on_click(move |_, _, cx| {
                    on_switch
                        .update(cx, |this, cx| {
                            let on = this.shown().is_none_or(|shown| !shown.sound_on);
                            this.set_sound_on(on, cx)
                        })
                        .ok();
                }),
            )
            .child(Field::new(
                id("sound-choice-field"),
                say!("settings.notifications.sound.default"),
                sound,
            ));
        // The volume, or the line that says whose it is: a column without a gap, each folding.
        let desktops = shown.choice == DESKTOP_SOUND;
        let volume = !desktops || shown.has_own_volume();
        let last = div()
            .flex()
            .flex_col()
            .child(presence(
                id("volume-block"),
                volume,
                Field::new(
                    id("volume-field"),
                    say!("settings.notifications.sound.volume"),
                    select,
                ),
            ))
            .child(
                presence(
                    id("desktop-volume-block"),
                    desktops,
                    hint_line(
                        "desktop-volume",
                        say!("settings.notifications.sound.desktop_volume"),
                        cx,
                    ),
                )
                .space(if volume { space::SM } else { px(0.) }),
            );
        body = body.child(last).child(hint_line(
            "sound-credits",
            say!("settings.notifications.sound.credits"),
            cx,
        ));
    }
    Section::new(
        "notifications-sound",
        say!("settings.notifications.sound.title"),
    )
    .child(waiting("sound", view, body, cx))
}

/// The quiet hours: on or off, the range and the days it starts on. The range and the days
/// unfold under the switch while it is on.
pub fn quiet_section(
    view: &NotificationSettings,
    this: WeakEntity<NotificationSettings>,
    cx: &App,
) -> Section {
    let mut body = card("quiet", cx);
    if let Some(shown) = &view.shown {
        let on_switch = this.clone();
        let time = |from: bool| {
            let current = if from {
                &shown.quiet_from
            } else {
                &shown.quiet_to
            };
            let all = times(current);
            let options = all.iter().map(|time| {
                SelectOption::new(
                    SharedString::from(time.clone()),
                    SharedString::from(time.clone()),
                )
            });
            let chosen = all.iter().position(|time| time == current).unwrap_or(0);
            let this = this.clone();
            Select::new(
                id(if from { "quiet-from" } else { "quiet-to" }),
                options,
                chosen,
            )
            .on_choose(move |index, _, cx| {
                let time = all[index].clone();
                this.update(cx, |this, cx| this.set_quiet_time(from, &time, cx))
                    .ok();
            })
        };
        let days = DAYS
            .iter()
            .fold(div().flex().flex_wrap().gap(space::LG), |row, day| {
                let on = shown.quiet_days.iter().any(|chosen| chosen == day);
                let this = this.clone();
                let day = *day;
                row.child(
                    Checkbox::new(
                        id(format!("quiet-day-{day}")),
                        if on {
                            CheckState::Checked
                        } else {
                            CheckState::Empty
                        },
                        day_label(day),
                    )
                    .labelled()
                    .on_change(move |state, _, cx| {
                        this.update(cx, |this, cx| {
                            this.set_quiet_day(day, state == CheckState::Checked, cx)
                        })
                        .ok();
                    }),
                )
            });
        let range = div()
            .flex()
            .flex_col()
            .gap(space::MD)
            .child(
                div()
                    .flex()
                    .gap(space::LG)
                    .child(div().flex_1().child(Field::new(
                        id("quiet-from-field"),
                        say!("settings.notifications.quiet.from"),
                        time(true),
                    )))
                    .child(div().flex_1().child(Field::new(
                        id("quiet-to-field"),
                        say!("settings.notifications.quiet.to"),
                        time(false),
                    ))),
            )
            .child(Field::new(
                id("quiet-days-field"),
                say!("settings.notifications.quiet.days"),
                days,
            ));
        body = body
            .child(
                Switch::new(
                    id("quiet-switch"),
                    shown.quiet_on,
                    say!("settings.notifications.quiet.title"),
                )
                .hint(say!("settings.notifications.quiet.hint"))
                .on_click(move |_, _, cx| {
                    on_switch
                        .update(cx, |this, cx| {
                            let on = this.shown().is_none_or(|shown| !shown.quiet_on);
                            this.set_quiet_on(on, cx)
                        })
                        .ok();
                }),
            )
            .child(presence(id("quiet-range-block"), shown.quiet_on, range).space(space::MD));
    }
    Section::new(
        "notifications-quiet",
        say!("settings.notifications.quiet.title"),
    )
    .child(waiting("quiet", view, body, cx))
}

/// Do not disturb: its switch, what it says under it, and, while it is off, how long it lasts once
/// it is turned on.
pub fn dnd_section(
    view: &NotificationSettings,
    this: WeakEntity<NotificationSettings>,
    cx: &App,
) -> Section {
    let p = palette(cx);
    let mut body = div().flex().flex_col();
    if let Some(shown) = &view.shown {
        let on = shown.dnd_on;
        let line = shown.dnd_line(|until| {
            let time = flottille_core::notification_settings::local_time(until);
            (time.minute / 60, time.minute % 60)
        });
        let on_switch = this.clone();
        let options = how_long().map(|(key, words)| SelectOption::new(key, words));
        let how =
            Select::new(id("dnd-how"), options, view.how_long).on_choose(move |index, _, cx| {
                this.update(cx, |this, cx| {
                    this.how_long = index;
                    cx.notify();
                })
                .ok();
            });
        body = body
            .child(
                Switch::new(
                    id("dnd-switch"),
                    on,
                    say!("settings.notifications.dnd.title"),
                )
                .on_click(move |_, _, cx| {
                    on_switch
                        .update(cx, |this, cx| this.set_do_not_disturb(!on, cx))
                        .ok();
                }),
            )
            // What it says under the switch fades when it changes (a time, then none).
            .child(changing(id("dnd-line-change"), line, move |line| {
                div()
                    .id(id("dnd-line"))
                    .reads(line.clone())
                    // Under the switch's label: past its track and the gap, on the scale.
                    .pl(crate::design::UNDER_SWITCH)
                    .text_detail()
                    .text_color(p.mute)
                    .child(line)
                    .test_support()
                    .into_any_element()
            }))
            .child(
                presence(
                    id("dnd-how-block"),
                    !on,
                    Field::new(
                        id("dnd-how-field"),
                        say!("settings.notifications.dnd.lasts"),
                        how,
                    ),
                )
                .space(space::MD),
            );
    }
    Section::new(
        "notifications-dnd",
        say!("settings.notifications.dnd.title"),
    )
    .child(waiting("dnd", view, card("dnd", cx).child(body), cx))
}

/// A project's own level for each kind: a select a kind, "As Settings" first.
pub fn project_section(
    view: &NotificationSettings,
    this: WeakEntity<NotificationSettings>,
    cx: &App,
) -> Section {
    let mut rows = div().flex().flex_col().gap(space::LG);
    if let (Some(shown), Some(project)) = (&view.shown, view.project()) {
        for kind in KINDS {
            let levels = levels_of(kind);
            let follows = match shown.level(kind) {
                "ring" => say!("settings.notifications.project.as_settings_ring"),
                "centre" => say!("settings.notifications.project.as_settings_no_ring"),
                _ => say!("settings.notifications.project.as_settings_off"),
            };
            let mut options = vec![SelectOption::new("default", follows)];
            options.extend(
                levels
                    .iter()
                    .map(|(key, words)| SelectOption::new(*key, *words)),
            );
            let chosen = shown
                .own(project, kind)
                .and_then(|own| levels.iter().position(|(key, _)| *key == own))
                .map_or(0, |at| at + 1);
            let keys: Vec<&'static str> = std::iter::once("default")
                .chain(levels.iter().map(|(key, _)| *key))
                .collect();
            let this = this.clone();
            let select = Select::new(id(format!("project-{kind}")), options, chosen).on_choose(
                move |index, _, cx| {
                    let (kind, word) = (*kind, keys[index]);
                    this.update(cx, |this, cx| this.set_kind(kind, word, cx))
                        .ok();
                },
            );
            rows = rows.child(Field::new(
                id(format!("project-{kind}-field")),
                label(kind),
                select,
            ));
        }
    }
    Section::new(
        "notifications-project",
        say!("settings.notifications.title"),
    )
    .sentence(say!("settings.notifications.project.sentence"))
    .child(waiting(
        "project",
        view,
        card("project", cx).child(rows),
        cx,
    ))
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

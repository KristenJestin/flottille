//! Notifications: what rings, with which sound, and when. One list for each of the twelve kinds
//! says its sound, and whether it is said at all; the volume is one for all of them. What is kept
//! and sent is [`NotificationSettings`]'s; when the phone is told, [`MachinesSection`]'s.
//!
//! What moves: the line under Do not disturb fades to the next one; the day it ends on, the quiet
//! hours and the warning of the desktop unfold and fold away; the button that plays a sound fades
//! with it.

use flottille_core::notification_settings::{
    DAYS, DESKTOP_SOUND, SOUNDS, default_for, group_label, may_be_off, morning_of, sound_label,
};
use gpui_design_system::motion::HOVER;
use gpui_design_system::{
    Button, Icon, NumberChange, Select, SelectOption, Slider, Switch, ToggleChips, changing, fade,
    palette, space,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, TestSupportExt as _, WeakEntity, Window, div,
};
use jiff::ToSpan as _;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use super::groups;
use super::usage::figures::day_said;
use crate::a11y::Told as _;
use crate::design::{BUTTON, SELECT, Scale as _, WIDE_SELECT};
use crate::machines_page::MachinesSection;
use crate::notification_settings::{
    Dnd, KEPT, NotificationSettings, OFF, SILENT, Shown, day_label, times, waiting,
};
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::card::{SettingsCard, line, setting};
use crate::settings::subject::{Line, Say, Subject, place};
use crate::shell::now_ms;

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "notifications",
    groups::top,
    Icon::Bell,
    || say!("settings.subjects.notifications.title"),
    LINES,
)
.shown(|page, cx| !page.is_of_all(cx))
.draw(draw);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("notifications-dnd", || {
        say!("settings.notifications.dnd.title")
    })
    .also(|| say!("settings.subjects.notifications.words.dnd")),
    Line::new("notifications-sound", || {
        say!("settings.notifications.sound.volume")
    })
    .also(|| say!("settings.subjects.notifications.words.volume")),
    Line::new("notifications-kinds", || {
        say!("settings.subjects.notifications.groups.waits")
    })
    .also(|| say!("settings.subjects.notifications.words.kinds")),
    Line::new("notifications-kinds", || {
        say!("settings.subjects.notifications.kinds.told.name")
    })
    .also(|| say!("settings.subjects.notifications.words.kind")),
    Line::new("notifications-kinds", || {
        say!("settings.subjects.notifications.kinds.question.name")
    })
    .also(|| say!("settings.subjects.notifications.words.kind")),
    Line::new("notifications-kinds", || {
        say!("settings.subjects.notifications.kinds.request.name")
    })
    .also(|| say!("settings.subjects.notifications.words.kind")),
    Line::new("notifications-kinds", || {
        say!("settings.subjects.notifications.kinds.vault.name")
    })
    .also(|| say!("settings.subjects.notifications.words.kind")),
    Line::new("notifications-goes-on", || {
        say!("settings.subjects.notifications.groups.goes_on")
    })
    .also(|| say!("settings.subjects.notifications.words.kinds")),
    Line::new("notifications-goes-on", || {
        say!("settings.subjects.notifications.kinds.report.name")
    })
    .also(|| say!("settings.subjects.notifications.words.kind")),
    Line::new("notifications-goes-on", || {
        say!("settings.subjects.notifications.kinds.routine.name")
    })
    .also(|| say!("settings.subjects.notifications.words.kind")),
    Line::new("notifications-goes-on", || {
        say!("settings.subjects.notifications.kinds.pull_request.name")
    })
    .also(|| say!("settings.subjects.notifications.words.kind")),
    Line::new("notifications-goes-on", || {
        say!("settings.subjects.notifications.kinds.ticket.name")
    })
    .also(|| say!("settings.subjects.notifications.words.kind")),
    Line::new("notifications-wrong", || {
        say!("settings.subjects.notifications.groups.wrong")
    })
    .also(|| say!("settings.subjects.notifications.words.kinds")),
    Line::new("notifications-wrong", || {
        say!("settings.subjects.notifications.kinds.failure.name")
    })
    .also(|| say!("settings.subjects.notifications.words.kind")),
    Line::new("notifications-wrong", || {
        say!("settings.subjects.notifications.kinds.paused.name")
    })
    .also(|| say!("settings.subjects.notifications.words.kind")),
    Line::new("notifications-wrong", || {
        say!("settings.subjects.notifications.kinds.incident.name")
    })
    .also(|| say!("settings.subjects.notifications.words.kind")),
    Line::new("notifications-wrong", || {
        say!("settings.subjects.notifications.kinds.daemon.name")
    })
    .also(|| say!("settings.subjects.notifications.words.kind")),
    Line::new("notifications-quiet", || {
        say!("settings.notifications.quiet.title")
    })
    .also(|| say!("settings.subjects.notifications.words.quiet")),
    Line::new("notifications-phone", || {
        say!("settings.subjects.notifications.phone")
    })
    .also(|| say!("settings.subjects.notifications.words.phone")),
];

/// A kind: its key, its name and what it is.
type Kind = (&'static str, Say, Say);

/// The name of the kind `key`, and the place of its line; none for one that is not chosen here.
pub(crate) fn kind(key: &str) -> Option<(Say, &'static str)> {
    let groups = [
        (&WAITS, "notifications-kinds"),
        (&GOES_ON, "notifications-goes-on"),
        (&WRONG, "notifications-wrong"),
    ];
    groups.into_iter().find_map(|(kinds, place)| {
        let found = kinds.iter().find(|(known, ..)| *known == key);
        found.map(|(_, name, _)| (*name, place))
    })
}

/// What waits for the user.
const WAITS: [Kind; 4] = [
    (
        "told",
        || say!("settings.subjects.notifications.kinds.told.name"),
        || say!("settings.subjects.notifications.kinds.told.line"),
    ),
    (
        "question",
        || say!("settings.subjects.notifications.kinds.question.name"),
        || say!("settings.subjects.notifications.kinds.question.line"),
    ),
    (
        "request",
        || say!("settings.subjects.notifications.kinds.request.name"),
        || say!("settings.subjects.notifications.kinds.request.line"),
    ),
    (
        "vault",
        || say!("settings.subjects.notifications.kinds.vault.name"),
        || say!("settings.subjects.notifications.kinds.vault.line"),
    ),
];

/// What goes on without the user.
const GOES_ON: [Kind; 4] = [
    (
        "report",
        || say!("settings.subjects.notifications.kinds.report.name"),
        || say!("settings.subjects.notifications.kinds.report.line"),
    ),
    (
        "routine",
        || say!("settings.subjects.notifications.kinds.routine.name"),
        || say!("settings.subjects.notifications.kinds.routine.line"),
    ),
    (
        "pull_request",
        || say!("settings.subjects.notifications.kinds.pull_request.name"),
        || say!("settings.subjects.notifications.kinds.pull_request.line"),
    ),
    (
        "ticket",
        || say!("settings.subjects.notifications.kinds.ticket.name"),
        || say!("settings.subjects.notifications.kinds.ticket.line"),
    ),
];

/// What went wrong.
const WRONG: [Kind; 4] = [
    (
        "failure",
        || say!("settings.subjects.notifications.kinds.failure.name"),
        || say!("settings.subjects.notifications.kinds.failure.line"),
    ),
    (
        "paused",
        || say!("settings.subjects.notifications.kinds.paused.name"),
        || say!("settings.subjects.notifications.kinds.paused.line"),
    ),
    (
        "incident",
        || say!("settings.subjects.notifications.kinds.incident.name"),
        || say!("settings.subjects.notifications.kinds.incident.line"),
    ),
    (
        "daemon",
        || say!("settings.subjects.notifications.kinds.daemon.name"),
        || say!("settings.subjects.notifications.kinds.daemon.line"),
    ),
];

fn draw(
    page: &mut SettingsPage,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> Vec<AnyElement> {
    let (entity, machines) = (page.notifications.clone(), page.machines.clone());
    follow(&entity, &machines, window, cx);
    let desktop = page.desktop_why.clone();
    let Some(shown) = entity.read(cx).shown().cloned() else {
        // The one place that says why they cannot be read; each card enters once they are.
        return vec![waiting("page", entity.read(cx), div(), cx)];
    };
    let view = entity.downgrade();
    let choosing = entity.read(cx).choosing_day;
    vec![
        first_card(&shown, choosing, desktop, &view, cx),
        place(
            "notifications-kinds",
            kinds_card(
                "notify-waits",
                say!("settings.subjects.notifications.groups.waits"),
                &WAITS,
                &shown,
                &view,
                window,
                cx,
            ),
        )
        .into_any_element(),
        place(
            "notifications-goes-on",
            kinds_card(
                "notify-goes-on",
                say!("settings.subjects.notifications.groups.goes_on"),
                &GOES_ON,
                &shown,
                &view,
                window,
                cx,
            ),
        )
        .into_any_element(),
        place(
            "notifications-wrong",
            kinds_card(
                "notify-wrong",
                say!("settings.subjects.notifications.groups.wrong"),
                &WRONG,
                &shown,
                &view,
                window,
                cx,
            ),
        )
        .into_any_element(),
        place("notifications-quiet", quiet_card(&shown, &view, cx)).into_any_element(),
        place("notifications-phone", phone_card(&machines, cx)).into_any_element(),
        credits(cx),
    ]
}

/// The page is drawn again as what the daemon keeps of them changes, and as when the phone is told
/// does.
fn follow(
    notifications: &Entity<NotificationSettings>,
    machines: &Entity<MachinesSection>,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) {
    let this = cx.weak_entity();
    let again = move |this: &WeakEntity<SettingsPage>, cx: &mut App| {
        this.update(cx, |_, cx| cx.notify()).ok();
    };
    let (on_notifications, on_machines) = (this.clone(), this);
    window.use_keyed_state("settings-notifications-follows", cx, |_, cx| {
        (
            cx.observe(notifications, move |_, _, cx| again(&on_notifications, cx)),
            cx.observe(machines, move |_, _, cx| again(&on_machines, cx)),
        )
    });
}

/// Tells the view what was chosen.
fn tell(
    view: &WeakEntity<NotificationSettings>,
    cx: &mut App,
    act: impl FnOnce(&mut NotificationSettings, &mut Context<NotificationSettings>),
) {
    view.update(cx, |view, cx| act(view, cx)).ok();
}

// ── Do not disturb, and how loud ───────────────────────────────────────────────────────────────

/// The choices of Do not disturb, in order.
fn dnd_choices() -> [(Dnd, &'static str, &'static str); 5] {
    [
        (Dnd::Off, "off", say!("common.is_off")),
        (
            Dnd::Hour,
            "one-hour",
            say!("settings.notifications.dnd.one_hour"),
        ),
        (
            Dnd::Tomorrow,
            "tomorrow",
            say!("settings.notifications.dnd.tomorrow"),
        ),
        (
            Dnd::Day,
            "day",
            say!("settings.subjects.notifications.dnd.until_day"),
        ),
        (
            Dnd::UntilOff,
            "until-off",
            say!("settings.notifications.dnd.until_off"),
        ),
    ]
}

/// How many days Do not disturb may end on: the longest of holidays.
const DAYS_AHEAD: i32 = 60;

/// What is said under Do not disturb, `today` being the day it is for the user.
fn dnd_said(shown: &Shown, now: u64, today: Date) -> String {
    let until = match (shown.dnd(now), shown.dnd_until) {
        (Dnd::Off, _) => return say!("settings.subjects.notifications.dnd.rings").to_owned(),
        (_, None) => return say!("settings.subjects.notifications.dnd.nothing").to_owned(),
        (_, Some(until)) => until,
    };
    let at = flottille_core::notification_settings::local_time(until).minute;
    let time = format!("{:02}:{:02}", at / 60, at % 60);
    match day_of(until) {
        day if day == today => say!("settings.subjects.notifications.dnd.until", time = time),
        day if day == today.saturating_add(1.day()) => {
            say!(
                "settings.subjects.notifications.dnd.until_tomorrow",
                time = time
            )
        }
        day => say!(
            "settings.subjects.notifications.dnd.until_date",
            day = day_said(day),
            time = time
        ),
    }
}

/// The day `at` is, on the machine's clock.
fn day_of(at: u64) -> Date {
    jiff::Timestamp::from_second((at / 1000) as i64)
        .unwrap_or_default()
        .to_zoned(TimeZone::system())
        .date()
}

fn first_card(
    shown: &Shown,
    choosing: bool,
    desktop: Option<String>,
    view: &WeakEntity<NotificationSettings>,
    cx: &mut Context<SettingsPage>,
) -> AnyElement {
    let p = palette(cx);
    let now = now_ms();
    let today = day_of(now);
    let dnd = match choosing {
        true => Dnd::Day,
        false => shown.dnd(now),
    };
    let choices = dnd_choices();
    let chosen = choices.iter().position(|(one, ..)| *one == dnd);
    let to = view.clone();
    let select = Select::new(
        "notify-dnd",
        choices.map(|(_, key, words)| SelectOption::new(key, words)),
        chosen.unwrap_or_default(),
    )
    .width(WIDE_SELECT)
    .on_choose(move |at, _, cx| tell(&to, cx, |view, cx| view.set_dnd(choices[at].0, cx)));
    let said = SharedString::from(dnd_said(shown, now, today));
    let said = changing("notify-dnd-said", said, move |said| {
        div()
            .id("notify-dnd-hint")
            .reads(said.clone())
            .text_detail()
            .text_color(p.mute)
            .child(said)
            .test_support()
            .into_any_element()
    });
    let dnd_line = line()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("notify-dnd-name")
                        .reads(say!("settings.notifications.dnd.title"))
                        .text_interface()
                        .text_color(p.text)
                        .child(say!("settings.notifications.dnd.title"))
                        .test_support(),
                )
                .child(said),
        )
        .child(div().flex_none().child(select));

    let to = view.clone();
    let volume = Slider::new(
        "notify-volume",
        say!("settings.notifications.sound.volume"),
        shown.volume as f64,
        0. ..=100.,
    )
    .on_change(move |change, _, cx| {
        if let NumberChange::Done(volume) = change {
            tell(&to, cx, |view, cx| view.set_volume_heard(volume as u64, cx));
        }
    });
    let volume = setting(
        "notify-volume",
        say!("settings.notifications.sound.volume"),
        None,
        div().w(WIDE_SELECT).child(volume),
        cx,
    );
    let why = desktop.clone().unwrap_or_default();
    let none_here = setting(
        "desktop-notifications",
        say!("settings.notifications.none_here"),
        Some(why.into()),
        div(),
        cx,
    );
    SettingsCard::new("notify-first")
        .line(place("notifications-dnd", dnd_line))
        .line_while(
            "notify-day-block",
            dnd == Dnd::Day,
            day_line(shown, choosing, today, view, cx),
        )
        .line(place("notifications-sound", volume))
        .line_while("desktop-notifications-block", desktop.is_some(), none_here)
        .into_any_element()
}

/// Which day Do not disturb ends on: that morning.
fn day_line(
    shown: &Shown,
    choosing: bool,
    today: Date,
    view: &WeakEntity<NotificationSettings>,
    cx: &App,
) -> impl IntoElement + use<> {
    let until = (shown.dnd_until.filter(|_| !choosing)).map(day_of);
    // From the day after tomorrow: tomorrow is a choice of its own.
    let mut days: Vec<Date> = (2..=DAYS_AHEAD)
        .map(|ahead| today.saturating_add(ahead.days()))
        .collect();
    if let Some(until) = until
        && !days.contains(&until)
    {
        days.push(until);
        days.sort();
    }
    let chosen = until.and_then(|until| days.iter().position(|day| *day == until));
    let options = days
        .iter()
        .map(|day| SelectOption::new(SharedString::from(day.to_string()), day_said(*day)));
    let select = Select::new("notify-day", options, chosen.unwrap_or_default())
        .width(WIDE_SELECT)
        .searchable(say!("settings.subjects.notifications.dnd.find_day"))
        .when(chosen.is_none(), |select| {
            select.mixed(say!("settings.subjects.notifications.dnd.choose_day"))
        });
    let to = view.clone();
    let select = select.on_choose(move |at, _, cx| {
        if let Some(until) = morning_of(&days[at].to_string()) {
            tell(&to, cx, |view, cx| view.set_dnd_day(until, cx));
        }
    });
    setting(
        "notify-day",
        say!("settings.subjects.notifications.dnd.last_day"),
        Some(say!("settings.subjects.notifications.dnd.last_day_line").into()),
        select,
        cx,
    )
}

// ── What rings, and with which sound ───────────────────────────────────────────────────────────

fn kinds_card(
    id: &'static str,
    title: &'static str,
    kinds: &[Kind],
    shown: &Shown,
    view: &WeakEntity<NotificationSettings>,
    window: &mut Window,
    cx: &mut App,
) -> SettingsCard {
    let mut card = SettingsCard::new(id).title(title);
    for (kind, name, says) in kinds {
        let control = div()
            .flex()
            .items_center()
            .gap(space::SM)
            .child(listen(kind, shown, view, window, cx))
            .child(heard_select(kind, name(), shown, view));
        let id = format!("notify-{kind}");
        card = card.line(setting(&id, name(), Some(says().into()), control, cx));
    }
    card
}

/// Plays the sound of `kind`. Its room stays while it has none to play.
fn listen(
    kind: &'static str,
    shown: &Shown,
    view: &WeakEntity<NotificationSettings>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let plays = ![SILENT, KEPT, OFF].contains(&shown.heard_as(kind));
    let t = fade(
        SharedString::from(format!("notify-{kind}-plays")),
        plays,
        HOVER,
        window,
        cx,
    );
    let to = view.clone();
    let button = Button::icon(
        SharedString::from(format!("notify-{kind}-listen")),
        Icon::Play,
        say!("settings.subjects.notifications.listen"),
    )
    .disabled(!plays)
    .on_click(move |_, _, cx| tell(&to, cx, |view, cx| view.listen(kind, cx)));
    div()
        .flex_none()
        .size(BUTTON)
        .opacity(t)
        .when(t > 0., |d| d.child(button))
}

/// The one list of a kind: no sound, no message, then the sounds, those that suit it first.
fn heard_select(
    kind: &'static str,
    name: &'static str,
    shown: &Shown,
    view: &WeakEntity<NotificationSettings>,
) -> Select {
    let now = shown.heard_as(kind);
    let silent = SelectOption::new(SILENT, say!("settings.subjects.notifications.silent"))
        .line(say!("settings.subjects.notifications.silent_line"));
    let kept = SelectOption::new(KEPT, say!("settings.subjects.notifications.kept"))
        .line(say!("settings.subjects.notifications.kept_line"));
    let mut options = vec![(SILENT, silent), (KEPT, kept)];
    if may_be_off(kind) {
        let nothing = SelectOption::new(OFF, say!("settings.subjects.notifications.nothing"))
            .line(say!("settings.subjects.notifications.nothing_line"));
        options.push((OFF, nothing));
    }
    let suits = group_label(default_for(kind));
    let sound = |sound: &'static str, label: &'static str, group: &'static str| {
        (sound, SelectOption::new(sound, label).group(group))
    };
    let (first, rest): (Vec<_>, Vec<_>) = SOUNDS
        .iter()
        .partition(|(sound, _)| group_label(sound) == suits);
    options.extend(
        (first.into_iter().chain(rest)).map(|&(key, label)| sound(key, label, group_label(key))),
    );
    // No longer offered, and kept by who chose it.
    if now == DESKTOP_SOUND {
        options.push(sound(
            DESKTOP_SOUND,
            sound_label(DESKTOP_SOUND).unwrap_or_default(),
            say!("settings.notifications.sound.others"),
        ));
    }
    let chosen = options.iter().position(|(key, _)| *key == now);
    let keys: Vec<&'static str> = options.iter().map(|(key, _)| *key).collect();
    let to = view.clone();
    Select::new(
        SharedString::from(format!("notify-{kind}-heard")),
        options.into_iter().map(|(_, option)| option),
        chosen.unwrap_or_default(),
    )
    .width(SELECT)
    .searchable(say!(
        "settings.subjects.notifications.find_sound",
        kind = name
    ))
    .on_choose(move |at, _, cx| tell(&to, cx, |view, cx| view.set_heard(kind, keys[at], cx)))
}

// ── When nothing rings, and the phone ──────────────────────────────────────────────────────────

fn quiet_card(shown: &Shown, view: &WeakEntity<NotificationSettings>, cx: &App) -> SettingsCard {
    let on = shown.quiet_on;
    let to = view.clone();
    let switch = Switch::new(
        "notify-quiet",
        on,
        say!("settings.notifications.quiet.title"),
    )
    .unlabelled()
    .on_click(move |_, _, cx| tell(&to, cx, |view, cx| view.set_quiet_on(!on, cx)));
    let time = |from: bool| {
        let (id, now) = match from {
            true => ("notify-quiet-from", &shown.quiet_from),
            false => ("notify-quiet-to", &shown.quiet_to),
        };
        let all = times(now);
        let options = all.iter().map(|time| {
            let time = SharedString::from(time.clone());
            SelectOption::new(time.clone(), time)
        });
        let chosen = all.iter().position(|time| time == now).unwrap_or_default();
        let to = view.clone();
        Select::new(id, options, chosen)
            .width(SELECT)
            .on_choose(move |at, _, cx| {
                tell(&to, cx, |view, cx| view.set_quiet_time(from, &all[at], cx))
            })
    };
    let to = view.clone();
    let days = DAYS
        .iter()
        .fold(
            ToggleChips::new(
                "notify-quiet-days",
                say!("settings.subjects.notifications.quiet.days"),
            ),
            |chips, day| {
                let on = shown.quiet_days.iter().any(|chosen| chosen == day);
                chips.word(*day, day_label(day), on)
            },
        )
        .on_turn(move |at, on, _, cx| {
            tell(&to, cx, |view, cx| view.set_quiet_day(DAYS[at], on, cx))
        });
    SettingsCard::new("notify-quiet-card")
        .title(say!("settings.notifications.quiet.title"))
        .line(setting(
            "notify-quiet",
            say!("settings.subjects.notifications.quiet.switch"),
            Some(say!("settings.subjects.notifications.quiet.line").into()),
            switch,
            cx,
        ))
        .line_while(
            "notify-quiet-from-block",
            on,
            setting(
                "notify-quiet-from",
                say!("settings.notifications.quiet.from"),
                None,
                time(true),
                cx,
            ),
        )
        .line_while(
            "notify-quiet-to-block",
            on,
            setting(
                "notify-quiet-to",
                say!("settings.subjects.notifications.quiet.until"),
                None,
                time(false),
                cx,
            ),
        )
        .line_while(
            "notify-quiet-days-block",
            on,
            setting(
                "notify-quiet-days",
                say!("settings.subjects.notifications.quiet.days"),
                None,
                days,
                cx,
            ),
        )
}

fn phone_card(machines: &Entity<MachinesSection>, cx: &App) -> SettingsCard {
    let always = machines.read(cx).notify() == "always";
    let to = machines.downgrade();
    let select = Select::new(
        "notify-phone-when",
        [
            SelectOption::new("away", say!("settings.subjects.notifications.phones.away"))
                .line(say!("settings.subjects.notifications.phones.away_line")),
            SelectOption::new(
                "always",
                say!("settings.subjects.notifications.phones.always"),
            )
            .line(say!("settings.subjects.notifications.phones.always_line")),
        ],
        usize::from(always),
    )
    .width(WIDE_SELECT)
    .on_choose(move |at, _, cx| {
        to.update(cx, |machines, cx| machines.choose_notify(at, cx))
            .ok();
    });
    SettingsCard::new("notify-phone-card")
        .title(say!("settings.subjects.notifications.phones.title"))
        .line(setting(
            "notify-phone",
            say!("settings.subjects.notifications.phone"),
            Some(say!("settings.subjects.notifications.phones.line").into()),
            select,
            cx,
        ))
}

/// Who made the sounds, and under which licence: it goes where they do.
fn credits(cx: &App) -> AnyElement {
    div()
        .id("notify-credits")
        .reads(say!("settings.notifications.sound.credits"))
        .px(space::LG)
        .text_small()
        .text_color(palette(cx).faint)
        .child(say!("settings.notifications.sound.credits"))
        .test_support()
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use flottille_core::notification_settings::SOUND_KINDS;

    #[test]
    fn each_of_the_twelve_kinds_has_its_line() {
        let drawn: Vec<&str> = (WAITS.iter().chain(&GOES_ON).chain(&WRONG))
            .map(|(kind, ..)| *kind)
            .collect();
        assert_eq!(drawn.len(), SOUND_KINDS.len());
        for kind in SOUND_KINDS {
            assert!(drawn.contains(kind), "{kind} has no line");
        }
    }

    #[test]
    fn do_not_disturb_says_until_when() {
        let morning = |date: &str| morning_of(date).unwrap();
        let today: Date = "2027-01-04".parse().unwrap();
        let now = morning("2027-01-04") + 60_000;
        let said = |on: bool, until: Option<u64>| {
            let shown = Shown {
                dnd_on: on,
                dnd_until: until,
                ..Shown::default()
            };
            dnd_said(&shown, now, today)
        };
        assert_eq!(said(false, None), "Everything below rings");
        assert_eq!(said(true, None), "Nothing rings");
        assert_eq!(
            said(true, Some(now + 3_540_000)),
            "Nothing rings until 09:00"
        );
        assert_eq!(
            said(true, Some(morning("2027-01-05"))),
            "Nothing rings until tomorrow, 08:00"
        );
        assert_eq!(
            said(true, Some(morning("2027-01-15"))),
            "Nothing rings until Fri 15 Jan, 08:00"
        );
    }
}

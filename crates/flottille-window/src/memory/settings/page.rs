//! The memory as a subject of the page of the settings: one switch, and under it what a session
//! is given, how long notes are kept, what sorts them and, folded, their limits; then the kinds of
//! notes. A value is chosen among a few at once; any other is typed in the dialog of before, which
//! the last choice of each list opens. What is asked of the daemon is the tab's
//! ([`super::MemorySettings`]).
//!
//! What moves: the lines unfold and fold away with the switch, and so do the limits, the kinds and
//! each kind; the rest is the kit's.

use gpui_design_system::{
    Button, Confirm, Icon, ListCard, Select, SelectOption, Switch, palette, presence, space,
};
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, TestSupportExt as _, Window, div, px,
};
use serde_json::json;

use super::{MemorySettings, Then};
use crate::commands::spaced;
use crate::design::Scale as _;
use crate::opening::For;
use crate::sentences::{say, say_count};
use crate::settings::card::{SettingsCard, folded, setting};
use crate::settings::subject::place;

/// About how many tokens a line of what a session is given takes: the 600 of before are 15 lines.
const A_LINE: u64 = 40;

/// The width of a choice: its list is as wide, and says each of its words on one line.
const CHOICE: Pixels = px(210.);

/// A number as the user reads it, its thousands apart.
fn grouped(n: u64) -> String {
    crate::settings::grouped(n as usize)
}

fn days_said(days: u64) -> String {
    match days {
        3650 => say!("settings.subjects.memory.ten_years").to_owned(),
        365 => say!("settings.subjects.memory.a_year").to_owned(),
        days => say_count!("settings.sessions.days", days),
    }
}

fn given_said(tokens: u64) -> String {
    match (tokens, tokens % A_LINE) {
        (0, _) => say!("settings.subjects.memory.nothing").to_owned(),
        (tokens, 0) => say_count!("settings.subjects.memory.lines", tokens / A_LINE),
        (tokens, _) => say!("settings.subjects.memory.tokens", count = grouped(tokens)),
    }
}

/// What a number typed is typed in.
type Type = fn(&mut MemorySettings, &mut Window, &mut Context<MemorySettings>);

impl MemorySettings {
    /// Unfolds the limits: a link or the search leads to one of them.
    pub fn open_limits(&mut self, cx: &mut Context<Self>) {
        self.limits_open = true;
        cx.notify();
    }

    /// Unfolds the kinds of notes.
    pub fn open_kinds(&mut self, cx: &mut Context<Self>) {
        self.kinds_open = true;
        cx.notify();
    }

    /// The page, drawn by the tab's own view.
    pub(super) fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let on = self.on();
        let name = say!("settings.subjects.memory.switch");
        let switch = Switch::new("memory-on", on, name)
            .unlabelled()
            .disabled(self.switching.is_some() || self.settings.is_none())
            .on_click(cx.listener(|this, _, _, cx| this.flip(cx)));
        let given = place("memory-given", self.given_line(cx));
        let keep = place("memory-keep", self.keep_line(cx));
        let writer = place("memory-writer", self.writer_line(cx));
        let limits = place("memory-limits", self.limits(window, cx));
        let card = SettingsCard::new("memory-what")
            .sentence(say!("settings.subjects.memory.sentence"))
            .line(place(
                "memory-on",
                setting("memory-switch", name, None, switch, cx),
            ))
            .line_while("memory-given-block", on, given)
            .line_while("memory-keep-block", on, keep)
            .line_while("memory-writer-block", on, writer)
            .line_while("memory-limits-block", on, limits);
        let kinds = place("memory-types", self.kinds_card(window, cx));
        div()
            .id("memory-settings")
            .flex()
            .flex_col()
            .child(card)
            .child(presence("memory-types-block", on, kinds).space(space::XXL))
            .child(self.left_line(cx))
            .child(self.ask_retire(cx))
            .into_any_element()
    }

    /// A choice among `values`, the one the daemon holds (`now`) added when it is another, and
    /// last what opens the dialog where any number is typed.
    #[allow(clippy::too_many_arguments)]
    fn choice(
        &self,
        id: &'static str,
        values: &[u64],
        now: u64,
        said: fn(u64) -> String,
        choose: fn(&mut Self, u64, &mut Context<Self>),
        other: Type,
        cx: &mut Context<Self>,
    ) -> Select {
        let mut values = values.to_vec();
        if !values.contains(&now) {
            values.push(now);
            values.sort();
        }
        let chosen = values.iter().position(|value| *value == now).unwrap_or(0);
        let mut options: Vec<SelectOption> = values
            .iter()
            .map(|value| SelectOption::new(value.to_string(), said(*value)))
            .collect();
        options.push(SelectOption::new(
            "other",
            say!("settings.subjects.memory.other"),
        ));
        let this = cx.entity().downgrade();
        Select::new(id, options, chosen)
            .width(CHOICE)
            .disabled(self.settings.is_none())
            .on_choose(move |at, window, cx| {
                this.update(cx, |this, cx| match values.get(at) {
                    Some(value) if *value == now => {}
                    Some(value) => choose(this, *value, cx),
                    None => other(this, window, cx),
                })
                .ok();
            })
    }

    fn set_keep(&mut self, key: &str, value: u64, cx: &mut Context<Self>) {
        let asked = Then::Set(For::no_form("keep"));
        self.ask("memory.set", json!({"keep": {key: value}}), asked, cx);
    }

    fn kept(&self, key: &str) -> Option<u64> {
        self.keep()[key].as_u64()
    }

    fn given_line(&self, cx: &mut Context<Self>) -> Div {
        let now = self
            .said()
            .and_then(|said| said["digest"].as_u64())
            .unwrap_or(15 * A_LINE);
        let select = self.choice(
            "memory-given-choice",
            &[0, 5 * A_LINE, 15 * A_LINE, 30 * A_LINE],
            now,
            given_said,
            |this, tokens, cx| {
                let asked = Then::Set(For::no_form("digest"));
                this.ask("memory.set", json!({"digest": tokens}), asked, cx);
            },
            Self::open_given,
            cx,
        );
        setting(
            "memory-given",
            say!("settings.subjects.memory.given"),
            None,
            select,
            cx,
        )
    }

    fn keep_line(&self, cx: &mut Context<Self>) -> Div {
        let select = self.choice(
            "memory-keep-choice",
            &[90, 365, 3650],
            self.kept("recorded_days").unwrap_or(365),
            days_said,
            |this, days, cx| this.set_keep("recorded_days", days, cx),
            Self::open_keep,
            cx,
        );
        setting(
            "memory-keep",
            say!("settings.subjects.memory.kept"),
            Some(say!("settings.subjects.memory.kept_line").into()),
            select,
            cx,
        )
    }

    /// The model that sorts the notes, with those that wait for it.
    fn writer_line(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        div()
            .id("memory-writer")
            .py(space::MD)
            .flex()
            .flex_col()
            .child(self.writer_body(say!("settings.subjects.memory.writer"), cx))
            .child(spaced(
                space::XS,
                div()
                    .text_detail()
                    .text_color(p.mute)
                    .child(say!("settings.subjects.memory.writer_line")),
            ))
            .test_support()
            .into_any_element()
    }

    /// What is seldom changed, folded.
    fn limits(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let session = self.choice(
            "memory-notes-choice",
            &[10, 20, 50],
            self.kept("notes").unwrap_or(20),
            grouped,
            |this, notes, cx| this.set_keep("notes", notes, cx),
            Self::open_keep,
            cx,
        );
        let project = self.choice(
            "memory-entries-choice",
            &[5_000, 20_000, 50_000],
            self.kept("entries").unwrap_or(20_000),
            grouped,
            |this, entries, cx| this.set_keep("entries", entries, cx),
            Self::open_keep,
            cx,
        );
        // The daemon takes 0 for "until I remove them", and says nothing of it then.
        let yours = self.choice(
            "memory-yours-choice",
            &[0, 365],
            self.kept("written_days").unwrap_or(0),
            |days| match days {
                0 => say!("settings.subjects.memory.until_removed").to_owned(),
                days => days_said(days),
            },
            |this, days, cx| this.set_keep("written_days", days, cx),
            Self::open_keep,
            cx,
        );
        let line = |id: &str, name: &'static str, hint: &'static str, choice: Select| {
            setting(id, name, Some(hint.into()), choice, cx)
        };
        let lines = div()
            .flex()
            .flex_col()
            .child(line(
                "memory-limit-session",
                say!("settings.subjects.memory.in_session"),
                say!("settings.subjects.memory.in_session_line"),
                session,
            ))
            .child(line(
                "memory-limit-project",
                say!("settings.subjects.memory.in_project"),
                say!("settings.subjects.memory.in_project_line"),
                project,
            ))
            .child(line(
                "memory-limit-yours",
                say!("settings.subjects.memory.yours"),
                say!("settings.subjects.memory.yours_line"),
                yours,
            ));
        folded(
            "memory-limits",
            say!("settings.subjects.memory.limits"),
            self.limits_open,
            lines,
            move |open, _, cx| {
                this.update(cx, |this, cx| {
                    this.limits_open = open;
                    cx.notify();
                })
                .ok();
            },
            window,
            cx,
        )
    }

    /// What is kept: the kinds of notes, folded, and what makes a new one.
    fn kinds_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> SettingsCard {
        let mut list = ListCard::new("memory-types-list");
        for (key, placement, kind) in self.kind_rows(cx) {
            let row = self.type_row(&kind, cx);
            let id = ElementId::Name(format!("memory-type-item-{key}").into());
            list = list.item(id, placement, row);
        }
        let this = cx.entity().downgrade();
        let new = Button::secondary("memory-type-new", say!("settings.subjects.memory.new_kind"))
            .leading(Icon::Plus)
            .on_click(cx.listener(|this, _, window, cx| this.open_type(None, window, cx)));
        let kinds = folded(
            "memory-kinds",
            say!("settings.subjects.memory.types"),
            self.kinds_open,
            list,
            move |open, _, cx| {
                this.update(cx, |this, cx| {
                    this.kinds_open = open;
                    cx.notify();
                })
                .ok();
            },
            window,
            cx,
        );
        SettingsCard::new("memory-types")
            .title(say!("settings.subjects.memory.kept_title"))
            .sentence(say!("settings.subjects.memory.types_line"))
            .trailing(new)
            .line(kinds)
    }

    fn ask_retire(&self, cx: &mut Context<Self>) -> Confirm {
        let kind = self.retiring.clone().unwrap_or_default();
        let (this, again) = (cx.entity().downgrade(), cx.entity().downgrade());
        crate::dialogs::confirm(
            "memory-type-retire-confirm",
            say!("settings.subjects.memory.retires", kind = kind),
            self.retiring.is_some(),
            cx,
        )
        .sentence(say!("settings.subjects.memory.retires_line"))
        .action(say!("settings.subjects.memory.retires_action"))
        .on_confirm(move |_, cx| {
            this.update(cx, |this, cx| this.retire(cx)).ok();
        })
        .on_cancel(move |_, cx| {
            again
                .update(cx, |this, cx| {
                    this.retiring = None;
                    cx.notify();
                })
                .ok();
        })
    }

    /// What a kind's dialog is called.
    pub(super) fn kind_title(kind: Option<&super::Kind>) -> SharedString {
        match kind {
            Some(kind) => say!("settings.subjects.memory.change_kind", kind = kind.name).into(),
            None => say!("settings.subjects.memory.new_kind").into(),
        }
    }
}

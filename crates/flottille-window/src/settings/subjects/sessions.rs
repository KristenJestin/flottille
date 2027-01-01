//! Sessions: their rules, from their start to their end. What is chosen acts at once, by the same
//! calls as the dialog's sections (`settings/new_sessions.rs`, `sessions.rs`, `compaction.rs`,
//! `tool_results.rs`), whose controls with a state of their own it shares.
//!
//! What moves: a line that needs another one's switch unfolds with it and folds away; the fold "How
//! it is summed up"; a warning of Full, of a model no longer offered; the card of a new session takes
//! the place of its skeleton.

use gpui_design_system::{
    Button, Select, SelectOption, Skeleton, Switch, awaiting, changing, palette, space,
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, Window, div,
};
use serde_json::json;

use super::groups;
use crate::a11y::Told as _;
use crate::design::{HEADER, SELECT, Scale as _, WIDE_SELECT};
use crate::glyphs;
use crate::sentences::{say, say_count};
use crate::settings::card::{SettingsCard, folded, model_line, setting};
use crate::settings::compaction::{KEPTS, MAXIMUMS, MINIMUMS, THRESHOLDS, margins};
use crate::settings::subject::{Line, Subject, place};
use crate::settings::{DAYS, LIMITS, REMIND_MINUTES, Reveal, SettingsPage, grouped};
use crate::workspaces_folder::Place;

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "sessions",
    groups::crew,
    glyphs::SESSION,
    || say!("settings.subjects.sessions.title"),
    LINES,
)
.shown(|page, cx| !page.is_of_all(cx))
.draw(draw);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("rules", || say!("settings.subjects.sessions.told.title"))
        .also(|| say!("settings.subjects.sessions.words.rules")),
    Line::new("new-sessions", || {
        say!("settings.subjects.sessions.starts.title")
    })
    .also(|| say!("settings.subjects.sessions.words.new")),
    Line::new("new-sessions", || {
        say!("settings.subjects.sessions.starts.model")
    })
    .also(|| say!("settings.subjects.sessions.words.start_on")),
    Line::new("new-sessions", || {
        say!("settings.subjects.sessions.starts.mode")
    })
    .also(|| say!("settings.subjects.sessions.words.mode")),
    Line::new("workspaces", || {
        say!("settings.subjects.sessions.starts.place")
    })
    .also(|| say!("settings.subjects.sessions.words.workspaces")),
    Line::new("sessions", || {
        say!("settings.subjects.sessions.waits.resume")
    })
    .also(|| say!("settings.subjects.sessions.words.resume")),
    Line::new("sessions", || {
        say!("settings.subjects.sessions.waits.remind")
    })
    .also(|| say!("settings.subjects.sessions.words.remind")),
    Line::new("sessions", || say!("settings.subjects.sessions.waits.end"))
        .also(|| say!("settings.subjects.sessions.words.end")),
    Line::new("compaction", || {
        say!("settings.subjects.sessions.long.switch")
    })
    .also(|| say!("settings.subjects.sessions.words.compaction")),
    Line::new("compaction", || say!("settings.subjects.sessions.long.by"))
        .also(|| say!("settings.subjects.sessions.words.by")),
    Line::new("compaction", || {
        say!("settings.subjects.sessions.long.past")
    })
    .also(|| say!("settings.subjects.sessions.words.past")),
    Line::new("compaction", || {
        say!("settings.subjects.sessions.long.fold")
    })
    .unfold(unfold),
    Line::new("compaction", || {
        say!("settings.subjects.sessions.long.kept")
    })
    .also(|| say!("settings.subjects.sessions.words.kept"))
    .unfold(unfold),
    Line::new("compaction", || {
        say!("settings.subjects.sessions.long.at_once")
    })
    .also(|| say!("settings.subjects.sessions.words.at_once"))
    .unfold(unfold),
    Line::new("compaction", || {
        say!("settings.subjects.sessions.long.back")
    })
    .also(|| say!("settings.subjects.sessions.words.back"))
    .unfold(unfold),
    Line::new("compaction", || {
        say!("settings.subjects.sessions.long.pause")
    })
    .also(|| say!("settings.subjects.sessions.words.pause"))
    .unfold(unfold),
    Line::new("compaction-guidance", || {
        say!("settings.subjects.sessions.keeps.title")
    })
    .also(|| say!("settings.subjects.sessions.words.keeps")),
    Line::new("tool-results", || {
        say!("settings.subjects.sessions.reads.title")
    })
    .also(|| say!("settings.subjects.sessions.words.tool_results")),
    Line::new("tool-results", || {
        say!("settings.subjects.sessions.reads.cut")
    })
    .also(|| say!("settings.subjects.sessions.words.cut")),
    Line::new("tool-results", || {
        say!("settings.subjects.sessions.reads.filters")
    })
    .also(|| say!("settings.subjects.sessions.words.filters")),
    Line::new("tool-results", || {
        say!("settings.subjects.sessions.reads.outline")
    })
    .also(|| say!("settings.subjects.sessions.words.outline")),
    Line::new("tool-results", || {
        say!("settings.subjects.sessions.reads.unchanged")
    })
    .also(|| say!("settings.subjects.sessions.words.unchanged")),
    Line::new("title-rule", || {
        say!("settings.subjects.sessions.titled.title")
    })
    .also(|| say!("settings.subjects.sessions.words.titles")),
];

fn unfold(page: &mut SettingsPage, cx: &mut Context<SettingsPage>) {
    page.summing_open = true;
    cx.notify();
}

fn draw(
    page: &mut SettingsPage,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> Vec<AnyElement> {
    follow(page, window, cx);
    let told = page.rules().clone().into_any_element();
    let starts = starts(page, cx);
    let waits = waits(page, cx);
    let long = long(page, window, cx);
    let keeps = page.compaction_guidance().clone().into_any_element();
    let reads = reads(page, cx);
    let titled = titled(page, cx);
    vec![
        place("rules", page.marked("rules", told, cx)).into_any_element(),
        done(page, cx),
        starts,
        place("sessions", page.marked("sessions", waits, cx)).into_any_element(),
        place("compaction", page.marked("compaction", long, cx)).into_any_element(),
        place("compaction-guidance", keeps).into_any_element(),
        place("tool-results", page.marked("tool-results", reads, cx)).into_any_element(),
        place("title-rule", page.marked("title-rule", titled, cx)).into_any_element(),
    ]
}

/// The page is drawn again as the folder of the workspaces and the rule of the titles change.
fn follow(page: &SettingsPage, window: &mut Window, cx: &mut Context<SettingsPage>) {
    let (folder, rule, this) = (
        page.workspaces.clone(),
        page.title_rule.clone(),
        cx.weak_entity(),
    );
    window.use_keyed_state("settings-sessions-follows", cx, |_, cx| {
        let other = this.clone();
        (
            cx.observe(&folder, move |_, _, cx| {
                this.update(cx, |_, cx| cx.notify()).ok();
            }),
            cx.observe(&rule, move |_, _, cx| {
                other.update(cx, |_, cx| cx.notify()).ok();
            }),
        )
    });
}

/// What comes once it is done: the review, a subject of its own.
fn done(page: &SettingsPage, cx: &mut Context<SettingsPage>) -> AnyElement {
    let p = palette(cx);
    let said = match page.reviews(cx) {
        None => "",
        Some(true) => say!("common.is_on"),
        Some(false) => say!("common.is_off"),
    };
    let shell = page.shell.clone();
    let control = div()
        .flex()
        .items_center()
        .gap(space::MD)
        .child(changing(
            "sessions-reviewed-change",
            SharedString::from(said),
            move |said| {
                div()
                    .id("sessions-reviewed-state")
                    .reads(said.clone())
                    .text_interface()
                    .text_color(p.mute)
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        ))
        .child(
            Button::secondary(
                "sessions-reviewed-open",
                say!("settings.subjects.sessions.done.open"),
            )
            .on_click(move |_, window, cx| {
                shell
                    .update(cx, |shell, cx| {
                        shell.open_settings_at(Reveal::Line("reviews", "review"), window, cx)
                    })
                    .ok();
            }),
        );
    SettingsCard::new("sessions-done")
        .title(say!("settings.subjects.sessions.done.title"))
        .line(setting(
            "sessions-reviewed",
            say!("settings.subjects.sessions.done.reviewed"),
            Some(say!("settings.subjects.sessions.done.reviewed_line").into()),
            control,
            cx,
        ))
        .into_any_element()
}

// ── A new session ──────────────────────────────────────────────────────────────────────────────

fn starts(page: &SettingsPage, cx: &mut Context<SettingsPage>) -> AnyElement {
    let model = div()
        .pb(space::XS)
        .child(model_line(
            "new-sessions-model",
            say!("settings.subjects.sessions.starts.model"),
            None,
            page.new_session_choice(cx),
            cx,
        ))
        .child(page.new_session_notice(cx));
    let mode = div()
        .flex()
        .flex_col()
        .child(setting(
            "new-sessions-mode",
            say!("settings.subjects.sessions.starts.mode"),
            Some(say!("settings.new_sessions.mode_hint").into()),
            page.new_session_modes(cx),
            cx,
        ))
        .child(div().pb(space::SM).child(page.full_note(cx)));
    let folder = page.marked("workspaces", workspaces(page, cx), cx);
    let card = SettingsCard::new("new-sessions")
        .title(say!("settings.subjects.sessions.starts.title"))
        .sentence(say!("settings.subjects.sessions.starts.line"))
        .line(model)
        .line(mode)
        .line(place("workspaces", folder));
    let card = awaiting(
        "new-sessions-waiting",
        !page.providers.known,
        Skeleton::new("new-sessions-skeleton").h(HEADER),
        card,
    )
    .into_any_element();
    place("new-sessions", page.marked("new-sessions", card, cx)).into_any_element()
}

/// Where its workspace goes: two folders known, or one of the user's, typed in its dialog.
fn workspaces(page: &SettingsPage, cx: &mut Context<SettingsPage>) -> AnyElement {
    const PLACES: [Place; 3] = [Place::Data, Place::Beside, Place::Own];
    let section = page.workspaces.read(cx);
    let now = section.place();
    let own = section
        .shown()
        .filter(|shown| shown.place == Place::Own)
        .and_then(|shown| shown.path.clone());
    // A file that cannot be followed, or read, is said where the folder is.
    let wrong = section
        .shown()
        .and_then(|shown| shown.error.clone())
        .or_else(|| section.problem().map(str::to_owned));
    let has_own = own.is_some();
    let known = section.shown().is_some();
    let options = [
        SelectOption::new("data", say!("settings.subjects.sessions.starts.in_data")),
        SelectOption::new("beside", say!("settings.subjects.sessions.starts.beside")),
        SelectOption::new("own", say!("settings.subjects.sessions.starts.own")),
    ];
    let (chooses, changes) = (page.workspaces.downgrade(), page.workspaces.downgrade());
    let chosen = PLACES.iter().position(|place| *place == now);
    let select = Select::new("sessions-workspaces", options, chosen.unwrap_or_default())
        .width(WIDE_SELECT)
        .disabled(!known)
        .on_choose(move |at, window, cx| {
            chooses
                .update(cx, |section, cx| section.choose(PLACES[at], window, cx))
                .ok();
        });
    let change = has_own.then(|| {
        Button::secondary("sessions-workspaces-change", say!("common.change")).on_click(
            move |_, window, cx| {
                changes
                    .update(cx, |section, cx| section.edit(window, cx))
                    .ok();
            },
        )
    });
    setting(
        "sessions-workspaces",
        say!("settings.subjects.sessions.starts.place"),
        wrong.or(own).map(SharedString::from),
        div()
            .flex()
            .items_center()
            .gap(space::SM)
            .children(change)
            .child(select),
        cx,
    )
    .into_any_element()
}

// ── While it waits ─────────────────────────────────────────────────────────────────────────────

/// A choice among `values`, "Never" first, the one in force added when it is another.
fn never_or(
    id: &'static str,
    values: &[u64],
    now: Option<u64>,
    off: bool,
    said: fn(u64) -> String,
    choose: fn(&mut SettingsPage, Option<u64>, &mut Context<SettingsPage>),
    cx: &mut Context<SettingsPage>,
) -> Select {
    let mut values = values.to_vec();
    if let Some(now) = now.filter(|now| !values.contains(now)) {
        values.push(now);
        values.sort();
    }
    let values: Vec<Option<u64>> = std::iter::once(None)
        .chain(values.into_iter().map(Some))
        .collect();
    let options = values.iter().map(|value| match value {
        None => SelectOption::new("never", say!("settings.subjects.sessions.never")),
        Some(value) => SelectOption::new(value.to_string(), said(*value)),
    });
    let chosen = values.iter().position(|value| *value == now);
    let this = cx.entity().downgrade();
    Select::new(id, options, chosen.unwrap_or_default())
        .width(SELECT)
        .disabled(off)
        .on_choose(move |at, _, cx| {
            this.update(cx, |this, cx| choose(this, values[at], cx))
                .ok();
        })
}

fn waits(page: &SettingsPage, cx: &mut Context<SettingsPage>) -> AnyElement {
    let resume = Switch::new(
        "sessions-resume-switch",
        page.resume_pending.or(page.resume).unwrap_or(false),
        say!("settings.subjects.sessions.waits.resume"),
    )
    .unlabelled()
    .disabled(page.resume.is_none() || page.resume_pending.is_some())
    .on_click(cx.listener(|this, _, _, cx| this.choose_resume(cx)));
    let remind = never_or(
        "sessions-remind-minutes",
        &REMIND_MINUTES,
        page.remind_minutes(),
        page.remind.is_none() || page.remind_pending.is_some(),
        |minutes| say_count!("settings.subjects.sessions.waits.after_minutes", minutes),
        SettingsPage::choose_remind,
        cx,
    );
    let end = never_or(
        "sessions-days",
        &DAYS,
        page.sessions_days(),
        page.sessions.is_none() || page.sessions_pending.is_some(),
        |days| say_count!("settings.subjects.sessions.waits.after_days", days),
        SettingsPage::choose_sessions,
        cx,
    );
    SettingsCard::new("sessions-waits")
        .title(say!("settings.subjects.sessions.waits.title"))
        .line(setting(
            "sessions-resume",
            say!("settings.subjects.sessions.waits.resume"),
            Some(say!("settings.subjects.sessions.waits.resume_line").into()),
            resume,
            cx,
        ))
        .line(setting(
            "sessions-remind",
            say!("settings.subjects.sessions.waits.remind"),
            Some(say!("settings.subjects.sessions.waits.remind_line").into()),
            remind,
            cx,
        ))
        .line(setting(
            "sessions-end",
            say!("settings.subjects.sessions.waits.end"),
            Some(say!("settings.subjects.sessions.waits.end_line").into()),
            end,
            cx,
        ))
        .into_any_element()
}

// ── When it gets long ──────────────────────────────────────────────────────────────────────────

fn tokens(value: Option<u64>) -> String {
    say!(
        "settings.compaction.tokens",
        count = grouped(value.unwrap_or_default() as usize)
    )
}

fn long(page: &SettingsPage, window: &mut Window, cx: &mut Context<SettingsPage>) -> AnyElement {
    let shown = page.compaction.clone().unwrap_or_default();
    let off = page.compaction.is_none() || page.compaction_pending;
    let on = shown.is_on();
    let switch = Switch::new(
        "compaction-switch",
        on,
        say!("settings.subjects.sessions.long.switch"),
    )
    .unlabelled()
    .disabled(off)
    .on_click(cx.listener(|this, _, _, cx| this.flip_compaction(cx)));
    let unready = crate::not_ready::not_ready(
        "compaction",
        &page.providers,
        crate::not_ready::opens_providers(page.shell.clone()),
        cx,
    );
    let name = say!("settings.subjects.sessions.long.by");
    let by = div()
        .pb(space::XS)
        .child(model_line(
            "compaction-by",
            name,
            Some(say!("settings.subjects.sessions.long.by_line")),
            page.summary_choice(name, cx),
            cx,
        ))
        .child(unready);
    let past = never_or(
        "compaction-threshold",
        &THRESHOLDS,
        shown.automatic.then_some(shown.threshold),
        off,
        |percent| say!("settings.subjects.sessions.long.percent", percent = percent),
        |this, percent, cx| {
            let params = match percent {
                None => json!({"automatic": false}),
                Some(percent) => json!({"automatic": true, "threshold": percent}),
            };
            this.set_compaction(params, cx)
        },
        cx,
    );
    let open = page.summing_open;
    let fine = fine(page, cx);
    let this = cx.entity().downgrade();
    let how = folded(
        "compaction-more",
        say!("settings.subjects.sessions.long.fold"),
        open,
        fine,
        move |open, _, cx| {
            this.update(cx, |this, cx| {
                this.summing_open = open;
                cx.notify();
            })
            .ok();
        },
        window,
        cx,
    );
    SettingsCard::new("compaction")
        .title(say!("settings.subjects.sessions.long.title"))
        .line(setting(
            "compaction-on",
            say!("settings.subjects.sessions.long.switch"),
            Some(say!("settings.subjects.sessions.long.switch_line").into()),
            switch,
            cx,
        ))
        .line_while("compaction-by-block", on, by)
        .line_while(
            "compaction-past-block",
            on,
            setting(
                "compaction-past",
                say!("settings.subjects.sessions.long.past"),
                Some(say!("settings.subjects.sessions.long.past_line").into()),
                past,
                cx,
            ),
        )
        .line_while("compaction-more-block", on, how)
        .into_any_element()
}

/// What few need of how a conversation is summed up.
fn fine(page: &SettingsPage, cx: &mut Context<SettingsPage>) -> AnyElement {
    let p = palette(cx);
    let shown = page.compaction.clone().unwrap_or_default();
    let off = page.compaction.is_none() || page.compaction_pending;
    let select = SettingsPage::compaction_select(off, cx.entity().downgrade());
    let among = |choices: &[(&str, &str, u64)]| -> Vec<Option<u64>> {
        choices.iter().map(|(_, _, value)| Some(*value)).collect()
    };
    let kept = select(
        "compaction-kept",
        among(&KEPTS),
        Some(shown.kept),
        tokens,
        "kept",
    );
    let maximums = std::iter::once(None)
        .chain(MAXIMUMS.iter().map(|value| Some(*value)))
        .collect();
    let at_once = select(
        "compaction-maximum",
        maximums,
        shown.maximum,
        |value| match value {
            None => say!("settings.subjects.sessions.never").to_owned(),
            value => tokens(value),
        },
        "maximum",
    );
    let margin = select(
        "compaction-margin",
        among(&margins()),
        Some(shown.margin),
        |value| {
            say_count!(
                "settings.compaction.minutes_before",
                value.unwrap_or_default()
            )
        },
        "margin",
    );
    let minimum = select(
        "compaction-minimum",
        among(&MINIMUMS),
        Some(shown.minimum),
        tokens,
        "minimum",
    );
    let back = Switch::new(
        "compaction-after-expiry",
        shown.after_expiry,
        say!("settings.subjects.sessions.long.back"),
    )
    .unlabelled()
    .disabled(off)
    .on_click(cx.listener(|this, _, _, cx| {
        let on = this.compaction.as_ref().is_some_and(|c| c.after_expiry);
        this.set_compaction(json!({"after_expiry": !on}), cx)
    }));
    let pause = Switch::new(
        "compaction-before-expiry",
        shown.before_expiry,
        say!("settings.subjects.sessions.long.pause"),
    )
    .unlabelled()
    .disabled(off)
    .on_click(cx.listener(|this, _, _, cx| {
        let on = this.compaction.as_ref().is_some_and(|c| c.before_expiry);
        this.set_compaction(json!({"before_expiry": !on}), cx)
    }));
    let lifetimes = SharedString::from(shown.lifetimes_said());
    let long_before = setting(
        "compaction-margin",
        say!("settings.subjects.sessions.long.margin"),
        None,
        margin.width(WIDE_SELECT),
        cx,
    );
    div()
        .flex()
        .flex_col()
        .child(setting(
            "compaction-kept",
            say!("settings.subjects.sessions.long.kept"),
            Some(say!("settings.subjects.sessions.long.kept_line").into()),
            kept.width(SELECT),
            cx,
        ))
        .child(setting(
            "compaction-maximum",
            say!("settings.subjects.sessions.long.at_once"),
            Some(say!("settings.subjects.sessions.long.at_once_line").into()),
            at_once.width(SELECT),
            cx,
        ))
        .child(setting(
            "compaction-after-expiry",
            say!("settings.subjects.sessions.long.back"),
            Some(say!("settings.subjects.sessions.long.back_line").into()),
            back,
            cx,
        ))
        .child(setting(
            "compaction-before-expiry",
            say!("settings.subjects.sessions.long.pause"),
            Some(say!("settings.subjects.sessions.long.pause_line").into()),
            pause,
            cx,
        ))
        .child(gpui_design_system::presence(
            "compaction-margin-block",
            shown.before_expiry,
            long_before,
        ))
        // For both of the two above.
        .child(setting(
            "compaction-minimum",
            say!("settings.subjects.sessions.long.minimum"),
            Some(say!("settings.subjects.sessions.long.minimum_line").into()),
            minimum.width(SELECT),
            cx,
        ))
        .child(
            div()
                .id("compaction-lifetimes")
                .reads(lifetimes.clone())
                .pt(space::SM)
                .text_detail()
                .text_color(p.faint)
                .child(lifetimes)
                .test_support(),
        )
        .into_any_element()
}

// ── What it reads, and how it is titled ────────────────────────────────────────────────────────

fn reads(page: &SettingsPage, cx: &mut Context<SettingsPage>) -> AnyElement {
    let asked = page.asked_tool_results();
    let limits: Vec<u64> = LIMITS.iter().map(|limit| *limit as u64).collect();
    let cut = never_or(
        "tool-results-limit",
        &limits,
        page.tool_results_limit().map(|limit| limit as u64),
        page.tool_results.is_none() || asked,
        |limit| {
            say!(
                "settings.tool_results.characters",
                count = grouped(limit as usize)
            )
        },
        |this, limit, cx| this.choose_tool_results(limit.map(|limit| limit as usize), cx),
        cx,
    );
    let filters = Switch::new(
        "tool-results-filters-switch",
        page.filters_pending.or(page.filters).unwrap_or(true),
        say!("settings.subjects.sessions.reads.filters"),
    )
    .unlabelled()
    .disabled(page.filters.is_none() || asked)
    .on_click(cx.listener(|this, _, _, cx| this.choose_filters(cx)));
    let outline = Switch::new(
        "tool-results-outline-switch",
        page.outline_pending.or(page.outline).unwrap_or(true),
        say!("settings.subjects.sessions.reads.outline"),
    )
    .unlabelled()
    .disabled(page.outline.is_none() || asked)
    .on_click(cx.listener(|this, _, _, cx| this.choose_outline(cx)));
    let unchanged = Switch::new(
        "tool-results-unchanged-switch",
        page.unchanged_pending.or(page.unchanged).unwrap_or(false),
        say!("settings.subjects.sessions.reads.unchanged"),
    )
    .unlabelled()
    .disabled(page.unchanged.is_none() || asked)
    .on_click(cx.listener(|this, _, _, cx| this.choose_unchanged(cx)));
    SettingsCard::new("tool-results")
        .title(say!("settings.subjects.sessions.reads.title"))
        .sentence(say!("settings.subjects.sessions.reads.line"))
        .line(setting(
            "tool-results-cut",
            say!("settings.subjects.sessions.reads.cut"),
            Some(say!("settings.subjects.sessions.reads.cut_line").into()),
            cut,
            cx,
        ))
        .line(setting(
            "tool-results-filters",
            say!("settings.subjects.sessions.reads.filters"),
            Some(say!("settings.subjects.sessions.reads.filters_line").into()),
            filters,
            cx,
        ))
        .line(setting(
            "tool-results-outline",
            say!("settings.subjects.sessions.reads.outline"),
            Some(say!("settings.subjects.sessions.reads.outline_line").into()),
            outline,
            cx,
        ))
        .line(setting(
            "tool-results-unchanged",
            say!("settings.subjects.sessions.reads.unchanged"),
            Some(say!("settings.subjects.sessions.reads.unchanged_line").into()),
            unchanged,
            cx,
        ))
        .into_any_element()
}

fn titled(page: &SettingsPage, cx: &mut Context<SettingsPage>) -> AnyElement {
    let p = palette(cx);
    let rule = page.title_rule.clone();
    let saved = rule.read(cx).saved().map(str::to_owned);
    let edit = Button::secondary("sessions-titled-edit", say!("common.edit"))
        .disabled(saved.is_none())
        .on_click(move |_, window, cx| rule.update(cx, |rule, cx| rule.edit(window, cx)));
    let said = match saved.as_deref().map(str::trim) {
        Some(rule) if !rule.is_empty() => SharedString::from(rule.to_owned()),
        _ => say!("settings.subjects.sessions.titled.none").into(),
    };
    let said = changing("sessions-titled-change", said, move |said| {
        div()
            .id("sessions-titled-rule")
            .reads(said.clone())
            .py(space::MD)
            .text_interface()
            .text_color(p.text)
            .child(said)
            .test_support()
            .into_any_element()
    });
    SettingsCard::new("sessions-titled")
        .title(say!("settings.subjects.sessions.titled.title"))
        .sentence(say!("settings.subjects.sessions.titled.line"))
        .trailing(edit)
        .line(said)
        .into_any_element()
}

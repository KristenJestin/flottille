//! Review as a subject of the page of the settings: whether changes are reviewed and when, then,
//! while they are, what is checked, each check on its model with its own instructions, and what every
//! reviewer is told. What is set goes the way the dialog's goes ([`super::checks`]).
//!
//! What moves: all that a review needs unfolds with its switch and folds away with it; a check's
//! instructions unfold under its line.

use gpui_design_system::{Disclosure, Switch, presence, space};
use gpui_kit::{AnyElement, App, Entity, IntoElement, ParentElement, SharedString, Styled, div};
use serde_json::{Value, json};

use super::super::{Listed, OnLine, Registry, Setting, projects_line, usage_line, worded_control};
use super::{CHECKS, DOORS, INSTRUCTIONS, NAME, VERIFIER, preview_of, usage, with, words};
use crate::sentences::say;
use crate::settings::card::{SettingsCard, setting as line};
use crate::settings::subject::place;

fn of<'a>(listed: &'a Listed, key: &str) -> Option<&'a Setting> {
    listed.settings.iter().find(|setting| setting.key == key)
}

/// A switch of the page, which sets `setting` to what `next` says it becomes.
fn switch(
    registry: &Entity<Registry>,
    setting: &Setting,
    id: String,
    name: String,
    on: bool,
    next: Value,
) -> Switch {
    let (registry, setting) = (registry.downgrade(), setting.clone());
    Switch::new(SharedString::from(id), on, name)
        .unlabelled()
        .on_click(move |_, _, cx| {
            let next = Some(next.clone());
            registry
                .update(cx, |registry, cx| {
                    registry.set(NAME, None, &setting, next, cx)
                })
                .ok();
        })
}

/// The cards of the page; none until the daemon listed Review.
pub(crate) fn page(registry: &Entity<Registry>, cx: &App) -> Vec<AnyElement> {
    let read = registry.read(cx);
    let Some(listed) = read.listed(NAME) else {
        return Vec::new();
    };
    let on = read.switch_on(NAME, None);
    let runs = on && listed.enabled;
    let flips = registry.downgrade();
    let whole = Switch::new(
        "review-switch",
        on,
        say!("settings.subjects.reviews.switch"),
    )
    .unlabelled()
    .disabled(read.pending.contains_key(&(NAME.to_owned(), None)))
    .on_click(move |_, _, cx| {
        flips
            .update(cx, |registry, cx| registry.flip(NAME, None, cx))
            .ok();
    });
    let mut first = SettingsCard::new("review")
        .sentence(say!("settings.subjects.reviews.line"))
        .line(line(
            "review",
            say!("settings.subjects.reviews.switch"),
            // Why its file cannot be used: it is off until it can.
            listed.error.clone().map(SharedString::from),
            whole,
            cx,
        ));
    for (key, _) in DOORS {
        let Some(setting) = of(listed, key) else {
            continue;
        };
        let door = setting.value == true;
        let id = format!("review-door-{key}");
        let control = switch(
            registry,
            setting,
            format!("{id}-switch"),
            setting.label.clone(),
            door,
            json!(!door),
        );
        first = first.line_while(
            SharedString::from(format!("{id}-block")),
            runs,
            line(
                &id,
                setting.label.clone(),
                Some(setting.hint.clone().into()),
                control,
                cx,
            ),
        );
    }
    first = first.line_while(
        "review-usage-block",
        runs,
        div()
            .py(space::MD)
            .child(usage_line("review-usage", &usage(listed, None), cx)),
    );
    let told = (read.guidance(NAME).cloned()).map(|editor| {
        presence("review-told-block", runs, place("review-told", editor)).space(space::XXL)
    });
    vec![
        div()
            .flex()
            .flex_col()
            .child(place("review", first))
            .child(projects_line(registry, NAME, on, cx))
            .child(
                presence(
                    "review-checks-block",
                    runs,
                    place("review-checks", checks_card(registry, listed, cx)),
                )
                .space(space::XXL),
            )
            .children(told)
            .into_any_element(),
    ]
}

/// What is checked: a line for each check, its model and its switch, then the last one, which reads
/// what the others found and always runs.
fn checks_card(registry: &Entity<Registry>, listed: &Listed, cx: &App) -> SettingsCard {
    let read = registry.read(cx);
    let providers = read
        .shell
        .upgrade()
        .map(|shell| shell.read(cx).providers().clone())
        .unwrap_or_default();
    let model = |setting: &Setting, disabled: bool| {
        let on_line = OnLine {
            name: say!("settings.subjects.reviews.model", check = setting.label),
            disabled,
        };
        worded_control(
            registry,
            NAME,
            None,
            setting,
            setting.chosen(),
            setting.value.clone(),
            &format!("review-setting-{}", setting.key),
            &providers,
            Some(&on_line),
        )
    };
    let mut card = SettingsCard::new("review-checks")
        .title(say!("settings.subjects.reviews.checks.title"))
        .sentence(say!("settings.subjects.reviews.checks.line"));
    let checks = of(listed, CHECKS);
    let chosen = checks
        .map(|checks| words(&checks.value))
        .unwrap_or_default();
    for (checks, check) in checks
        .iter()
        .flat_map(|checks| checks.options.iter().map(move |check| (checks, check)))
    {
        let Some(setting) = of(listed, &format!("{check}_model")) else {
            continue;
        };
        let on = chosen.contains(check);
        let id = format!("review-check-{check}");
        let turned = json!(with(&checks.options, &chosen, check, !on));
        let control = div()
            .flex()
            .items_center()
            .gap(space::MD)
            .children(model(setting, !on))
            .child(switch(
                registry,
                checks,
                format!("{id}-switch"),
                setting.label.clone(),
                on,
                turned,
            ));
        let instructions = read.check_guidance(NAME, check).cloned().map(|editor| {
            let text = editor.read(cx).shown().map(|shown| shown.text.clone());
            let (registry, part) = (registry.downgrade(), check.clone());
            let fold = Disclosure::new(
                SharedString::from(format!("{id}-instructions")),
                INSTRUCTIONS,
                read.is_unfolded(NAME, check),
            )
            .summary(preview_of(text.as_deref()))
            .body(editor)
            .on_toggle(move |_, _, cx| {
                registry
                    .update(cx, |registry, cx| registry.toggle_part(NAME, &part, cx))
                    .ok();
            });
            div().pb(space::MD).child(fold)
        });
        card = card.line(
            div()
                .flex()
                .flex_col()
                .child(line(
                    &id,
                    setting.label.clone(),
                    Some(setting.hint.clone().into()),
                    control,
                    cx,
                ))
                .children(instructions),
        );
    }
    let Some(last) = of(listed, VERIFIER) else {
        return card;
    };
    card.line(line(
        "review-check-verifier",
        last.label.clone(),
        Some(last.hint.clone().into()),
        div().children(model(last, false)),
        cx,
    ))
}

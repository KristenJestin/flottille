//! Review in a project's settings: whether its changes are reviewed, by whom it starts, what each
//! review checks and on which model; each as every project, or the project's own. What is set goes the
//! way the dialog's goes ([`super::checks`]).

use gpui_design_system::{Switch, space};
use gpui_kit::{AnyElement, App, Entity, IntoElement, ParentElement, SharedString, Styled, div};
use serde_json::{Value, json};

use super::super::{Listed, OnLine, Registry, Setting, bare_control};
use super::{CHECKS, DOORS, NAME, VERIFIER, with, words};
use crate::commands::ShellOf;
use crate::sentences::say;
use crate::settings::Reveal;
use crate::settings::own::Own;

/// The check in sight; the others are under "More".
const SECURITY: &str = "security";

/// The lines of the card, and those of its "More".
pub(crate) struct Lines {
    pub(crate) first: Vec<AnyElement>,
    pub(crate) more: Vec<AnyElement>,
}

fn said(on: bool) -> &'static str {
    match on {
        true => say!("common.is_on"),
        false => say!("common.is_off"),
    }
}

/// None until the daemon listed Review.
pub(crate) fn lines(
    registry: &Entity<Registry>,
    project: &str,
    shell: &ShellOf,
    cx: &App,
) -> Option<Lines> {
    let read = registry.read(cx);
    let listed = read.listed(NAME)?;
    let side = listed.in_project(project);
    let on = read.switch_on(NAME, Some(project));
    // Off for every project, no project turns it on.
    let runs = on && listed.enabled;
    let flips = registry.downgrade();
    let whose = project.to_owned();
    let flip = move |cx: &mut App| {
        flips
            .update(cx, |registry, cx| registry.flip(NAME, Some(&whose), cx))
            .ok();
    };
    let back = flip.clone();
    let pending = (NAME.to_owned(), Some(project.to_owned()));
    let whole = Switch::new(
        "project-review-switch",
        runs,
        say!("project_settings.ends.reviewed"),
    )
    .unlabelled()
    .disabled(!listed.enabled || read.pending.contains_key(&pending))
    .on_click(move |_, _, cx| flip(cx));
    let off = side.is_some_and(|side| side.switch == Some(false));
    let held = (!listed.enabled).then(|| say!("project_settings.ends.reviews_off"));
    let mut first = vec![
        Own::new(
            "project-review",
            say!("project_settings.ends.reviewed"),
            off && listed.enabled,
            said(listed.enabled),
        )
        .held(held)
        .base(shell, Reveal::Line("reviews", "review"))
        .on_follow(move |_, cx| back(cx))
        .line(whole, cx)
        .into_any_element(),
    ];
    // Why the project's own values cannot be used.
    let wrong = side.and_then(|side| side.error.clone());
    first.extend(wrong.map(|why| {
        div()
            .pb(space::SM)
            .child(crate::commands::problem_line(
                "project-review-wrong",
                Some(SharedString::from(why)),
                gpui_kit::px(0.),
                cx,
            ))
            .into_any_element()
    }));
    let mut more = Vec::new();
    for (key, _) in DOORS {
        let door = setting_of(listed, key);
        more.extend(door.map(|door| door_line(registry, listed, door, project, shell, runs, cx)));
    }
    if let Some(checks) = setting_of(listed, CHECKS) {
        for check in &checks.options {
            let line = check_line(registry, listed, checks, check, project, shell, runs, cx);
            match check == SECURITY {
                true => first.extend(line),
                false => more.extend(line),
            }
        }
        let models = checks.options.iter().map(|check| format!("{check}_model"));
        for key in models.chain([VERIFIER.to_owned()]) {
            let model = setting_of(listed, &key);
            let line = model
                .and_then(|model| model_line(registry, listed, model, project, shell, runs, cx));
            more.extend(line);
        }
    }
    Some(Lines { first, more })
}

fn setting_of<'a>(listed: &'a Listed, key: &str) -> Option<&'a Setting> {
    let found = listed.settings.iter().find(|setting| setting.key == key);
    found.filter(|setting| setting.per_project)
}

/// What the project says of `setting` itself.
fn own_of(listed: &Listed, project: &str, key: &str) -> Option<Value> {
    listed.in_project(project)?.settings.get(key).cloned()
}

/// Sets `setting` in the project to a value, or to none for what every project has.
fn sets(
    registry: &Entity<Registry>,
    setting: &Setting,
    project: &str,
) -> impl Fn(Option<Value>, &mut App) + Clone + 'static + use<> {
    let (registry, setting) = (registry.downgrade(), setting.clone());
    let project = project.to_owned();
    move |value, cx| {
        registry
            .update(cx, |registry, cx| {
                registry.set(NAME, Some(&project), &setting, value, cx)
            })
            .ok();
    }
}

/// One of the two ways a review starts besides the user's own.
fn door_line(
    registry: &Entity<Registry>,
    listed: &Listed,
    setting: &Setting,
    project: &str,
    shell: &ShellOf,
    runs: bool,
    cx: &App,
) -> AnyElement {
    let everywhere = setting.value == true;
    let own = own_of(listed, project, &setting.key).and_then(|own| own.as_bool());
    let on = own.unwrap_or(everywhere);
    let id = format!("project-review-door-{}", setting.key);
    let (set, back) = (
        sets(registry, setting, project),
        sets(registry, setting, project),
    );
    let switch = Switch::new(
        SharedString::from(format!("{id}-switch")),
        on,
        setting.label.clone(),
    )
    .unlabelled()
    .disabled(!runs)
    .on_click(move |_, _, cx| set(Some(json!(!on)), cx));
    Own::new(id, setting.label.clone(), own.is_some(), said(everywhere))
        .base(shell, Reveal::Line("reviews", "review"))
        .on_follow(move |_, cx| back(None, cx))
        .line(switch, cx)
        .into_any_element()
}

/// Whether the project's reviews make that check. The checks are one value: taking one of its own
/// makes the others its own as they are.
#[allow(clippy::too_many_arguments)]
fn check_line(
    registry: &Entity<Registry>,
    listed: &Listed,
    checks: &Setting,
    check: &str,
    project: &str,
    shell: &ShellOf,
    runs: bool,
    cx: &App,
) -> Option<AnyElement> {
    let named = setting_of(listed, &format!("{check}_model"))?;
    let everywhere = words(&checks.value);
    let own = own_of(listed, project, &checks.key).map(|own| words(&own));
    let chosen = own.clone().unwrap_or_else(|| everywhere.clone());
    let on = chosen.iter().any(|known| known == check);
    let on_everywhere = everywhere.iter().any(|known| known == check);
    let id = format!("project-review-check-{check}");
    let (set, back) = (
        sets(registry, checks, project),
        sets(registry, checks, project),
    );
    let turned = json!(with(&checks.options, &chosen, check, !on));
    // The last one that differs gone, the project has nothing of its own.
    let inherited = with(&checks.options, &chosen, check, on_everywhere);
    let inherited = (inherited != everywhere).then(|| json!(inherited));
    let switch = Switch::new(
        SharedString::from(format!("{id}-switch")),
        on,
        named.label.clone(),
    )
    .unlabelled()
    .disabled(!runs)
    .on_click(move |_, _, cx| set(Some(turned.clone()), cx));
    let name = say!("project_settings.ends.check", check = named.label);
    let line = Own::new(
        id,
        name,
        own.is_some() && on != on_everywhere,
        said(on_everywhere),
    )
    .base(shell, Reveal::Line("reviews", "review-checks"))
    .on_follow(move |_, cx| back(inherited.clone(), cx))
    .line(switch, cx);
    Some(line.into_any_element())
}

/// The model of a check.
fn model_line(
    registry: &Entity<Registry>,
    listed: &Listed,
    setting: &Setting,
    project: &str,
    shell: &ShellOf,
    runs: bool,
    cx: &App,
) -> Option<AnyElement> {
    let providers = registry
        .read(cx)
        .shell
        .upgrade()
        .map(|shell| shell.read(cx).providers().clone())
        .unwrap_or_default();
    let own = own_of(listed, project, &setting.key);
    let id = format!("project-review-setting-{}", setting.key);
    let name = say!("settings.subjects.reviews.model", check = setting.label);
    let on_line = OnLine {
        name: name.clone(),
        disabled: !runs,
    };
    let everywhere = match setting.chosen() {
        Some(value) => {
            let text = |key: &str| value[key].as_str();
            let provider = text("provider").unwrap_or_default();
            providers
                .model_said(provider, text("model"))
                .unwrap_or_else(|| provider.to_owned())
        }
        None => setting.default_said(&providers).0,
    };
    let is_own = own.is_some();
    // Following, its control shows what every project's reviews run on.
    let shown = own.or_else(|| setting.chosen());
    let control = bare_control(
        registry,
        NAME,
        Some(project),
        setting,
        shown,
        setting.value.clone(),
        &id,
        &providers,
        Some(&on_line),
    )?;
    let back = sets(registry, setting, project);
    let line = Own::new(format!("{id}-line"), name, is_own, everywhere)
        .base(shell, Reveal::Line("reviews", "review-checks"))
        .on_follow(move |_, cx| back(None, cx))
        .line(control, cx);
    Some(line.into_any_element())
}

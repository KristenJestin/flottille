//! A workspace's teardown in a removal's confirmation (`docs/projects.md`, "The teardown"): one
//! box per step, with its label and its line, set to its default; only the steps left checked
//! run. The user's dialog of a removal and the card of an agent's request draw them the same way,
//! each box unfolding and fading in with the dialog, its mark drawn in as it changes.

use std::rc::Rc;

use gpui_design_system::{CheckState, Checkbox, Type as _, enter, palette, space};
use gpui_kit::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, Window, div,
};
use serde_json::Value;

/// One step of a workspace's teardown, as its confirmation shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct TeardownBox {
    pub label: String,
    /// What it runs, with the values its task's parameters give.
    pub line: String,
    /// Its box when the confirmation opens.
    pub checked: bool,
}

impl TeardownBox {
    /// The steps of a workspace as the daemon keeps them.
    pub fn of(steps: &[flottille_core::workspace::Teardown]) -> Vec<TeardownBox> {
        steps
            .iter()
            .map(|step| TeardownBox {
                label: step.label.clone(),
                line: flottille_core::params::shown(&step.line, &step.args),
                checked: step.checked,
            })
            .collect()
    }

    /// A line of an agent's removal card naming a step (`Teardown step, checked: “<label>”:
    /// <line>`), or none for any other line.
    pub fn of_said(said: &str) -> Option<TeardownBox> {
        let (checked, rest) = match said.strip_prefix(CHECKED) {
            Some(rest) => (true, rest),
            None => (false, said.strip_prefix(UNCHECKED)?),
        };
        let (label, line) = rest.strip_prefix('“')?.split_once("”: ")?;
        Some(TeardownBox {
            label: label.to_owned(),
            line: line.to_owned(),
            checked,
        })
    }
}

/// The daemon's words for a step of an agent's removal card (`actions::TEARDOWN_CHECKED`).
const CHECKED: &str = "Teardown step, checked: ";
const UNCHECKED: &str = "Teardown step, unchecked: ";

/// The labels of the steps left checked, in order: what the removal is asked to run.
pub fn chosen(steps: &[TeardownBox], checked: &[bool]) -> Vec<String> {
    steps
        .iter()
        .zip(checked)
        .filter(|(_, checked)| **checked)
        .map(|(step, _)| step.label.clone())
        .collect()
}

/// What a removal's answer says of the teardown steps that failed, for its toast: none when each
/// was done.
pub fn failed_said(removed: &Value) -> Option<String> {
    let failed: Vec<String> = removed["teardown"]
        .as_array()?
        .iter()
        .filter(|step| step["outcome"] == "failed")
        .map(|step| {
            let output = step["output"].as_str().unwrap_or_default();
            let last = output.lines().last().unwrap_or_default();
            format!(
                "“{}” failed: {last}",
                step["label"].as_str().unwrap_or_default()
            )
        })
        .collect();
    (!failed.is_empty()).then(|| failed.join("; "))
}

/// The boxes of `steps`, `checked` saying each one's state; `toggle` is told the step whose box
/// was clicked. They come in after the dialog's words, one after the other (`first` being the
/// place of the first in the dialog's entrance).
pub fn boxes(
    key: &str,
    steps: &[TeardownBox],
    checked: &[bool],
    first: usize,
    toggle: impl Fn(usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let p = palette(cx);
    let toggle = Rc::new(toggle);
    div()
        .flex()
        .flex_col()
        .gap(space::SM)
        .child(
            div()
                .text_size(gpui_kit::px(12.))
                .text_color(p.faint)
                .child("Teardown: the steps left checked run before anything is removed"),
        )
        .children(steps.iter().enumerate().map(|(index, step)| {
            let on = checked.get(index).copied().unwrap_or(step.checked);
            let toggle = toggle.clone();
            let id = format!("{key}-teardown-{index}");
            enter(
                ElementId::Name(format!("{id}-enter").into()),
                first + index,
                div()
                    .flex()
                    .flex_col()
                    .gap(space::XS)
                    .child(
                        Checkbox::new(
                            ElementId::Name(id.clone().into()),
                            match on {
                                true => CheckState::Checked,
                                false => CheckState::Empty,
                            },
                            SharedString::from(step.label.clone()),
                        )
                        .labelled()
                        .on_change(move |_, window, cx| toggle(index, window, cx)),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(format!("{id}-line").into()))
                            .pl(gpui_kit::px(24.))
                            .mono(11.5)
                            .text_color(p.faint)
                            .child(step.line.clone())
                            .test_support(),
                    ),
            )
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_card_s_line_is_read_as_its_box() {
        assert_eq!(
            TeardownBox::of_said("Teardown step, unchecked: “Free the port”: tools/port free"),
            Some(TeardownBox {
                label: "Free the port".into(),
                line: "tools/port free".into(),
                checked: false,
            })
        );
        assert!(TeardownBox::of_said("Nothing would be lost").is_none());
    }

    #[test]
    fn a_removal_s_failed_steps_are_said_with_their_last_line() {
        let removed = json!({"teardown": [
            {"label": "Drop", "outcome": "done"},
            {"label": "Port", "outcome": "failed", "output": "freeing\nno such port"},
        ]});
        assert_eq!(
            failed_said(&removed).as_deref(),
            Some("“Port” failed: no such port")
        );
        assert_eq!(failed_said(&json!({"teardown": []})), None);
    }

    #[test]
    fn a_workspace_s_step_is_shown_with_its_values() {
        let step: flottille_core::workspace::Teardown = serde_json::from_value(json!({
            "label": "Drop", "checked": true, "places": [null], "line": "tools/db drop",
            "args": ["--db", "app login"], "time_limit": 60, "on_failure": "warn",
        }))
        .unwrap();
        assert_eq!(
            TeardownBox::of(&[step])[0].line,
            "tools/db drop --db 'app login'"
        );
    }
}

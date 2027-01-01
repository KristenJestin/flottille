//! What few projects set (`docs/projects.md`, "The file"): what the daemon says of it, and the dialog
//! of what is typed. What is chosen among a few acts at once, in its subject.

use std::collections::BTreeMap;

use flottille_core::command::split_line;
use flottille_core::project::RepositorySet;
use gpui_design_system::{Button, Field, Modal, follow_theme};
use gpui_kit::base::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement, IntoElement as _,
    ParentElement, SharedString, Styled, TestSupportExt as _, Window, div,
};
use serde_json::{Value, json};

use super::{ProjectSettingsPage, Saving, styled_input};
use crate::commands::boxed;
use crate::design::{self, Scale as _};
use crate::opening::Opened;
use crate::sentences::say;
use gpui_design_system::{palette, space};

/// What few projects set, as `project.settings` says it.
#[derive(Clone, Debug, PartialEq)]
pub struct Rare {
    /// What its agents start on when they name nothing; none when they follow every project's.
    pub provider: Option<String>,
    pub model: Option<String>,
    /// The repositories a workspace takes when it names none.
    pub repositories: RepositorySet,
    /// How many agents one may have at work at once.
    pub children: u64,
    /// The seconds a step of its workspaces may take.
    pub run_limit: u64,
    /// What is never run, each in words.
    pub never: Vec<Vec<String>>,
    pub variables: BTreeMap<String, String>,
    /// The format of its pull requests' titles, empty for none.
    pub title: String,
    pub reviewers: Vec<String>,
}

impl Rare {
    /// None for a machine of a version that does not say it: nothing of it is drawn then.
    pub fn of(settings: &Value) -> Option<Self> {
        let text = |key: &str| settings[key].as_str().map(str::to_owned);
        Some(Self {
            children: settings["max_children"].as_u64()?,
            run_limit: settings["run_time_limit"].as_u64()?,
            provider: text("provider"),
            model: text("model"),
            repositories: serde_json::from_value(settings["default_repositories"].clone())
                .unwrap_or(RepositorySet::All),
            never: serde_json::from_value(settings["never"].clone()).unwrap_or_default(),
            variables: serde_json::from_value(settings["variables"].clone()).unwrap_or_default(),
            title: text("pull_request_title").unwrap_or_default(),
            reviewers: super::strings(&settings["reviewers"]),
        })
    }
}

/// What is typed in a dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    Reviewers,
    PullTitle,
    Never,
    Variables,
    /// The git remote of the repository of that path.
    Remote(String),
}

impl Typed {
    /// Its key of `project.set_settings`.
    fn key(&self) -> &'static str {
        match self {
            Typed::Reviewers => "reviewers",
            Typed::PullTitle => "pull_request_title",
            Typed::Never => "never",
            Typed::Variables => "variables",
            Typed::Remote(_) => "remote",
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Typed::Reviewers => say!("project_settings.ends.reviewers"),
            Typed::PullTitle => say!("project_settings.ends.pull_title"),
            Typed::Never => say!("project_settings.runs.never"),
            Typed::Variables => say!("project_settings.workspaces.variables"),
            Typed::Remote(_) => say!("project_settings.repositories.remote"),
        }
    }

    fn hint(&self) -> &'static str {
        match self {
            Typed::Reviewers => say!("project_settings.typed.reviewers"),
            Typed::PullTitle => say!("project_settings.typed.pull_title"),
            Typed::Never => say!("project_settings.typed.never"),
            Typed::Variables => say!("project_settings.typed.variables"),
            Typed::Remote(_) => say!("project_settings.typed.remote"),
        }
    }

    fn example(&self) -> &'static str {
        match self {
            Typed::Reviewers => say!("project_settings.typed.examples.reviewers"),
            Typed::PullTitle => say!("project_settings.typed.examples.pull_title"),
            Typed::Never => say!("project_settings.typed.examples.never"),
            Typed::Variables => say!("project_settings.typed.examples.variables"),
            Typed::Remote(_) => "origin",
        }
    }

    /// Whether it is typed on several lines.
    fn is_long(&self) -> bool {
        matches!(self, Typed::Never | Typed::Variables)
    }

    /// What the daemon is given for what was typed, or why it cannot be.
    fn read(&self, text: &str) -> Result<Value, String> {
        let text = text.trim();
        let lines = || text.lines().map(str::trim).filter(|line| !line.is_empty());
        Ok(match self {
            Typed::PullTitle => json!(text),
            Typed::Remote(_) => json!(text),
            Typed::Reviewers => {
                let names = text.split(|c: char| c == ',' || c.is_whitespace());
                let names = names.map(|name| name.trim_start_matches('@'));
                json!(names.filter(|name| !name.is_empty()).collect::<Vec<_>>())
            }
            Typed::Never => json!(lines().map(split_line).collect::<Result<Vec<_>, _>>()?),
            Typed::Variables => {
                let mut variables = BTreeMap::new();
                for line in lines() {
                    let (name, value) = line
                        .split_once('=')
                        .ok_or_else(|| say!("project_settings.typed.no_equal", line = line))?;
                    variables.insert(name.trim().to_owned(), value.trim().to_owned());
                }
                json!(variables)
            }
        })
    }
}

/// The words of a command as they are typed again: one with a space in it is quoted.
pub(super) fn line_of(words: &[String]) -> String {
    let words =
        words.iter().map(
            |word| match word.is_empty() || word.contains(char::is_whitespace) {
                true => format!("\"{word}\""),
                false => word.clone(),
            },
        );
    words.collect::<Vec<_>>().join(" ")
}

/// The dialog of what is typed: its fields are made as it first opens.
#[derive(Default)]
pub(super) struct Form {
    pub(super) opened: Opened<Typed>,
    line: Option<Entity<InputState>>,
    text: Option<Entity<TextareaState>>,
    pub(super) error: Option<SharedString>,
}

impl ProjectSettingsPage {
    /// What few projects set, once its machine said it.
    pub fn rare(&self) -> Option<&Rare> {
        self.rare.as_ref()
    }

    /// What the dialog of `what` starts from.
    fn typed_now(&self, what: &Typed) -> String {
        let Some(rare) = &self.rare else {
            return String::new();
        };
        match what {
            Typed::Reviewers => rare.reviewers.join(", "),
            Typed::PullTitle => rare.title.clone(),
            Typed::Never => {
                let lines = rare.never.iter().map(|words| line_of(words));
                lines.collect::<Vec<_>>().join("\n")
            }
            Typed::Variables => {
                let lines = rare.variables.iter();
                let lines = lines.map(|(name, value)| format!("{name}={value}"));
                lines.collect::<Vec<_>>().join("\n")
            }
            Typed::Remote(path) => {
                let form = self.forms.iter().find(|form| &form.path == path);
                form.map(|form| form.remote.clone()).unwrap_or_default()
            }
        }
    }

    /// Opens the dialog of `what`, on what the file has.
    pub fn type_rare(&mut self, what: Typed, window: &mut Window, cx: &mut Context<Self>) {
        let (now, example) = (self.typed_now(&what), what.example());
        let focus = match what.is_long() {
            true => {
                let field = self.long_field(window, cx);
                field.update(cx, |field, cx| {
                    field.set_placeholder(example, window, cx);
                    field.set_value(&now, window, cx);
                });
                field.read(cx).focus_handle(cx)
            }
            false => {
                let field = self.short_field(window, cx);
                field.update(cx, |field, cx| {
                    field.set_placeholder(example, window, cx);
                    field.set_value(now, window, cx);
                });
                field.read(cx).focus_handle(cx)
            }
        };
        window.focus(&focus, cx);
        self.typed.error = None;
        self.typed.opened.open(what);
        cx.notify();
    }

    fn short_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(field) = &self.typed.line {
            return field.clone();
        }
        let field = cx.new(|cx| styled_input("", window, cx));
        self._subscriptions
            .push(cx.subscribe(&field, |this, _, event, cx| match event {
                InputEvent::Change => this.typed_changed(cx),
                InputEvent::PressEnter { .. } => this.save_typed(cx),
                _ => {}
            }));
        self.typed.line = Some(field.clone());
        field
    }

    fn long_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
        if let Some(field) = &self.typed.text {
            return field.clone();
        }
        let field = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx).auto_grow(4, 14);
            follow_theme(&mut field, cx);
            field
        });
        self._subscriptions
            .push(cx.subscribe(&field, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.typed_changed(cx);
                }
            }));
        self.typed.text = Some(field.clone());
        field
    }

    fn typed_changed(&mut self, cx: &mut Context<Self>) {
        self.typed.error = None;
        cx.notify();
    }

    /// What is in the field of the dialog open.
    pub fn typed_text(&self, cx: &App) -> String {
        match self.typed.opened.on() {
            Some(what) if what.is_long() => {
                let text = self.typed.text.as_ref();
                text.map(|field| field.read(cx).value().to_string())
            }
            _ => {
                let line = self.typed.line.as_ref();
                line.map(|field| field.read(cx).value().to_string())
            }
        }
        .unwrap_or_default()
    }

    /// The field of the dialog of what is typed on a line, and of what is on several.
    pub fn typed_field(&self) -> Option<&Entity<InputState>> {
        self.typed.line.as_ref()
    }

    pub fn typed_area(&self) -> Option<&Entity<TextareaState>> {
        self.typed.text.as_ref()
    }

    fn typed_savable(&self, cx: &App) -> bool {
        let open = self.typed.opened.on();
        !self.unread.is_saving(cx)
            && open.is_some_and(|what| self.typed_text(cx).trim() != self.typed_now(what).trim())
    }

    pub fn save_typed(&mut self, cx: &mut Context<Self>) {
        if !self.typed_savable(cx) {
            return;
        }
        let Some(what) = self.typed.opened.on().cloned() else {
            return;
        };
        let value = match what.read(&self.typed_text(cx)) {
            Ok(value) => value,
            Err(why) => {
                self.typed.error = Some(why.into());
                return cx.notify();
            }
        };
        match &what {
            Typed::Remote(path) => {
                let saving = Saving::Forge { path: path.clone() };
                let asked = self.typed.opened.ask(saving);
                self.save_repository(path, json!({"remote": value}), asked, cx);
            }
            _ => {
                let asked = self.typed.opened.ask(Saving::Key(what.key()));
                self.save_keys(json!({what.key(): value}), asked, cx);
            }
        }
    }

    fn close_typed(&mut self, cx: &mut Context<Self>) {
        self.typed.opened.close();
        self.typed.error = None;
        cx.notify();
    }

    /// The dialog of what is typed, drawn beside the others of the page.
    pub(super) fn typed_dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let s = this.read(cx);
        let what = s.typed.opened.on().cloned();
        let title = what.as_ref().map_or("", Typed::name);
        let closed = this.downgrade();
        let modal =
            crate::dialogs::modal_of("project-typed-dialog", title, what.is_some(), this, cx)
                .on_close(move |_, cx| {
                    closed.update(cx, |this, cx| this.close_typed(cx)).ok();
                });
        let Some(what) = what else {
            return modal;
        };
        let p = palette(cx);
        let s = this.read(cx);
        let field = match (what.is_long(), &s.typed.text, &s.typed.line) {
            (true, Some(text), _) => div()
                .id("project-typed-text")
                .px(space::MD)
                .py(space::SM)
                .rounded(design::radius::CONTROL)
                .bg(p.field)
                .border_1()
                .border_color(p.field_line)
                .mono_code()
                .child(text.clone())
                .test_support()
                .into_any_element(),
            (_, _, Some(line)) => {
                boxed("project-typed-line", Input::new(line), cx).into_any_element()
            }
            _ => return modal,
        };
        let field = Field::new("project-typed-field", what.name(), field)
            .hint(what.hint())
            .error(s.typed.error.clone());
        modal.child(field).action(
            Button::primary("project-typed-save", say!("common.save"))
                .disabled(!s.typed_savable(cx))
                .on_click(window.listener_for(this, |this, _, _, cx| this.save_typed(cx))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_is_read_as_the_file_has_it() {
        assert_eq!(
            Typed::Reviewers.read("alice, @bob  carol,").unwrap(),
            json!(["alice", "bob", "carol"])
        );
        assert_eq!(
            Typed::Never.read("git push\n\n  rm -rf  \n").unwrap(),
            json!([["git", "push"], ["rm", "-rf"]])
        );
        assert_eq!(
            Typed::Variables.read("A = b=c\nD=").unwrap(),
            json!({"A": "b=c", "D": ""})
        );
        assert!(Typed::Variables.read("no value").is_err());
        assert!(Typed::Never.read("git push && rm").is_err());
    }

    #[test]
    fn a_command_is_typed_again_as_it_was_read() {
        let words = vec!["git".to_owned(), "commit all".to_owned()];
        assert_eq!(split_line(&line_of(&words)).unwrap(), words);
    }

    #[test]
    fn a_machine_of_before_says_nothing_of_it() {
        assert_eq!(Rare::of(&json!({"name": "atlas", "windows": false})), None);
    }
}

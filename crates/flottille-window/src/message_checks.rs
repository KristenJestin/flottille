//! The project's message checks, in the Rules section of its Settings (`docs/projects.md`,
//! "Message checks"): one command line each, run on an agent's commit message, a pull request's
//! title and a squash message. The page says them and holds Edit, which opens their dialog
//! (#1650): never a field typed on the page. The window writes nothing itself: Save is the
//! daemon's (`project.set_message_checks`), and the page shows what the daemon says next.

use gpui_design_system::{
    Button, Field, Modal, Section, Toast, follow_theme, growing, palette, space, toast,
};
use gpui_kit::base::input::{InputEvent, TextareaState};
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, Focusable as _, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, TestSupportExt as _,
    Window, div,
};

use crate::actions::Command;
use crate::commands::perform_later;
use crate::design::{Scale as _, radius};
use crate::opening::{For, Opened, Unread, VALUE};
use crate::project_settings::value_row;
use crate::sentences::say;
use crate::settings::card::{SettingsCard, told};
use crate::settings::frame::as_page;

/// What the section says they are for.
pub const SENTENCE: &str = "Command lines run on a message before an agent commits, opens a pull \
                            request (its title) or merges by squash; {message} stands for the \
                            file that holds it. One that fails refuses it, and the agent is told \
                            why. They are yours: the repository's own hooks never run.";

/// What says that a save of `project`'s was refused, in a toast: no form is there to say it.
pub fn refused(project: &str) -> String {
    format!("The message checks of {project} were not saved")
}

pub struct MessageChecks {
    shell: crate::commands::ShellOf,
    project: String,
    /// Made when first drawn, since a text field needs a window.
    field: Option<Entity<TextareaState>>,
    /// The checks as the daemon last said them; none until it answered.
    saved: Option<Vec<String>>,
    /// The saves not read again, on which Edit waits.
    unread: Unread,
    /// Why the last save was refused, under the field until the text changes.
    problem: Option<SharedString>,
    /// Its dialog.
    form: Opened,
    _subscriptions: Vec<Subscription>,
}

impl MessageChecks {
    pub fn new(shell: crate::commands::ShellOf, project: String) -> Self {
        let unread = Unread::of(&shell, format!("{project}/message_checks"));
        Self {
            shell,
            project,
            field: None,
            saved: None,
            unread,
            problem: None,
            form: Opened::default(),
            _subscriptions: Vec::new(),
        }
    }

    pub fn saved(&self) -> Option<&Vec<String>> {
        self.saved.as_ref()
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn field(&self) -> Option<&Entity<TextareaState>> {
        self.field.as_ref()
    }

    /// The text in the field.
    pub fn typed(&self, cx: &gpui_kit::App) -> Option<String> {
        self.field
            .as_ref()
            .map(|field| field.read(cx).value().to_string())
    }

    /// The checks the field holds: one a line, blank lines left out.
    fn lines(&self, cx: &gpui_kit::App) -> Option<Vec<String>> {
        self.typed(cx).map(|typed| {
            typed
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect()
        })
    }

    /// Opens the dialog, its field holding the checks kept.
    pub fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = match self.field.clone() {
            Some(field) => field,
            None => self.make_field(window, cx),
        };
        let text = self.saved.clone().unwrap_or_default().join("\n");
        field.update(cx, |field, cx| field.set_value(&text, window, cx));
        // Its field takes the focus, as every form's dialog gives it.
        let focus = field.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.problem = None;
        self.form.open(());
        cx.notify();
    }

    /// The dialog closed by Cancel, Escape or its scrim: what was typed is dropped as it opens
    /// again.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.form.is_open() {
            self.form.close();
            self.problem = None;
            cx.notify();
        }
    }

    /// Whether its dialog is open.
    pub fn is_open(&self) -> bool {
        self.form.is_open()
    }

    /// Whether Save has something to write: the field differs from what the daemon last said.
    pub fn savable(&self, cx: &gpui_kit::App) -> bool {
        !self.unread.is_saving(cx) && self.is_edited(cx)
    }

    /// Whether the field differs from what the daemon last said.
    fn is_edited(&self, cx: &gpui_kit::App) -> bool {
        match (&self.saved, self.lines(cx)) {
            (Some(saved), Some(lines)) => *saved != lines,
            _ => false,
        }
    }

    /// What the settings say the file declares, in the read numbered `read`: the field follows it
    /// unless something is being typed.
    pub fn read(
        &mut self,
        read: u64,
        checks: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.unread.is_old(read) {
            return;
        }
        self.unread.read(read, cx);
        if !self.is_edited(cx)
            && let Some(field) = self.field.clone()
        {
            let text = checks.join("\n");
            field.update(cx, |field, cx| field.set_value(&text, window, cx));
        }
        self.saved = Some(checks);
        cx.notify();
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        let Some(checks) = self.lines(cx) else {
            return;
        };
        if !self.savable(cx) {
            return;
        }
        let asked = self.form.ask(());
        self.unread.saving(VALUE, VALUE, &asked, cx);
        self.problem = None;
        let command = Command::SaveMessageChecks {
            project: self.project.clone(),
            checks,
            asked,
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// The daemon's answer to a save: the checks it wrote, or why it wrote nothing, said under
    /// the field it was asked from. What is typed in a dialog opened since stays.
    pub fn answered(
        &mut self,
        asked: &For,
        saved: Result<Vec<String>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let its = self.form.answered(asked, saved.is_ok());
        match saved {
            Ok(checks) => {
                let typing = self.form.is_open() && self.is_edited(cx);
                if !typing && let Some(field) = self.field.clone() {
                    let text = checks.join("\n");
                    field.update(cx, |field, cx| field.set_value(&text, window, cx));
                }
                self.saved = Some(checks);
                self.unread.known(cx);
            }
            Err(why) => {
                let read = Command::ReadProjectSettings(self.project.clone());
                perform_later(&self.shell, read, cx);
                match its {
                    true => self.problem = Some(why.into()),
                    false => toast(Toast::failure(refused(&self.project)).detail(why), cx),
                }
            }
        }
        cx.notify();
    }

    fn make_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
        let field = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder("pnpm commitlint --edit {message}");
            follow_theme(&mut field, cx);
            field
        });
        self._subscriptions
            .push(cx.subscribe(&field, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.problem = None;
                    cx.notify();
                }
            }));
        if let Some(saved) = &self.saved {
            let text = saved.join("\n");
            field.update(cx, |field, cx| field.set_value(&text, window, cx));
        }
        self.field = Some(field.clone());
        field
    }
}

impl MessageChecks {
    /// The dialog they are typed in, drawn beside the project's settings: open while editing. A
    /// refusal is said under its field, and the dialog stays.
    pub fn dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let s = this.read(cx);
        let (project, open) = (s.project.clone(), s.form.is_open());
        let id = |part: &str| ElementId::Name(format!("message-checks-{part}-{project}").into());
        let closed = this.downgrade();
        let modal = crate::dialogs::modal_of(
            id("dialog"),
            "Commit and pull request checks",
            open,
            this,
            cx,
        )
        .on_close(move |_, cx| {
            closed.update(cx, |this, cx| this.close(cx)).ok();
        });
        let s = this.read(cx);
        // Made as it opens (`edit`): a dialog never opened has nothing to show.
        let Some(field) = s.field.clone() else {
            return modal;
        };
        let p = palette(cx);
        let text = div()
            .id(id("text"))
            .px(space::MD)
            .py(space::SM)
            .rounded(radius::CONTROL)
            .bg(p.field)
            .border_1()
            .border_color(p.field_line)
            .mono_code()
            .child(field)
            .test_support();
        // The field grows by a line as a check is added, and its height eases there.
        let text = growing(id("text-height"), text);
        modal
            .child(
                Field::new(id("input-field"), "One command line per line", text)
                    .optional()
                    .hint("None by default. A check that cannot run refuses too.")
                    .error(s.problem.clone()),
            )
            .action(
                Button::primary(id("save"), "Save")
                    .disabled(!s.savable(cx))
                    .on_click(window.listener_for(this, |this, _, _, cx| this.save(cx))),
            )
    }
}

impl Render for MessageChecks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let project = self.project.clone();
        let id = |part: &str| ElementId::Name(format!("message-checks-{part}-{project}").into());
        let edit = Button::secondary(id("edit"), "Edit")
            .disabled(self.saved.is_none() || self.unread.holds(VALUE, cx))
            .on_click(cx.listener(|this, _, window, cx| this.edit(window, cx)));
        let saved = self.saved.clone().unwrap_or_default().join("\n");
        if as_page(cx) {
            let none = say!("settings.subjects.no_text");
            return SettingsCard::new("message-checks")
                .title(say!("project_settings.ends.words"))
                .sentence(say!("project_settings.ends.words_line"))
                .line(told("message-checks", None, &saved, none, true, edit, cx))
                .into_any_element();
        }
        Section::new(
            format!("message-checks-{project}"),
            "Commit and pull request checks",
        )
        .sentence(SENTENCE)
        .child(Field::new(
            id("field"),
            "One command line per line",
            value_row(id, &saved, "None", edit, cx),
        ))
        .into_any_element()
    }
}

//! The project's conventions in its Settings (`docs/projects.md`, "Branch format" and "Pull
//! request template"): the regular expression its branches match, a field of the Branches
//! section, and the description of a pull request opened without one, beside the message checks.
//! Each is off when empty. The page says it and holds Edit, which opens its dialog (#1650): never a
//! field typed on the page. The window writes nothing itself: Save is the daemon's
//! (`project.set_conventions`), and the page shows what the daemon says next.
//!
//! The title rule (#1889, `docs/projects.md`, "Title rule") is one too: the project's, in its
//! Instructions, and the user's for every project, in Settings › Agents, which
//! `provider.set_new_session_title_rule` saves.

use gpui_design_system::{
    Button, Field, Modal, Section, Toast, Type as _, follow_theme, growing, palette, space, toast,
};
use gpui_kit::base::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, Focusable as _, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, TestSupportExt as _,
    Window, div, px,
};

use crate::actions::Command;
use crate::commands::perform_later;
use crate::opening::{For, Opened, Unread, VALUE};
use crate::project_settings::{field_frame, styled_input, value_row};

/// Which convention a section edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    BranchFormat,
    PullRequestTemplate,
    /// The project's title rule, in place of the global one.
    TitleRule,
    /// The user's title rule for every project: the section of Settings, of no project.
    GlobalTitleRule,
}

/// The dialog of the global title rule, among the window's modals.
pub const GLOBAL_TITLE_RULE_MODAL: &str = "global-title-rule";

impl Kind {
    /// Its key in `project.settings` and `project.set_conventions`.
    pub fn key(self) -> &'static str {
        match self {
            Kind::BranchFormat => "branch_format",
            Kind::PullRequestTemplate => "pull_request_template",
            Kind::TitleRule | Kind::GlobalTitleRule => "title_rule",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Kind::BranchFormat => "branch-format",
            Kind::PullRequestTemplate => "pull-request-template",
            Kind::TitleRule => "title-rule",
            Kind::GlobalTitleRule => "global-title-rule",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::BranchFormat => "Allowed names",
            Kind::PullRequestTemplate => "Template, in Markdown",
            Kind::TitleRule | Kind::GlobalTitleRule => "Title rule",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Kind::BranchFormat => "Empty: any name. Anchor with ^ and $.",
            Kind::PullRequestTemplate => {
                "Off when empty: a pull request opened without a \
                                          description has none."
            }
            Kind::TitleRule => {
                "One line, in your words. The limits stay: 3 to 8 words, 60 characters. Empty: \
                 the global rule."
            }
            Kind::GlobalTitleRule => {
                "One line, in your words. The limits stay: 3 to 8 words, 60 characters. Empty: \
                 Flottille's guidance alone."
            }
        }
    }

    /// What its row says when it is off.
    fn empty(self) -> &'static str {
        match self {
            Kind::BranchFormat => "Any name",
            Kind::PullRequestTemplate | Kind::GlobalTitleRule => "None",
            Kind::TitleRule => "The global rule",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Kind::BranchFormat => "Branch format",
            Kind::PullRequestTemplate => "Pull request template",
            Kind::TitleRule | Kind::GlobalTitleRule => "Title rule",
        }
    }

    fn placeholder(self) -> &'static str {
        match self {
            Kind::BranchFormat => "^(feat|fix|chore)/[A-Z]+-[0-9]+-[a-z0-9-]+$",
            Kind::PullRequestTemplate => "## Why\n\n## How to verify",
            Kind::TitleRule | Kind::GlobalTitleRule => {
                "Start with the ticket's key, then what is done"
            }
        }
    }

    /// What a field holds compared with what is kept: a pattern without its surrounding spaces,
    /// a template as typed.
    fn kept(self, typed: &str) -> String {
        match self {
            Kind::BranchFormat | Kind::TitleRule | Kind::GlobalTitleRule => typed.trim().to_owned(),
            Kind::PullRequestTemplate => match typed.trim().is_empty() {
                true => String::new(),
                false => typed.to_owned(),
            },
        }
    }

    /// What says that its save was refused, in a toast: no form is there to say it. `project` is
    /// the one it is of, empty for the global rule.
    pub fn refused(self, project: &str) -> String {
        match self {
            Kind::BranchFormat => format!("The branch format of {project} was not saved"),
            Kind::PullRequestTemplate => {
                format!("The pull request template of {project} was not saved")
            }
            Kind::TitleRule => format!("The title rule of {project} was not saved"),
            Kind::GlobalTitleRule => "The title rule was not saved".to_owned(),
        }
    }

    fn saved(self, value: &str) -> Toast {
        match (self, value.is_empty()) {
            (Kind::BranchFormat, true) => Toast::success("Branch format saved")
                .detail("Branches are no longer checked against a format."),
            (Kind::BranchFormat, false) => Toast::success("Branch format saved")
                .detail(format!("New branches must match {value}.")),
            (Kind::PullRequestTemplate, true) => Toast::success("Pull request template saved")
                .detail("A pull request opened without a description has none."),
            (Kind::PullRequestTemplate, false) => Toast::success("Pull request template saved")
                .detail("A pull request opened without a description takes it."),
            (Kind::TitleRule, true) => Toast::success("Title rule saved")
                .detail("This project's new sessions follow the global rule."),
            (Kind::TitleRule, false) => {
                Toast::success("Title rule saved").detail("This project's new sessions follow it.")
            }
            (Kind::GlobalTitleRule, true) => Toast::success("Title rule saved")
                .detail("New sessions follow Flottille's guidance alone."),
            (Kind::GlobalTitleRule, false) => Toast::success("Title rule saved")
                .detail("New sessions follow it, unless their project has its own."),
        }
    }
}

/// The field of a section, made when first drawn since a text field needs a window: one line
/// for a pattern, several for a template.
#[derive(Clone)]
enum Text {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
}

impl Text {
    fn value(&self, cx: &App) -> String {
        match self {
            Text::Line(field) => field.read(cx).value().to_string(),
            Text::Area(field) => field.read(cx).value().to_string(),
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        let focus = match self {
            Text::Line(field) => field.read(cx).focus_handle(cx),
            Text::Area(field) => field.read(cx).focus_handle(cx),
        };
        window.focus(&focus, cx);
    }

    fn set(&self, text: &str, window: &mut Window, cx: &mut App) {
        match self {
            Text::Line(field) => field.update(cx, |field, cx| field.set_value(text, window, cx)),
            Text::Area(field) => field.update(cx, |field, cx| field.set_value(text, window, cx)),
        }
    }
}

pub struct Convention {
    shell: crate::commands::ShellOf,
    project: String,
    kind: Kind,
    field: Option<Text>,
    /// The convention as the daemon last said it, empty when off; none until it answered.
    saved: Option<String>,
    /// The saves not read again, on which Edit waits.
    unread: Unread,
    /// Why the last save was refused, under the field until the text changes.
    problem: Option<SharedString>,
    /// Its dialog.
    form: Opened,
    /// What all machines have to do with the global title rule's section, given by the Settings
    /// page that shows it.
    pub(crate) scope: crate::all_settings::ScopeSlot,
    _subscriptions: Vec<Subscription>,
}

impl Convention {
    pub fn new(shell: crate::commands::ShellOf, project: String, kind: Kind) -> Self {
        let unread = Unread::of(&shell, format!("{project}/{}", kind.key()));
        Self {
            shell,
            project,
            kind,
            field: None,
            saved: None,
            unread,
            problem: None,
            form: Opened::default(),
            scope: Default::default(),
            _subscriptions: Vec::new(),
        }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The field takes the focus when its dialog is on top.
    pub fn focus_handle(&self, cx: &App) -> Option<gpui_kit::FocusHandle> {
        self.field.as_ref().map(|field| match field {
            Text::Line(field) => field.read(cx).focus_handle(cx),
            Text::Area(field) => field.read(cx).focus_handle(cx),
        })
    }

    /// What the daemon says is kept, when it says it without a window at hand (`provider.list`):
    /// the field takes it when the dialog opens.
    pub fn known(&mut self, value: String, cx: &mut Context<Self>) {
        if self.saved.as_ref() != Some(&value) {
            self.saved = Some(value);
            cx.notify();
        }
    }

    /// The convention the file has, empty when off.
    pub fn saved(&self) -> Option<&str> {
        self.saved.as_deref()
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// The text in the field, none before it is drawn.
    pub fn typed(&self, cx: &App) -> Option<String> {
        self.field.as_ref().map(|field| field.value(cx))
    }

    /// Types `text` into the field, as the user would.
    pub fn type_text(&self, text: &str, window: &mut Window, cx: &mut App) {
        if let Some(field) = &self.field {
            field.set(text, window, cx);
        }
    }

    /// Opens its dialog, the field holding what is kept.
    pub fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = match self.field.clone() {
            Some(field) => field,
            None => self.make_field(window, cx),
        };
        field.set(self.saved.as_deref().unwrap_or_default(), window, cx);
        // Its field takes the focus, as every form's dialog gives it.
        field.focus(window, cx);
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
    pub fn savable(&self, cx: &App) -> bool {
        !self.unread.is_saving(cx) && self.is_edited(cx)
    }

    /// Whether the field differs from what the daemon last said.
    fn is_edited(&self, cx: &App) -> bool {
        match (&self.saved, self.typed(cx)) {
            (Some(saved), Some(typed)) => *saved != self.kind.kept(&typed),
            _ => false,
        }
    }

    /// What the settings say the file holds, in the read numbered `read`: the field follows it
    /// unless something is being typed.
    pub fn read(&mut self, read: u64, value: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.unread.is_old(read) {
            return;
        }
        self.unread.read(read, cx);
        let typing = self.savable(cx) || self.unread.is_saving(cx);
        if !typing && let Some(field) = self.field.clone() {
            field.set(&value, window, cx);
        }
        self.saved = Some(value);
        cx.notify();
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        let Some(typed) = self.typed(cx) else {
            return;
        };
        if !self.savable(cx) {
            return;
        }
        let asked = self.form.ask(self.kind);
        self.unread.saving(VALUE, VALUE, &asked, cx);
        self.problem = None;
        let command = match self.kind {
            Kind::GlobalTitleRule => Command::SaveTitleRule {
                value: self.kind.kept(&typed),
                asked,
            },
            _ => Command::SaveConvention {
                project: self.project.clone(),
                key: self.kind.key(),
                value: self.kind.kept(&typed),
                asked,
            },
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// The daemon's answer to a save of the global title rule: the rule new sessions follow now,
    /// and whether it is all machines' (this machine's emptied under it), which the toast says.
    pub fn answered_global(
        &mut self,
        asked: &For<Kind>,
        saved: Result<(String, bool), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let said = match &saved {
            Ok((rule, true)) => Some(
                Toast::success("This machine follows all machines' title rule")
                    .detail(format!("New sessions follow it: {rule}")),
            ),
            _ => None,
        };
        self.settled(asked, saved.map(|(rule, _)| rule), said, window, cx);
    }

    /// The daemon's answer to a save: the convention it wrote, or why it wrote nothing, said
    /// under the field it was asked from.
    pub fn answered(
        &mut self,
        asked: &For<Kind>,
        saved: Result<String, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settled(asked, saved, None, window, cx);
    }

    /// A save answered, its toast `said` when it is not the kind's own: the dialog it was asked
    /// from closes, and what is typed in one opened since stays.
    fn settled(
        &mut self,
        asked: &For<Kind>,
        saved: Result<String, String>,
        said: Option<Toast>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let its = self.form.answered(asked, saved.is_ok());
        match saved {
            Ok(value) => {
                toast(said.unwrap_or_else(|| self.kind.saved(&value)), cx);
                let typing = self.form.is_open() && self.is_edited(cx);
                if !typing && let Some(field) = self.field.clone() {
                    field.set(&value, window, cx);
                }
                self.saved = Some(value);
                self.unread.known(cx);
            }
            Err(why) => {
                match self.kind {
                    // Said with the providers, never read by the section.
                    Kind::GlobalTitleRule => {
                        self.unread.known(cx);
                    }
                    _ => {
                        let read = Command::ReadProjectSettings(self.project.clone());
                        perform_later(&self.shell, read, cx);
                    }
                }
                match its {
                    true => self.problem = Some(why.into()),
                    false => toast(
                        Toast::failure(asked.what.refused(&self.project)).detail(why),
                        cx,
                    ),
                }
            }
        }
        cx.notify();
    }

    fn make_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Text {
        let placeholder = self.kind.placeholder();
        let field = match self.kind {
            Kind::BranchFormat | Kind::TitleRule | Kind::GlobalTitleRule => {
                let field = cx.new(|cx| styled_input(placeholder, window, cx));
                self._subscriptions
                    .push(cx.subscribe(&field, |this, _, event, cx| match event {
                        InputEvent::Change => this.changed(cx),
                        InputEvent::PressEnter { .. } => this.save(cx),
                        _ => {}
                    }));
                Text::Line(field)
            }
            Kind::PullRequestTemplate => {
                let field = cx.new(|cx| {
                    let mut field = TextareaState::new(window, cx)
                        .auto_grow(4, 14)
                        .placeholder(placeholder);
                    follow_theme(&mut field, cx);
                    field
                });
                self._subscriptions
                    .push(cx.subscribe(&field, |this, _, event, cx| {
                        if matches!(event, InputEvent::Change) {
                            this.changed(cx);
                        }
                    }));
                Text::Area(field)
            }
        };
        if let Some(saved) = &self.saved {
            field.set(saved, window, cx);
        }
        self.field = Some(field.clone());
        field
    }

    /// Save follows what is typed, and a refusal leaves once the text changes.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        cx.notify();
    }
}

impl Convention {
    /// The dialog it is typed in, drawn beside the project's settings: open while editing. A
    /// refusal is said under its field, and the dialog stays.
    pub fn dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let s = this.read(cx);
        let (project, kind, open) = (s.project.clone(), s.kind, s.form.is_open());
        let id = |part: &str| element(kind, &project, part);
        let closed = this.downgrade();
        let modal = crate::dialogs::modal_of(id("dialog"), kind.title(), open, this, cx).on_close(
            move |_, cx| {
                closed.update(cx, |this, cx| this.close(cx)).ok();
            },
        );
        let s = this.read(cx);
        // Made as it opens (`edit`): a dialog never opened has nothing to show.
        let Some(field) = s.field.clone() else {
            return modal;
        };
        let p = palette(cx);
        let control = match field {
            Text::Line(field) => field_frame(id("input"), &field, cx).into_any_element(),
            Text::Area(field) => {
                let text = div()
                    .id(id("text"))
                    .px(space::MD)
                    .py(space::SM)
                    .rounded(px(8.))
                    .bg(p.field)
                    .border_1()
                    .border_color(p.line2)
                    .mono(12.5)
                    .line_height(px(20.))
                    .child(field)
                    .test_support();
                // The field grows by a line as the template does, and its height eases there.
                growing(id("text-height"), text).into_any_element()
            }
        };
        modal
            .child(
                Field::new(id("input-field"), kind.label(), control)
                    .optional()
                    .hint(kind.hint())
                    .error(s.problem.clone()),
            )
            .action(
                Button::primary(id("save"), "Save")
                    .disabled(!s.savable(cx))
                    .on_click(window.listener_for(this, |this, _, _, cx| this.save(cx))),
            )
    }
}

impl Render for Convention {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (project, kind) = (self.project.clone(), self.kind);
        let id = |part: &str| element(kind, &project, part);
        let edit = Button::secondary(id("edit"), "Edit")
            .disabled(self.saved.is_none() || self.unread.holds(VALUE, cx))
            .on_click(cx.listener(|this, _, window, cx| this.edit(window, cx)));
        let saved = self.saved.clone().unwrap_or_default();
        let field = Field::new(
            id("field"),
            kind.label(),
            value_row(id, &saved, kind.empty(), edit, cx),
        );
        // The branch format is a field of the page's Branches section, beside the prefix.
        match kind {
            Kind::BranchFormat => field.into_any_element(),
            Kind::TitleRule => {
                Section::new(format!("{}-section-{project}", kind.id()), "Session titles")
                    .sentence(
                        "How this project's sessions are titled, in place of the global rule. An \
                     agent reads it when it titles its session or launches one.",
                    )
                    .child(field)
                    .into_any_element()
            }
            Kind::GlobalTitleRule => crate::all_settings::scoped(
                Section::new(format!("{}-section", kind.id()), "Session titles"),
                self.scope.get(),
                cx,
            )
            .sentence(
                "How sessions are titled, for every project unless it has its own rule. An agent \
                 reads it when it titles its session or launches one; your own title always wins.",
            )
            .child(field)
            .into_any_element(),
            Kind::PullRequestTemplate => Section::new(
                format!("{}-section-{project}", kind.id()),
                "Pull request template",
            )
            .sentence(
                "The description of a pull request an agent opens without one, in Markdown. \
                 Agents are told it exists, so that they fill it rather than replace it.",
            )
            .child(field)
            .into_any_element(),
        }
    }
}

/// The id of a convention's element: `<kind>-<part>-<project>`, `<kind>-<part>` of no project.
fn element(kind: Kind, project: &str, part: &str) -> ElementId {
    match project.is_empty() {
        true => ElementId::Name(format!("{}-{part}", kind.id()).into()),
        false => ElementId::Name(format!("{}-{part}-{project}", kind.id()).into()),
    }
}

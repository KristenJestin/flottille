//! The memory in a project's settings (`docs/memory.md`, "In the window"): the project's own
//! switch, shown while the memory is on on this machine, and its private words, which a global
//! entry may never name, edited in a dialog (rule 13). The window writes nothing itself:
//! `memory.set {project, on}` and `{project, private}` are the daemon's.
//!
//! What moves: the section folds away while the memory is off on the machine and unfolds when it
//! is on; the private words fade in where the former ones were when they change; a refusal unfolds
//! under the dialog's field; the switch and the buttons fade as the kit's do.

use gpui_design_system::{
    Button, Card, Field, Modal, Section, Switch, Toast, presence, space, toast,
};
use gpui_kit::base::input::{Input, InputState};
use gpui_kit::{
    App, Context, ElementId, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Window, div,
};
use serde_json::{Value, json};

use crate::actions::Command;
use crate::commands::{ShellOf, boxed, line_field, perform_later};
use crate::opening::{For, Opened, Unread, VALUE};
use crate::project_settings::value_row;
use crate::providers::next_read;

/// What the daemon's answers lead to.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// `memory.settings` of the project, the read `asked`.
    Read { asked: u64 },
    /// `memory.set` of the project.
    Set(For<Setting>),
}

/// What of the project's memory is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    On,
    Private,
}

impl Setting {
    /// What says that it was refused, in a toast: no form of `project` is there to say it.
    pub fn refused(self, project: &str) -> String {
        match self {
            Setting::On => format!("The memory of {project} was not turned on or off"),
            Setting::Private => format!("The private words of {project} were not saved"),
        }
    }
}

pub struct ProjectMemory {
    shell: ShellOf,
    project: String,
    asked: u64,
    /// `memory.settings {project}`, once answered.
    said: Option<Value>,
    /// What the switch was asked to become.
    switching: Option<bool>,
    form: Opened,
    field: Option<Entity<InputState>>,
    problem: Option<SharedString>,
    /// The private words saved and not read again, on which Edit waits.
    unread: Unread,
}

impl ProjectMemory {
    pub fn new(shell: ShellOf, project: String) -> Self {
        let unread = Unread::of(&shell, format!("{project}/memory"));
        Self {
            shell,
            project,
            asked: 0,
            said: None,
            switching: None,
            form: Opened::default(),
            field: None,
            problem: None,
            unread,
        }
    }

    fn ask(&self, method: &str, params: Value, then: Then, cx: &mut App) {
        perform_later(
            &self.shell,
            Command::Ask {
                method: method.to_owned(),
                params,
                then: crate::extensions::Then::Memory(super::Then::Project(
                    self.project.clone(),
                    then,
                )),
            },
            cx,
        );
    }

    /// Reads the project's switch and words.
    pub fn read(&mut self, cx: &mut App) {
        self.asked = next_read();
        let asked = self.asked;
        self.ask(
            "memory.settings",
            json!({"project": self.project}),
            Then::Read { asked },
            cx,
        );
    }

    pub fn answered(&mut self, then: Then, answer: Result<Value, String>, cx: &mut Context<Self>) {
        match then {
            Then::Read { asked } => {
                if asked == self.asked
                    && let Ok(said) = answer
                {
                    self.said = Some(said);
                    self.switching = None;
                    self.unread.read(asked, cx);
                    cx.notify();
                }
            }
            Then::Set(asked) => {
                if asked.what == Setting::On {
                    self.switching = None;
                }
                let its = self.form.answered(&asked, answer.is_ok());
                match answer {
                    Ok(said) => {
                        self.said = Some(said);
                        // A read asked before says what it was.
                        self.asked = next_read();
                        self.unread.known(cx);
                    }
                    Err(why) => {
                        self.read(cx);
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
        }
    }

    fn on(&self) -> bool {
        self.switching.unwrap_or_else(|| {
            self.said
                .as_ref()
                .is_none_or(|said| said["project"]["on"] != false)
        })
    }

    fn private(&self) -> Vec<String> {
        self.said
            .as_ref()
            .and_then(|said| said["project"]["private"].as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|word| word.as_str().map(str::to_owned))
            .collect()
    }

    fn flip(&mut self, cx: &mut Context<Self>) {
        let on = !self.on();
        self.switching = Some(on);
        self.ask(
            "memory.set",
            json!({"project": self.project, "on": on}),
            Then::Set(For::no_form(Setting::On)),
            cx,
        );
        cx.notify();
    }

    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.is_none() {
            self.field = Some(line_field("Acme, Orbit", window, cx));
        }
        let words = self.private().join(", ");
        if let Some(field) = &self.field {
            field.update(cx, |field, cx| field.set_value(&words, window, cx));
        }
        self.problem = None;
        self.form.open(());
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(field) = &self.field else {
            return;
        };
        let words: Vec<String> = field
            .read(cx)
            .value()
            .split([',', '\n'])
            .map(str::trim)
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect();
        let asked = self.form.ask(Setting::Private);
        self.unread.saving(VALUE, VALUE, &asked, cx);
        self.ask(
            "memory.set",
            json!({"project": self.project, "private": words}),
            Then::Set(asked),
            cx,
        );
        cx.notify();
    }

    /// Its dialog, drawn with the project's settings' others.
    pub fn dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let closed = this.downgrade();
        let open = this.read(cx).form.is_open();
        let modal = crate::dialogs::modal_of(
            "project-memory-private-form",
            "Private words",
            open,
            this,
            cx,
        )
        .sentence(
            "Words that are this project's own: a client, a product, a person. A global entry \
             that names one is refused, as one naming the project is.",
        )
        .on_close(move |_, cx| {
            closed
                .update(cx, |this, cx| {
                    this.form.close();
                    cx.notify();
                })
                .ok();
        });
        let s = this.read(cx);
        let Some(field) = &s.field else {
            return modal;
        };
        modal
            .child(
                Field::new(
                    "project-memory-private-field",
                    "Words",
                    boxed("project-memory-private-words-box", Input::new(field), cx),
                )
                .hint("Separated by commas.")
                .error(s.problem.clone()),
            )
            .action(
                Button::primary("project-memory-private-save", "Save")
                    .disabled(s.unread.is_saving(cx))
                    .on_click(window.listener_for(this, |this, _, _, cx| this.save(cx))),
            )
    }
}

impl Render for ProjectMemory {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Shown while the memory is on on this machine: off there, it is off everywhere.
        let shown = self.said.as_ref().is_some_and(|said| said["on"] != false);
        let id = |part: &str| ElementId::Name(format!("project-memory-private-{part}").into());
        let edit = Button::secondary("project-memory-private-edit", "Edit")
            .disabled(self.said.is_none() || self.unread.holds(VALUE, cx))
            .on_click(cx.listener(|this, _, window, cx| this.edit(window, cx)));
        let words = self.private().join(", ");
        let body = div()
            .p(space::LG)
            .flex()
            .flex_col()
            .child(
                Switch::new(
                    "project-memory-on",
                    self.on(),
                    "Keep the memory of the work",
                )
                .hint(
                    "Off, this project records nothing, its agents note and recall nothing, \
                         and its sessions start with none of it. Its entries stay.",
                )
                .disabled(self.said.is_none() || self.switching.is_some())
                .on_click(cx.listener(|this, _, _, cx| this.flip(cx))),
            )
            .child(div().pt(space::MD).child(Field::new(
                "project-memory-private",
                "Private words",
                value_row(id, &words, "None", edit, cx),
            )));
        presence(
            "project-memory-block",
            shown,
            Section::new("project-memory", "Memory")
                .sentence("What this project's sessions remember of its work.")
                .child(Card::new().id("project-memory-card").child(body)),
        )
    }
}

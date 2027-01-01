//! The memory in a project's settings (`docs/memory.md`, "In the window"): the project's own
//! switch, shown while the memory is on on this machine. The window writes nothing itself:
//! `memory.set {project, on}` is the daemon's.
//!
//! What moves: the section folds away while the memory is off on the machine and unfolds when it
//! is on; the switch fades as the kit's do.

use gpui_design_system::{Card, Section, Switch, Toast, presence, space, toast};
use gpui_kit::{App, Context, IntoElement, ParentElement, Render, Styled, Window, div};
use serde_json::{Value, json};

use crate::actions::Command;
use crate::commands::{ShellOf, perform_later};
use crate::providers::next_read;

/// What the daemon's answers lead to.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// `memory.settings` of the project, the read `asked`.
    Read { asked: u64 },
    /// `memory.set` of the project's switch.
    Set,
}

/// What says that the switch of `project` was refused, in a toast.
pub fn refused(project: &str) -> String {
    format!("The memory of {project} was not turned on or off")
}

pub struct ProjectMemory {
    shell: ShellOf,
    project: String,
    asked: u64,
    /// `memory.settings {project}`, once answered.
    said: Option<Value>,
    /// What the switch was asked to become.
    switching: Option<bool>,
}

impl ProjectMemory {
    pub fn new(shell: ShellOf, project: String) -> Self {
        Self {
            shell,
            project,
            asked: 0,
            said: None,
            switching: None,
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

    /// Reads the project's switch.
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
                    cx.notify();
                }
            }
            Then::Set => {
                self.switching = None;
                match answer {
                    Ok(said) => {
                        self.said = Some(said);
                        // A read asked before says what it was.
                        self.asked = next_read();
                    }
                    Err(why) => {
                        self.read(cx);
                        toast(Toast::failure(refused(&self.project)).detail(why), cx);
                    }
                }
                cx.notify();
            }
        }
    }

    pub(crate) fn is_known(&self) -> bool {
        self.said.is_some()
    }

    /// Whether the memory is on on this machine: off there, it is off everywhere.
    pub(crate) fn is_on_everywhere(&self) -> bool {
        self.said.as_ref().is_some_and(|said| said["on"] != false)
    }

    pub(crate) fn is_switching(&self) -> bool {
        self.switching.is_some()
    }

    /// Whether the project keeps nothing, its own way or every project's.
    pub(crate) fn is_off(&self) -> bool {
        self.is_known() && !(self.is_on_everywhere() && self.on())
    }

    pub(crate) fn on(&self) -> bool {
        self.switching.unwrap_or_else(|| {
            self.said
                .as_ref()
                .is_none_or(|said| said["project"]["on"] != false)
        })
    }

    pub(crate) fn flip(&mut self, cx: &mut Context<Self>) {
        let on = !self.on();
        self.switching = Some(on);
        self.ask(
            "memory.set",
            json!({"project": self.project, "on": on}),
            Then::Set,
            cx,
        );
        cx.notify();
    }
}

impl Render for ProjectMemory {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Shown while the memory is on on this machine: off there, it is off everywhere.
        let shown = self.is_on_everywhere();
        let body = div().p(space::LG).flex().flex_col().child(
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
        );
        presence(
            "project-memory-block",
            shown,
            Section::new("project-memory", "Memory")
                .sentence("What this project's sessions remember of its work.")
                .child(Card::new().id("project-memory-card").child(body)),
        )
    }
}

//! The values of a task's parameters (`docs/projects.md`, "Parameters"), asked before the user runs
//! it: a dialog with a field per parameter, a box per boolean, each with its label and its bounds.
//! A value outside them is said under its field, and nothing runs; the values within them go to
//! the daemon, which checks them again. Whatever ran the task (a place's ▶, the Tasks tab's Run, a
//! session's rail) is given the values back and runs it as it would have without them.

use std::rc::Rc;

use flottille_core::params::{ParamKind, TaskParam};
use gpui_design_system::{
    Button, CheckState, Checkbox, Field, Select, SelectOption, follow_theme, space,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, FocusHandle, Focusable as _, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, Window, div,
};
use serde_json::{Map, Value};

use crate::commands::{boxed, problem_line};

/// The dialog's id; each parameter's field is `run-param-<name>`, its button `run-params-run`.
pub const MODAL: &str = "run-params";

/// What runs the task once its values are given.
type OnRun = Rc<dyn Fn(Map<String, Value>, &mut App)>;

/// What the user gives a parameter.
enum Given {
    Text(Entity<InputState>),
    Checked(bool),
    /// The index of the chosen option: an optional choice's first option is none.
    Chosen(usize),
}

pub struct RunParams {
    open: bool,
    task: String,
    line: String,
    params: Vec<TaskParam>,
    given: Vec<Given>,
    /// What is wrong with each value, under its field.
    errors: Vec<Option<SharedString>>,
    /// What is wrong with the values together.
    problem: Option<SharedString>,
    on_run: Option<OnRun>,
    focus: Option<FocusHandle>,
    _subscriptions: Vec<Subscription>,
}

impl Default for RunParams {
    fn default() -> Self {
        Self::new()
    }
}

impl RunParams {
    pub fn new() -> Self {
        Self {
            open: false,
            task: String::new(),
            line: String::new(),
            params: Vec::new(),
            given: Vec::new(),
            errors: Vec::new(),
            problem: None,
            on_run: None,
            focus: None,
            _subscriptions: Vec::new(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The field of a string parameter.
    pub fn field(&self, name: &str) -> Option<&Entity<InputState>> {
        let at = self.params.iter().position(|param| param.name == name)?;
        match &self.given[at] {
            Given::Text(field) => Some(field),
            _ => None,
        }
    }

    /// What is said under a parameter's field.
    pub fn error(&self, name: &str) -> Option<&str> {
        let at = self.params.iter().position(|param| param.name == name)?;
        self.errors[at].as_deref()
    }

    /// Opens the dialog on the task `task`, its fields empty; `on_run` is given the values.
    pub fn open(
        &mut self,
        task: &str,
        line: &str,
        params: &[TaskParam],
        on_run: impl Fn(Map<String, Value>, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._subscriptions.clear();
        self.given = params
            .iter()
            .map(|param| match param.kind {
                ParamKind::String => {
                    let placeholder = SharedString::from(param.pattern.clone().unwrap_or_default());
                    let field = cx.new(|cx| {
                        let mut field = InputState::new(window, cx).placeholder(placeholder);
                        follow_theme(&mut field, cx);
                        field
                    });
                    Given::Text(field)
                }
                ParamKind::Boolean => Given::Checked(false),
                ParamKind::Choice => Given::Chosen(0),
            })
            .collect();
        for (at, given) in self.given.iter().enumerate() {
            if let Given::Text(field) = given {
                // Typing clears what was said of the value; Enter runs.
                self._subscriptions.push(cx.subscribe_in(
                    field,
                    window,
                    move |this, _, event, _, cx| match event {
                        InputEvent::Change => {
                            if this.errors[at].take().is_some() | this.problem.take().is_some() {
                                cx.notify();
                            }
                        }
                        InputEvent::PressEnter { .. } => this.run(cx),
                        _ => {}
                    },
                ));
            }
        }
        self.task = task.to_owned();
        self.line = line.to_owned();
        self.params = params.to_vec();
        self.errors = vec![None; params.len()];
        self.problem = None;
        self.on_run = Some(Rc::new(on_run));
        self.open = true;
        self.focus = self.given.iter().find_map(|given| match given {
            Given::Text(field) => Some(field.read(cx).focus_handle(cx)),
            _ => None,
        });
        if let Some(focus) = &self.focus {
            window.focus(focus, cx);
        }
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }

    /// Ticks or unticks a boolean.
    pub fn check(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(at) = self.params.iter().position(|param| param.name == name)
            && let Given::Checked(set) = &mut self.given[at]
        {
            *set = !*set;
            self.problem = None;
            cx.notify();
        }
    }

    /// Chooses the option `index` of a choice.
    pub fn choose(&mut self, name: &str, index: usize, cx: &mut Context<Self>) {
        if let Some(at) = self.params.iter().position(|param| param.name == name)
            && let Given::Chosen(chosen) = &mut self.given[at]
        {
            *chosen = index;
            self.errors[at] = None;
            self.problem = None;
            cx.notify();
        }
    }

    /// The choice's options: none first when it may be left out.
    fn options(param: &TaskParam) -> Vec<Option<String>> {
        let none = (param.optional).then_some(None);
        none.into_iter()
            .chain(param.values.iter().cloned().map(Some))
            .collect()
    }

    /// The values as given, each checked against its bounds: what is wrong is said under its
    /// field, and nothing runs; within them, the task runs with them.
    pub fn run(&mut self, cx: &mut Context<Self>) {
        let mut values = Map::new();
        let mut wrong = false;
        for (at, param) in self.params.iter().enumerate() {
            let value = match &self.given[at] {
                Given::Text(field) => {
                    let text = field.read(cx).value().to_string();
                    (!text.is_empty()).then_some(Value::String(text))
                }
                Given::Checked(set) => set.then_some(Value::Bool(true)),
                Given::Chosen(index) => Self::options(param)
                    .get(*index)
                    .cloned()
                    .flatten()
                    .map(Value::String),
            };
            self.errors[at] = match &value {
                None if param.required() => Some(format!("Required: {}.", param.bounds()).into()),
                None => None,
                Some(value) => param
                    .value(value)
                    .err()
                    .map(|why| format!("{}.", capital(&why)).into()),
            };
            wrong |= self.errors[at].is_some();
            if let Some(value) = value {
                values.insert(param.name.clone(), value);
            }
        }
        if !wrong
            && let Err(why) =
                flottille_core::params::arguments(&self.task, &self.params, Some(&values))
        {
            self.problem = Some(capital(why.strip_prefix("refused: ").unwrap_or(&why)).into());
            wrong = true;
        }
        if wrong {
            cx.notify();
            return;
        }
        if let Some(on_run) = self.on_run.clone() {
            on_run(values, cx);
        }
        self.close(cx);
    }

    /// The field of one parameter.
    fn row(&self, at: usize, cx: &mut Context<Self>) -> Field {
        let param = &self.params[at];
        let name = param.name.clone();
        let id = format!("run-param-{name}");
        let bounds = param.bounds();
        let control = match &self.given[at] {
            Given::Text(field) => boxed(id.clone(), Input::new(field), cx).into_any_element(),
            Given::Checked(set) => {
                let state = match set {
                    true => CheckState::Checked,
                    false => CheckState::Empty,
                };
                let this = cx.entity().downgrade();
                let flag = param.flag.clone().unwrap_or_default();
                Checkbox::new(ElementId::Name(id.clone().into()), state, flag)
                    .labelled()
                    .on_change(move |_, _, cx| {
                        this.update(cx, |this, cx| this.check(&name, cx)).ok();
                    })
                    .into_any_element()
            }
            Given::Chosen(chosen) => {
                let options = Self::options(param).into_iter().map(|value| match value {
                    Some(value) => SelectOption::new(
                        SharedString::from(value.clone()),
                        SharedString::from(value),
                    ),
                    None => SelectOption::new("none", "None"),
                });
                let this = cx.entity().downgrade();
                Select::new(ElementId::Name(id.clone().into()), options, *chosen)
                    .on_choose(move |index, _, cx| {
                        this.update(cx, |this, cx| this.choose(&name, index, cx))
                            .ok();
                    })
                    .into_any_element()
            }
        };
        let mut field = Field::new(
            ElementId::Name(format!("{id}-field").into()),
            SharedString::from(param.name.clone()),
            control,
        )
        .hint(SharedString::from(bounds))
        .error(self.errors[at].clone());
        if param.optional && param.kind != ParamKind::Boolean {
            field = field.optional();
        }
        field
    }

    /// Asks the values of `task`'s parameters in the dialog, `on_run` given them; false for a task
    /// with none, which runs as it is.
    pub fn ask(
        shell: &gpui_kit::WeakEntity<crate::shell::Shell>,
        task: &crate::tasks::TaskInfo,
        on_run: impl Fn(Map<String, Value>, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if task.params.is_empty() {
            return false;
        }
        let Some(dialog) = shell
            .upgrade()
            .map(|shell| shell.read(cx).run_params().clone())
        else {
            return false;
        };
        dialog.update(cx, |dialog, cx| {
            dialog.open(&task.name, &task.line, &task.params, on_run, window, cx)
        });
        true
    }

    /// What has the focus when the dialog opens.
    pub fn focus_handle(&self) -> Option<FocusHandle> {
        self.focus.clone()
    }
}

/// `text` with a capital first letter.
pub(crate) fn capital(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

impl Render for RunParams {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let rows: Vec<_> = (0..self.params.len()).map(|at| self.row(at, cx)).collect();
        crate::dialogs::modal(MODAL, format!("Run {}", self.task), self.open, cx)
            .sentence(format!(
                "Its values go after `{}` as whole arguments, never through a shell.",
                self.line
            ))
            .on_close(move |_, cx| {
                this.update(cx, |this, cx| this.close(cx)).ok();
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().flex().flex_col().gap(space::LG).children(rows))
                    .child(problem_line(
                        "run-params-error",
                        self.problem.clone(),
                        space::SM,
                        cx,
                    )),
            )
            .action(
                Button::primary("run-params-run", "Run")
                    .on_click(cx.listener(|this, _, _, cx| this.run(cx))),
            )
    }
}

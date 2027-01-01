//! The Check Flottille section of Settings, General: what `flottille doctor` checks (#1179,
//! `docs/cli.md`, "flottille doctor"). Each provider is a row with whether its agents can run,
//! why not, and where the window can make it the fix (Turn on); then the sandbox that confines
//! the agents' commands, then the command lines the projects' forges and trackers need. The
//! window decides nothing: each part is the daemon's own answer (`provider.list`, `daemon.status`,
//! `project.programs`), read when the section is first shown and when the user asks again.
//!
//! What moves: the section's body unfolds in place of its skeleton (`awaiting`), a state fades
//! when its words change (`changing`), a fix unfolds and folds away with the state it mends
//! (`presence_of`), and the buttons are the kit's (their hover and press fade).

use gpui_design_system::{Icon, Toast, icon, toast};
use gpui_kit::{
    Context, ElementId, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    TestSupportExt as _, div, px,
};
use serde_json::{Value, json};

use crate::a11y::Told as _;
use crate::actions::Command;
use crate::design::Scale as _;
use crate::programs::ProgramState;
use crate::providers::Provider;
use crate::sentences::say;

/// What to do with the daemon's answer to a request of the section.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// `provider.list`.
    Providers,
    /// `daemon.status`: the sandbox's part.
    Sandbox,
    /// `project.programs` of `project`.
    Programs { project: String },
    /// `provider.enable` of `name`, after which the providers are read again.
    Enable { name: String },
}

/// What the daemon says confines the commands of the agents (`daemon.status`'s `sandbox`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sandbox {
    pub warnings: Vec<String>,
}

impl Sandbox {
    fn of(value: &Value) -> Sandbox {
        Sandbox {
            warnings: value["warnings"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|warning| warning.as_str().map(str::to_owned))
                .collect(),
        }
    }
}

/// A command line a project's forge or tracker needs, with the projects that need it.
#[derive(Clone, Debug, PartialEq)]
struct Needed {
    state: ProgramState,
    used_by: Vec<String>,
}

pub struct CheckSection {
    shell: crate::commands::ShellOf,
    /// Asked once the section is shown: never in a loop.
    started: bool,
    providers: Option<Vec<Provider>>,
    sandbox: Option<Result<Sandbox, String>>,
    programs: Vec<Needed>,
    /// Requests sent and not answered: Check again waits for them.
    pending: usize,
}

impl CheckSection {
    pub fn new(shell: crate::commands::ShellOf) -> Self {
        Self {
            shell,
            started: false,
            providers: None,
            sandbox: None,
            programs: Vec::new(),
            pending: 0,
        }
    }

    /// Whether it asked the daemon already ([`Self::ensure`]).
    pub fn is_started(&self) -> bool {
        self.started
    }

    /// Reads the checks the first time the section is shown.
    pub fn ensure(&mut self, cx: &mut Context<Self>) {
        if !self.started {
            self.started = true;
            // The page is being drawn while it asks: after.
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                this.update(cx, |this, cx| this.check_again(cx)).ok();
            });
        }
    }

    /// Reads every check anew.
    pub fn check_again(&mut self, cx: &mut Context<Self>) {
        if self.pending > 0 {
            return;
        }
        self.started = true;
        // Its machine's projects, not those of the machine in front (#1271).
        let machine = self.shell.machine();
        let projects: Vec<String> = self
            .shell
            .upgrade()
            .map(|shell| shell.read(cx).projects_on(machine))
            .unwrap_or_default();
        self.programs.clear();
        self.ask("provider.list", json!({}), Then::Providers, cx);
        self.ask("daemon.status", json!({}), Then::Sandbox, cx);
        for project in projects {
            let params = json!({"name": project});
            self.ask("project.programs", params, Then::Programs { project }, cx);
        }
        cx.notify();
    }

    fn ask(&mut self, method: &str, params: Value, then: Then, cx: &mut Context<Self>) {
        self.pending += 1;
        self.shell.perform(
            Command::Ask {
                method: method.to_owned(),
                params,
                then: crate::extensions::Then::Check(then),
            },
            cx,
        );
    }

    /// The fix of a provider that is off: what its switch in Settings does.
    pub fn turn_on(&mut self, name: &str, cx: &mut Context<Self>) {
        let then = Then::Enable {
            name: name.to_owned(),
        };
        self.ask("provider.enable", json!({"name": name}), then, cx);
    }

    /// The providers as the section reads them, with the program each one needs.
    pub fn providers(&self) -> &[Provider] {
        self.providers.as_deref().unwrap_or_default()
    }

    /// The daemon's answer to a request of the section.
    pub fn answered(&mut self, then: Then, answer: Result<Value, String>, cx: &mut Context<Self>) {
        self.pending = self.pending.saturating_sub(1);
        match then {
            Then::Providers => {
                if let Ok(read) = &answer {
                    self.providers = Some(
                        read["providers"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(Provider::of)
                            .collect(),
                    );
                }
            }
            Then::Sandbox => {
                self.sandbox = Some(answer.map(|status| Sandbox::of(&status["sandbox"])));
            }
            Then::Programs { project } => {
                if let Ok(read) = &answer {
                    let states = read["repositories"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .chain(std::iter::once(&read["tracker"]).filter(|t| !t.is_null()));
                    for state in states {
                        let state = ProgramState::of(state);
                        match self.programs.iter_mut().find(|needed| {
                            needed.state.program == state.program && needed.state.host == state.host
                        }) {
                            Some(needed) => {
                                if !needed.used_by.contains(&project) {
                                    needed.used_by.push(project.clone());
                                }
                            }
                            None => self.programs.push(Needed {
                                state,
                                used_by: vec![project.clone()],
                            }),
                        }
                    }
                }
            }
            Then::Enable { name } => match answer {
                // The state of the row is read again, as `doctor` would say it.
                // The shell is being updated while it hands the answer: ask after.
                Ok(_) => {
                    let this = cx.entity().downgrade();
                    self.pending += 1;
                    cx.defer(move |cx| {
                        this.update(cx, |this, cx| {
                            this.pending -= 1;
                            this.ask("provider.list", json!({}), Then::Providers, cx);
                        })
                        .ok();
                    });
                }
                Err(why) => toast(
                    Toast::failure(say!("settings.check.not_turned_on", name = name)).detail(why),
                    cx,
                ),
            },
        }
        cx.notify();
    }
}

/// One thing checked, as Settings, Version says it in a line.
pub(crate) struct Found {
    /// What its element is named after.
    pub id: String,
    pub name: String,
    /// Whether it works; none while it is turned off, or not read yet.
    pub well: Option<bool>,
    /// What is wrong, or that it is off.
    pub said: Option<String>,
    /// The provider that [`CheckSection::turn_on`] mends.
    pub turn_on: Option<String>,
}

impl CheckSection {
    /// Whether answers are waited for.
    pub fn is_checking(&self) -> bool {
        self.pending > 0
    }

    /// What was found, `None` until something was: each provider, what the commands of a session
    /// are kept from, then each program the projects need.
    pub(crate) fn found(&self) -> Option<Vec<Found>> {
        let mut found = Vec::new();
        for provider in self.providers.as_ref()? {
            let well = provider.enabled.then_some(provider.ready);
            let mut said: Vec<String> = Vec::new();
            match well {
                None => said.push(say!("common.is_off").to_owned()),
                Some(false) => said.extend(provider.why.clone()),
                Some(true) => {}
            }
            said.extend(provider.warnings.iter().cloned());
            found.push(Found {
                id: format!("provider-{}", provider.name),
                name: provider.title.clone(),
                well,
                said: (!said.is_empty()).then(|| said.join(" · ")),
                turn_on: (!provider.enabled).then(|| provider.name.clone()),
            });
        }
        let (well, said) = match &self.sandbox {
            None => (None, Some(say!("settings.check.reading").to_owned())),
            Some(Err(why)) => (Some(false), Some(why.clone())),
            Some(Ok(sandbox)) if sandbox.warnings.is_empty() => (Some(true), None),
            Some(Ok(sandbox)) => (Some(false), Some(sandbox.warnings.join(" · "))),
        };
        found.push(Found {
            id: "sandbox".to_owned(),
            name: say!("settings.subjects.version.check_sandbox").to_owned(),
            well,
            said,
            turn_on: None,
        });
        for Needed { state, used_by } in &self.programs {
            let lacks = state.lacks().unwrap_or_default();
            found.push(Found {
                id: format!("program-{}-{}", state.program, state.host),
                name: say!(
                    "settings.subjects.version.check_program",
                    program = state.program,
                    projects = used_by.join(", ")
                ),
                well: Some(state.is_ready()),
                said: (!state.is_ready() && !lacks.is_empty()).then_some(lacks),
                turn_on: None,
            });
        }
        Some(found)
    }
}

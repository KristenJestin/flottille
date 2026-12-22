//! A new session from the phone (#1768): what the New session sheet offers for a project, with
//! the window's defaults (`flottille-window`'s `composer.rs`, `first_pick`; its mode picker; its
//! place menu), and the parameters of `agent.start` as the window's composer sends them
//! (`actions.rs`, `start_params`).

use serde_json::{Value, json};

use crate::MobileError;

/// What a session of a project can start on, and the choices made when the user changes none.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StartChoices {
    /// The agents a session can start on now (enabled and ready), in the machine's order.
    pub agents: Vec<StartAgent>,
    /// The agent chosen: the project's, else the one chosen for new sessions, else the first;
    /// empty when none can start a session.
    pub agent: String,
    /// When no agent can start a session: why each cannot, in the window's words.
    pub why_none: Vec<String>,
    /// The mode a session the user starts is in, `ask`, `auto` or `full`.
    pub mode: String,
    /// The project's workspaces, by name; the project's folder is the place none names.
    pub places: Vec<StartPlace>,
    /// The repositories a new workspace takes (the project's default set), each with the base
    /// rule its field proposes, as the window's New workspace form asks them.
    pub repositories: Vec<StartRepository>,
}

/// A repository a new workspace takes, and what its base field proposes while it is empty.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StartRepository {
    /// Its path in the project (`.` for the project's folder).
    pub path: String,
    /// What the window names it by: the project's name for its folder, else its path.
    pub label: String,
    /// `base: main, else master`, or `base: the project's rule` while none is known.
    pub rule: String,
}

/// An agent a session can start on.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StartAgent {
    /// Its provider's name, what `agent.start` takes.
    pub name: String,
    /// What it is shown by (`Claude`).
    pub title: String,
    /// The model and the effort a session on it starts with, as the window chooses them: the
    /// project's model for the project's provider, the ones chosen for new sessions for theirs;
    /// none for the machine's default.
    pub model: Option<String>,
    pub effort: Option<String>,
    /// What the user can act on before a session starts on it (`Codex's login expired: sign in
    /// again…`), as the window says it under its pickers.
    pub warnings: Vec<String>,
    /// The usage limits of its account on that machine; empty for one that gives none.
    pub limits: Vec<StartLimit>,
}

/// One window of the usage limits of an agent's account.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StartLimit {
    /// How much of it is used, in the window's words: `5-hour limit: 67% used`.
    pub said: String,
    /// When it resets, in milliseconds since the epoch, when the agent says it.
    pub resets_at: Option<u64>,
}

/// A workspace of the project, and whether a session can start there now.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StartPlace {
    pub workspace: String,
    /// False while it is prepared, or when its preparation failed.
    pub ready: bool,
}

const MODES: [&str; 3] = ["ask", "auto", "full"];

/// The sheet's choices, from `provider.list` and `workspace.list` of the project.
pub(crate) fn choices(
    providers: &Value,
    workspaces: &Value,
    repositories: &Value,
    default_set: &Value,
) -> StartChoices {
    let list = providers["providers"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let offered: Vec<&Value> = list
        .iter()
        .filter(|provider| provider["enabled"] == true && provider["ready"] == true)
        .collect();
    let is_offered = |name: &str| offered.iter().any(|provider| provider["name"] == name);
    let project = (
        providers["project"]["provider"].as_str(),
        providers["project"]["model"].as_str(),
    );
    let setting = &providers["new_session"];
    let setting = (
        setting["provider"].as_str(),
        setting["model"].as_str(),
        setting["effort"].as_str(),
    );
    let agents: Vec<StartAgent> = offered
        .iter()
        .map(|provider| {
            let name = provider["name"].as_str().unwrap_or_default();
            let projects = project_model(provider, project, name);
            let (mut model, mut effort) = (projects.clone(), None);
            // The setting gives what the project leaves out, and its effort goes with its own
            // model only.
            if setting.0 == Some(name) {
                if model.is_none() {
                    model = setting.1.map(str::to_owned);
                }
                if model.as_deref() == setting.1 {
                    effort = setting.2.map(str::to_owned);
                }
            }
            let (model, effort) = kept(provider, projects.as_deref(), model, effort);
            let kinds = provider["warning_kinds"].as_array();
            let warnings = provider["warnings"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .filter(|(at, _)| {
                    kinds
                        .and_then(|kinds| kinds.get(*at))
                        .and_then(Value::as_str)
                        == Some("sign_in")
                })
                .filter_map(|(_, warning)| warning.as_str().map(str::to_owned))
                .collect();
            StartAgent {
                name: name.to_owned(),
                title: provider["title"].as_str().unwrap_or(name).to_owned(),
                model,
                effort,
                warnings,
                limits: provider["limits"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|window| {
                        Some(StartLimit {
                            said: flottille_protocol::words::limit_said(window)?,
                            resets_at: window["resets_at"].as_u64(),
                        })
                    })
                    .collect(),
            }
        })
        .collect();
    let agent = [project.0, setting.0]
        .into_iter()
        .flatten()
        .find(|name| is_offered(name))
        .or_else(|| agents.first().map(|agent| agent.name.as_str()))
        .unwrap_or_default()
        .to_owned();
    let why_none = match agents.is_empty() {
        true if list.is_empty() => vec!["Flottille lists no provider".to_owned()],
        true => list.iter().map(provider_state).collect(),
        false => Vec::new(),
    };
    let mode = providers["new_session_mode"]
        .as_str()
        .filter(|mode| MODES.contains(mode))
        .unwrap_or("auto")
        .to_owned();
    let mut places: Vec<StartPlace> = workspaces["workspaces"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|workspace| {
            Some(StartPlace {
                workspace: workspace["name"].as_str()?.to_owned(),
                ready: workspace["steps"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .all(|step| matches!(step["state"].as_str(), Some("done" | "skipped"))),
            })
        })
        .collect();
    places.sort_by(|a, b| a.workspace.cmp(&b.workspace));
    let project = repositories["name"].as_str().unwrap_or_default();
    // The default set when the project names one, else every repository.
    let taken: Option<Vec<&str>> = default_set
        .as_array()
        .map(|set| set.iter().filter_map(Value::as_str).collect());
    let repositories = repositories["repositories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|repository| {
            let path = repository["path"].as_str()?;
            if taken.as_ref().is_some_and(|taken| !taken.contains(&path)) {
                return None;
            }
            let rule: Vec<&str> = repository["base"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            Some(StartRepository {
                path: path.to_owned(),
                label: match path {
                    "." if !project.is_empty() => project.to_owned(),
                    path => path.to_owned(),
                },
                rule: rule_said(&rule),
            })
        })
        .collect();
    StartChoices {
        agents,
        agent,
        why_none,
        mode,
        places,
        repositories,
    }
}

/// What a repository's base field says when it is empty, as the window's form says it.
fn rule_said(rule: &[&str]) -> String {
    match rule {
        [first, rest @ ..] => {
            let rest: String = rest.iter().map(|b| format!(", else {b}")).collect();
            format!("base: {first}{rest}")
        }
        [] => "base: the project's rule".to_owned(),
    }
}

/// `workspace.create`'s parameters, as the window's New workspace form sends them: a name typed
/// (the form makes nothing without one), no ticket, the project's default set of repositories,
/// the branch when one is typed, and the bases typed.
pub(crate) fn workspace_params(
    project: &str,
    name: &str,
    branch: Option<&str>,
    bases: &std::collections::HashMap<String, String>,
) -> Result<Value, MobileError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(MobileError::new("a workspace needs a name"));
    }
    let branch = branch.map(str::trim).filter(|branch| !branch.is_empty());
    let bases: std::collections::BTreeMap<&str, &str> = bases
        .iter()
        .map(|(path, base)| (path.as_str(), base.trim()))
        .filter(|(_, base)| !base.is_empty())
        .collect();
    Ok(json!({
        "project": project,
        "name": name,
        "ticket": null,
        "repositories": null,
        "branch": branch,
        "bases": bases,
    }))
}

/// The ids `provider` lists, once a session said them.
fn listed(provider: &Value) -> Option<Vec<&str>> {
    provider["models"].as_array().map(|models| {
        models
            .iter()
            .filter_map(|model| model["id"].as_str())
            .collect()
    })
}

/// The model listed under `id` (or `id` without its date suffix), as the window's
/// `Provider::model` finds it.
fn model_of<'a>(provider: &'a Value, id: &str) -> Option<&'a Value> {
    let listed = flottille_protocol::models::listed_model(listed(provider)?, id)?;
    provider["models"]
        .as_array()?
        .iter()
        .find(|model| model["id"] == listed)
}

/// The model a session takes when none is asked, as the window's `Provider::default_model`.
fn default_model(provider: &Value) -> Option<&Value> {
    let models = provider["models"].as_array()?;
    if let Some(marked) = models
        .iter()
        .find(|model| model["default"] == true && model["stands_for"].is_null())
    {
        return Some(marked);
    }
    let stands_for = models
        .iter()
        .find(|model| model["id"] == flottille_protocol::models::OWN_CHOICE)
        .and_then(|model| model["stands_for"].as_str());
    let ids = listed(provider)?;
    let id = stands_for
        .and_then(|s| ids.iter().copied().find(|id| *id == s))
        .or_else(|| {
            ids.iter()
                .copied()
                .find(|id| *id != flottille_protocol::models::OWN_CHOICE)
        })?;
    models.iter().find(|model| model["id"] == id)
}

/// The project's model, when a session on `name` without a model takes it: the one of its
/// family a session starts on when the list dropped it (the window's `project_model`).
fn project_model(
    provider: &Value,
    project: (Option<&str>, Option<&str>),
    name: &str,
) -> Option<String> {
    let model = project.1.filter(|_| project.0 == Some(name))?;
    let resolved = listed(provider)
        .and_then(|ids| flottille_protocol::models::resolved_model(ids, model))
        .unwrap_or(model);
    Some(resolved.to_owned())
}

/// The model and effort, less a model or an effort the provider is known not to offer, as the
/// window's `Pick::kept`: a model the list dropped is the one of its family a session starts on,
/// one of no family offered goes with its effort, and the project's model stays (the machine
/// says why it cannot start on it).
fn kept(
    provider: &Value,
    projects: Option<&str>,
    mut model: Option<String>,
    mut effort: Option<String>,
) -> (Option<String>, Option<String>) {
    if let Some(asked) = &model
        && model_of(provider, asked).is_none()
        && let Some(resolved) =
            listed(provider).and_then(|ids| flottille_protocol::models::resolved_model(ids, asked))
    {
        model = Some(resolved.to_owned());
    }
    if let Some(asked) = &model
        && provider["models"].is_array()
        && model_of(provider, asked).is_none()
        && projects != Some(asked.as_str())
    {
        model = None;
        effort = None;
    }
    if model.is_none() {
        model = projects.map(str::to_owned);
    }
    let of = match &model {
        Some(model) => model_of(provider, model),
        None => default_model(provider),
    };
    if let Some(chosen) = &effort
        && let Some(efforts) = of.and_then(|model| model["efforts"].as_array())
        && !efforts.iter().any(|offered| offered == chosen.as_str())
    {
        effort = None;
    }
    (model, effort)
}

/// A provider's state in a sentence, as the window's `Provider::state` says it.
fn provider_state(provider: &Value) -> String {
    let name = provider["name"].as_str().unwrap_or_default();
    match provider["why"].as_str() {
        Some(why) => format!("{name} {why}"),
        None if provider["ready"] == true => "Ready".to_owned(),
        None => format!("{name} is not ready"),
    }
}

/// `agent.start`'s parameters, as the window's composer sends them: what is left out is a null,
/// which the daemon reads as absent. What the window refuses before it sends is refused here.
pub(crate) fn params(
    project: &str,
    workspace: Option<&str>,
    agent: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    mode: &str,
    message: &str,
) -> Result<Value, MobileError> {
    if !MODES.contains(&mode) {
        return Err(MobileError::new(format!(
            "{} is not a mode: ask, auto or full",
            mode.escape_debug()
        )));
    }
    let message = message.trim();
    if message.is_empty() {
        return Err(MobileError::new("the message is empty"));
    }
    Ok(json!({
        "project": project,
        "workspace": workspace,
        "provider": agent,
        "model": model,
        "effort": effort,
        "gate_mode": mode,
        "message": message,
    }))
}

/// The title of a session started: the machine's, else the first line of its message, as the
/// window's composer names it.
pub(crate) fn title(started: &Value, message: &str) -> String {
    match started["agent"]["title"].as_str() {
        Some(title) if !title.trim().is_empty() => title.to_owned(),
        _ => message
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default()
            .to_owned(),
    }
}

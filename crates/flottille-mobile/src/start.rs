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
pub(crate) fn choices(providers: &Value, workspaces: &Value) -> StartChoices {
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
            let (mut model, mut effort) = (None, None);
            if project.0 == Some(name) {
                model = project.1;
            }
            // The setting gives what the project leaves out, and its effort goes with its own
            // model only.
            if setting.0 == Some(name) {
                if model.is_none() {
                    model = setting.1;
                }
                if model == setting.1 {
                    effort = setting.2;
                }
            }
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
                model: model.map(str::to_owned),
                effort: effort.map(str::to_owned),
                warnings,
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
    StartChoices {
        agents,
        agent,
        why_none,
        mode,
        places,
    }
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

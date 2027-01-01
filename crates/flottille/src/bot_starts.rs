//! What a new bot starts with (`docs/bots.md`, "What a new bot starts with"): its own model, and
//! those of its sessions and of its helpers, as the user chose them once for the bots to come, in
//! `new-bot.toml`. A bot made keeps what it was made with: a change here changes none.

use std::sync::Arc;

use flottille_core::bot::{ModelLine, Models};
use flottille_core::paths::Paths;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::bots::{checked_on, launched_checked, settle_lines};
use crate::daemon::Daemon;
use crate::projects::Failure;

const FILE: &str = "new-bot.toml";

/// Said when the user chose others.
const CHANGED: &str = "bot.starts_changed";

/// What the user chose, as the file says it; none while they chose nothing.
fn read(paths: &Paths) -> Result<Option<Models>, String> {
    match std::fs::read_to_string(paths.new_bot()) {
        Ok(text) => Models::parse(&text)
            .map(Some)
            .map_err(|error| format!("{FILE}: {error}")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{FILE}: {error}")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    models: Option<Models>,
}

/// Answers `bot.starts` and `bot.set_starts`.
pub fn call(daemon: &Arc<Daemon>, method: &str, params: Value) -> Result<Value, Failure> {
    if method == "bot.set_starts" {
        let Set { models } = serde_json::from_value(params)?;
        set(daemon, models)?;
    }
    let models = read(&daemon.paths).map_err(|why| Failure::new("invalid-config", why))?;
    Ok(json!({"models": models}))
}

fn set(daemon: &Daemon, models: Option<Models>) -> Result<(), Failure> {
    let mut models = models.unwrap_or_default();
    let said = |lines: &[ModelLine]| !lines.is_empty();
    let said = (said(&models.sessions_models), said(&models.helpers_models));
    settle_lines(&mut models, said);
    if let Some(provider) = &models.bot_provider {
        let (model, effort) = (models.bot.clone(), models.bot_effort.clone());
        models.bot = checked_on(daemon, provider, None, model, effort)?;
    }
    launched_checked(daemon, &mut models, None, &Models::default())?;
    let file = daemon.paths.new_bot();
    let written = match models == Models::default() {
        true => match std::fs::remove_file(&file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        },
        false => {
            let text = models
                .to_toml()
                .map_err(|error| Failure::new("unavailable", format!("{FILE}: {error}")))?;
            std::fs::create_dir_all(&daemon.paths.config)
                .and_then(|()| crate::providers::write_in_place(&file, &text))
        }
    };
    written.map_err(|error| Failure::new("unavailable", format!("{FILE}: {error}")))?;
    daemon
        .emit(CHANGED, json!({}))
        .map(drop)
        .map_err(|error| Failure::new("unavailable", error.to_string()))
}

/// Gives `params` of `bot.create` what the user chose for a new bot, for each part its `models` say
/// nothing of. What cannot run any more, or cannot be read, is left out: it never keeps a bot from
/// being made.
pub fn fill(daemon: &Daemon, params: &mut Value) {
    let starts = match read(&daemon.paths) {
        Ok(Some(starts)) => starts,
        Ok(None) => return,
        Err(why) => {
            eprintln!("flottille daemon: {why}: a new bot starts without it");
            return;
        }
    };
    let runs = |provider: &Option<String>, model: Option<&String>, effort: &Option<String>| {
        provider.as_ref().is_none_or(|provider| {
            checked_on(daemon, provider, None, model.cloned(), effort.clone()).is_ok()
        })
    };
    let kept = |lines: &[ModelLine]| -> Vec<ModelLine> {
        lines
            .iter()
            .filter(|line| runs(&line.provider, Some(&line.model), &line.effort))
            .cloned()
            .collect()
    };
    let own = runs(
        &starts.bot_provider,
        starts.bot.as_ref(),
        &starts.bot_effort,
    );
    let (sessions, helpers) = (kept(&starts.sessions_models), kept(&starts.helpers_models));
    let Some(params) = params.as_object_mut() else {
        return;
    };
    let models = params.entry("models").or_insert(Value::Null);
    if models.is_null() {
        *models = json!({});
    }
    let Some(models) = models.as_object_mut() else {
        return;
    };
    let leaves_out = |keys: &[&str]| !keys.iter().any(|key| models.contains_key(*key));
    let (no_own, no_sessions, no_helpers) = (
        leaves_out(&["bot", "bot_provider", "bot_effort"]),
        leaves_out(&["sessions_models", "sessions"]),
        leaves_out(&["helpers_models", "helpers", "helpers_as_sessions"]),
    );
    if no_own && own {
        models.insert("bot".into(), json!(starts.bot));
        models.insert("bot_provider".into(), json!(starts.bot_provider));
        models.insert("bot_effort".into(), json!(starts.bot_effort));
    }
    if no_sessions {
        models.insert("sessions_models".into(), json!(sessions));
    }
    if no_helpers {
        models.insert("helpers_models".into(), json!(helpers));
        models.insert(
            "helpers_as_sessions".into(),
            json!(starts.helpers_as_sessions),
        );
    }
}

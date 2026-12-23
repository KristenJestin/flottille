//! A bot's ⋯ on the phone (`docs/bots.md`, "Its settings"): what the window's bot menu reads and
//! changes, through the same methods, on the bot's machine.

use serde_json::{Map, Value, json};

use crate::MobileError;
use crate::mobile::Core;

/// The entries of a bot's own memory a read lists, as the window's first page does.
const MEMORY_PAGE: u64 = 50;

/// The days and the ceiling of a machine that does not say them yet: the daemon's defaults
/// (`flottille_core::bot`, which the mobile core does not link).
const STALE_DAYS: u32 = 3;
const CEILING: u64 = 120_000;

/// A bot's settings as `bot.show` gives them: what its Settings sheet reads.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct BotSettings {
    pub name: String,
    pub role: String,
    /// `ask`, `auto` or `full`.
    pub mode: String,
    /// It covers every project, as they are registered; else [`BotSettings::scope`].
    pub all_projects: bool,
    pub scope: Vec<String>,
    /// The days a task goes without movement before it wakes the bot.
    pub stale_days: u32,
    /// The size of its context, in tokens, past which it compacts at rest.
    pub ceiling: u64,
    /// Set apart from the user's other bots: it writes to none and takes no message of theirs.
    pub apart: bool,
    /// The models of the bot, of its sessions and of its helpers, and their efforts: empty when
    /// left to the provider's recommended one.
    pub bot_model: String,
    pub bot_effort: String,
    pub sessions_model: String,
    pub sessions_effort: String,
    pub helpers_model: String,
    pub helpers_effort: String,
    /// The machine it runs on.
    pub machine: String,
}

/// What a `bot.set` changes: only what is said.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct BotChanges {
    #[uniffi(default = None)]
    pub name: Option<String>,
    #[uniffi(default = None)]
    pub role: Option<String>,
    #[uniffi(default = None)]
    pub mode: Option<String>,
    /// `true` covers every project; [`BotChanges::scope`] is then not read.
    #[uniffi(default = None)]
    pub all_projects: Option<bool>,
    #[uniffi(default = None)]
    pub scope: Option<Vec<String>>,
    #[uniffi(default = None)]
    pub stale_days: Option<u32>,
    #[uniffi(default = None)]
    pub ceiling: Option<u64>,
    #[uniffi(default = None)]
    pub apart: Option<bool>,
    #[uniffi(default = None)]
    pub show_work: Option<bool>,
    #[uniffi(default = None)]
    pub default: Option<bool>,
}

/// An entry of a bot's own memory, as its Memory sheet lists it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MemoryEntry {
    pub id: String,
    /// Its type (`decision`, `fact`…).
    pub kind: String,
    pub title: String,
    pub body: String,
    /// When what it records happened (milliseconds since the epoch).
    pub at: u64,
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// The settings `bot.show` gave of a bot of `machine`.
pub(crate) fn settings(machine: &str, shown: &Value) -> BotSettings {
    let bot = &shown["bot"];
    let models = &bot["models"];
    BotSettings {
        name: text(&bot["name"]),
        role: text(&bot["role"]),
        mode: text(&bot["mode"]),
        all_projects: !bot["scope"].is_array(),
        scope: bot["scope"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|project| project.as_str().map(str::to_owned))
            .collect(),
        stale_days: bot["stale_days"]
            .as_u64()
            .map_or(STALE_DAYS, |days| days as u32),
        ceiling: bot["ceiling"].as_u64().unwrap_or(CEILING),
        apart: bot["apart"] == true,
        bot_model: text(&models["bot"]),
        bot_effort: text(&models["bot_effort"]),
        sessions_model: text(&models["sessions"]),
        sessions_effort: text(&models["sessions_effort"]),
        helpers_model: text(&models["helpers"]),
        helpers_effort: text(&models["helpers_effort"]),
        machine: bot["machine"].as_str().unwrap_or(machine).to_owned(),
    }
}

/// The parameters of `bot.set` for `changes` of `bot`.
pub(crate) fn set_params(bot: &str, changes: BotChanges) -> Value {
    let mut params = Map::new();
    params.insert("bot".into(), bot.into());
    let mut put = |key: &str, value: Option<Value>| {
        if let Some(value) = value {
            params.insert(key.into(), value);
        }
    };
    put("name", changes.name.map(Value::from));
    put(
        "scope",
        match (changes.all_projects, changes.scope) {
            (Some(true), _) => Some("all".into()),
            (_, Some(projects)) => Some(json!(projects)),
            _ => None,
        },
    );
    put("mode", changes.mode.map(Value::from));
    put("role", changes.role.map(Value::from));
    put("stale_days", changes.stale_days.map(Value::from));
    put("ceiling", changes.ceiling.map(Value::from));
    put("apart", changes.apart.map(Value::from));
    put("show_work", changes.show_work.map(Value::from));
    put("default", changes.default.map(Value::from));
    Value::Object(params)
}

/// The entries `memory.list` gave.
pub(crate) fn memory(listed: &Value) -> Vec<MemoryEntry> {
    listed["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| MemoryEntry {
            id: text(&entry["id"]),
            kind: text(&entry["type"]),
            title: text(&entry["title"]),
            body: text(&entry["body"]),
            at: entry["at"].as_u64().unwrap_or_default(),
        })
        .collect()
}

#[uniffi::export]
impl Core {
    /// The settings of the bot `bot` of `machine` (`bot.show`), as its Settings sheet reads them.
    pub async fn bot_settings(
        &self,
        machine: String,
        bot: String,
    ) -> Result<BotSettings, MobileError> {
        let shown = self
            .call(machine.clone(), "bot.show", json!({"bot": bot}))
            .await?;
        Ok(settings(&machine, &shown))
    }

    /// Changes what `changes` says of the bot `bot` (`bot.set`): its settings, its default, its
    /// "Show its work". Refused in its machine's words.
    pub async fn set_bot(
        &self,
        machine: String,
        bot: String,
        changes: BotChanges,
    ) -> Result<(), MobileError> {
        self.call(machine, "bot.set", set_params(&bot, changes))
            .await
            .map(drop)
    }

    /// The bot's notebook, read only (`bot.notebook`).
    pub async fn bot_notebook(&self, machine: String, bot: String) -> Result<String, MobileError> {
        let read = self
            .call(machine, "bot.notebook", json!({"bot": bot}))
            .await?;
        Ok(text(&read["text"]))
    }

    /// The entries of the bot's own memory (`memory.list`), as the window's first page lists them.
    pub async fn bot_memory(
        &self,
        machine: String,
        bot: String,
    ) -> Result<Vec<MemoryEntry>, MobileError> {
        let listed = self
            .call(
                machine,
                "memory.list",
                json!({"bot": bot, "state": "all", "limit": MEMORY_PAGE}),
            )
            .await?;
        Ok(memory(&listed))
    }

    /// Removes the memory entry `id` (`memory.remove`), with its revisions.
    pub async fn remove_memory(&self, machine: String, id: String) -> Result<(), MobileError> {
        self.call(machine, "memory.remove", json!({"id": id}))
            .await
            .map(drop)
    }

    /// Removes the bot (`bot.remove`): its conversation, its settings and its own memory go.
    pub async fn remove_bot(&self, machine: String, bot: String) -> Result<(), MobileError> {
        self.call(machine, "bot.remove", json!({"bot": bot}))
            .await
            .map(drop)
    }
}

impl Core {
    /// `method` with `params` on `machine`: its answer.
    async fn call(
        &self,
        machine: String,
        method: &'static str,
        params: Value,
    ) -> Result<Value, MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move { inner.call(&machine, method, params).await })
            .await
    }
}

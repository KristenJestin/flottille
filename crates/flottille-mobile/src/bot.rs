//! A bot's ⋯ on the phone (`docs/bots.md`, "Its settings"): what the window's bot menu reads and
//! changes, through the same methods, on the bot's machine.

use flottille_protocol::accounts::Offered;
use flottille_protocol::words::provider_title;
use serde_json::{Map, Value, json};

use crate::MobileError;
use crate::face::FaceLook;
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
    /// Its face, when its look is one.
    pub face: Option<FaceLook>,
    /// Its machine takes a part of a face and keeps the rest; one of before what a face wears takes
    /// the head, the colour and the mouth together.
    pub takes_parts: bool,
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
    /// The models of the bot, of its sessions and of its helpers, each after its provider's name
    /// (`Codex · recommended` for one left alone), and their efforts: to be shown, never sent. A
    /// machine of before says no provider: the model alone, empty when left alone.
    pub bot_model: String,
    pub bot_effort: String,
    pub sessions_model: String,
    pub sessions_effort: String,
    pub helpers_model: String,
    pub helpers_effort: String,
    /// The machine it runs on.
    pub machine: String,
    /// The accounts it may run on, the active one first: empty while there is nothing to choose.
    pub accounts: Vec<BotAccount>,
}

/// One of the accounts a bot may run on.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct BotAccount {
    /// Its name, as [`BotChanges::account`] takes it: empty for the active one, whichever it is.
    pub name: String,
    pub title: String,
    /// How much of it is used, or why it cannot run a bot.
    pub detail: String,
    pub chosen: bool,
}

/// A face given to a bot in the place of the one it had.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FaceChange {
    pub had: FaceLook,
    pub look: FaceLook,
    /// What changed alone is sent ([`BotSettings::takes_parts`]).
    pub parts: bool,
}

impl FaceChange {
    /// The `face` of the look `bot.set` takes: what changed, so that a head or a colour changed
    /// elsewhere meanwhile stays. A machine of before is told the head, the colour and the mouth each
    /// time.
    fn sent(&self) -> Map<String, Value> {
        fn names(look: &FaceLook) -> impl Iterator<Item = (&'static str, &str)> {
            let known = [
                ("head", look.head.as_str()),
                ("colour", look.colour.as_str()),
            ];
            known.into_iter().chain(look.worn())
        }
        let mut face = Map::new();
        for ((key, name), (_, had)) in names(&self.look).zip(names(&self.had)) {
            let whole = !self.parts && ["head", "colour"].contains(&key);
            if whole || (name != had && !name.is_empty()) {
                face.insert(key.into(), name.into());
            }
        }
        if !self.parts || self.look.mouth != self.had.mouth {
            face.insert("mouth".into(), self.look.mouth.into());
        } else if face.contains_key("head") && face.contains_key("colour") {
            // Left out beside a head and a colour, it would be none.
            face.insert("mouth".into(), Value::Null);
        }
        face
    }
}

/// Whether `kept`, the face its machine answered with, has all that was `sent` of what a face wears:
/// a machine of before says nothing of what it drops.
fn whole(sent: &Value, kept: &Value) -> bool {
    let mut worn = ["eyes", "top", "mark", "temper"].iter();
    worn.all(|key| sent[key].is_null() || sent[key] == kept[key])
}

/// What a `bot.set` changes: only what is said.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct BotChanges {
    #[uniffi(default = None)]
    pub name: Option<String>,
    #[uniffi(default = None)]
    pub role: Option<String>,
    #[uniffi(default = None)]
    pub face: Option<FaceChange>,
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
    /// The account it runs on, by its name; empty for the active one.
    #[uniffi(default = None)]
    pub account: Option<String>,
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

/// The model of `kind` as its settings say it, after the name of the provider it runs on: the bot's
/// own when it names none.
fn model_said(models: &Value, kind: &str) -> String {
    let named = models[format!("{kind}_provider")].as_str();
    let model = models[kind].as_str();
    match named.or(models["bot_provider"].as_str()) {
        Some(provider) => format!(
            "{} · {}",
            provider_title(provider),
            model.unwrap_or("recommended")
        ),
        None => model.unwrap_or_default().to_owned(),
    }
}

/// The settings `bot.show` gave of a bot of `machine`.
pub(crate) fn settings(machine: &str, shown: &Value) -> BotSettings {
    let bot = &shown["bot"];
    let models = &bot["models"];
    BotSettings {
        name: text(&bot["name"]),
        role: text(&bot["role"]),
        face: FaceLook::said(&bot["look"]["face"]),
        takes_parts: bot.get("worn").is_some(),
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
        bot_model: model_said(models, "bot"),
        bot_effort: text(&models["bot_effort"]),
        sessions_model: model_said(models, "sessions"),
        sessions_effort: text(&models["sessions_effort"]),
        helpers_model: model_said(models, "helpers"),
        helpers_effort: text(&models["helpers_effort"]),
        machine: bot["machine"].as_str().unwrap_or(machine).to_owned(),
        accounts: Offered::list(bot)
            .into_iter()
            .map(|offered| BotAccount {
                name: offered.name.unwrap_or_default(),
                title: offered.title,
                detail: offered.detail,
                chosen: offered.chosen,
            })
            .collect(),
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
    let face = changes.face.map(|face| json!({"face": face.sent()}));
    put("look", face);
    put("stale_days", changes.stale_days.map(Value::from));
    put("ceiling", changes.ceiling.map(Value::from));
    put("apart", changes.apart.map(Value::from));
    let account = |name: String| match name.is_empty() {
        true => Value::Null,
        false => name.into(),
    };
    put("account", changes.account.map(account));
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
    /// "Show its work". Refused in its machine's words. `false` when its machine, of before what a
    /// face wears, kept a part only of the face given.
    pub async fn set_bot(
        &self,
        machine: String,
        bot: String,
        changes: BotChanges,
    ) -> Result<bool, MobileError> {
        let params = set_params(&bot, changes);
        let sent = params["look"]["face"].clone();
        let kept = self.call(machine, "bot.set", params).await?;
        Ok(whole(&sent, &kept["bot"]["look"]["face"]))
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

    /// Pauses what the bot listens to as `listen`, or resumes it (`bot.listen_pause`,
    /// `bot.listen_resume`).
    pub async fn pause_listen(
        &self,
        machine: String,
        listen: u64,
        paused: bool,
    ) -> Result<(), MobileError> {
        let method = match paused {
            true => "bot.listen_pause",
            false => "bot.listen_resume",
        };
        self.call(machine, method, json!({"listen": listen}))
            .await
            .map(drop)
    }

    /// Removes what the bot listens to as `listen` (`bot.listen_remove`).
    pub async fn remove_listen(&self, machine: String, listen: u64) -> Result<(), MobileError> {
        self.call(machine, "bot.listen_remove", json!({"listen": listen}))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn worn() -> Value {
        json!({"head": "dome", "colour": "teal", "mouth": true, "eyes": "iris",
            "top": "cook", "mark": "none", "temper": "shy"})
    }

    /// What `bot.set` is told when the face `bot.show` says becomes `chosen` of it.
    fn sent(bot: Value, chosen: impl Fn(&mut FaceLook)) -> Value {
        let read = settings("server", &json!({"bot": bot}));
        let had = read.face.expect("a face");
        let mut look = had.clone();
        chosen(&mut look);
        let changes = BotChanges {
            face: Some(FaceChange {
                had,
                look,
                parts: read.takes_parts,
            }),
            ..BotChanges::default()
        };
        let mut params = set_params("b1", changes);
        assert_eq!(params["bot"], "b1");
        params["look"]["face"].take()
    }

    #[test]
    fn a_face_chosen_on_the_phone_says_what_changed_alone() {
        let bot = json!({"name": "Ada", "look": {"face": worn()}, "worn": {}});
        let hat = sent(bot.clone(), |look| look.top = "wizard".into());
        assert_eq!(hat, json!({"top": "wizard"}));
        let mouth = sent(bot.clone(), |look| look.mouth = false);
        assert_eq!(mouth, json!({"mouth": false}));
        // The mouth left out beside both would be none: it is said unchanged.
        let both = sent(bot, |look| {
            look.head = "egg".into();
            look.colour = "#12ab34".into();
        });
        assert_eq!(
            both,
            json!({"head": "egg", "colour": "#12ab34", "mouth": null})
        );
    }

    #[test]
    fn a_piece_the_phone_does_not_know_is_not_said_nor_taken_off() {
        let mut face = worn();
        for (family, name) in [("head", "tall-pill"), ("hair", "curls"), ("eyes", "half")] {
            face[family] = name.into();
        }
        let bot = json!({"name": "Ada", "look": {"face": face}, "worn": {}});
        let hat = sent(bot, |look| look.top = "wizard".into());
        assert_eq!(hat, json!({"top": "wizard"}));
    }

    #[test]
    fn a_machine_of_before_keeps_a_part_of_the_face_and_the_phone_knows() {
        let plain = json!({"head": "dome", "colour": "teal", "mouth": true});
        let bot = json!({"name": "Ada", "look": {"face": plain}});
        let hat = sent(bot, |look| look.top = "wizard".into());
        assert_eq!(
            hat,
            json!({"head": "dome", "colour": "teal", "mouth": true, "top": "wizard"})
        );
        assert!(!whole(&hat, &plain), "it dropped the hat");
        assert!(whole(&json!({"top": "cook"}), &worn()));
        assert!(whole(&Value::Null, &Value::Null), "no face was given");
    }
}

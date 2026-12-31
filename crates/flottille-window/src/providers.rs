//! The providers as `provider.list` gives them, and what the window says of each: whether it is
//! enabled and ready, why not, how it signs in. A key is never shown, nor held: the daemon gives
//! the name of the variable set, never its value.

use std::sync::atomic::{AtomicU64, Ordering};

use flottille_core::provider;
use gpui_design_system::{Chosen, ModelEntry};
use serde_json::Value;

use crate::sentences::say;

/// The `provider.list` reads, numbered as they are asked, whoever asks: answers come back in any
/// order, and one older than an answer applied is dropped (`Shell`).
static READS: AtomicU64 = AtomicU64::new(0);

/// The number of a read about to be asked.
pub fn next_read() -> u64 {
    READS.fetch_add(1, Ordering::Relaxed) + 1
}

/// What the window says of a model before a session of its provider said the models.
pub const MODEL_UNKNOWN: &str = "model not known yet";
/// A provider's entry in a model choice while it has said no model.
const MODELS_LEARNT: &str = "models learnt at its first session";

/// A model a provider's sessions offered.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub id: String,
    /// The name its provider shows it by, once a session said it.
    pub name: Option<String>,
    /// `None` until a session had this model.
    pub efforts: Option<Vec<String>>,
    /// The model a new session takes when none is asked.
    pub default: bool,
    /// The effort it runs with when none is asked, once a session said it.
    pub default_effort: Option<String>,
    /// The model this one, the provider's own `default`, stands for, when the provider says.
    pub stands_for: Option<String>,
    /// What its provider says it is for, when it says something.
    pub description: Option<String>,
}

impl Model {
    /// How the window names it: its provider's name for it.
    pub fn label(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.id.clone())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Provider {
    pub name: String,
    pub title: String,
    pub enabled: bool,
    pub ready: bool,
    /// A clause after its name saying why its agents cannot run, as the daemon says it.
    pub why: Option<String>,
    /// What that is about, by a word of the daemon's (`docs/protocol.md`, `provider.list`); none
    /// from a daemon of before.
    pub why_kind: Option<String>,
    pub warnings: Vec<String>,
    /// The warnings the daemon told are about a sign-in (`warning_kinds`): the one the composer
    /// says, where the user can act on it. Empty from a daemon that tells no kinds.
    pub sign_in_warnings: Vec<String>,
    /// Its program's name, and where and at which version it was found.
    pub program: String,
    pub program_path: Option<String>,
    pub version: Option<String>,
    /// Its login file, found or not: checked for presence only, by the daemon.
    pub login: Option<String>,
    pub login_present: bool,
    /// The name of the API key variable found set.
    pub api_key: Option<String>,
    /// A test program stands for it.
    pub overridden: bool,
    /// `None` until a session of its agent said them.
    pub models: Option<Vec<Model>>,
    /// Its start check runs now (Codex's): what it offers a model is being looked at.
    pub checking: bool,
    /// What its start check found is known: the user can have it made again.
    pub checked: bool,
    /// The lines of the configuration that accept what its start check refused, by name.
    pub consent: Option<String>,
    /// The models were said by another version of its program: shown, but they refuse nothing.
    pub models_outdated: bool,
    /// The daemon is listing its models now: efforts not known yet may come.
    pub models_learning: bool,
    /// Whether its agents take images in a prompt, as the last that started said; `None` before
    /// one did.
    pub images: Option<bool>,
    /// Its program's accounts, the first one first; `None` for a provider without
    /// accounts, or a daemon of before.
    pub accounts: Option<Vec<crate::accounts::Account>>,
    /// How the user signs in to one of them.
    pub sign_in: crate::accounts::SignIn,
    /// The windows of its account's usage limits; null for a provider that gives none, or a
    /// daemon of before.
    pub limits: Value,
}

/// Every provider, in order, or why the daemon could not list them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Providers {
    pub list: Vec<Provider>,
    /// The daemon's sentence when it could not list them (`providers.toml` cannot be read).
    pub error: Option<String>,
    /// Whether the daemon answered yet.
    pub known: bool,
    /// The Auto judge the user chose: its provider and its model (the provider's default when
    /// none).
    pub judge: Option<(String, Option<String>)>,
    /// Flottille picked the judge, and the user has not seen the notice that says so yet.
    pub judge_picked: bool,
    /// What the user chose a new session starts on: its provider, and its model and effort (the
    /// provider's to propose when none); `None` while nothing is chosen.
    pub new_session: Option<NewSession>,
    /// The mode a session the user starts is in, `ask`, `auto` or `full`, as the machine keeps it;
    /// `None` until the daemon said.
    pub new_session_mode: Option<String>,
    /// How the user wants sessions titled, for every project; `None` when they said nothing.
    pub new_session_title_rule: Option<String>,
    /// A confined command of this machine can read the environment of the user's other programs
    /// (macOS), which the choice of a mode says.
    pub environments_open: bool,
}

/// The provider, the model and the effort a new session starts on, as the user chose them.
pub type NewSession = (String, Option<String>, Option<String>);

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

impl Provider {
    pub fn of(entry: &Value) -> Provider {
        let mut provider = Provider::read(entry);
        provider.unword_own_choice();
        provider
    }

    /// The row of the provider's own choice (`default`) is never shown by a name that says
    /// "default", nor by none: models stored under the adapter's "Default (recommended)" are
    /// shown by the model they stand for or run, else by the provider's, until a session says
    /// them again (the daemon names the row by its model then).
    fn unword_own_choice(&mut self) {
        let Some(models) = self.models.as_mut() else {
            return;
        };
        let Some(row) = models.iter().find(|m| m.id == provider::OWN_CHOICE) else {
            return;
        };
        if row
            .name
            .as_deref()
            .is_some_and(|n| !provider::says_default(n))
        {
            return;
        }
        // An alias is the model it stands for; a row that runs a model of its own, or any other
        // row, is not a model the others tell.
        let named = |id: &str| {
            let model = models.iter().find(|m| m.id == id)?;
            let label = model.label();
            (model.id != provider::OWN_CHOICE && !provider::says_default(&label)).then_some(label)
        };
        let shown = row
            .stands_for
            .as_deref()
            .and_then(named)
            .unwrap_or_else(|| format!("{}'s model", self.title));
        if let Some(row) = models.iter_mut().find(|m| m.id == provider::OWN_CHOICE) {
            row.name = Some(shown);
        }
    }

    fn read(entry: &Value) -> Provider {
        let warnings: Vec<String> = entry["warnings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(text)
            .collect();
        Provider {
            name: text(&entry["name"]).unwrap_or_default(),
            title: text(&entry["title"]).unwrap_or_default(),
            enabled: entry["enabled"] == true,
            ready: entry["ready"] == true,
            why: text(&entry["why"]),
            why_kind: text(&entry["why_kind"]),
            warnings: warnings.clone(),
            sign_in_warnings: warnings
                .into_iter()
                .zip(entry["warning_kinds"].as_array().into_iter().flatten())
                .filter(|(_, kind)| *kind == "sign_in")
                .map(|(warning, _)| warning)
                .collect(),
            program: text(&entry["program"]["name"]).unwrap_or_default(),
            program_path: text(&entry["program"]["path"]),
            version: text(&entry["program"]["version"]),
            login: text(&entry["login"]["path"]),
            login_present: entry["login"]["present"] == true,
            api_key: text(&entry["login"]["api_key"]),
            overridden: !entry["override"].is_null(),
            models: entry["models"].as_array().map(|models| {
                models
                    .iter()
                    .map(|model| Model {
                        id: text(&model["id"]).unwrap_or_default(),
                        name: text(&model["name"]),
                        efforts: model["efforts"]
                            .as_array()
                            .map(|efforts| efforts.iter().filter_map(text).collect()),
                        default: model["default"] == true,
                        default_effort: text(&model["default_effort"]),
                        stands_for: text(&model["stands_for"]),
                        description: text(&model["description"]),
                    })
                    .collect()
            }),
            checking: entry["checking"] == true,
            checked: entry["check"].is_object(),
            consent: entry["check"]["consent"]
                .as_array()
                .map(|lines| lines.iter().filter_map(text).collect::<Vec<_>>().join("\n"))
                .filter(|lines| !lines.is_empty()),
            models_outdated: entry["models_outdated"] == true,
            models_learning: entry["models_learning"] == true,
            images: entry["images"].as_bool(),
            accounts: entry["accounts"]
                .as_array()
                .map(|accounts| accounts.iter().map(crate::accounts::Account::of).collect()),
            sign_in: crate::accounts::SignIn::of(&entry["sign_in"]),
            limits: entry["limits"].clone(),
        }
    }

    /// Whether a session can start on it: the composer offers only these.
    pub fn offered(&self) -> bool {
        self.enabled && self.ready
    }

    /// Its state in a sentence: `Ready`, or why not as the daemon says it.
    pub fn state(&self) -> String {
        match &self.why {
            None if self.ready => "Ready".into(),
            None => format!("{} is not ready", self.name),
            Some(why) => format!("{} {why}", self.name),
        }
    }

    /// Why it is not ready, in the daemon's words: its clause may end with how to change a file, and
    /// stops before it.
    pub(crate) fn reason(&self) -> Option<&str> {
        let why = self.why.as_deref()?;
        let why = why.strip_prefix("is not ready: ").unwrap_or(why);
        why.split(" (").next()
    }

    /// What is said of it where a model is chosen, while it is enabled and offers none: why it is
    /// not ready, or that it is being looked at again.
    pub fn not_ready_line(&self) -> Option<String> {
        if !self.enabled || self.ready {
            return None;
        }
        if self.checking {
            return Some(say!("models.checking", title = self.title));
        }
        let why = self.reason()?;
        Some(say!("models.not_ready", title = self.title, why = why))
    }

    /// What the settings page says of it, once, on its row (`docs/design.md` §10): `Ready ·
    /// signed in`, `Not signed in: run` (the command follows in a block to copy), `Not found on
    /// this machine` (a link to how to install it follows), or `Off: sessions that run keep
    /// running` when its switch is off. Never the path of a login file, the name of a variable
    /// nor a file of the configuration.
    pub fn said(&self) -> String {
        if !self.enabled {
            return "Off: sessions that run keep running".into();
        }
        if self.overridden {
            return if self.ready { "Ready" } else { "Not ready" }.into();
        }
        if self.program_path.is_none() {
            return "Not found on this machine".into();
        }
        if self.checking {
            return "Checking…".into();
        }
        if let Some(why) = self.reason() {
            return format!("Not ready: {why}");
        }
        match (self.login_present, &self.api_key) {
            (true, _) => "Ready · signed in".into(),
            (false, Some(_)) => "Ready · signed in with an API key".into(),
            (false, None) => "Not signed in: run".into(),
        }
    }

    /// Whether the row shows the command that signs it in, under its line: its program was found,
    /// and no login nor key was.
    pub fn needs_sign_in(&self) -> bool {
        self.enabled
            && !self.overridden
            && self.program_path.is_some()
            && self.why.is_none()
            && !self.login_present
            && self.api_key.is_none()
    }

    /// Whether the row offers its start check again, on its own line: one was made, and none runs.
    pub fn offers_check(&self) -> bool {
        self.enabled && self.checked && !self.checking
    }

    /// What the row gives to copy for a user who accepts what its start check refused.
    pub fn offered_consent(&self) -> Option<String> {
        self.consent
            .clone()
            .filter(|_| self.enabled && !self.checking)
    }

    /// Whether the row links to how to install its program: it was not found.
    pub fn needs_install(&self) -> bool {
        self.enabled && !self.overridden && self.program_path.is_none()
    }

    /// The page that says how to install its program.
    pub fn install_page(&self) -> Option<&'static str> {
        match self.program.as_str() {
            "claude" => Some("https://docs.claude.com/en/docs/claude-code/setup"),
            "codex" => Some("https://github.com/openai/codex"),
            "opencode" => Some("https://opencode.ai/docs/"),
            _ => None,
        }
    }

    /// Whether each of its accounts says its own limits: its row then says none.
    pub fn accounts_say_limits(&self) -> bool {
        let mut accounts = self.accounts.iter().flatten();
        accounts.any(|account| !account.limits.is_empty())
    }

    /// The command that signs its program in, on the account new sessions start on.
    pub fn sign_in_command(&self) -> String {
        let active = self.accounts.iter().flatten().find(|one| one.active);
        if let Some(account) = active.filter(|account| !account.first()) {
            return account.sign_in_command(&self.sign_in);
        }
        match self.program.as_str() {
            "opencode" => "opencode auth login".into(),
            program => format!("{program} login"),
        }
    }

    /// The model a new session takes, once a session said the models: the one marked (the
    /// provider's own `default` when it stands for no other), else the one Flottille applies,
    /// what that `default` stands for or the first model.
    pub fn default_model(&self) -> Option<&Model> {
        let models = self.models.as_ref()?;
        if let Some(marked) = models.iter().find(|m| m.default && m.stands_for.is_none()) {
            return Some(marked);
        }
        let stands_for = models
            .iter()
            .find(|m| m.id == provider::OWN_CHOICE)
            .and_then(|m| m.stands_for.as_deref());
        let id = provider::default_model(models.iter().map(|m| m.id.as_str()), stands_for)?;
        models.iter().find(|m| m.id == id)
    }

    /// The model listed under that id, or that id without its date suffix (the daemon takes both).
    pub fn model(&self, id: &str) -> Option<&Model> {
        let models = self.models.as_ref()?;
        let listed = provider::listed_model(models.iter().map(|m| m.id.as_str()), id)?;
        models.iter().find(|m| m.id == listed)
    }

    /// The model a stored id runs on (`provider::resolved_model`): the one listed as it is, else
    /// the newest listed of its family, as the daemon starts a session on it.
    pub fn resolved_model(&self, id: &str) -> Option<&Model> {
        let models = self.models.as_ref()?;
        let listed = provider::resolved_model(models.iter().map(|m| m.id.as_str()), id)?;
        models.iter().find(|m| m.id == listed)
    }
}

impl Providers {
    /// The model a provider's session runs on, as the window names it: the model asked as it is;
    /// none asked, or the provider's own `default`, the model it takes by its name; `None` when no
    /// session said which that is.
    pub fn model_said(&self, provider: &str, model: Option<&str>) -> Option<String> {
        match model {
            Some(model) if model != crate::composer::DEFAULT => Some(model.to_owned()),
            _ => {
                let provider = self.get(provider)?;
                crate::composer::named(Some(provider), provider.default_model()?)
            }
        }
    }

    /// The same as a sentence says it: when no session said the models yet, that it is not known.
    pub fn model_line(&self, provider: &str, model: Option<&str>) -> String {
        self.model_said(provider, model)
            .unwrap_or_else(|| MODEL_UNKNOWN.to_owned())
    }

    pub fn of(answer: Result<&Value, String>) -> Providers {
        match answer {
            Ok(answer) => Providers {
                list: answer["providers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(Provider::of)
                    .collect(),
                error: None,
                known: true,
                judge: text(&answer["judge"]["provider"])
                    .map(|provider| (provider, text(&answer["judge"]["model"]))),
                judge_picked: answer["judge"]["picked"] == true,
                new_session: text(&answer["new_session"]["provider"]).map(|provider| {
                    (
                        provider,
                        text(&answer["new_session"]["model"]),
                        text(&answer["new_session"]["effort"]),
                    )
                }),
                new_session_mode: text(&answer["new_session_mode"]),
                new_session_title_rule: text(&answer["new_session_title_rule"]),
                environments_open: answer["environments_open"] == true,
            },
            Err(error) => Providers {
                list: Vec::new(),
                error: Some(error),
                known: true,
                judge: None,
                judge_picked: false,
                new_session: None,
                new_session_mode: None,
                new_session_title_rule: None,
                environments_open: false,
            },
        }
    }

    pub fn get(&self, name: &str) -> Option<&Provider> {
        self.list.iter().find(|p| p.name == name)
    }

    /// The providers a session can start on, in order.
    pub fn offered(&self) -> impl Iterator<Item = &Provider> {
        self.list.iter().filter(|p| p.offered())
    }

    /// What a `ModelChoice` offers: the models of the providers enabled and ready, as the daemon
    /// knows them, each provider's recommended one (the model it takes when none is named)
    /// marked; a provider whose models no session said yet, by its name.
    pub fn model_entries(&self) -> Vec<ModelEntry> {
        self.entries(&[], None, None, None, &[])
    }

    /// What the agent picker offers: the same, for the one provider `only` when it is given (the
    /// Reply dock's picker, which never changes the provider of a running session), the model the
    /// project's file gives (`projects`: its provider and model) named so.
    pub fn agent_entries(
        &self,
        only: Option<&str>,
        projects: Option<(&str, &str)>,
    ) -> Vec<ModelEntry> {
        self.entries(&[], None, only, projects, &[])
    }

    /// The same for one row of a list of models: those of `taken` (a provider and a model each), which
    /// its other rows have, are there and cannot be chosen.
    pub fn list_entries(&self, only: Option<&str>, taken: &[(String, String)]) -> Vec<ModelEntry> {
        self.entries(&[], None, only, None, taken)
    }

    /// The same, the recommended model of a provider being the one `gives` names for it (a
    /// feature's own rule), its own when `gives` says none.
    pub fn model_entries_giving(&self, gives: &[(String, Option<String>)]) -> Vec<ModelEntry> {
        self.entries(gives, None, None, None, &[])
    }

    /// The same where the rule depends on the session's provider (Review's checks): each
    /// provider's recommended model is marked for its own sessions.
    pub fn model_entries_per_provider(
        &self,
        gives: &[(String, Option<String>)],
    ) -> Vec<ModelEntry> {
        self.entries(
            gives,
            Some(&|provider: &Provider| format!("recommended for {} sessions", provider.title)),
            None,
            None,
            &[],
        )
    }

    /// What Flottille's judge and compactor run on, by provider: the smallest model where
    /// Flottille knows it (`SMALLEST`), the provider's own elsewhere.
    pub fn smallest() -> Vec<(String, Option<String>)> {
        provider::SMALLEST
            .iter()
            .map(|(name, model)| ((*name).to_owned(), Some((*model).to_owned())))
            .collect()
    }

    /// The model, by its id, that `provider`'s entry marked recommended stands for under `gives`.
    pub fn recommended(
        &self,
        provider: &str,
        gives: &[(String, Option<String>)],
    ) -> Option<String> {
        recommended_of(self.get(provider)?, gives).map(|m| m.id.clone())
    }

    /// A model chosen as a `ModelChoice` shows it where no model chosen is the provider's own,
    /// not the recommended one (the judge's, the compactor's): by the model it runs on.
    pub fn chosen_running(&self, provider: &str, model: Option<&str>) -> Chosen {
        let own = || self.get(provider)?.default_model().map(|m| m.id.as_str());
        let model = model
            .filter(|m| *m != crate::composer::DEFAULT)
            .or_else(own);
        self.chosen(provider, model)
    }

    fn entries(
        &self,
        gives: &[(String, Option<String>)],
        mark: Option<&dyn Fn(&Provider) -> String>,
        only: Option<&str>,
        projects: Option<(&str, &str)>,
        taken: &[(String, String)],
    ) -> Vec<ModelEntry> {
        let mut entries = Vec::new();
        for provider in self
            .offered()
            .filter(|p| only.is_none_or(|name| p.name == name))
        {
            let recommended = recommended_of(provider, gives).map(|m| m.id.as_str());
            let listed: Vec<&Model> = provider
                .models
                .iter()
                .flatten()
                .filter(|m| m.id != crate::composer::DEFAULT || recommended == Some(m.id.as_str()))
                .collect();
            // Its models not known yet, it is still the provider's model that applies: marked, so
            // that a select never opens on another provider's.
            if listed.is_empty() {
                entries.push(
                    ModelEntry::new(
                        provider.name.clone(),
                        provider.title.clone(),
                        None,
                        MODELS_LEARNT,
                    )
                    .recommended(),
                );
            }
            for model in listed {
                let levels: Vec<&String> =
                    crate::composer::levels(model.efforts.as_deref().unwrap_or_default()).collect();
                let maker = flottille_protocol::makers::maker(&model.id);
                let label = model.label();
                // Its maker is said beside it.
                let name = match (&maker, label.rsplit_once('/')) {
                    (Some(_), Some((_, name))) => name.to_owned(),
                    _ => label,
                };
                let mut entry = ModelEntry::new(
                    provider.name.clone(),
                    provider.title.clone(),
                    Some(model.id.clone().into()),
                    if projects == Some((provider.name.as_str(), model.id.as_str())) {
                        format!("{name} · the project's")
                    } else {
                        name
                    },
                )
                .efforts(levels.iter().copied().cloned())
                .efforts_titled(crate::model_choice::effort_said);
                if let Some(maker) = maker {
                    entry = entry.maker(maker.name, crate::brands::mark(&maker.key));
                }
                // The effort it runs with when none is chosen: what its provider said, else the
                // middle one, as the daemon applies it.
                if let Some(effort) = model
                    .default_effort
                    .as_ref()
                    .filter(|e| levels.contains(e))
                    .or_else(|| provider::middle_effort(&levels).copied())
                {
                    entry = entry.proposes(effort.clone());
                }
                if recommended == Some(model.id.as_str()) {
                    entry = match mark {
                        Some(mark) => entry.recommended_as(mark(provider)),
                        None => entry.recommended(),
                    };
                }
                if taken
                    .iter()
                    .any(|(of, id)| *of == provider.name && *id == model.id)
                {
                    entry = entry.taken(say!("models.in_the_list"));
                }
                entries.push(entry);
            }
        }
        entries
    }

    /// A model chosen as a `ModelChoice` shows it: `None` is the provider's recommended one, which
    /// the choice selects and marks; the provider's own `default` is the same.
    pub fn chosen(&self, provider: &str, model: Option<&str>) -> Chosen {
        let model = model
            .filter(|m| *m != crate::composer::DEFAULT)
            .map(|m| m.to_owned().into());
        Chosen::Model(provider.to_owned().into(), model)
    }

    /// Why no session can start, one sentence per provider; empty when one can, or while the
    /// daemon has not answered.
    pub fn why_none(&self) -> Vec<String> {
        if !self.known || self.offered().next().is_some() {
            return Vec::new();
        }
        if let Some(error) = &self.error {
            return vec![error.clone()];
        }
        if self.list.is_empty() {
            return vec!["Flottille lists no provider".into()];
        }
        self.list.iter().map(Provider::state).collect()
    }
}

/// The model `provider`'s recommended entry stands for: the one `gives` names for it, else its
/// own.
fn recommended_of<'a>(
    provider: &'a Provider,
    gives: &[(String, Option<String>)],
) -> Option<&'a Model> {
    gives
        .iter()
        .find(|(name, _)| *name == provider.name)
        .and_then(|(_, model)| provider.model(model.as_deref()?))
        .or_else(|| provider.default_model())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn listed() -> Value {
        json!({"providers": [
            {"name": "claude", "title": "Claude", "enabled": true, "ready": true, "why": null,
             "warnings": [], "program": {"name": "claude", "present": true, "path": "/usr/bin/claude",
             "version": "2.1.295", "checked": "2.1.295"},
             "login": {"present": true, "path": "/home/someone/.claude/.credentials.json", "api_key": null},
             "override": null,
             "models": [{"id": "sonnet", "efforts": ["low", "high"], "default": true}, {"id": "opus", "efforts": null}]},
            {"name": "opencode", "title": "OpenCode", "enabled": true, "ready": false,
             "why": "is not ready: `opencode` is not on PATH (install it)", "warnings": [],
             "program": {"name": "opencode", "present": false, "path": null, "version": null, "checked": "1.19.0"},
             "login": {"present": false, "path": "/home/someone/.local/share/opencode/auth.json", "api_key": "OPENAI_API_KEY"},
             "override": null, "models": null}
        ]})
    }

    #[test]
    fn only_the_enabled_and_ready_providers_are_offered() {
        let providers = Providers::of(Ok(&listed()));
        let offered: Vec<&str> = providers.offered().map(|p| p.name.as_str()).collect();
        assert_eq!(offered, ["claude"]);
        assert!(providers.why_none().is_empty());
        let claude = providers.get("claude").unwrap();
        assert_eq!(claude.default_model().unwrap().id, "sonnet");
        assert_eq!(claude.model("opus").unwrap().efforts, None);
    }

    #[test]
    fn a_model_id_without_its_date_suffix_is_the_listed_model() {
        let mut dated = listed();
        dated["providers"][0]["models"][0]["id"] = json!("sonnet-4-5-20250929");
        let providers = Providers::of(Ok(&dated));
        let claude = providers.get("claude").unwrap();
        assert_eq!(
            claude.model("sonnet-4-5").unwrap().id,
            "sonnet-4-5-20250929"
        );
        assert!(claude.model("sonnet-4-6").is_none());
    }

    #[test]
    fn a_provider_says_its_state_once_and_never_a_path_nor_a_variable() {
        let providers = Providers::of(Ok(&listed()));
        let claude = providers.get("claude").unwrap();
        assert_eq!(claude.state(), "Ready");
        assert_eq!(claude.said(), "Ready · signed in");
        let opencode = providers.get("opencode").unwrap();
        assert_eq!(opencode.said(), "Not found on this machine");
        let mut keyed = listed();
        keyed["providers"][0]["login"]["present"] = json!(false);
        keyed["providers"][0]["login"]["api_key"] = json!("ANTHROPIC_API_KEY");
        let keyed = Providers::of(Ok(&keyed));
        assert_eq!(
            keyed.get("claude").unwrap().said(),
            "Ready · signed in with an API key"
        );
        let mut unsigned = listed();
        unsigned["providers"][0]["login"]["present"] = json!(false);
        let unsigned = Providers::of(Ok(&unsigned));
        assert_eq!(unsigned.get("claude").unwrap().said(), "Not signed in: run");
        assert!(unsigned.get("claude").unwrap().needs_sign_in());
        assert_eq!(
            unsigned.get("claude").unwrap().sign_in_command(),
            "claude login"
        );
        assert!(opencode.needs_install());
        assert!(opencode.install_page().is_some());
        let mut off = listed();
        off["providers"][0]["enabled"] = json!(false);
        let off = Providers::of(Ok(&off));
        assert_eq!(
            off.get("claude").unwrap().said(),
            "Off: sessions that run keep running"
        );
    }

    #[test]
    fn when_none_is_offered_each_says_why() {
        let mut answer = listed();
        answer["providers"][0]["enabled"] = json!(false);
        answer["providers"][0]["ready"] = json!(false);
        answer["providers"][0]["why"] = json!("is not enabled (here is how)");
        let providers = Providers::of(Ok(&answer));
        assert_eq!(
            providers.why_none(),
            [
                "claude is not enabled (here is how)",
                "opencode is not ready: `opencode` is not on PATH (install it)"
            ]
        );
        let broken = Providers::of(Err("providers.toml: claude.enabled: invalid type".into()));
        assert_eq!(
            broken.why_none(),
            ["providers.toml: claude.enabled: invalid type"]
        );
        assert!(
            Providers::default().why_none().is_empty(),
            "not before the daemon answered"
        );
    }

    #[test]
    fn a_model_is_shown_by_its_name_and_the_alias_says_what_it_stands_for() {
        let providers = Providers::of(Ok(&json!({"providers": [
            {"name": "claude", "title": "Claude", "enabled": true, "ready": true,
             "models": [
                {"id": "default", "name": "Default (recommended)", "efforts": null,
                 "stands_for": "fable"},
                {"id": "fable", "name": "Fable", "efforts": ["low"], "default": true,
                 "default_effort": "low"},
                {"id": "haiku", "efforts": null}]}
        ]})));
        let claude = providers.get("claude").unwrap();
        let labels: Vec<String> = claude.models.iter().flatten().map(Model::label).collect();
        assert_eq!(labels, ["Fable", "Fable", "haiku"]);
        assert_eq!(
            claude.model("default").unwrap().stands_for.as_deref(),
            Some("fable")
        );
        let fable = claude.default_model().unwrap();
        assert_eq!(
            (fable.id.as_str(), fable.default_effort.as_deref()),
            ("fable", Some("low"))
        );
    }

    #[test]
    fn a_stored_default_recommended_name_is_not_shown() {
        // What the daemon stored before it named the row by its model: the adapter's wording,
        // or no name at all.
        for name in [Some("Default (recommended)"), None] {
            let mut stored = json!({"id": "default", "efforts": ["low", "high"], "default": true});
            if let Some(name) = name {
                stored["name"] = json!(name);
            }
            let providers = Providers::of(Ok(&json!({"providers": [
                {"name": "claude", "title": "Claude", "enabled": true, "ready": true,
                 "models": [stored, {"id": "opus", "name": "Claude Opus 5.5", "efforts": null}]}
            ]})));
            let pick = crate::actions::Pick {
                provider: Some("claude".into()),
                model: None,
                effort: None,
            };
            let pickers = crate::composer::Pickers {
                providers: &providers,
                pick: &pick,
                project: (None, None),
            };
            let mut said = vec![pickers.model_shown()];
            said.push(providers.model_line("claude", None));
            for line in &said {
                assert!(
                    !line.to_lowercase().contains("default"),
                    "{name:?}: {said:?}"
                );
                assert!(!line.contains("recommended"), "{name:?}: {said:?}");
            }
            assert_eq!(said[0], "Claude's model", "{name:?}");
        }
    }

    #[test]
    fn a_default_with_no_row_of_its_own_is_shown_and_picked_by_its_name() {
        let providers = Providers::of(Ok(&json!({"providers": [
            {"name": "claude", "title": "Claude", "enabled": true, "ready": true,
             "models": [
                {"id": "default", "name": "Opus 5.5 (1M context)", "efforts": ["low", "high"],
                 "default": true},
                {"id": "opus", "name": "Claude Opus 5.5", "efforts": ["low", "high"]}]}
        ]})));
        let claude = providers.get("claude").unwrap();
        assert_eq!(claude.default_model().unwrap().id, "default");
        let pick = crate::actions::Pick {
            provider: Some("claude".into()),
            model: None,
            effort: None,
        };
        let pickers = crate::composer::Pickers {
            providers: &providers,
            pick: &pick,
            project: (None, None),
        };
        assert_eq!(pickers.model_shown(), "Opus 5.5 (1M context)");
    }
}

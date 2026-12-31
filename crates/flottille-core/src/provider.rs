//! The providers an agent runs on (`docs/agents.md`, "Providers"): their names, and the user's
//! choice of those enabled, `providers.toml` in Flottille's configuration folder.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::agent::GateMode;
use crate::paths::Paths;

/// Every provider Flottille knows, in the order they are listed and chosen by default.
pub const NAMES: [&str; 3] = ["claude", "opencode", "codex"];

/// Enabled when the file says nothing of them: the provider Flottille always had.
const ENABLED_BY_DEFAULT: [&str; 1] = ["claude"];

/// The providers whose bare mode is known by their start check, whatever their version: the user names
/// the tools and the addresses they accept of each (`accept_tools`, `accept_addresses`).
const CHECKED: [&str; 2] = ["opencode", "codex"];

/// What the user accepts of a provider that its start check refuses.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Accepted {
    /// The tools of its own it may offer, by name (`accept_tools`).
    pub tools: Vec<String>,
    /// The addresses it may ask for beside those Flottille expects (`accept_addresses`), each as
    /// Flottille says it: `host/path`.
    pub addresses: Vec<String>,
}

pub use flottille_protocol::models::{OWN_CHOICE, listed_model, resolved_model};

/// Whether a label says the word "default": a model is never shown by it, whoever worded it
/// (Claude's adapter words its own choice "Default (recommended)").
pub fn says_default(label: &str) -> bool {
    label.to_lowercase().contains("default")
}

/// The model a provider's session takes when none is asked, among the ids it lists: the one its
/// `default` stands for (`stands_for`) when listed, `default` itself when it stands for a model
/// no other id runs, else the first one that is not `default`.
pub fn default_model<'a>(
    offered: impl IntoIterator<Item = &'a str>,
    stands_for: Option<&str>,
) -> Option<&'a str> {
    let offered: Vec<&str> = offered.into_iter().collect();
    stands_for
        .and_then(|s| offered.iter().copied().find(|v| *v == s))
        .or_else(|| offered.iter().copied().find(|v| *v != OWN_CHOICE))
}

/// The smallest model of each provider, in the form its agent takes it: what Flottille picks as
/// the Auto judge and the compactor for a user who never chose one (`docs/design.md` §7.1), and
/// what the window marks recommended for them. A provider not listed gets nothing picked: its
/// smallest model is not known for sure.
pub const SMALLEST: [(&str, &str); 1] = [("claude", "haiku")];

/// The family of each program's own small, quick model, by its name and never by a version: what is
/// proposed to a bot for small, clear tasks, while the program offers one (`docs/bots.md`, "The models
/// proposed for it"). Not [`SMALLEST`], what Flottille runs by itself with nobody choosing. OpenCode
/// has none: it offers the models of many makers, none of them its own.
pub const SMALL_FAMILIES: [(&str, &str); 2] = [("claude", "haiku"), ("codex", "luna")];

/// The small model of `provider` among those it `offered`: the newest of its family.
pub fn small_model<'a>(
    provider: &str,
    offered: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let (_, family) = SMALL_FAMILIES.iter().find(|(name, _)| *name == provider)?;
    resolved_model(offered, family)
}

/// The name of a provider's first account: the folder its program keeps its sign-in in by default
/// (`docs/agents.md`, "Accounts").
pub const DEFAULT_ACCOUNT: &str = "Default";

/// The accounts of one provider (`docs/agents.md`, "Accounts"), as its table holds them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Accounts {
    /// Those the user added (`[[<provider>.accounts]]`), after its first one.
    pub added: Vec<Account>,
    /// The one new sessions start on (`account`); none is the first one.
    pub active: Option<String>,
    /// The folders of those the user removed (`removed_folders`): their sign-in may still be there,
    /// so the gate keeps guarding each while it is on the disk.
    pub removed_folders: Vec<std::path::PathBuf>,
}

/// An account the user added: its name, and the folder its program keeps its sign-in in.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Account {
    pub name: String,
    pub folder: std::path::PathBuf,
}

/// Why `name` cannot be a new account's beside `accounts`, and why `folder` cannot be its folder.
pub fn refuse_account(
    accounts: &[Account],
    name: &str,
    folder: &std::path::Path,
) -> Option<String> {
    if name.trim().is_empty() || name.trim() != name || name.chars().any(char::is_control) {
        return Some("an account has a name, without spaces around it".into());
    }
    if name == DEFAULT_ACCOUNT || accounts.iter().any(|account| account.name == name) {
        return Some(format!("there is an account named {name} already"));
    }
    if !folder.is_absolute() {
        return Some("the folder of an account is a full path, or one under ~".into());
    }
    None
}

/// The effort a model runs with when its provider does not say one: the middle of the levels it
/// offers (the upper one of the two middles), `default` aside.
pub fn middle_effort<S: AsRef<str>>(levels: &[S]) -> Option<&S> {
    let offered: Vec<&S> = levels.iter().filter(|l| l.as_ref() != OWN_CHOICE).collect();
    offered.get(offered.len() / 2).copied()
}

/// Which providers the user enabled: each known name, with its choice.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    enabled: BTreeMap<&'static str, bool>,
    accepted: BTreeMap<&'static str, Accepted>,
    /// Where `allow_unqualified_version` is set, which no longer counts.
    old_consents: Vec<&'static str>,
    /// The Auto judge (`[judge]`): the one the user chose, or the one Flottille picked for them
    /// (`picked`); none while neither, or when the user chose none.
    pub judge: Option<Judge>,
    /// Whether the file says anything of the judge, a judge or `judge = "none"`: Flottille picks
    /// one only while it does not, so that a user who chose none never gets one.
    pub judge_set: bool,
    /// The judge, or no judge, is all machines' (`all_machines`): this machine chose none.
    pub judge_from_all: bool,
    /// What a new session starts on (`[new_session]`), when the user chose: none follows what the
    /// provider proposes.
    pub new_session: Option<NewSession>,
    /// The mode a session the user starts is in (`new_session_mode`): the user's choice, Auto when
    /// the file says none. A session an agent starts, and a child, keep their own rules.
    pub new_session_mode: GateMode,
    /// How the user wants sessions titled (`new_session_title_rule`), in their words; none keeps
    /// Flottille's guidance alone. A project's `title_rule` replaces it.
    pub new_session_title_rule: Option<String>,
    /// The accounts of each provider whose table names some, by the provider's name.
    pub accounts: BTreeMap<&'static str, Accounts>,
}

/// The provider, model and effort a new session starts on, as `[new_session]` holds them. The
/// model and the effort left out are the provider's to propose.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct NewSession {
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// What `judge = "none"` says: the user chose no judge, and Auto asks like Ask.
pub const NO_JUDGE: &str = "none";

/// The names of the values of all machines these settings read (`all_machines`).
pub const NEW_SESSION: &str = "new_session";
pub const JUDGE: &str = "judge";
/// The user's title rule for every project, a value of all machines as the rules are.
pub const TITLE_RULE: &str = "new_session_title_rule";

/// What a title rule holds at most, in characters: it rides in every root's instructions.
pub const TITLE_RULE_LONGEST: usize = 500;

/// A title rule (`new_session_title_rule`, a project's `title_rule`), trimmed, none when empty,
/// or why it is refused: one line of at most [`TITLE_RULE_LONGEST`] characters, wherever it is
/// written, by hand included.
pub fn check_title_rule(rule: &str) -> Result<Option<String>, String> {
    let rule = rule.trim();
    if rule.contains(['\n', '\r']) {
        return Err("a title rule is one line: write it without a line break".to_owned());
    }
    if rule.chars().count() > TITLE_RULE_LONGEST {
        return Err(format!(
            "a title rule is at most {TITLE_RULE_LONGEST} characters"
        ));
    }
    Ok(Some(rule.to_owned()).filter(|rule| !rule.is_empty()))
}

/// All machines' new session, as its value says it: `{"provider", "model", "effort"}` in JSON.
pub fn shared_new_session(value: &str) -> Result<NewSession, String> {
    let chosen: NewSession = serde_json::from_str(value).map_err(|error| error.to_string())?;
    match known(&chosen.provider) {
        true => Ok(chosen),
        false => Err(format!("unknown provider {}", chosen.provider)),
    }
}

/// All machines' judge, as its value says it: `none`, or `{"provider", "model"}` in JSON.
pub fn shared_judge(value: &str) -> Result<Option<Judge>, String> {
    if value == NO_JUDGE {
        return Ok(None);
    }
    let judge: Judge = serde_json::from_str(value).map_err(|error| error.to_string())?;
    if judge.picked {
        return Err("picked is Flottille's to say".to_owned());
    }
    match known(&judge.provider) {
        true => Ok(Some(judge)),
        false => Err(format!("unknown provider {}", judge.provider)),
    }
}

/// The model that judges the calls to judge in Auto (`docs/design.md` §7), as `[judge]` holds it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Judge {
    pub provider: String,
    /// The provider's default model when none is named.
    #[serde(default)]
    pub model: Option<String>,
    /// Flottille picked it, and the user has not yet seen the notice that says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub picked: bool,
}

impl Judge {
    /// Who judged, as a verdict records it: `claude haiku`.
    pub fn who(&self) -> String {
        match &self.model {
            Some(model) => format!("{} {model}", self.provider),
            None => self.provider.clone(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    enabled: Option<bool>,
    allow_unqualified_version: Option<bool>,
    accept_tools: Option<Vec<String>>,
    accept_addresses: Option<Vec<String>>,
    account: Option<String>,
    accounts: Option<Vec<Account>>,
    removed_folders: Option<Vec<std::path::PathBuf>>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            enabled: NAMES
                .iter()
                .map(|name| (*name, ENABLED_BY_DEFAULT.contains(name)))
                .collect(),
            accepted: BTreeMap::new(),
            old_consents: Vec::new(),
            judge: None,
            judge_set: false,
            judge_from_all: false,
            new_session: None,
            new_session_mode: GateMode::default(),
            new_session_title_rule: None,
            accounts: BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn enabled(&self, name: &str) -> bool {
        self.enabled.get(name).copied().unwrap_or(false)
    }

    /// The accounts of `provider` the user added.
    pub fn added_accounts(&self, provider: &str) -> &[Account] {
        self.accounts
            .get(provider)
            .map_or(&[], |accounts| &accounts.added)
    }

    /// The name of the account new sessions of `provider` start on.
    pub fn active_account(&self, provider: &str) -> &str {
        self.accounts
            .get(provider)
            .and_then(|accounts| accounts.active.as_deref())
            .unwrap_or(DEFAULT_ACCOUNT)
    }

    /// What the user accepts of the provider.
    pub fn accepted(&self, name: &str) -> Accepted {
        self.accepted.get(name).cloned().unwrap_or_default()
    }

    /// Whether the provider's table says `allow_unqualified_version`, which no longer counts.
    pub fn old_consent(&self, name: &str) -> bool {
        self.old_consents.contains(&name)
    }

    /// What this machine runs on: its own `providers.toml` (`own`), under which all machines'
    /// choice of a new session and of the judge applies while it made none.
    pub fn load(paths: &Paths) -> Result<Settings, String> {
        let mut settings = Settings::own(paths)?;
        settings.follow(&crate::all_machines::all(paths));
        Ok(settings)
    }

    /// Reads `providers.toml`: the defaults when there is none. The error names the file and
    /// the key at fault.
    pub fn own(paths: &Paths) -> Result<Settings, String> {
        match std::fs::read_to_string(file(paths)) {
            Ok(text) => Settings::parse(&text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(error) => Err(format!("providers.toml: {error}")),
        }
    }

    /// `all` machines' values, where this machine chose nothing: a judge Flottille picked is no
    /// choice of the user's. A value that cannot be read is none.
    fn follow(&mut self, all: &BTreeMap<String, String>) {
        if self.new_session_title_rule.is_none() {
            self.new_session_title_rule = all
                .get(TITLE_RULE)
                .and_then(|value| check_title_rule(value).ok().flatten());
        }
        if self.new_session.is_none() {
            self.new_session = all
                .get(NEW_SESSION)
                .and_then(|value| shared_new_session(value).ok());
        }
        if (!self.judge_set || self.judge.as_ref().is_some_and(|judge| judge.picked))
            && let Some(judge) = all.get(JUDGE).and_then(|value| shared_judge(value).ok())
        {
            self.judge = judge;
            self.judge_set = true;
            self.judge_from_all = true;
        }
    }

    /// The text of `providers.toml`, checked: a provider Flottille does not know is refused, so
    /// that a typo is never silently ignored.
    pub fn parse(text: &str) -> Result<Settings, String> {
        let refuse = |message: String| format!("providers.toml: {message}");
        let mut table: toml::Table = text
            .parse()
            .map_err(|e: toml::de::Error| refuse(e.message().into()))?;
        let judge = table.remove("judge");
        let new_session = table.remove("new_session");
        let new_session_mode = table.remove("new_session_mode");
        let title_rule = table.remove("new_session_title_rule");
        let entries: BTreeMap<String, Entry> = serde_path_to_error::deserialize(table)
            .map_err(|error| refuse(format!("{}: {}", error.path(), error.inner().message())))?;
        let mut settings = Settings {
            judge_set: judge.is_some(),
            ..Settings::default()
        };
        if let Some(judge) = judge.filter(|judge| judge.as_str() != Some(NO_JUDGE)) {
            let judge: Judge = serde_path_to_error::deserialize(judge).map_err(|error| {
                refuse(format!(
                    "judge.{}: {}",
                    error.path(),
                    error.inner().message()
                ))
            })?;
            if !known(&judge.provider) {
                return Err(refuse(format!(
                    "judge.provider: unknown provider {}: the providers are {}",
                    judge.provider,
                    NAMES.join(", ")
                )));
            }
            settings.judge = Some(judge);
        }
        if let Some(mode) = new_session_mode {
            settings.new_session_mode =
                mode.as_str().and_then(GateMode::parse).ok_or_else(|| {
                    refuse("new_session_mode: the modes are ask, auto and full".into())
                })?;
        }
        if let Some(rule) = title_rule {
            let rule = rule
                .as_str()
                .ok_or_else(|| refuse("new_session_title_rule: it is text".into()))?;
            settings.new_session_title_rule = check_title_rule(rule)
                .map_err(|why| refuse(format!("new_session_title_rule: {why}")))?;
        }
        if let Some(new_session) = new_session {
            let chosen: NewSession =
                serde_path_to_error::deserialize(new_session).map_err(|error| {
                    refuse(format!(
                        "new_session.{}: {}",
                        error.path(),
                        error.inner().message()
                    ))
                })?;
            if !known(&chosen.provider) {
                return Err(refuse(format!(
                    "new_session.provider: unknown provider {}: the providers are {}",
                    chosen.provider,
                    NAMES.join(", ")
                )));
            }
            settings.new_session = Some(chosen);
        }
        for (name, entry) in entries {
            let known = NAMES.iter().find(|known| **known == name).ok_or_else(|| {
                refuse(format!(
                    "{name}: unknown provider: the providers are {}",
                    NAMES.join(", ")
                ))
            })?;
            if let Some(enabled) = entry.enabled {
                settings.enabled.insert(known, enabled);
            }
            if entry.account.is_some()
                || entry.accounts.is_some()
                || entry.removed_folders.is_some()
            {
                let mut accounts: Vec<Account> = Vec::new();
                for account in entry.accounts.unwrap_or_default() {
                    if let Some(why) = refuse_account(&accounts, &account.name, &account.folder) {
                        return Err(refuse(format!("{name}.accounts: {why}")));
                    }
                    accounts.push(account);
                }
                if let Some(active) = &entry.account
                    && active != DEFAULT_ACCOUNT
                    && !accounts.iter().any(|account| &account.name == active)
                {
                    return Err(refuse(format!(
                        "{name}.account: there is no account named {active}"
                    )));
                }
                let of_provider = Accounts {
                    added: accounts,
                    active: entry.account.filter(|active| active != DEFAULT_ACCOUNT),
                    removed_folders: entry.removed_folders.unwrap_or_default(),
                };
                settings.accounts.insert(known, of_provider);
            }
            let checked = CHECKED.contains(known);
            for (key, given) in [
                ("accept_tools", entry.accept_tools.is_some()),
                ("accept_addresses", entry.accept_addresses.is_some()),
            ] {
                if given && !checked {
                    return Err(refuse(format!(
                        "{name}.{key}: only OpenCode and Codex are checked by what they offer and \
                         ask for"
                    )));
                }
            }
            if entry.allow_unqualified_version.is_some() && !checked {
                return Err(refuse(format!(
                    "{name}.allow_unqualified_version: its version is never refused"
                )));
            }
            if entry.allow_unqualified_version == Some(true) {
                settings.old_consents.push(known);
            }
            let accepted = Accepted {
                tools: entry.accept_tools.unwrap_or_default(),
                addresses: entry.accept_addresses.unwrap_or_default(),
            };
            if accepted != Accepted::default() {
                settings.accepted.insert(known, accepted);
            }
        }
        Ok(settings)
    }
}

/// The folders of the accounts that `text` names, every provider's, added and removed, read without checking
/// anything else of it: what the gate keeps guarding when the file cannot be read as settings.
/// When it is not TOML at all, every full path it quotes is taken for one: the file holds no
/// other.
pub fn account_folders_of(text: &str) -> Vec<std::path::PathBuf> {
    let Ok(table) = text.parse::<toml::Table>() else {
        return text
            .split('"')
            .skip(1)
            .step_by(2)
            .filter(|quoted| quoted.starts_with('/'))
            .map(std::path::PathBuf::from)
            .collect();
    };
    let mut folders = Vec::new();
    for provider in table.values() {
        let list = |key: &str| {
            provider
                .get(key)
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
        };
        let added = list("accounts").filter_map(|account| account.get("folder")?.as_str());
        let removed = list("removed_folders").filter_map(toml::Value::as_str);
        folders.extend(added.chain(removed).map(std::path::PathBuf::from));
    }
    folders
}

/// `$XDG_CONFIG_HOME/flottille/providers.toml`.
pub fn file(paths: &Paths) -> std::path::PathBuf {
    paths.config.join("providers.toml")
}

/// A provider Flottille knows, by its name.
pub fn known(name: &str) -> bool {
    NAMES.contains(&name)
}

/// When something resets, in the machine's local time: `at 13:00` today, else its whole date,
/// `tomorrow 13:00`, `Monday 28 December, 09:00`. `None` for an instant no calendar has.
pub fn reset_said(at: u64, now: u64) -> Option<String> {
    reset_said_in(at, now, &jiff::tz::TimeZone::system())
}

/// The same for what is stored, its day whole whatever the day: `tomorrow` would be false once
/// midnight passed.
pub fn reset_dated(at: u64) -> Option<String> {
    let zone = jiff::tz::TimeZone::system();
    with_clock(at, &zone, |clock| clock.whole(at))
}

/// What `say` says on the machine's clock at `now`.
pub fn on_this_clock<T>(
    now: u64,
    say: impl FnOnce(&flottille_protocol::usage_limits::Clock) -> T,
) -> Option<T> {
    with_clock(now, &jiff::tz::TimeZone::system(), say)
}

/// What parts the title of a usage limit's notification from when it resets.
pub const IT_RESETS: &str = ", it resets ";

/// The title of a usage limit's notification, `title`, its reset `at` said in this machine's local
/// time: another machine's may be in another zone.
pub fn reset_retold(title: &str, at: u64) -> String {
    match (title.split_once(IT_RESETS), reset_dated(at)) {
        (Some((limit, _)), Some(when)) => format!("{limit}{IT_RESETS}{when}"),
        _ => title.to_owned(),
    }
}

fn reset_said_in(at: u64, now: u64, zone: &jiff::tz::TimeZone) -> Option<String> {
    offset(at, zone)?;
    with_clock(now, zone, |clock| clock.when(at))
}

/// How far east of UTC `zone` is at `ms`, in seconds; `None` for an instant no calendar has.
fn offset(ms: u64, zone: &jiff::tz::TimeZone) -> Option<i64> {
    let at = jiff::Timestamp::from_millisecond(i64::try_from(ms).ok()?).ok()?;
    Some(i64::from(zone.to_offset(at).seconds()))
}

fn with_clock<T>(
    now: u64,
    zone: &jiff::tz::TimeZone,
    say: impl FnOnce(&flottille_protocol::usage_limits::Clock) -> T,
) -> Option<T> {
    offset(now, zone)?;
    Some(say(&flottille_protocol::usage_limits::Clock {
        now,
        offset: &|ms| offset(ms, zone).unwrap_or(0),
        twelve: false,
    }))
}

/// The usage limits of a provider's account on one line, as every client says them (`limits` of
/// `provider.list`): `5-hour limit: 67% used, resets at 13:00 · Weekly limit: 11% used, resets
/// Monday 28 December, 09:00`, in the machine's local time, the day said when it is not today's. `None`
/// for a provider that gives none. A window whose reset has passed is left out: a client may show
/// what it read a while ago.
pub fn limits_said(limits: &serde_json::Value, now: u64) -> Option<String> {
    limits_said_in(limits, now, &jiff::tz::TimeZone::system())
}

fn limits_said_in(
    limits: &serde_json::Value,
    now: u64,
    zone: &jiff::tz::TimeZone,
) -> Option<String> {
    let said: Vec<String> = limits
        .as_array()?
        .iter()
        .filter(|window| window["resets_at"].as_u64().is_none_or(|at| at > now))
        .filter_map(|window| {
            let used = flottille_protocol::words::limit_said(window)?;
            let resets = window["resets_at"]
                .as_u64()
                .and_then(|at| reset_said_in(at, now, zone))
                .map(|when| format!(", resets {when}"));
            Some(used + &resets.unwrap_or_default())
        })
        .collect();
    (!said.is_empty()).then(|| said.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limits_of_an_account_are_said_on_one_line_in_the_users_time() {
        // 22 December 2026, 10:00 in Paris (09:00 UTC).
        const NOW: u64 = 1_797_930_000_000;
        const HOUR: u64 = 3_600_000;
        let zone = jiff::tz::TimeZone::get("Europe/Paris").unwrap();
        let said = |limits: serde_json::Value| limits_said_in(&limits, NOW, &zone);
        assert_eq!(
            said(serde_json::json!([
                {"minutes": 300, "used_percent": 67, "resets_at": NOW + 3 * HOUR},
                {"minutes": 10_080, "used_percent": 11, "resets_at": NOW + 143 * HOUR}
            ]))
            .as_deref(),
            Some(
                "5-hour limit: 67% used, resets at 13:00 · \
                 Weekly limit: 11% used, resets Monday 28 December, 09:00"
            )
        );
        assert_eq!(
            said(serde_json::json!([{"minutes": 300, "used_percent": 2, "resets_at": null}]))
                .as_deref(),
            Some("5-hour limit: 2% used")
        );
        assert_eq!(said(serde_json::json!([])), None);
        // The one that has reset is left out, the other stays.
        assert_eq!(
            said(serde_json::json!([
                {"minutes": 300, "used_percent": 67, "resets_at": NOW},
                {"minutes": 10_080, "used_percent": 11, "resets_at": NOW + 1}
            ]))
            .as_deref(),
            Some("Weekly limit: 11% used, resets at 10:00")
        );
        assert_eq!(said(serde_json::Value::Null), None);
    }

    #[test]
    fn a_reset_told_by_another_machine_is_said_in_the_user_s_time() {
        let now = 1_797_930_000_000;
        let at = now + 4 * 86_400_000;
        let told = "Claude's usage limit is reached, it resets on 1 Jan 2020, 05:00";
        assert_eq!(
            reset_retold(told, at),
            format!(
                "Claude's usage limit is reached, it resets {}",
                reset_dated(at).unwrap()
            )
        );
        assert_eq!(reset_retold("Failed", at), "Failed");
    }

    #[test]
    fn a_model_id_without_its_date_suffix_is_the_listed_model() {
        let listed = [
            "haiku",
            "claude-haiku-4-5-20251001",
            "claude-sonnet-4-5-20250929",
        ];
        // The listed id itself, and the id without its date.
        assert_eq!(
            listed_model(listed, "claude-haiku-4-5-20251001"),
            Some("claude-haiku-4-5-20251001")
        );
        assert_eq!(
            listed_model(listed, "claude-haiku-4-5"),
            Some("claude-haiku-4-5-20251001")
        );
        assert_eq!(listed_model(listed, "haiku"), Some("haiku"));
        // Not a date, a wrong date, a prefix of the name, or a model that is not listed.
        assert_eq!(listed_model(listed, "claude-haiku-4"), None);
        assert_eq!(listed_model(listed, "claude-haiku-4-5-2025"), None);
        assert_eq!(listed_model(listed, "claude-opus-4-5"), None);
        assert_eq!(
            listed_model(["claude-haiku-4-5-2025101x"], "claude-haiku-4-5"),
            None
        );
        // Two listed models that answer to it: none is guessed.
        assert_eq!(listed_model(["m-1-20250101", "m-1-20260101"], "m-1"), None);
        // An exact id wins over a dated one.
        assert_eq!(listed_model(["m-1", "m-1-20250101"], "m-1"), Some("m-1"));
    }

    #[test]
    fn the_family_order_is_by_version_not_by_list_order() {
        let listed = [
            "default",
            "opus",
            "claude-fable-5-1",
            "claude-fable-5-2",
            "sonnet",
            "claude-fable-5",
            "claude-haiku-4-5-20251001",
            "claude-opus-4-8",
            "claude-opus-5",
        ];
        // An alias that left the list, and an id that left it: the newest of the family.
        assert_eq!(resolved_model(listed, "fable"), Some("claude-fable-5-2"));
        assert_eq!(
            resolved_model(listed, "claude-fable-4-9"),
            Some("claude-fable-5-2")
        );
        // `5` is newer than `4-8`, whichever comes first.
        assert_eq!(
            resolved_model(listed, "claude-opus-4-5"),
            Some("claude-opus-5")
        );
        // An id with its date is matched by its version, as today.
        assert_eq!(
            resolved_model(listed, "claude-haiku-4"),
            Some("claude-haiku-4-5-20251001")
        );
        assert_eq!(
            resolved_model(listed, "haiku"),
            Some("claude-haiku-4-5-20251001")
        );
        // Offered as is: itself, never another of its family.
        assert_eq!(resolved_model(listed, "opus"), Some("opus"));
        assert_eq!(
            resolved_model(listed, "claude-fable-5"),
            Some("claude-fable-5")
        );
        // No family offered.
        assert_eq!(resolved_model(listed, "gpt-5"), None);
        assert_eq!(resolved_model(listed, "5"), None);
        // Of two of the same version, the newest date.
        assert_eq!(
            resolved_model(["m-1-20250101", "m-1-20260101"], "m"),
            Some("m-1-20260101")
        );
        // What is asked is never another model of its family.
        assert_eq!(listed_model(listed, "fable"), None);
        assert_eq!(listed_model(listed, "claude-haiku-4-6"), None);
    }

    #[test]
    fn a_dashed_date_is_a_date_not_a_version() {
        let listed = ["gpt-5-mini-2025-08-07", "gpt-5.1-mini"];
        assert_eq!(resolved_model(listed, "mini"), Some("gpt-5.1-mini"));
        assert_eq!(
            resolved_model(["m-1-2025-08-07", "m-1-2026-01-02"], "m"),
            Some("m-1-2026-01-02")
        );
        // The two ways of writing a date compare as one.
        assert_eq!(
            resolved_model(["m-1-20250807", "m-1-2026-01-02"], "m"),
            Some("m-1-2026-01-02")
        );
    }

    #[test]
    fn two_models_of_one_version_and_date_are_ordered_by_their_id() {
        for listed in [["a-fable-5", "b-fable-5"], ["b-fable-5", "a-fable-5"]] {
            assert_eq!(resolved_model(listed, "fable"), Some("b-fable-5"));
        }
    }

    #[test]
    fn the_auto_judge_is_read_from_its_table_and_none_is_chosen_by_default() {
        assert_eq!(Settings::default().judge, None);
        let settings = Settings::parse(
            "[claude]\nenabled = true\n[judge]\nprovider = \"claude\"\nmodel = \"haiku\"\n",
        )
        .unwrap();
        assert_eq!(
            settings.judge,
            Some(Judge {
                provider: "claude".into(),
                model: Some("haiku".into()),
                picked: false,
            })
        );
        assert!(settings.judge_set);
        assert!(!Settings::default().judge_set);
        assert!(settings.enabled("claude"));
        let unknown = Settings::parse("[judge]\nprovider = \"gemini\"\n").unwrap_err();
        assert!(
            unknown.starts_with("providers.toml: judge.provider"),
            "{unknown}"
        );
        let key = Settings::parse("[judge]\nprovider = \"claude\"\nwho = 1\n").unwrap_err();
        assert!(key.contains("judge"), "{key}");
    }

    #[test]
    fn what_a_new_session_starts_on_is_read_from_its_table_and_follows_the_provider_by_default() {
        assert_eq!(Settings::default().new_session, None);
        let settings = Settings::parse(
            "[new_session]\nprovider = \"claude\"\nmodel = \"opus\"\neffort = \"high\"\n",
        )
        .unwrap();
        assert_eq!(
            settings.new_session,
            Some(NewSession {
                provider: "claude".into(),
                model: Some("opus".into()),
                effort: Some("high".into()),
            })
        );
        let bare = Settings::parse("[new_session]\nprovider = \"codex\"\n").unwrap();
        assert_eq!(bare.new_session.unwrap().model, None);
        let unknown = Settings::parse("[new_session]\nprovider = \"gemini\"\n").unwrap_err();
        assert!(
            unknown.starts_with("providers.toml: new_session.provider"),
            "{unknown}"
        );
        let key = Settings::parse("[new_session]\nprovider = \"claude\"\nwho = 1\n").unwrap_err();
        assert!(key.contains("new_session"), "{key}");
    }

    #[test]
    fn the_title_rule_of_new_sessions_is_read_trimmed_and_none_when_empty() {
        assert_eq!(Settings::default().new_session_title_rule, None);
        let set = Settings::parse("new_session_title_rule = \" Ticket first \"\n").unwrap();
        assert_eq!(set.new_session_title_rule.as_deref(), Some("Ticket first"));
        let empty = Settings::parse("new_session_title_rule = \"\"\n").unwrap();
        assert_eq!(empty.new_session_title_rule, None);
        let error = Settings::parse("new_session_title_rule = 1\n").unwrap_err();
        assert!(error.contains("new_session_title_rule"), "{error}");
        // Written by hand past the limits: refused with the key's name, as the method refuses it.
        let lines = Settings::parse("new_session_title_rule = \"Ticket\\nthen\"\n").unwrap_err();
        assert!(
            lines.starts_with("providers.toml: new_session_title_rule: a title rule is one line"),
            "{lines}"
        );
        let long = format!("new_session_title_rule = \"{}\"\n", "x".repeat(501));
        let long = Settings::parse(&long).unwrap_err();
        assert!(long.contains("at most 500 characters"), "{long}");
    }

    #[test]
    fn the_mode_a_new_session_starts_in_is_auto_unless_the_file_says_another() {
        assert_eq!(Settings::default().new_session_mode, GateMode::Auto);
        let full =
            Settings::parse("new_session_mode = \"full\"\n[claude]\nenabled = true\n").unwrap();
        assert_eq!(full.new_session_mode, GateMode::Full);
        let error = Settings::parse("new_session_mode = \"yolo\"\n").unwrap_err();
        assert!(
            error.starts_with("providers.toml: new_session_mode"),
            "{error}"
        );
    }

    #[test]
    fn a_judge_chosen_none_is_told_apart_from_a_judge_never_chosen() {
        let none = Settings::parse("judge = \"none\"\n").unwrap();
        assert_eq!(none.judge, None);
        assert!(none.judge_set);
        let picked =
            Settings::parse("[judge]\nprovider = \"claude\"\nmodel = \"haiku\"\npicked = true\n")
                .unwrap();
        assert!(picked.judge.unwrap().picked);
        assert!(Settings::parse("judge = \"some\"\n").is_err());
    }

    #[test]
    fn without_a_file_claude_is_enabled_and_opencode_is_not() {
        let settings = Settings::default();
        assert!(settings.enabled("claude"));
        assert!(!settings.enabled("opencode"));
        assert!(!settings.enabled("codex"));
    }

    #[test]
    fn the_file_enables_and_disables_each_provider() {
        let settings =
            Settings::parse("[claude]\nenabled = false\n[opencode]\nenabled = true\n").unwrap();
        assert!(!settings.enabled("claude"));
        assert!(settings.enabled("opencode"));
        assert_eq!(
            Settings::parse("[opencode]\n").unwrap(),
            Settings::default()
        );
    }

    #[test]
    fn the_tools_accepted_are_named_and_the_old_consent_to_a_version_only_noted() {
        for name in ["opencode", "codex"] {
            let settings = Settings::parse(&format!(
                "[{name}]\nenabled = true\nallow_unqualified_version = true\n\
                 accept_tools = [\"clock.now\"]\naccept_addresses = [\"example.com/x\"]\n"
            ))
            .unwrap();
            let accepted = settings.accepted(name);
            assert_eq!(accepted.tools, ["clock.now"]);
            assert_eq!(accepted.addresses, ["example.com/x"]);
            assert!(settings.old_consent(name));
            // One provider's are not another's.
            for other in NAMES.into_iter().filter(|other| *other != name) {
                assert_eq!(settings.accepted(other), Accepted::default());
                assert!(!settings.old_consent(other));
            }
            let refused = format!("[{name}]\nallow_unqualified_version = false\n");
            assert!(!Settings::parse(&refused).unwrap().old_consent(name));
        }
        let other = Settings::parse("[claude]\naccept_tools = []\n").unwrap_err();
        assert!(
            other.contains("claude.accept_tools: only OpenCode and Codex"),
            "{other}"
        );
        let version = Settings::parse("[claude]\nallow_unqualified_version = true\n").unwrap_err();
        assert_eq!(
            version,
            "providers.toml: claude.allow_unqualified_version: its version is never refused"
        );
    }

    #[test]
    fn two_programs_may_each_have_an_account_of_the_same_name() {
        // A full path is said another way on Windows.
        let [a, b, c] = match cfg!(windows) {
            true => ["C:/a", "C:/b", "C:/c"],
            false => ["/a", "/b", "/c"],
        };
        let text = format!(
            "[claude]\naccount = \"Work\"\n[[claude.accounts]]\nname = \"Work\"\n\
             folder = \"{a}\"\n[codex]\nremoved_folders = [\"{c}\"]\n[[codex.accounts]]\n\
             name = \"Work\"\nfolder = \"{b}\"\n"
        );
        let settings = Settings::parse(&text).unwrap();
        assert_eq!(settings.active_account("claude"), "Work");
        assert_eq!(settings.active_account("codex"), DEFAULT_ACCOUNT);
        assert_eq!(settings.added_accounts("claude")[0].folder.as_os_str(), a);
        assert_eq!(settings.added_accounts("codex")[0].folder.as_os_str(), b);
        assert!(settings.added_accounts("opencode").is_empty());
        let mut folders = account_folders_of(&text);
        folders.sort();
        assert_eq!(folders, [a, b, c].map(std::path::PathBuf::from));
        // Of a file that is no settings, each program's all the same.
        assert_eq!(account_folders_of(&format!("{text}[gemini]\n")).len(), 3);
    }

    #[test]
    fn an_unknown_provider_or_key_is_refused_with_its_key() {
        let unknown = Settings::parse("[gemini]\nenabled = true\n").unwrap_err();
        assert_eq!(
            unknown,
            "providers.toml: gemini: unknown provider: the providers are claude, opencode, codex"
        );
        let key = Settings::parse("[claude]\nenable = true\n").unwrap_err();
        assert!(key.starts_with("providers.toml: claude.enable: "), "{key}");
        let kind = Settings::parse("[claude]\nenabled = \"yes\"\n").unwrap_err();
        assert!(
            kind.starts_with("providers.toml: claude.enabled: "),
            "{kind}"
        );
    }

    #[test]
    fn the_default_model_is_what_default_stands_for_else_the_first_concrete_one() {
        let offered = ["default", "haiku", "fable"];
        assert_eq!(default_model(offered, Some("fable")), Some("fable"));
        assert_eq!(default_model(offered, Some("gone")), Some("haiku"));
        assert_eq!(default_model(offered, None), Some("haiku"));
        assert_eq!(default_model(offered, Some("default")), Some("default"));
        assert_eq!(default_model(["default"], None), None);
    }

    #[test]
    fn the_middle_effort_is_the_upper_middle_of_the_levels_offered() {
        assert_eq!(middle_effort(&["low", "high"]), Some(&"high"));
        assert_eq!(
            middle_effort(&["default", "low", "medium", "high", "xhigh"]),
            Some(&"high")
        );
        assert_eq!(
            middle_effort(&["low", "medium", "high", "xhigh", "max"]),
            Some(&"high")
        );
        assert_eq!(middle_effort(&["low"]), Some(&"low"));
        assert_eq!(middle_effort::<&str>(&[]), None);
    }
}

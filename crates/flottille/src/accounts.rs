//! Claude's accounts (`docs/agents.md`, "Accounts"): each a folder where Claude Code keeps its
//! sign-in (`CLAUDE_CONFIG_DIR`), by a name. The first one is the folder Claude Code uses on its
//! own; the user adds the others and chooses the active one, which new sessions start on. A
//! sign-in is only ever checked for its presence: its file is never opened.

use std::path::{Path, PathBuf};

use flottille_core::paths::Paths;
use flottille_core::provider::{self, Account, DEFAULT_ACCOUNT, Settings, WITH_ACCOUNTS};
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::projects::Failure;

/// The file a folder of Claude Code's holds once signed in.
const SIGN_IN: &str = ".credentials.json";

/// The folder Claude Code keeps its sign-in in when nothing says another: the daemon's
/// `$CLAUDE_CONFIG_DIR`, else `~/.claude`. The first account's.
pub fn default_folder() -> Option<PathBuf> {
    match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir)),
        None => Some(PathBuf::from(std::env::var_os("HOME")?).join(".claude")),
    }
}

/// The sign-in file of a folder of Claude Code's.
pub fn sign_in_file(folder: &Path) -> PathBuf {
    folder.join(SIGN_IN)
}

/// Whether the folder is signed in: its sign-in file is there, never opened.
fn signed_in(folder: &Path) -> bool {
    sign_in_file(folder).symlink_metadata().is_ok()
}

/// Every account of this machine, the first one first: its name and its folder.
fn all(settings: &Settings) -> Vec<(String, Option<PathBuf>)> {
    std::iter::once((DEFAULT_ACCOUNT.to_owned(), default_folder()))
        .chain(
            settings
                .accounts
                .iter()
                .map(|account| (account.name.clone(), Some(account.folder.clone()))),
        )
        .collect()
}

/// The accounts as `provider.list` gives them.
pub fn listed(settings: &Settings) -> Value {
    let active = settings.active_account();
    json!(
        all(settings)
            .into_iter()
            .map(|(name, folder)| json!({
                "signed_in": folder.as_deref().is_some_and(signed_in),
                "active": name == active,
                "name": name,
                "folder": folder,
            }))
            .collect::<Vec<_>>()
    )
}

/// The account a new root starts on: the active one.
pub fn active(paths: &Paths) -> Result<String, Failure> {
    Settings::load(paths)
        .map(|settings| settings.active_account().to_owned())
        .map_err(|error| Failure::new("invalid-config", error))
}

/// The folder a Claude agent on `account` runs with: `None` for the first account (and an agent
/// of before), which runs as Claude Code does on its own. Why it cannot start when this machine
/// has no account of that name, or that account is not signed in here.
pub fn folder(paths: &Paths, account: Option<&str>) -> Result<Option<PathBuf>, String> {
    let Some(name) = account.filter(|name| *name != DEFAULT_ACCOUNT) else {
        return Ok(None);
    };
    let settings = Settings::load(paths)?;
    let Some(account) = settings.accounts.iter().find(|a| a.name == name) else {
        return Err(format!(
            "this machine has no Claude account named {name}: add it in Settings, Agents, and \
             sign in to it"
        ));
    };
    if !signed_in(&account.folder) {
        return Err(format!(
            "this machine's Claude account {name} is not signed in: sign in to it in a terminal \
             (CLAUDE_CONFIG_DIR={} claude, then /login), then start the session again",
            account.folder.display()
        ));
    }
    Ok(Some(account.folder.clone()))
}

/// The account a turn of an agent on `provider` is counted on: its tree's for Claude, the first
/// one for an agent of before; none, empty, for another provider.
pub fn counted(provider: &str, account: Option<&str>) -> String {
    match provider {
        "claude" => account.unwrap_or(DEFAULT_ACCOUNT).to_owned(),
        _ => String::new(),
    }
}

/// Answers `provider.add_account`, `provider.remove_account` and `provider.set_account`.
pub fn call(daemon: &Daemon, method: &str, params: Value) -> Result<Value, Failure> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Asked {
        provider: String,
        name: String,
        #[serde(default)]
        folder: Option<PathBuf>,
    }
    let Asked {
        provider,
        name,
        folder,
    } = serde_json::from_value(params)?;
    if !provider::known(&provider) {
        return Err(Failure::new(
            "not-found",
            format!(
                "there is no provider {provider}: the providers are {}",
                provider::NAMES.join(", ")
            ),
        ));
    }
    if !WITH_ACCOUNTS.contains(&provider.as_str()) {
        return Err(Failure::refused("only Claude has accounts"));
    }
    let changed = match method {
        "provider.add_account" => {
            let folder = folder.ok_or_else(|| {
                Failure::new("invalid-params", "an account is added with its folder")
            })?;
            // `~/…` is the home of the user the daemon runs for, on its own machine.
            let folder = folder
                .to_str()
                .and_then(crate::projects::home_expanded)
                .unwrap_or(folder);
            edit(&daemon.paths, &provider, |settings| {
                if let Some(why) = provider::refuse_account(&settings.accounts, &name, &folder) {
                    return Err(Failure::refused(why));
                }
                settings.accounts.push(Account { name, folder });
                Ok(true)
            })?
        }
        "provider.remove_account" => edit(&daemon.paths, &provider, |settings| {
            if name == DEFAULT_ACCOUNT {
                return Err(Failure::refused(
                    "the first account stays: it is the folder Claude Code uses on its own",
                ));
            }
            let before = settings.accounts.len();
            settings.accounts.retain(|account| account.name != name);
            if settings.accounts.len() == before {
                return Err(no_account(&name));
            }
            if settings.account.as_deref() == Some(name.as_str()) {
                settings.account = None;
            }
            Ok(true)
        })?,
        _ => edit(&daemon.paths, &provider, |settings| {
            if name != DEFAULT_ACCOUNT && !settings.accounts.iter().any(|a| a.name == name) {
                return Err(no_account(&name));
            }
            let chosen = (name != DEFAULT_ACCOUNT).then_some(name);
            if settings.account == chosen {
                return Ok(false);
            }
            settings.account = chosen;
            Ok(true)
        })?,
    };
    let settings =
        Settings::load(&daemon.paths).map_err(|error| Failure::new("invalid-config", error))?;
    let accounts = listed(&settings);
    if changed {
        daemon
            .emit(
                "provider.accounts_changed",
                json!({"provider": provider, "accounts": accounts}),
            )
            .map_err(|error| Failure::new("unavailable", error.to_string()))?;
    }
    Ok(json!({"accounts": accounts}))
}

fn no_account(name: &str) -> Failure {
    Failure::new("not-found", format!("there is no account named {name}"))
}

/// Changes the accounts under the provider's table of `providers.toml` with `change`, the rest of
/// the file kept as the user wrote it. Whether it changed.
fn edit(
    paths: &Paths,
    provider: &str,
    change: impl FnOnce(&mut Settings) -> Result<bool, Failure>,
) -> Result<bool, Failure> {
    let mut refused = None;
    let changed = crate::providers::edit_judge(paths, |before, document| {
        let mut settings = before.clone();
        match change(&mut settings) {
            Ok(false) => return false,
            Ok(true) => {}
            Err(failure) => {
                refused = Some(failure);
                return false;
            }
        }
        if !document.contains_key(provider) {
            document.insert(provider, toml_edit::Item::Table(toml_edit::Table::new()));
        }
        let Some(table) = document[provider].as_table_like_mut() else {
            refused = Some(Failure::new(
                "invalid-config",
                format!("providers.toml: {provider}: not a table"),
            ));
            return false;
        };
        match &settings.account {
            Some(active) => {
                table.insert("account", toml_edit::value(active.as_str()));
            }
            None => {
                table.remove("account");
            }
        }
        if settings.accounts.is_empty() {
            table.remove("accounts");
        } else {
            let mut accounts = toml_edit::ArrayOfTables::new();
            for account in &settings.accounts {
                let mut row = toml_edit::Table::new();
                row.insert("name", toml_edit::value(account.name.as_str()));
                row.insert(
                    "folder",
                    toml_edit::value(account.folder.to_string_lossy().as_ref()),
                );
                accounts.push(row);
            }
            table.insert("accounts", toml_edit::Item::ArrayOfTables(accounts));
        }
        true
    })?;
    match refused {
        Some(failure) => Err(failure),
        None => Ok(changed),
    }
}

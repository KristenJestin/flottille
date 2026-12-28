//! Claude's accounts (`docs/agents.md`, "Accounts"): each a folder where Claude Code keeps its
//! sign-in (`CLAUDE_CONFIG_DIR`), by a name. The first one is the folder Claude Code uses on its
//! own; the user adds the others and chooses the active one, which new sessions start on. A
//! sign-in is only ever checked for its presence: its file is never opened.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use flottille_core::agent::{Agent, AgentState};
use flottille_core::paths::Paths;
use flottille_core::provider::{self, Account, DEFAULT_ACCOUNT, Settings, WITH_ACCOUNTS};
use flottille_core::store::Next;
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

/// Whether the folder is signed in: its sign-in file is there, never opened. A link to nothing is
/// no sign-in.
fn signed_in(folder: &Path) -> bool {
    std::fs::metadata(sign_in_file(folder)).is_ok_and(|meta| meta.is_file())
}

/// This machine's folders, set at the daemon's start: the gate reads the accounts from them
/// without being given them.
static PATHS: OnceLock<Paths> = OnceLock::new();

/// The state of `providers.toml` (its time and size), `None` when it is not there.
type FileState = Option<(SystemTime, u64)>;

/// What was last read of `providers.toml`: the state it was read in, and the last settings that
/// could be read, kept while the file cannot be.
static READ: Mutex<Option<(FileState, Settings)>> = Mutex::new(None);

/// Sets this machine's folders: the daemon's start, once.
pub fn init(paths: &Paths) {
    let _ = PATHS.set(paths.clone());
    // Read once now: a file broken later still leaves these settings to the gate.
    known();
}

/// The settings as `providers.toml` says them now, read again only when the file changed
/// (its time and size); `None` before [`init`] (a test of a part alone). A file that cannot be read
/// as settings (a typo of the user's) leaves the last settings that could be, which [`init`] read
/// first and every change read again at once, with the folders the file names besides, read
/// without checking the rest: the accounts' folders stay guarded.
fn known() -> Option<Settings> {
    let paths = PATHS.get()?;
    let mut read = READ.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let state = file_state(paths);
    if let Some((was, settings)) = read.as_ref()
        && *was == state
    {
        return Some(settings.clone());
    }
    Some(read_again(paths, &mut read, state))
}

/// The state of `providers.toml`.
fn file_state(paths: &Paths) -> FileState {
    std::fs::metadata(provider::file(paths))
        .ok()
        .and_then(|meta| Some((meta.modified().ok()?, meta.len())))
}

/// Reads `providers.toml` into `read`, its state `state`: the last settings, and the folders the
/// file names, when it cannot be read as settings.
fn read_again(
    paths: &Paths,
    read: &mut Option<(FileState, Settings)>,
    state: FileState,
) -> Settings {
    let settings = match Settings::load(paths) {
        Ok(settings) => settings,
        Err(_) => {
            let mut kept = read.take().map(|(_, last)| last).unwrap_or_default();
            let text = std::fs::read_to_string(provider::file(paths)).unwrap_or_default();
            for folder in provider::account_folders_of(&text) {
                if !kept.removed_folders.contains(&folder) {
                    kept.removed_folders.push(folder);
                }
            }
            kept
        }
    };
    *read = Some((state, settings.clone()));
    settings
}

/// Reads the settings again at once after a write of the daemon's own, which may keep the file's
/// time and size: the gate is never left without them.
fn reread() {
    let Some(paths) = PATHS.get() else {
        return;
    };
    let mut read = READ.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let state = file_state(paths);
    read_again(paths, &mut read, state);
}

/// The folders where Claude Code keeps a sign-in other than `~/.claude`, which the gate knows by
/// its name (`gate.rs`, "agent_folder"): the daemon's own `$CLAUDE_CONFIG_DIR` and every account's,
/// each as written and where it leads. The gate treats each as `~/.claude`: a login's place.
pub fn login_folders() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .into_iter()
        .collect();
    if let Some(settings) = known() {
        folders.extend(settings.accounts.into_iter().map(|account| account.folder));
        // A removed account's sign-in may still be there, or come back with its drive: guarded.
        folders.extend(settings.removed_folders);
    }
    let real: Vec<PathBuf> = folders
        .iter()
        .filter_map(|folder| crate::place::real_path(folder).ok())
        .collect();
    folders.extend(real);
    folders.sort();
    folders.dedup();
    folders
}

/// The folder of the active account: where Flottille's own questions run (the Auto judge, the
/// compactor, the reading of the models), and where a sign-in is looked for.
pub fn active_folder() -> Option<PathBuf> {
    let settings = known();
    let active = settings.as_ref().map(Settings::active_account);
    settings
        .as_ref()
        .and_then(|settings| {
            settings
                .accounts
                .iter()
                .find(|a| Some(a.name.as_str()) == active)
        })
        .map(|account| account.folder.clone())
        .or_else(default_folder)
}

/// The name of the active account, as `providers.toml` says it now; `None` before [`init`].
/// Flottille's own questions (the Auto judge, the compactor, the reading of the models) run on it:
/// a user signed in to work accounts only gets a judge that works.
pub fn active_name() -> Option<String> {
    known().map(|settings| settings.active_account().to_owned())
}

/// A folder as it is on the disk: every link followed, a part that is not there yet kept as
/// written.
fn real(folder: &Path) -> PathBuf {
    crate::place::real_path(folder).unwrap_or_else(|_| folder.to_owned())
}

/// Why `folder` cannot be an account's: in a project, a workspace or a folder of Flottille's own,
/// where an agent works or Flottille keeps its state, or holding one (the home itself): the gate
/// guards an account's folder whole, and what is in it would be out of every agent's reach.
fn misplaced(daemon: &Daemon, folder: &Path) -> Option<String> {
    let said = |relation: &str, what: String| {
        Some(format!(
            "{} {relation} {what}: an account's folder is a folder of its own, outside every \
             project and Flottille's folders",
            folder.display()
        ))
    };
    let paths = &daemon.paths;
    for own in [&paths.data, &paths.state, &paths.config, &paths.runtime] {
        let own = real(own);
        if folder.starts_with(&own) {
            return said("is in", "a folder of Flottille's own".into());
        }
        if own.starts_with(folder) {
            return said("holds", format!("Flottille's folder {}", own.display()));
        }
    }
    let mut places: Vec<(PathBuf, String)> = Vec::new();
    for project in crate::projects::all(daemon) {
        places.push((
            real(&project.folder),
            format!("the project {}", project.name),
        ));
        places.push((
            real(&project.workspaces_root),
            format!("the workspaces of the project {}", project.name),
        ));
    }
    let workspaces = daemon
        .read(|store| store.workspaces(None))
        .unwrap_or_default();
    places.extend(workspaces.iter().map(|workspace| {
        (
            real(&workspace.folder),
            format!("the workspace {} of {}", workspace.name, workspace.project),
        )
    }));
    for (place, what) in places {
        if folder.starts_with(&place) {
            return said("is in", format!("{what}, where agents work"));
        }
        if place.starts_with(folder) {
            return said("holds", format!("{what}, where agents work"));
        }
    }
    None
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

/// The accounts of `provider` an agent can run on now, by name. A key in the environment signs every
/// one in as the same: one alone is then named.
pub fn usable(paths: &Paths, provider: &str, settings: &Settings) -> Vec<String> {
    let mut usable: Vec<String> = all(settings)
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| cannot_run(paths, provider, name).is_none())
        .collect();
    let by_key = crate::providers::get(provider).is_some_and(|provider| {
        let set = |key: &&str| std::env::var_os(key).is_some_and(|value| !value.is_empty());
        provider.api_keys.iter().any(set)
    });
    if by_key {
        usable.truncate(1);
    }
    usable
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

/// Whether `provider` has more than one account on this machine: something to choose.
pub fn several(paths: &Paths, provider: &str) -> bool {
    WITH_ACCOUNTS.contains(&provider)
        && Settings::load(paths).is_ok_and(|settings| !settings.accounts.is_empty())
}

/// The accounts of `provider` a bot may run on, as its settings offer them: each with how much of it
/// is used, in percent, `null` until a session on it said it. `chosen` is among them when this
/// machine no longer has it, and says so (`here`). Empty while there is nothing to choose.
pub fn offered(daemon: &Daemon, provider: &'static str, chosen: Option<&str>) -> Value {
    let settings = match Settings::load(&daemon.paths) {
        Ok(settings) if WITH_ACCOUNTS.contains(&provider) => settings,
        _ => return json!([]),
    };
    let Value::Array(mut offered) = listed(&settings) else {
        return json!([]);
    };
    let gone = chosen.filter(|chosen| offered.iter().all(|account| account["name"] != *chosen));
    if offered.len() == 1 && gone.is_none() {
        return json!([]);
    }
    for account in &mut offered {
        let name = account["name"].as_str().unwrap_or_default().to_owned();
        account["here"] = true.into();
        account["used"] = crate::providers::most_used(daemon, provider, &name)
            .max(crate::quota::spent(daemon, provider, &name, None).then_some(100))
            .into();
    }
    offered.extend(gone.map(|name| {
        json!({"name": name, "folder": null, "signed_in": false, "active": false, "here": false,
            "used": null})
    }));
    json!(offered)
}

/// The account a new root starts on: the active one.
pub fn active(paths: &Paths) -> Result<String, Failure> {
    Settings::load(paths)
        .map(|settings| settings.active_account().to_owned())
        .map_err(|error| Failure::new("invalid-config", error))
}

/// How the reasons an agent cannot run on its account start ([`folder`]).
pub const NOT_THERE: &str = "this machine has no Claude account named ";
pub const SIGNED_OUT: &str = "this machine's Claude account ";
/// How the reason of one signed out ends, for a session.
pub const START_AGAIN: &str = "then start the session again";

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
            "{NOT_THERE}{name}: add it in Settings, Agents, and \
             sign in to it"
        ));
    };
    if !signed_in(&account.folder) {
        return Err(format!(
            "{SIGNED_OUT}{name} is not signed in: sign in to it in a terminal \
             (CLAUDE_CONFIG_DIR={} claude, then /login), {START_AGAIN}",
            account.folder.display()
        ));
    }
    Ok(Some(account.folder.clone()))
}

/// Why an agent of `provider` cannot run on `account` now, `None` when it can: this machine has it,
/// signed in, or something else signs the first one in (a variable of the environment).
pub fn cannot_run(paths: &Paths, provider: &str, account: &str) -> Option<String> {
    if let Err(why) = folder(paths, Some(account)) {
        return Some(why);
    }
    let provider = crate::providers::get(provider)?;
    let runs = account != DEFAULT_ACCOUNT
        || crate::providers::overridden(provider).is_some()
        || provider
            .api_keys
            .iter()
            .any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()))
        || default_folder().as_deref().is_some_and(signed_in);
    (!runs).then(|| {
        format!(
            "{SIGNED_OUT}{account} is not signed in: sign in to it in a terminal (claude, then \
             /login), {START_AGAIN}"
        )
    })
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
            // Kept where it leads, so that the gate and the checks below see the real folder.
            let folder = match folder.is_absolute() {
                true => real(&folder),
                false => folder,
            };
            if folder.is_absolute()
                && let Some(why) = misplaced(daemon, &folder)
            {
                return Err(Failure::refused(why));
            }
            edit(&daemon.paths, &provider, |settings| {
                if let Some(why) = provider::refuse_account(&settings.accounts, &name, &folder) {
                    return Err(Failure::refused(why));
                }
                let taken = default_folder()
                    .map(|first| (DEFAULT_ACCOUNT.to_owned(), first))
                    .into_iter()
                    .chain(
                        settings
                            .accounts
                            .iter()
                            .map(|a| (a.name.clone(), a.folder.clone())),
                    )
                    .find(|(_, other)| real(other) == folder);
                if let Some((other, _)) = taken {
                    return Err(Failure::refused(format!(
                        "{} is the folder of the account {other} already: each account has a \
                         folder of its own",
                        folder.display()
                    )));
                }
                // A folder removed before is an account's again.
                settings
                    .removed_folders
                    .retain(|removed| real(removed) != folder);
                settings.accounts.push(Account { name, folder });
                Ok(true)
            })?
        }
        "provider.remove_account" => {
            if name == DEFAULT_ACCOUNT {
                return Err(Failure::refused(
                    "the first account stays: it is the folder Claude Code uses on its own",
                ));
            }
            // Its folder would leave the gate's guard while a session still signs in from it. The
            // check and the removal are one step under the store's lock, which an agent made
            // takes to be written: none starts on it in between.
            let paths = daemon.paths.clone();
            daemon
                .write(|store| {
                    // At rest and about to go elsewhere, one runs on the account it leaves no more.
                    let uses = |agent: &Agent, next: Option<&Next>| {
                        let leaves = agent.state == AgentState::Idle
                            && next.is_some_and(|next| {
                                let to = next.provider.as_deref().unwrap_or(&provider);
                                (to != provider || next.account != name)
                                    && crate::providers::get(to).is_some_and(|to| {
                                        crate::places::can_run(&paths, to, &next.account)
                                    })
                            });
                        (agent.account.as_deref() == Some(name.as_str()) && !leaves)
                            || next.is_some_and(|next| next.account == name)
                    };
                    let mut running = Vec::new();
                    for agent in store.live_agents()? {
                        if uses(&agent, store.next(&agent.id)?.as_ref()) {
                            running.push(match agent.title {
                                Some(title) => format!("{} ({title})", agent.id),
                                None => agent.id,
                            });
                        }
                    }
                    if !running.is_empty() {
                        return Ok((
                            Err(Failure::refused(format!(
                                "the account {name} is in use by {}: stop {} first",
                                running.join(", "),
                                if running.len() == 1 { "it" } else { "them" }
                            ))),
                            None,
                        ));
                    }
                    // A bot runs on its account as a session does, though no list of sessions
                    // holds it; nobody stops it, and it changes account.
                    let mut bots = Vec::new();
                    for bot in store.bot_records()? {
                        let next = store.next(&bot.id)?;
                        if !bot.state.is_final() && uses(&bot, next.as_ref()) {
                            let named = store.bot(&bot.id)?.map(|bot| bot.name);
                            bots.push(format!("{} ({})", bot.id, named.unwrap_or_default()));
                        }
                    }
                    if !bots.is_empty() {
                        return Ok((
                            Err(Failure::refused(format!(
                                "the account {name} is in use by {}: choose another one in {} \
                                 settings first",
                                bots.join(", "),
                                if bots.len() == 1 { "its" } else { "their" }
                            ))),
                            None,
                        ));
                    }
                    Ok((remove(&paths, &provider, &name), None))
                })
                .map_err(|error| Failure::new("unavailable", error.to_string()))??;
            // Another account may take its name.
            crate::providers::forget_limits(daemon, &provider, Some(&name));
            crate::quota::account_removed(daemon, &provider, &name);
            true
        }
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
    reread();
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

/// Removes the account `name` of `provider`: its folder is kept among the removed ones, which the
/// gate keeps guarding, since its sign-in may still be there.
fn remove(paths: &Paths, provider: &str, name: &str) -> Result<bool, Failure> {
    edit(paths, provider, |settings| {
        let Some(at) = settings.accounts.iter().position(|a| a.name == name) else {
            return Err(no_account(name));
        };
        let gone = settings.accounts.remove(at);
        if !settings.removed_folders.contains(&gone.folder) {
            settings.removed_folders.push(gone.folder);
        }
        if settings.account.as_deref() == Some(name) {
            settings.account = None;
        }
        Ok(true)
    })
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
        if settings.removed_folders.is_empty() {
            table.remove("removed_folders");
        } else {
            let mut removed = toml_edit::Array::new();
            for folder in &settings.removed_folders {
                removed.push(folder.to_string_lossy().as_ref());
            }
            table.insert("removed_folders", toml_edit::value(removed));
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
